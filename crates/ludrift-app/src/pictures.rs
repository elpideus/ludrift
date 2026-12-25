//! A game's pictures, chosen by hand (`art.*`): for each kind (cover, background, logo, icon),
//! SteamGridDB's to pick from (with a key), a picture file of one's own, none, or the store's again.
//! What's picked here stays, whatever the stores or an update bring. And where the logo sits.
//!
//! It's a tab of the game's settings ([`crate::game_tabs`]). What narrows the pictures is
//! [`crate::picture_filters`]'s. Only the rows near the view are drawn, so
//! only their pictures are fetched; the next page is asked for as the last row comes near.

use crate::controls::{self, Off as _};
use crate::data::{self, Library};
use crate::downloads::pick;
use crate::fade;
use crate::game_menu::{beside, line};
use crate::goto::{self, Goto};
use crate::help;
use crate::i18n::{t, tf};
use crate::keys::CloseTop;
use crate::looks::Looks;
use crate::menus;
use crate::picture_filters::{Hidden, Kind, Moving, Wanted, language_name, style_name};
use crate::remote;
use crate::shell::Shell;
use crate::sift;
use crate::theme;
use crate::video::{Setup, VideoView};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, FontWeight,
    Global, ImgResourceLoader, IntoElement, ObjectFit, ParentElement, Pixels, Render, RenderImage,
    Resource, Rgba, SharedString, WeakEntity, Window, anchored, canvas, deferred, div, img, point,
    prelude::*, px,
};
use ludrift_core::Engine;
use ludrift_core::prefs::LogoPlace;
use ludrift_video::{Options, Player};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Between the pictures.
const GAP: f32 = 10.;
/// Pictures kept read once they're far from the view: more than these are let go of.
const KEPT: usize = 120;
/// First frames of animated pictures read at once.
const AT_ONCE: usize = 3;
/// How long an answer may take before the list it replaces is dimmed.
const SLOW: Duration = Duration::from_millis(400);
/// How often it's looked whether a key was given, while there's none.
const KEY_LOOK: Duration = Duration::from_secs(2);

/// A picture to choose from (`art.options`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Picture {
    /// SteamGridDB's number for it.
    id: u64,
    url: String,
    thumb: String,
    width: u32,
    height: u32,
    style: Option<String>,
    animated: bool,
    mime: Option<String>,
    language: Option<String>,
    author: Option<String>,
}

/// A page of them.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Page {
    pictures: Vec<Picture>,
    page: usize,
    total: usize,
    more: bool,
    languages: Vec<String>,
    every_language: bool,
}

/// Whether a SteamGridDB key is set, where logos sit, and whether names show beside the ones in the
/// middle (`art.settings`).
#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    steamgriddb_key: bool,
    #[serde(default)]
    logo_place: LogoPlace,
    #[serde(default)]
    name_with_logo: bool,
}

/// A game's picture of a kind as it's shown now (`art.shown`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Now {
    from: String,
    picture: Option<String>,
    store: Option<String>,
    spare: bool,
}

impl Now {
    /// It was said here, not by the stores: it can be taken back.
    fn by_hand(&self) -> bool {
        matches!(self.from.as_str(), "hand" | "none")
    }

    /// Where it comes from, in a line.
    fn line(&self) -> String {
        match (self.from.as_str(), &self.picture) {
            ("none", _) => t("pictures-now-cleared").into(),
            ("hand", Some(p)) if !p.starts_with("http") => {
                let file = Path::new(p).file_name().unwrap_or_default();
                let file = file.to_string_lossy().into_owned();
                tf("pictures-now-file", &[("file", file.into())])
            }
            ("hand", Some(p))
                if remote::host(p).is_some_and(|h| h.ends_with("steamgriddb.com")) =>
            {
                t("pictures-now-picked-griddb").into()
            }
            ("hand", _) => t("pictures-now-picked").into(),
            (_, None) => t("pictures-now-none").into(),
            ("steam", _) => t("pictures-now-spare-steam").into(),
            ("steamgriddb", _) if self.spare => t("pictures-now-spare-griddb").into(),
            ("steamgriddb", _) => t("pictures-now-griddb").into(),
            _ => match &self.store {
                Some(s) => tf(
                    "pictures-now-from",
                    &[("store", data::store_label(s).into())],
                ),
                None => t("pictures-now-store").into(),
            },
        }
    }
}

/// What was found of a kind: the pages asked for so far.
#[derive(Default)]
struct Found {
    pictures: Vec<Rc<Picture>>,
    page: usize,
    total: usize,
    more: bool,
}

impl Found {
    /// The next page, after the ones before it.
    fn add(&mut self, page: Page) {
        // one that moved from a page to the next meanwhile is there already
        let mut seen: HashSet<String> = self.pictures.iter().map(|p| p.url.clone()).collect();
        self.pictures.extend(
            page.pictures
                .into_iter()
                .filter(|p| seen.insert(p.url.clone()))
                .map(Rc::new),
        );
        self.page = page.page;
        self.total = page.total;
        self.more = page.more;
    }

    /// How many match. SteamGridDB counts a few it doesn't give: once all are here, they're counted.
    fn count(&self) -> usize {
        match self.more {
            true => self.total,
            false => self.pictures.len(),
        }
    }
}

/// One kind's list.
struct List {
    wanted: Wanted,
    /// What the pictures shown were asked with (`None`: nothing was asked yet).
    asked: Option<Wanted>,
    /// The number of the last question: an answer to an older one is dropped.
    question: u64,
    /// The pictures (an error: none to show, and why). The old ones stay until the new ones come.
    found: Option<Result<Found, String>>,
    /// An answer is on its way, to replace them; and it takes long.
    waiting: bool,
    slow: bool,
    /// The next page is on its way, or why it didn't come.
    turning: bool,
    stuck: Option<String>,
    languages: BTreeSet<String>,
    /// Those are all there are.
    every_language: bool,
}

impl List {
    /// Keeps the languages a page tells of; the last one read of all the pictures completes them.
    fn learn(&mut self, page: &Page) {
        self.languages.extend(page.languages.iter().cloned());
        let all = self.asked.as_ref().is_some_and(Wanted::every_language);
        self.every_language |= all && (page.every_language || !page.more);
    }

    /// Whether SteamGridDB wants a key, or another one.
    fn wants_key(&self) -> bool {
        matches!(&self.found, Some(Err(e)) if goto::fix_for(e) == Some(Goto::SteamGridDb))
    }
}

/// A menu that stays open while something in it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Language,
    Hidden,
}

/// A filter's choice: its name, whether it's the one picked, and what picking it changes.
type Choice = (SharedString, bool, Rc<dyn Fn(&mut Wanted)>);

/// An animated picture's first frame.
enum Still {
    Coming,
    Here(Arc<RenderImage>),
    Failed,
}

/// The pictures of a game, to choose by hand.
pub struct Pictures {
    engine: Arc<Engine>,
    game: i64,
    kind: Kind,
    lists: [List; 4],
    now: HashMap<String, Now>,
    /// Where logos sit (Settings), and this game's (`None`: as there).
    place_said: LogoPlace,
    place_own: Option<LogoPlace>,
    /// Whether the name shows beside a logo in the middle, likewise.
    named_said: bool,
    named_own: Option<bool>,
    error: Option<String>,
    /// There's no SteamGridDB key: it's looked for one now and then.
    keyless: bool,
    /// What's being changed: a picture's address, or "" for the rest.
    busy: Option<String>,
    menu: Option<Menu>,
    /// The picture seen larger, by its place in the list, and what had the keyboard before.
    larger: Option<usize>,
    focus: FocusHandle,
    focused: Option<(AnyWindowHandle, FocusHandle)>,
    playing: Option<(String, Entity<VideoView>)>,
    stills: HashMap<String, Still>,
    /// The pictures read so far, by their address: let go of when they're too many.
    read: HashSet<String>,
    /// Where the list was when it was last drawn.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// For pictures and tests of the window: answers the actions in the engine's place (`None`: no
/// answer ever comes).
type Answers = dyn Fn(&str, &Value) -> Option<Result<Value, String>>;
struct Rehearsed(Rc<Answers>);
impl Global for Rehearsed {}

/// Has these answers stand for the engine's, for pictures and tests.
pub fn rehearse(
    answers: impl Fn(&str, &Value) -> Option<Result<Value, String>> + 'static,
    cx: &mut App,
) {
    cx.set_global(Rehearsed(Rc::new(answers)));
}

/// The kind the next Pictures tab of a game begins with.
#[derive(Default)]
struct Begin(Option<(i64, Kind)>);
impl Global for Begin {}

/// Opens the settings of the game whose page is shown at its pictures of a kind.
fn open_at(shell: &WeakEntity<Shell>, game: i64, kind: Kind, cx: &mut App) {
    cx.set_global(Begin(Some((game, kind))));
    shell
        .update(cx, |s, cx| s.game_settings_at("pictures", cx))
        .ok();
}

// ---- where a logo sits ----

pub(crate) fn place_name(place: LogoPlace) -> &'static str {
    t(match place {
        LogoPlace::Maker => "pictures-logo-place-maker",
        LogoPlace::BottomLeft => "pictures-logo-place-bottom-left",
        LogoPlace::Center => "pictures-logo-place-center",
    })
}

/// "As in Settings (bottom left)"
fn place_as_said(said: LogoPlace) -> String {
    let place = place_name(said).to_lowercase();
    tf("pictures-logo-place-as-said", &[("place", place.into())])
}

/// The places a game's logo can have, the one it has ticked: `own` of its own, else as `said` in
/// Settings. `pick` puts it there.
fn place_items(
    mut menu: PopupMenu,
    (said, own): (LogoPlace, Option<LogoPlace>),
    pick: impl Fn(Option<LogoPlace>, &mut App) + 'static,
) -> PopupMenu {
    let pick = Rc::new(pick);
    let choice = |label: SharedString, place: Option<LogoPlace>| {
        let pick = pick.clone();
        controls::menu_choice(label, own == place).on_click(move |_, _, cx| pick(place, cx))
    };
    menu = menu
        .item(choice(place_as_said(said).into(), None))
        .item(PopupMenuItem::separator());
    for place in [LogoPlace::Maker, LogoPlace::BottomLeft, LogoPlace::Center] {
        menu = menu.item(choice(place_name(place).into(), Some(place)));
    }
    menu
}

/// What can be done with the pictures on a game's page: where its logo sits, another logo or
/// background, none of them, or the ones its sources have again. For the menu of whatever stands for
/// the game whose page is shown.
pub fn picture_items(
    menu: PopupMenu,
    game: i64,
    library: &WeakEntity<Library>,
    shell: &WeakEntity<Shell>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(l) = library.upgrade() else {
        return menu;
    };
    let (g, said, named) = {
        let l = l.read(cx);
        let Some(g) = l.game(game).cloned() else {
            return menu;
        };
        let named = (l.logo_place_of(&g) == LogoPlace::Center).then(|| l.name_with_logo_of(&g));
        (g, l.logo_place, named)
    };
    let cleared = |kind: Kind| g.cleared.iter().any(|k| k == kind.key());
    // (without a logo it's the name that sits there)
    let menu = match cleared(Kind::Logo) {
        true => menu,
        false => {
            let (weak, own) = (library.clone(), g.logo_place);
            menu.submenu_with_icon(
                Some(beside(Icon::new(Lucide::Move))),
                t("pictures-logo-place"),
                window,
                cx,
                move |menu, _, _| {
                    let weak = weak.clone();
                    place_items(menu, (said, own), move |place, cx| {
                        weak.update(cx, |l, cx| l.place_logo(game, place, cx)).ok();
                    })
                },
            )
        }
    };
    let menu = match named {
        None => menu,
        Some(on) => {
            let weak = library.clone();
            let words = t(if on {
                "pictures-no-name"
            } else {
                "pictures-name"
            });
            menu.item(
                line(Icon::new(Lucide::Type), words, false).on_click(move |_, _, cx| {
                    weak.update(cx, |l, cx| l.name_logo(game, !on, cx)).ok();
                }),
            )
        }
    };
    let change = |kind: Kind, words: &'static str| {
        let shell = shell.clone();
        line(Icon::new(Lucide::Image), t(words), false)
            .on_click(move |_, _, cx| open_at(&shell, game, kind, cx))
    };
    let mut menu = menu
        .item(change(Kind::Logo, "pictures-change-logo"))
        .item(change(Kind::Hero, "pictures-change-background"));
    let mut ends = Vec::new();
    for (kind, there, clear, back) in [
        (
            Kind::Logo,
            g.art.logo.is_some(),
            "pictures-no-logo",
            "pictures-logo-back",
        ),
        (
            Kind::Hero,
            g.art.hero.is_some(),
            "pictures-no-background",
            "pictures-background-back",
        ),
    ] {
        let weak = library.clone();
        if cleared(kind) {
            ends.push(
                line(Icon::new(Lucide::Undo2), t(back), false).on_click(move |_, _, cx| {
                    weak.update(cx, |l, cx| l.restore_picture(game, kind.key(), cx))
                        .ok();
                }),
            );
        } else if there {
            ends.push(line(Icon::new(Lucide::ImageOff), t(clear), false).on_click(
                move |_, _, cx| {
                    weak.update(cx, |l, cx| l.clear_picture(game, kind.key(), cx))
                        .ok();
                },
            ));
        }
    }
    if !ends.is_empty() {
        menu = menu.item(PopupMenuItem::separator());
    }
    ends.into_iter().fold(menu, PopupMenu::item)
}

// ---- how the pictures are laid out ----

/// How one kind's pictures stand in a list of a width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lay {
    columns: usize,
    width: f32,
    height: f32,
}

impl Lay {
    fn of(kind: Kind, room: f32) -> Lay {
        // the narrowest one gets, and its width over its height
        let (least, shape) = match kind {
            Kind::Cover => (112., 2. / 3.),
            Kind::Hero => (250., 1920. / 620.),
            Kind::Logo => (170., 2.),
            Kind::Icon => (76., 1.),
        };
        // a little larger where there's a lot of room
        let least = least * (1. + ((room - 700.) / 2000.).clamp(0., 0.4));
        let columns = (((room + GAP) / (least + GAP)).floor() as usize).max(1);
        let width = ((room - GAP * (columns - 1) as f32) / columns as f32).max(1.);
        Lay {
            columns,
            width,
            height: (width / shape).round(),
        }
    }

    /// From one row to the next.
    fn step(&self) -> f32 {
        self.height + GAP
    }

    fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }

    /// The rows in the view, or a scroll away from it: the list starts at `top` in a window `view`
    /// high.
    fn near(&self, top: f32, view: f32, rows: usize) -> Range<usize> {
        let reach = view * 0.6;
        let first = ((-top - reach) / self.step()).floor().max(0.) as usize;
        let last = ((view + reach - top) / self.step()).ceil().max(0.) as usize;
        first.min(rows)..last.min(rows)
    }

    /// A place in the list, empty.
    fn cell(&self, n: usize) -> gpui_kit::Div {
        div()
            .absolute()
            .left(px((n % self.columns) as f32 * (self.width + GAP)))
            .top(px((n / self.columns) as f32 * self.step()))
            .w(px(self.width))
            .h(px(self.height))
    }

    /// The list, while it's on its way.
    fn shape(self, high: f32) -> AnyElement {
        let rows = (high / self.step()).ceil().max(1.) as usize;
        div()
            .relative()
            .w_full()
            .h(px(high))
            .overflow_hidden()
            .children(
                (0..rows * self.columns)
                    .map(|n| self.cell(n).child(fade::bone().size_full().rounded_lg())),
            )
            .into_any_element()
    }
}

/// How large a picture is shown in a room: as large as fits, a small one twice its size at most. One
/// whose size isn't known takes all of it.
fn larger_size(own: (u32, u32), room: (f32, f32)) -> (f32, f32) {
    let (w, h) = (own.0 as f32, own.1 as f32);
    if w < 1. || h < 1. {
        return room;
    }
    let by = (room.0 / w).min(room.1 / h).min(2.);
    (w * by, h * by)
}

/// What's behind a picture that shows through: a logo or an icon. White words need a dark one, black
/// words a light one.
fn plate(kind: Kind, style: Option<&str>) -> Rgba {
    match (kind, style, theme::is_light()) {
        (Kind::Logo, Some("black"), true) => theme::hover(),
        (Kind::Logo, Some("black"), false) => theme::text_dim(),
        (Kind::Logo, _, true) => theme::text_dim(),
        (Kind::Icon, _, true) => theme::hover(),
        _ => theme::card(),
    }
}

// ---- what a picture is, in words ----

fn file_type(mime: &str) -> String {
    match mime {
        "image/png" => "PNG".into(),
        "image/jpeg" => "JPEG".into(),
        "image/webp" => "WebP".into(),
        "image/vnd.microsoft.icon" => "ICO".into(),
        other => other.rsplit('/').next().unwrap_or(other).to_uppercase(),
    }
}

/// "Alternate · 600 × 900 · PNG · English"
fn facts(p: &Picture) -> String {
    let size = (p.width > 0 && p.height > 0).then(|| format!("{} × {}", p.width, p.height));
    // (an animated PNG is drawn as its first frame: gpui plays only WebP and GIF)
    let moves = p.animated.then(|| match p.mime.as_deref() {
        Some("image/png") => t("pictures-animated-still"),
        _ => t("pictures-animated"),
    });
    [
        p.style.as_deref().map(|s| style_name(s).to_string()),
        size,
        p.mime.as_deref().map(file_type),
        p.language.as_deref().map(|l| language_name(l).to_string()),
        moves.map(String::from),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A picture's page on SteamGridDB.
fn page_of(kind: Kind, id: u64) -> Option<String> {
    let kind = match kind {
        Kind::Cover => "grid",
        Kind::Hero => "hero",
        Kind::Logo => "logo",
        Kind::Icon => "icon",
    };
    (id > 0).then(|| format!("https://www.steamgriddb.com/{kind}/{id}"))
}

fn by(p: &Picture) -> Option<String> {
    let author = p.author.as_deref()?;
    Some(tf("pictures-by", &[("author", author.into())]))
}

fn dim(text: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .text_sm()
        .text_color(theme::text_dim())
        .child(text.into())
}

/// Where Ludrift shows a kind of picture.
fn used_for(kind: Kind) -> &'static str {
    t(match kind {
        Kind::Cover => "pictures-cover-used",
        Kind::Hero => "pictures-background-used",
        Kind::Logo => "pictures-logo-used",
        Kind::Icon => "pictures-icon-used",
    })
}

impl Pictures {
    /// It's as wide as its place and as long as its pictures: the window it's in scrolls it.
    pub fn new(engine: Arc<Engine>, game: i64, cx: &mut Context<Self>) -> Pictures {
        remote::follow(cx);
        // what was read for it leaves with it
        cx.on_release(|this: &mut Pictures, cx| {
            for (_, still) in this.stills.drain() {
                if let Still::Here(image) = still {
                    cx.drop_image(image, None);
                }
            }
            for url in std::mem::take(&mut this.read) {
                this.forget(&url, cx);
            }
        })
        .detach();
        let tastes = Looks::load().pictures;
        let list = || List {
            wanted: Wanted {
                narrow: Default::default(),
                tastes,
            },
            asked: None,
            question: 0,
            found: None,
            waiting: false,
            slow: false,
            turning: false,
            stuck: None,
            languages: BTreeSet::new(),
            every_language: false,
        };
        let begin = match cx.default_global::<Begin>().0.take() {
            Some((of, kind)) if of == game => kind,
            _ => Kind::Cover,
        };
        let mut p = Pictures {
            engine,
            game,
            kind: begin,
            lists: [list(), list(), list(), list()],
            now: HashMap::new(),
            place_said: LogoPlace::default(),
            place_own: None,
            named_said: false,
            named_own: None,
            error: None,
            keyless: false,
            busy: None,
            menu: None,
            larger: None,
            focus: cx.focus_handle(),
            focused: None,
            playing: None,
            stills: HashMap::new(),
            read: HashSet::new(),
            place: Rc::default(),
        };
        p.look(cx);
        p.look_place(cx);
        p.show(begin, cx);
        p
    }

    /// Calls an action (or the answers that stand for it).
    fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        action: &'static str,
        input: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        let Some(answers) = cx.try_global::<Rehearsed>().map(|r| r.0.clone()) else {
            return data::call(&self.engine, action, input, cx, done);
        };
        let Some(answer) = answers(action, &input) else {
            return;
        };
        let result = answer.and_then(|v| serde_json::from_value::<T>(v).map_err(|e| e.to_string()));
        cx.spawn(async move |this, cx| {
            this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn list(&self) -> &List {
        &self.lists[self.kind as usize]
    }

    fn list_mut(&mut self) -> &mut List {
        &mut self.lists[self.kind as usize]
    }

    /// The pictures of the kind shown that are here.
    fn pictures(&self) -> &[Rc<Picture>] {
        match &self.list().found {
            Some(Ok(f)) => &f.pictures,
            _ => &[],
        }
    }

    // ---- asking ----

    /// Asks where each kind's picture comes from now.
    fn look(&self, cx: &mut Context<Self>) {
        self.call(
            "art.shown",
            json!({ "game": format!("#{}", self.game) }),
            cx,
            |this, r: Result<HashMap<String, Now>, String>, _| match r {
                Ok(now) => this.now = now,
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// Asks where logos sit, and this game's.
    fn look_place(&self, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Own {
            #[serde(default)]
            logo_place: Option<LogoPlace>,
            #[serde(default)]
            name_with_logo: Option<bool>,
        }
        let game = json!({ "game": format!("#{}", self.game) });
        self.call("game.info", game, cx, |this, r: Result<Own, String>, _| {
            (this.place_own, this.named_own) = r
                .map(|o| (o.logo_place, o.name_with_logo))
                .unwrap_or_default();
        });
        self.call(
            "art.settings",
            json!({}),
            cx,
            |this, r: Result<Said, String>, _| {
                (this.place_said, this.named_said) = r
                    .map(|s| (s.logo_place, s.name_with_logo))
                    .unwrap_or_default();
            },
        );
    }

    /// Puts the logo somewhere (`None`: as in Settings).
    fn put_logo(&mut self, place: Option<LogoPlace>, cx: &mut Context<Self>) {
        self.place_own = place;
        let input = json!({ "game": format!("#{}", self.game), "place": place });
        self.set_place("art.logo-place", input, cx);
    }

    /// Shows or hides the name beside the logo.
    fn put_name(&mut self, on: bool, cx: &mut Context<Self>) {
        self.named_own = data::own_unless_said(on, self.named_said);
        let input = json!({ "game": format!("#{}", self.game), "on": self.named_own });
        self.set_place("art.name-with-logo", input, cx);
    }

    /// Has the engine keep what was chosen of the logo's place; as it was again when it can't.
    fn set_place(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.error = None;
        self.call(action, input, cx, |this, r: Result<Value, String>, cx| {
            if let Err(e) = r {
                this.error = Some(e);
                this.look_place(cx);
            }
        });
        cx.notify();
    }

    /// Shows a kind's choices, asking for them the first time.
    fn show(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.error = None;
        self.refresh(cx);
    }

    /// Asks for the kind's pictures when they aren't the ones wanted, or didn't come.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let list = self.list();
        let failed = matches!(list.found, Some(Err(_)));
        if failed || list.asked.as_ref() != Some(&list.wanted) {
            self.ask(cx);
        }
        cx.notify();
    }

    /// Asks for the kind's first page.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let (game, kind) = (self.game, self.kind);
        let list = self.list_mut();
        list.asked = Some(list.wanted.clone());
        list.question += 1;
        list.waiting = true;
        list.turning = false;
        list.stuck = None;
        let question = list.question;
        // shown as a new list once they're asked for again after an error
        if matches!(list.found, Some(Err(_))) {
            list.found = None;
        }
        let input = list.wanted.input(game, kind, 0);
        self.call(
            "art.options",
            input,
            cx,
            move |this, r: Result<Page, String>, cx| {
                let list = &mut this.lists[kind as usize];
                if list.question != question {
                    return;
                }
                list.waiting = false;
                list.slow = false;
                list.found = Some(r.map(|page| {
                    list.learn(&page);
                    let mut found = Found::default();
                    found.add(page);
                    found
                }));
                if list.wants_key() && !this.keyless {
                    this.await_key(cx);
                }
                if this.kind == kind {
                    this.close_larger(cx);
                }
            },
        );
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLOW).await;
            this.update(cx, |this, cx| {
                let list = &mut this.lists[kind as usize];
                if list.waiting && list.question == question {
                    list.slow = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Without a key, looks for one until there is: it's given in Settings, elsewhere in the window.
    fn await_key(&mut self, cx: &mut Context<Self>) {
        self.call(
            "art.settings",
            json!({}),
            cx,
            |this, r: Result<Said, String>, cx| {
                let given = r.map_or(true, |s| s.steamgriddb_key);
                if !given {
                    this.keyless = true;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(KEY_LOOK).await;
                        this.update(cx, |this, cx| this.await_key(cx)).ok();
                    })
                    .detach();
                } else if std::mem::take(&mut this.keyless) {
                    this.refresh(cx);
                }
            },
        );
    }

    /// Asks for the kind's next page, unless it's on its way.
    fn turn(&mut self, cx: &mut Context<Self>) {
        let (game, kind) = (self.game, self.kind);
        let list = self.list_mut();
        let Some(Ok(found)) = &list.found else { return };
        if !found.more || list.turning || list.waiting || list.stuck.is_some() {
            return;
        }
        let question = list.question;
        let Some(asked) = &list.asked else { return };
        let input = asked.input(game, kind, found.page + 1);
        list.turning = true;
        self.call(
            "art.options",
            input,
            cx,
            move |this, r: Result<Page, String>, _| {
                let list = &mut this.lists[kind as usize];
                if list.question != question {
                    return;
                }
                list.turning = false;
                match (r, matches!(list.found, Some(Ok(_)))) {
                    (Ok(page), true) => {
                        list.learn(&page);
                        if let Some(Ok(found)) = &mut list.found {
                            found.add(page);
                        }
                    }
                    (Err(e), _) => list.stuck = Some(e),
                    _ => {}
                }
            },
        );
    }

    /// Reads every page, for the languages there are: SteamGridDB doesn't tell them otherwise.
    fn learn_languages(&mut self, cx: &mut Context<Self>) {
        let (game, kind) = (self.game, self.kind);
        let list = self.list();
        if list.every_language {
            return;
        }
        // of all the pictures, not only of those a filter lets through
        let all = Wanted {
            narrow: Default::default(),
            tastes: list.wanted.tastes,
        };
        let mut input = all.input(game, kind, 0);
        input["whole"] = true.into();
        input["limit"] = 1.into();
        self.call(
            "art.options",
            input,
            cx,
            move |this, r: Result<Page, String>, _| {
                let list = &mut this.lists[kind as usize];
                // without an answer, the ones known are all there is to choose from
                list.every_language = true;
                if let Ok(page) = r {
                    list.languages.extend(page.languages);
                }
            },
        );
    }

    /// Changes what narrows the kind's pictures.
    fn narrow(&mut self, change: impl FnOnce(&mut Wanted), cx: &mut Context<Self>) {
        let before = self.list().wanted.tastes;
        change(&mut self.list_mut().wanted);
        let tastes = self.list().wanted.tastes;
        if tastes != before {
            // a taste is the same for every kind and every game
            for list in &mut self.lists {
                list.wanted.tastes = tastes;
                // more pictures may bring more languages
                list.every_language = false;
            }
            let mut looks = Looks::load();
            looks.pictures = tastes;
            self.error = looks.save().err();
        }
        self.refresh(cx);
    }

    // ---- changing the game's picture ----

    /// Changes the picture of a kind; `what`: the picture's address (else "").
    fn act(
        &mut self,
        action: &'static str,
        kind: Kind,
        input: Value,
        what: String,
        cx: &mut Context<Self>,
    ) {
        let mut input = input;
        input["game"] = format!("#{}", self.game).into();
        input["kind"] = kind.key().into();
        self.busy = Some(what);
        self.error = None;
        self.call(action, input, cx, |this, r: Result<Value, String>, cx| {
            this.busy = None;
            match r {
                Ok(_) => {
                    this.close_larger(cx);
                    this.look(cx);
                }
                Err(e) => this.error = Some(e),
            }
        });
        cx.notify();
    }

    fn choose(&mut self, p: &Picture, cx: &mut Context<Self>) {
        if self.busy.is_none() {
            let input = json!({ "picture": p.url });
            self.act("art.choose", self.kind, input, p.url.clone(), cx);
        }
    }

    /// Asks for a file of one's own, for the kind that shows now: another may by the time it's
    /// chosen.
    fn choose_file(&mut self, cx: &mut Context<Self>) {
        let kind = self.kind;
        pick(
            true,
            t("pictures-file-prompt"),
            cx,
            move |this: &mut Pictures, r, cx| this.file_chosen(kind, r, cx),
        )
    }

    fn file_chosen(&mut self, kind: Kind, file: Result<PathBuf, String>, cx: &mut Context<Self>) {
        match file {
            Ok(file) => {
                let input = json!({ "picture": file.display().to_string() });
                self.act("art.choose", kind, input, String::new(), cx)
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The kind's picture, as it's shown now.
    fn now(&self) -> Option<&Now> {
        self.now.get(self.kind.key())
    }

    /// The address of the kind's picture, when it isn't the store's.
    fn chosen(&self) -> Option<&str> {
        let now = self.now()?;
        now.picture.as_deref().filter(|_| now.from != "store")
    }

    // ---- one seen larger ----

    /// Shows a picture larger, wherever it is in the list by now.
    fn open_larger(&mut self, p: &Picture, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.pictures().iter().position(|o| o.url == p.url) else {
            return;
        };
        if self.larger.is_none() {
            self.focused = window.focused(cx).map(|f| (window.window_handle(), f));
        }
        window.focus(&self.focus, cx);
        self.look_at(n, cx);
    }

    /// Shows the picture at a place in the list, larger.
    fn look_at(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(p) = self.pictures().get(n).cloned() else {
            return;
        };
        self.larger = Some(n);
        // an animated one plays: its small video, whose frames are light
        self.playing = (p.animated && crate::video::supported()).then(|| {
            let video = remote::here(&p.thumb, cx).unwrap_or_else(|| p.thumb.clone());
            let view = cx.new(|cx| VideoView::new(video, Setup::clip(), cx));
            (p.thumb.clone(), view)
        });
        if n + 1 >= self.pictures().len() {
            self.turn(cx);
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let to = self.larger.and_then(|n| match forward {
            true => Some(n + 1),
            false => n.checked_sub(1),
        });
        if let Some(n) = to {
            self.look_at(n, cx);
        }
    }

    fn close_larger(&mut self, cx: &mut Context<Self>) {
        if self.larger.take().is_none() {
            return;
        }
        self.playing = None;
        if let Some((of, before)) = self.focused.take() {
            // (once this is done: the window may be the one at work)
            cx.defer(move |cx| {
                of.update(cx, |_, window, cx| window.focus(&before, cx))
                    .ok();
            });
        }
        cx.notify();
    }

    // ---- the pictures' files ----

    /// A picture's file, once it's here (a file of its own is).
    fn file(url: &str, cx: &App) -> Option<PathBuf> {
        match url.starts_with("http") {
            true => remote::here(url, cx).map(PathBuf::from),
            false => Some(url.into()),
        }
    }

    /// Lets go of a picture that was read: gpui keeps each one, whole, until it's told not to.
    fn forget(&self, url: &str, cx: &mut App) {
        // the one the game's page shows stays
        if self.now.values().any(|n| n.picture.as_deref() == Some(url)) {
            return;
        }
        if let Some(file) = Self::file(url, cx) {
            cx.remove_asset::<ImgResourceLoader>(&Resource::Path(Arc::from(file.as_path())));
        }
    }

    /// Lets go of the pictures far from the view, when there are many.
    fn tidy(&mut self, near: &[Rc<Picture>], cx: &mut App) {
        if self.read.len() + self.stills.len() <= KEPT.max(near.len() * 2) {
            return;
        }
        let near: HashSet<&str> = near.iter().map(|p| p.thumb.as_str()).collect();
        let far: Vec<String> = self
            .read
            .iter()
            .filter(|u| !near.contains(u.as_str()))
            .cloned()
            .collect();
        for url in far {
            self.read.remove(&url);
            self.forget(&url, cx);
        }
        self.stills.retain(|url, still| {
            let keep = near.contains(url.as_str()) || matches!(still, Still::Coming);
            if let (false, Still::Here(image)) = (keep, still) {
                cx.drop_image(image.clone(), None);
            }
            keep
        });
    }

    /// An animated picture's first frame, once read: its thumbnail is a video.
    fn first_frame(&mut self, url: &str, cx: &mut Context<Self>) {
        let coming = self.stills.values().filter(|s| matches!(s, Still::Coming));
        if self.stills.contains_key(url) || coming.count() >= AT_ONCE {
            return;
        }
        let file = match url.starts_with("http") {
            false => url.to_string(),
            true => match remote::fetch(url, cx) {
                remote::Stage::Coming => return,
                remote::Stage::Here(p) => p.path,
                remote::Stage::Failed => {
                    self.stills.insert(url.into(), Still::Failed);
                    return;
                }
            },
        };
        let still = Options {
            muted: true,
            silent: true,
            looping: false,
            autoplay: false,
            max_width: 480,
        };
        let player = match crate::video::supported().then(|| Player::open(&file, still)) {
            Some(Ok(p)) => p,
            _ => {
                self.stills.insert(url.into(), Still::Failed);
                return;
            }
        };
        self.stills.insert(url.into(), Still::Coming);
        let (tell, mut told) = futures::channel::mpsc::unbounded::<()>();
        player.on_change(move || {
            let _ = tell.unbounded_send(());
        });
        let url = url.to_string();
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            let mut patience = Box::pin(cx.background_executor().timer(Duration::from_secs(10)));
            let frame = loop {
                if let Some(frame) = player.frame_since(0) {
                    break Some(frame);
                }
                if player.error().is_some() {
                    break None;
                }
                let next = futures::future::select(told.next(), &mut patience).await;
                if matches!(next, futures::future::Either::Right(_)) {
                    break None;
                }
            };
            drop(player);
            let image = frame.and_then(|f| {
                let pixels = image::RgbaImage::from_raw(f.width, f.height, f.data.to_vec())?;
                Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
            });
            this.update(cx, |this, cx| {
                this.stills
                    .insert(url, image.map_or(Still::Failed, Still::Here));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ---- drawing ----

    /// The kinds: which one's pictures show.
    fn tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_1p5()
            .children(Kind::ALL.map(|kind| {
                let label = t(match kind {
                    Kind::Cover => "pictures-cover",
                    Kind::Hero => "pictures-background",
                    Kind::Logo => "pictures-logo",
                    Kind::Icon => "pictures-icon",
                });
                let on = self.kind == kind;
                let id = SharedString::from(format!("pictures-{}", kind.key()));
                let tab = sift::choice(id, None, label, None, on)
                    .on_click(cx.listener(move |this, _, _, cx| this.show(kind, cx)));
                // (the one in use says it under it)
                match on {
                    true => tab.into_any_element(),
                    false => help::hover(tab, used_for(kind)).into_any_element(),
                }
            }))
            .into_any_element()
    }

    /// The kind's picture as it's shown now: where it's from, and what else it can be.
    fn current(&self, cx: &mut Context<Self>) -> AnyElement {
        let (wide, high) = match self.kind {
            Kind::Cover => (48., 72.),
            Kind::Hero => (174., 56.),
            Kind::Logo => (144., 56.),
            Kind::Icon => (56., 56.),
        };
        let inner = matches!(self.kind, Kind::Logo | Kind::Icon);
        let now = self.now();
        let picture = now.and_then(|n| n.picture.clone());
        let file = picture
            .as_ref()
            .and_then(|p| remote::picture(p, cx))
            .map(|p| p.path);
        let preview = div()
            .relative()
            .flex_none()
            .w(px(wide))
            .h(px(high))
            .rounded_md()
            .overflow_hidden()
            .bg(plate(self.kind, None))
            .when(now.is_some() && picture.is_none(), |d| {
                let d = d.border_1().border_color(theme::edge());
                d.flex().items_center().justify_center().child(
                    Icon::new(Lucide::ImageOff)
                        .size(px(18.))
                        .text_color(theme::text_dim()),
                )
            })
            .when_some(file, |d, p| {
                let id = SharedString::from(format!("pictures-now-{}", self.kind.key()));
                let shown = fade::picture(id, Some(p)).rounded_md();
                d.when(inner, |d| d.p_1p5()).child(match inner {
                    true => shown.fit(ObjectFit::Contain).plain(),
                    false => shown,
                })
            });
        let (text, color) = match (&self.error, now) {
            (Some(e), _) => (e.clone(), theme::danger()),
            (None, Some(now)) => (now.line(), theme::text()),
            (None, None) => (String::new(), theme::text()),
        };
        let words = div()
            .flex_1()
            .min_w(px(200.))
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                controls::line("pictures-now", text)
                    .h(px(20.))
                    .line_height(px(20.))
                    .text_sm()
                    .text_color(color),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(used_for(self.kind)),
            );
        let busy = self.busy.is_some();
        let by_hand = now.is_some_and(Now::by_hand);
        let none = now.is_none_or(|n| n.from == "none" || n.picture.is_none());
        let buttons = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .child(
                controls::button("pictures-file")
                    .small()
                    .label(t("pictures-file"))
                    .off(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
            )
            .child(
                controls::button("pictures-show-none")
                    .small()
                    .label(t("pictures-show-none"))
                    .tooltip(t("pictures-show-none-tip"))
                    .off(busy || none)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.act("art.clear", this.kind, json!({}), String::new(), cx)
                    })),
            )
            .child(
                controls::button("pictures-store")
                    .small()
                    .label(t("pictures-store"))
                    .tooltip(t("pictures-store-tip"))
                    .off(busy || !by_hand)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.act("art.unchoose", this.kind, json!({}), String::new(), cx)
                    })),
            );
        help::card()
            .w_full()
            .min_h(px(92.))
            .px_3()
            .py_2()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(preview)
            .child(words)
            .child(buttons)
            .into_any_element()
    }

    /// Where the logo sits on the game's page.
    fn place(&self, cx: &mut Context<Self>) -> AnyElement {
        let (said, own) = (self.place_said, self.place_own);
        let entity = cx.entity().downgrade();
        let label = own.map_or_else(|| place_as_said(said), |p| place_name(p).into());
        let button = controls::button("pictures-logo-place")
            .outline()
            .small()
            .dropdown_caret(true)
            .label(label)
            .dropdown_menu(move |menu, _, _| {
                let entity = entity.clone();
                place_items(menu, (said, own), move |place, cx| {
                    entity.update(cx, |this, cx| this.put_logo(place, cx)).ok();
                })
            });
        let pair = || div().flex().items_center().gap_3();
        // (nothing to choose while the logo sits elsewhere)
        let name = (own.unwrap_or(said) == LogoPlace::Center).then(|| {
            pair()
                .child(
                    help::Label::new(
                        "pictures-name-with-logo-label",
                        t("pictures-name-with-logo"),
                    )
                    .help(t("pictures-name-with-logo-help")),
                )
                .child(
                    controls::switch("pictures-name-with-logo")
                        .checked(self.named_own.unwrap_or(self.named_said))
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.put_name(*on, cx))),
                )
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_6()
            .gap_y_2()
            .px_3()
            .child(
                pair()
                    .child(
                        help::Label::new("pictures-logo-place-label", t("pictures-logo-place"))
                            .help(t("pictures-logo-place-help")),
                    )
                    .child(button),
            )
            .children(name)
            .into_any_element()
    }

    /// A filter's button: what it's on, or its name.
    fn filter(id: &'static str, label: impl Into<SharedString>, on: bool) -> Button {
        controls::button(id)
            .outline()
            .small()
            .dropdown_caret(true)
            .label(label)
            .when(on, |b| {
                b.text_color(theme::accent()).border_color(theme::accent())
            })
    }

    /// A filter with a choice of one.
    fn choice(&self, button: Button, choices: Vec<Choice>, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity().downgrade();
        button
            .dropdown_menu(move |mut menu, _, _| {
                for (label, on, change) in &choices {
                    let (entity, change) = (entity.clone(), change.clone());
                    menu = menu.item(controls::menu_choice(label.clone(), *on).on_click(
                        move |_, _, cx| {
                            entity
                                .update(cx, |this, cx| this.narrow(|w| change(w), cx))
                                .ok();
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    fn style_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        let picked = self.list().wanted.narrow.style;
        let label = picked.map_or(t("picture-filters-style").into(), style_name);
        let mut choices: Vec<Choice> = vec![(
            t("picture-filters-any-style").into(),
            picked.is_none(),
            Rc::new(|w| w.narrow.style = None),
        )];
        for &style in self.kind.styles() {
            choices.push((
                style_name(style),
                picked == Some(style),
                Rc::new(move |w| w.narrow.style = Some(style)),
            ));
        }
        let button = Self::filter("pictures-style", label, picked.is_some());
        self.choice(button, choices, cx)
    }

    fn size_filter(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sizes = self.kind.sizes();
        if sizes.is_empty() {
            return None;
        }
        let picked = self.list().wanted.narrow.size;
        let label = picked
            .and_then(|n| sizes.get(n))
            .map_or(t("picture-filters-size").to_string(), |s| s.name.clone());
        let mut choices: Vec<Choice> = vec![(
            t("picture-filters-any-size").into(),
            picked.is_none(),
            Rc::new(|w| w.narrow.size = None),
        )];
        for (n, size) in sizes.into_iter().enumerate() {
            choices.push((
                size.name.into(),
                picked == Some(n),
                Rc::new(move |w| w.narrow.size = Some(n)),
            ));
        }
        let button = Self::filter("pictures-size", label, picked.is_some());
        Some(self.choice(button, choices, cx))
    }

    fn moving_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        let picked = self.list().wanted.tastes.moving;
        let choices = Moving::ALL
            .map(|m| {
                let set: Rc<dyn Fn(&mut Wanted)> = Rc::new(move |w| w.tastes.moving = m);
                (m.name().into(), m == picked, set)
            })
            .into();
        let button = Self::filter("pictures-moving", picked.name(), picked != Moving::Still);
        self.choice(button, choices, cx)
    }

    fn order_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        let newest = self.list().wanted.narrow.newest;
        let name = |newest: bool| match newest {
            true => t("picture-filters-newest"),
            false => t("picture-filters-best"),
        };
        let choices = [false, true]
            .map(|n| {
                let set: Rc<dyn Fn(&mut Wanted)> = Rc::new(move |w| w.narrow.newest = n);
                (name(n).into(), n == newest, set)
            })
            .into();
        let button = controls::button("pictures-order")
            .ghost()
            .small()
            .dropdown_caret(true)
            .label(name(newest));
        self.choice(button, choices, cx)
    }

    /// A menu that stays open while things in it change.
    fn popover(
        &self,
        which: Menu,
        button: Button,
        body: fn(&mut Pictures, &mut Context<Pictures>) -> AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (picker, view) = (cx.entity(), cx.entity());
        let id = match which {
            Menu::Language => "pictures-language-menu",
            Menu::Hidden => "pictures-hidden-menu",
        };
        Popover::new(id)
            .anchor(Anchor::TopLeft)
            .trigger(button)
            .open(self.menu == Some(which))
            .on_open_change(move |open, _, cx| {
                picker.update(cx, |p, cx| {
                    p.menu = open.then_some(which);
                    if p.menu == Some(Menu::Language) {
                        p.learn_languages(cx);
                    }
                    cx.notify();
                })
            })
            .p_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(theme::flyout())
            .border_1()
            .border_color(theme::edge())
            .content(move |_, _, cx| view.update(cx, body))
            .into_any_element()
    }

    /// The language of the pictures' words: when there's more than one, or there may be.
    fn language_filter(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.list();
        let picked = list.wanted.narrow.language.as_deref();
        let more = matches!(&list.found, Some(Ok(f)) if f.more) && !list.every_language;
        // most games have more than one: it's there from the start, so it pushes nothing aside later
        let first = list.found.is_none();
        // nor does it go away under its own menu, once that finds there's one only
        let open = self.menu == Some(Menu::Language);
        if picked.is_none() && list.languages.len() < 2 && !more && !first && !open {
            return None;
        }
        let label = picked.map_or(t("picture-filters-language").into(), language_name);
        let button = Self::filter("pictures-language", label, picked.is_some()).off(first);
        Some(self.popover(Menu::Language, button, Self::language_list, cx))
    }

    fn language_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let list = self.list();
        let picked = list.wanted.narrow.language.clone();
        let mut named: Vec<(SharedString, Option<String>)> = list
            .languages
            .iter()
            .map(|code| (language_name(code), Some(code.clone())))
            .collect();
        named.sort();
        named.insert(0, (t("picture-filters-any-language").into(), None));
        let all = list.every_language;
        div()
            .id("pictures-languages")
            .min_w(px(180.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1()
            .children(named.into_iter().map(|(name, code)| {
                let on = code == picked;
                div()
                    .id(SharedString::from(format!("language-{code:?}")))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .child(
                        div()
                            .size(px(14.))
                            .flex_none()
                            .when(on, |d| d.child(Icon::new(IconName::Check).size(px(14.)))),
                    )
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        let code = code.clone();
                        this.narrow(|w| w.narrow.language = code, cx);
                    }))
            }))
            .when(!all, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(28.))
                        .px_2()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(Spinner::new().xsmall().color(theme::text_dim().into()))
                        .child(t("picture-filters-reading-languages")),
                )
            })
            .into_any_element()
    }

    /// The kinds left out from the start: one menu, a switch for each.
    fn hidden_filter(&self, cx: &mut Context<Self>) -> AnyElement {
        let tastes = self.list().wanted.tastes;
        let any = Hidden::ALL.into_iter().any(|h| tastes.shows(h));
        let button = Self::filter("pictures-hidden", tastes.hidden_label(), any);
        self.popover(Menu::Hidden, button, Self::hidden_list, cx)
    }

    fn hidden_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tastes = self.list().wanted.tastes;
        div()
            .w(px(260.))
            .flex()
            .flex_col()
            .py_2()
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("picture-filters-hidden-title")),
            )
            .children(Hidden::ALL.map(|h| {
                let detail = (h == Hidden::Flashing).then(|| t("picture-filters-flashing-detail"));
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_h(px(36.))
                    .px_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().child(h.name()))
                            .children(
                                detail.map(|d| {
                                    div().text_xs().text_color(theme::text_dim()).child(d)
                                }),
                            ),
                    )
                    .child(
                        controls::switch(SharedString::from(format!("pictures-{}", h.key())))
                            .checked(tastes.shows(h))
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                let on = *on;
                                this.narrow(|w| w.tastes.set(h, on), cx)
                            })),
                    )
            }))
            .into_any_element()
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.narrow(Wanted::clear, cx);
    }

    /// The line over the pictures: what narrows them, how many there are, their order.
    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = self.list();
        let count = match &list.found {
            Some(Ok(f)) if f.count() > 0 => tf("pictures-count", &[("count", f.count().into())]),
            _ => String::new(),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .child(self.style_filter(cx))
            .children(self.size_filter(cx))
            .child(self.moving_filter(cx))
            .child(self.hidden_filter(cx))
            .children(self.language_filter(cx))
            .when(list.wanted.narrows(), |d| {
                d.child(
                    controls::button("pictures-clear")
                        .ghost()
                        .small()
                        .label(t("picture-filters-clear"))
                        .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                )
            })
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(
                        // (its place is there before it is)
                        dim(count)
                            .min_w(px(90.))
                            .flex_none()
                            .whitespace_nowrap()
                            .text_right(),
                    )
                    .child(self.order_filter(cx)),
            )
            .into_any_element()
    }

    /// A small mark over a picture.
    fn mark(icon: impl Into<Icon>, strong: bool) -> gpui_kit::Div {
        let (back, ink) = match strong {
            true => (theme::accent(), theme::on_accent()),
            false => (theme::flyout(), theme::text()),
        };
        div()
            .absolute()
            .size(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(back)
            .child(icon.into().size(px(13.)).text_color(ink))
    }

    /// The small picture of a choice, filling its place.
    fn thumb(&mut self, n: usize, p: &Picture, cx: &mut Context<Self>) -> AnyElement {
        let fit = || match self.kind {
            Kind::Cover | Kind::Hero => ObjectFit::Cover,
            Kind::Logo | Kind::Icon => ObjectFit::Contain,
        };
        if !p.animated {
            self.read.insert(p.thumb.clone());
            return fade::picture(("picture-thumb", n), Some(p.thumb.clone()))
                .fit(fit())
                .rounded_lg()
                .into_any_element();
        }
        let fit = fit();
        self.first_frame(&p.thumb, cx);
        let content = match self.stills.get(&p.thumb) {
            Some(Still::Here(image)) => Some(
                img(image.clone())
                    .size_full()
                    .rounded_lg()
                    .object_fit(fit)
                    .into_any_element(),
            ),
            Some(Still::Failed) => Some(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(Lucide::Film)
                            .size(px(24.))
                            .text_color(theme::text_dim()),
                    )
                    .into_any_element(),
            ),
            _ => None,
        };
        fade::swap(("picture-still", n), content.map(whole), || {
            whole(fade::bone().size_full().rounded_lg())
        })
        .size_full()
        .into_any_element()
    }

    /// A picture to choose.
    fn tile(&mut self, n: usize, p: &Rc<Picture>, lay: &Lay, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.chosen() == Some(p.url.as_str());
        let busy = self.busy.as_ref() == Some(&p.url);
        let inner = matches!(self.kind, Kind::Logo | Kind::Icon);
        let tip = [by(p), Some(facts(p))]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
        let thumb = self.thumb(n, p, cx);
        // (without its first frame, the same sign is all there is of it)
        let blank = matches!(self.stills.get(&p.thumb), Some(Still::Failed));
        let (picked, larger) = (p.clone(), p.clone());
        let tile = lay
            .cell(n)
            .id(("picture", n))
            .group("picture")
            .rounded_lg()
            .bg(plate(self.kind, p.style.as_deref()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&picked, cx)))
            .child(
                div()
                    .size_full()
                    .when(inner, |d| d.p(px((lay.height * 0.12).min(14.))))
                    .child(thumb),
            )
            // over the picture, which fills the place
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_lg()
                    .when(chosen, |d| d.border_2().border_color(theme::accent()))
                    .when(!chosen, |d| {
                        d.border_1()
                            .border_color(theme::edge())
                            .group_hover("picture", |s| s.border_color(theme::accent()))
                    }),
            )
            .when(p.animated && !blank, |d| {
                d.child(Self::mark(Lucide::Film, false).left(px(6.)).bottom(px(6.)))
            })
            .when(chosen && !busy, |d| {
                d.child(Self::mark(IconName::Check, true).right(px(6.)).top(px(6.)))
            })
            .when(busy, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_lg()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(Rgba {
                            a: 0.6,
                            ..theme::ground()
                        })
                        .child(Spinner::new().small().color(theme::text().into())),
                )
            })
            .child(help::hover(
                Self::mark(Lucide::Maximize2, false)
                    .id(("picture-larger", n))
                    .right(px(6.))
                    .bottom(px(6.))
                    .invisible()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .group_hover("picture", |s| s.visible())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_larger(&larger, window, cx)
                    })),
                t("pictures-larger"),
            ));
        let (entity, picture, kind) = (cx.entity().downgrade(), p.clone(), self.kind);
        let now = chosen || self.busy.is_some();
        menus::context(help::hover(tile, tip), move |menu, _, _| {
            let (weak, picked) = (entity.clone(), picture.clone());
            let menu = match now {
                true => menu,
                false => menu.item(
                    controls::menu_item(IconName::Check, t("pictures-use"), false).on_click(
                        move |_, _, cx| {
                            weak.update(cx, |this, cx| this.choose(&picked, cx)).ok();
                        },
                    ),
                ),
            };
            let (weak, larger) = (entity.clone(), picture.clone());
            let menu = menu.item(
                controls::menu_item(
                    Icon::new(Lucide::Maximize2),
                    t("pictures-open-larger"),
                    false,
                )
                .on_click(move |_, window, cx| {
                    weak.update(cx, |this, cx| this.open_larger(&larger, window, cx))
                        .ok();
                }),
            );
            let menu = menu.item(PopupMenuItem::separator());
            let menu = match page_of(kind, picture.id) {
                Some(page) => menu.item(
                    controls::menu_item(
                        IconName::ExternalLink,
                        t("pictures-on-steamgriddb"),
                        false,
                    )
                    .on_click(move |_, _, _| crate::pages::open(&page)),
                ),
                None => menu,
            };
            menu.item(menus::copy_item(t("menus-copy-link"), picture.url.clone()))
        })
        .into_any_element()
    }

    /// The pictures: the rows near the view, in the room of all of them.
    fn grid(&mut self, lay: Lay, top: f32, view: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(Ok(found)) = &self.list().found else {
            return div().into_any_element();
        };
        let here = found.pictures.len();
        // places for the next page: what's left of the last row, and one more
        let coming = match found.more && self.list().stuck.is_none() {
            true => (here / lay.columns + 2) * lay.columns - here,
            false => 0,
        };
        let rows = lay.rows(here + coming);
        let near = lay.near(top, view, rows);
        let cells = near.start * lay.columns..(near.end * lay.columns).min(here + coming);
        let shown: Vec<(usize, Rc<Picture>)> = cells
            .clone()
            .filter_map(|n| Some((n, found.pictures.get(n)?.clone())))
            .collect();
        let slow = self.list().slow;
        if cells.end >= here && self.place.get().is_some() {
            self.turn(cx);
        }
        let pictures: Vec<Rc<Picture>> = shown.iter().map(|(_, p)| p.clone()).collect();
        self.tidy(&pictures, cx);
        let tiles: Vec<AnyElement> = shown
            .iter()
            .map(|(n, p)| self.tile(*n, p, &lay, cx))
            .collect();
        div()
            .relative()
            .w_full()
            .h(px((rows as f32 * lay.step() - GAP).max(0.)))
            .when(slow, |d| d.opacity(0.5))
            .children(tiles)
            .children(
                cells
                    .filter(|n| *n >= here)
                    .map(|n| lay.cell(n).child(fade::bone().size_full().rounded_lg())),
            )
            .into_any_element()
    }

    /// Something said in the place of the pictures, with what can be done about it.
    fn instead(lines: Vec<AnyElement>, buttons: Vec<AnyElement>, high: f32) -> AnyElement {
        div()
            .w_full()
            .h(px(high))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .text_center()
            .children(lines)
            .when(!buttons.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .children(buttons),
                )
            })
            .into_any_element()
    }

    /// Why there are no pictures: a key to give, say, with the way to it.
    fn trouble(&self, why: &str, high: f32, cx: &mut Context<Self>) -> AnyElement {
        let why_words = dim(why.to_string()).text_color(theme::text());
        let mut lines = vec![why_words.into_any_element()];
        let mut buttons = Vec::new();
        let again = || {
            controls::button("pictures-again")
                .small()
                .label(t("pictures-again"))
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)))
                .into_any_element()
        };
        match goto::fix_button("pictures-fix", why) {
            Some(fix) => {
                buttons.push(fix.into_any_element());
                if !self.keyless {
                    // (without a key it goes on by itself once there's one)
                    buttons.push(again());
                } else {
                    lines.push(dim(t("pictures-key-where")).into_any_element());
                    buttons.push(
                        controls::button("pictures-key-get")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::ExternalLink))
                            .label(t("pictures-key-get"))
                            .on_click(|_, _, _| {
                                crate::pages::open(
                                    "https://www.steamgriddb.com/profile/preferences/api",
                                )
                            })
                            .into_any_element(),
                    );
                }
            }
            None => buttons.push(again()),
        }
        Self::instead(lines, buttons, high)
    }

    /// The pictures of the kind, or what stands for them. `high`: how much of them shows at once.
    fn body(
        &mut self,
        room: f32,
        high: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = self.place.get();
        let width = place.map_or(room, |p| f32::from(p.size.width));
        let lay = Lay::of(self.kind, width);
        let view = f32::from(window.viewport_size().height);
        let top = place.map_or(0., |p| f32::from(p.top()));
        let stuck = self.list().stuck.clone();
        let content = match &self.list().found {
            None => None,
            Some(Err(e)) => {
                let e = e.clone();
                Some(self.trouble(&e, high, cx))
            }
            Some(Ok(f)) if f.pictures.is_empty() => {
                let narrowed = self.list().asked.as_ref().is_some_and(Wanted::narrows);
                Some(match narrowed {
                    true => Self::instead(
                        vec![dim(t("pictures-no-match")).into_any_element()],
                        vec![
                            controls::button("pictures-clear-all")
                                .small()
                                .label(t("picture-filters-clear"))
                                .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                                .into_any_element(),
                        ],
                        high,
                    ),
                    false => Self::instead(
                        vec![dim(t("pictures-none")).into_any_element()],
                        Vec::new(),
                        high,
                    ),
                })
            }
            Some(Ok(_)) => Some(self.grid(lay, top, view, cx)),
        };
        let seen = self.place.clone();
        let entity = cx.entity().downgrade();
        div()
            .relative()
            .w_full()
            .min_h(px(high))
            .child(
                fade::swap(
                    SharedString::from(format!("pictures-list-{}", self.kind.key())),
                    content,
                    move || lay.shape(high),
                )
                .w_full(),
            )
            // where it is now: once that brings other rows near, or another width, they're drawn
            .child(
                canvas(
                    move |at, window, cx| {
                        let old = seen.replace(Some(at));
                        let row = |top: Pixels| (f32::from(top) / lay.step() * 2.).round();
                        let same = old.is_some_and(|o| {
                            o.size.width == at.size.width && row(o.top()) == row(at.top())
                        });
                        if !same {
                            window.defer(cx, move |_, cx| {
                                entity.update(cx, |_, cx| cx.notify()).ok();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(stuck.map(|e| {
                // the next page didn't come
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .pt_3()
                    .child(dim(e))
                    .child(
                        controls::button("pictures-more-again")
                            .small()
                            .label(t("pictures-again"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.list_mut().stuck = None;
                                this.turn(cx);
                                cx.notify();
                            })),
                    )
            }))
            .into_any_element()
    }

    /// One picture larger, over the whole window: what it is, the ones beside it, and the button
    /// that picks it.
    fn overlay(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.larger?;
        let p = self.pictures().get(n)?.clone();
        let (last, count) = match &self.list().found {
            Some(Ok(f)) => (n + 1 >= f.pictures.len(), f.count()),
            _ => (true, 0),
        };
        let playing = self
            .playing
            .as_ref()
            .filter(|(url, _)| *url == p.thumb)
            .map(|(_, v)| v.clone());
        let white = gpui_kit::rgb(0xffffff);
        let grey = gpui_kit::rgb(0xb0b0b0);
        let picture: AnyElement = match playing {
            Some(video) => video.into_any_element(),
            None if p.animated => self.thumb(n, &p, cx),
            None => {
                // the small one until the whole one is here
                let whole = !p.url.starts_with("http")
                    || matches!(remote::fetch(&p.url, cx), remote::Stage::Here(_));
                let source = if whole { &p.url } else { &p.thumb };
                self.read.insert(source.clone());
                fade::picture("pictures-larger-shown", Some(source.clone()))
                    .fit(ObjectFit::Contain)
                    .plain()
                    .into_any_element()
            }
        };
        let arrow = |id: &'static str, icon: IconName, forward: bool, there: bool| {
            let tip = match forward {
                true => "pages-next-key",
                false => "pages-previous-key",
            };
            div().w(px(56.)).flex().justify_center().when(there, |d| {
                d.child(
                    controls::button(id)
                        .ghost()
                        .large()
                        // (white in the light theme too: it's over black)
                        .icon(Icon::new(icon).text_color(white))
                        .tooltip(t(tip))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.step(forward, cx)
                        })),
                )
            })
        };
        let (before, after) = (
            arrow("pictures-before", IconName::ChevronLeft, false, n > 0),
            arrow("pictures-after", IconName::ChevronRight, true, !last),
        );
        let size = window.viewport_size();
        // the room between the arrows, and between what's over the picture and under it
        let room = (f32::from(size.width) - 112., f32::from(size.height) - 140.);
        let (across, down) = larger_size((p.width, p.height), room);
        let ground = plate(self.kind, p.style.as_deref());
        let picked = p.clone();
        let title = by(&p).unwrap_or_else(|| style_name(p.style.as_deref().unwrap_or("")).into());
        let layer = div()
            .id("pictures-larger")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &CloseTop, _, cx| this.close_larger(cx)))
            .on_key_down(cx.listener(|this, e: &gpui_kit::KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => this.close_larger(cx),
                    "left" => this.step(false, cx),
                    "right" => this.step(true, cx),
                    "enter" => {
                        let p = this.larger.and_then(|n| this.pictures().get(n).cloned());
                        if let Some(p) = p {
                            this.choose(&p, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .w(size.width)
            .h(size.height)
            .flex()
            .flex_col()
            .bg(Rgba {
                a: 0.92,
                ..gpui_kit::rgb(0x000000)
            })
            .text_color(white)
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| this.close_larger(cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(title),
                            )
                            .child(div().text_xs().text_color(grey).child(facts(&p))),
                    )
                    .child(div().flex_none().text_xs().text_color(grey).child(tf(
                        "pictures-place",
                        &[("at", (n + 1).into()), ("count", count.into())],
                    )))
                    .child(
                        controls::button("pictures-larger-close")
                            .ghost()
                            .icon(Icon::new(Lucide::X).text_color(white))
                            .tooltip(t("pages-close-key"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_larger(cx)
                            })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .child(before)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .id("pictures-larger-picture")
                                    .relative()
                                    .w(px(across))
                                    .h(px(down))
                                    .max_w_full()
                                    .max_h_full()
                                    // what shows through is on the same ground as in the list
                                    .when(matches!(self.kind, Kind::Logo | Kind::Icon), |d| {
                                        d.p_4().rounded_xl().bg(ground)
                                    })
                                    // a click on the picture keeps it open
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(picture),
                            ),
                    )
                    .child(after),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .py_4()
                    .children(
                        self.error
                            .clone()
                            .map(|e| div().text_sm().text_color(grey).child(e)),
                    )
                    .child(
                        controls::button("pictures-use")
                            .primary()
                            .label(t("pictures-use"))
                            .loading(self.busy.is_some())
                            .off(self.busy.is_some() || self.chosen() == Some(p.url.as_str()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.choose(&picked, cx)
                            })),
                    ),
            );
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(layer))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

/// Something filling the place it fades in.
fn whole(e: impl IntoElement) -> AnyElement {
    div().size_full().child(e).into_any_element()
}

impl Render for Pictures {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let high = f32::from(window.viewport_size().height);
        // without a key there's nothing to narrow
        let keyless = self.list().wants_key();
        let filters = (!keyless).then(|| self.filters(cx));
        let tabs = self.tabs(cx);
        let current = self.current(cx);
        let place = (self.kind == Kind::Logo).then(|| self.place(cx));
        let list = self.body(600., (high * 0.5).clamp(200., 420.), window, cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(tabs)
            .child(current)
            .children(place)
            .children(filters)
            .child(list)
            .children(self.overlay(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::HeadlessAppContext;

    fn page(urls: &[&str], page: usize, total: usize, more: bool) -> Page {
        Page {
            pictures: urls
                .iter()
                .map(|u| Picture {
                    url: u.to_string(),
                    ..Picture::default()
                })
                .collect(),
            page,
            total,
            more,
            ..Page::default()
        }
    }

    #[test]
    fn the_pictures_fill_their_room() {
        for kind in Kind::ALL {
            for room in [380., 600., 738., 1400.] {
                let lay = Lay::of(kind, room);
                let used = lay.width * lay.columns as f32 + GAP * (lay.columns - 1) as f32;
                assert!((used - room).abs() < 0.1, "{kind:?} {room}");
            }
        }
        assert_eq!(Lay::of(Kind::Hero, 380.).columns, 1);
        assert!(Lay::of(Kind::Cover, 380.).columns >= 3);
        // narrower than one: still one
        assert_eq!(Lay::of(Kind::Hero, 120.).columns, 1);
    }

    #[test]
    fn only_the_rows_near_the_view_are_drawn() {
        let lay = Lay {
            columns: 4,
            width: 100.,
            height: 90.,
        };
        assert_eq!(lay.rows(9), 3);
        // at the top of the list, in a window 500 high: five rows, and three in reach
        assert_eq!(lay.near(0., 500., 50), 0..8);
        // scrolled 2000 down
        assert_eq!(lay.near(-2000., 500., 50), 17..28);
        // the end, and a list shorter than the view
        assert_eq!(lay.near(-4900., 500., 50), 46..50);
        assert_eq!(lay.near(0., 500., 2), 0..2);
        // not scrolled to yet
        assert_eq!(lay.near(2000., 500., 50), 0..0);
    }

    #[test]
    fn a_larger_picture_keeps_its_shape() {
        assert_eq!(larger_size((600, 900), (1000., 450.)), (300., 450.));
        assert_eq!(larger_size((3840, 1240), (960., 900.)), (960., 310.));
        assert_eq!(larger_size((64, 64), (1000., 700.)), (128., 128.));
        assert_eq!(larger_size((0, 0), (1000., 700.)), (1000., 700.));
    }

    #[test]
    fn pages_follow_one_another_with_no_picture_twice() {
        let mut found = Found::default();
        found.add(page(&["a", "b"], 0, 5, true));
        assert_eq!(found.count(), 5);
        // SteamGridDB's count holds one it never gives
        found.add(page(&["b", "c", "d"], 1, 5, false));
        let urls: Vec<&str> = found.pictures.iter().map(|p| p.url.as_str()).collect();
        assert_eq!(urls, ["a", "b", "c", "d"]);
        assert_eq!((found.page, found.count()), (1, 4));
    }

    /// The view with no window, and answers in SteamGridDB's place: 120 pictures named after their
    /// style, once a key was given.
    fn asked(given: bool) -> (HeadlessAppContext, Entity<Pictures>, Rc<Cell<bool>>) {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx =
            HeadlessAppContext::with_platform(text, Arc::new(crate::assets::Assets), || Ok(None));
        let key = Rc::new(Cell::new(given));
        let has = key.clone();
        let view = cx.update(|cx| {
            rehearse(
                move |action, input| {
                    Some(match action {
                        "art.settings" => Ok(json!({ "steamgriddb_key": has.get() })),
                        "art.options" if has.get() => {
                            let page = input["page"].as_u64().unwrap_or(0) as usize;
                            let style = input["styles"][0].as_str().unwrap_or("any");
                            let named = |n| json!({ "url": format!("{style}-{n}") });
                            let language = ["en", "it", "ru"][page];
                            let here = page * 50..(page * 50 + 50).min(120);
                            Ok(json!({ "pictures": here.map(named).collect::<Vec<_>>(),
                                "page": page, "total": 120, "more": page < 2,
                                "languages": [language] }))
                        }
                        "art.options" => Err("Give a SteamGridDB key in Settings first.".into()),
                        _ => Ok(json!({})),
                    })
                },
                cx,
            );
            let engine = Arc::new(Engine::builder().build().unwrap());
            cx.new(|cx| Pictures::new(engine, 1, cx))
        });
        cx.run_until_parked();
        (cx, view, key)
    }

    #[test]
    fn a_name_beside_the_logo_follows_settings_unless_said_otherwise() {
        let (mut cx, view, _) = asked(true);
        let sent: Rc<std::cell::RefCell<Vec<Value>>> = Rc::default();
        let log = sent.clone();
        cx.update(|cx| {
            rehearse(
                move |action, input| {
                    if action == "art.name-with-logo" {
                        log.borrow_mut().push(input["on"].clone());
                    }
                    Some(Ok(json!({})))
                },
                cx,
            );
            view.update(cx, |p, cx| {
                assert_eq!((p.named_said, p.named_own), (false, None));
                p.put_name(true, cx);
                p.put_name(false, cx);
                p.named_said = true;
                p.put_name(false, cx);
                p.put_name(true, cx);
            });
        });
        assert_eq!(
            *sent.borrow(),
            [json!(true), json!(null), json!(false), json!(null)]
        );
    }

    #[test]
    fn the_last_filter_chosen_is_the_one_that_counts() {
        let (mut cx, view, _) = asked(true);
        view.update(&mut cx, |p, cx| {
            assert_eq!(p.pictures()[0].url, "any-0");
            p.narrow(|w| w.narrow.style = Some("blurred"), cx);
            p.narrow(|w| w.narrow.style = Some("material"), cx);
            // the old ones stay until the new ones are here
            assert_eq!(p.pictures()[0].url, "any-0");
        });
        cx.run_until_parked();
        view.update(&mut cx, |p, cx| {
            assert_eq!(p.pictures()[0].url, "material-0");
            assert!(!p.list().waiting && !p.list().every_language);
            // another kind has filters of its own
            p.show(Kind::Hero, cx);
            assert_eq!(p.list().wanted.narrow, Default::default());
            p.show(Kind::Cover, cx);
            p.clear(cx);
        });
        cx.run_until_parked();
        view.update(&mut cx, |p, _| assert_eq!(p.pictures()[0].url, "any-0"));
    }

    #[test]
    fn a_file_is_for_the_kind_it_was_asked_for() {
        let (mut cx, view, _) = asked(true);
        let put = Rc::new(Cell::new(None));
        let heard = put.clone();
        cx.update(|cx| {
            rehearse(
                move |action, input| {
                    if action == "art.choose" {
                        heard.set(Some(input.clone()));
                    }
                    Some(Ok(json!({})))
                },
                cx,
            )
        });
        view.update(&mut cx, |p, cx| {
            // the background's pictures show by the time a file for the cover is chosen
            p.show(Kind::Hero, cx);
            p.file_chosen(Kind::Cover, Ok("/home/me/doom.png".into()), cx);
        });
        cx.run_until_parked();
        let put = put.take().expect("nothing was put there");
        assert_eq!(put["kind"], Kind::Cover.key());
        assert_eq!(put["picture"], "/home/me/doom.png");
    }

    #[test]
    fn a_picture_is_seen_larger_wherever_it_moved_to() {
        let (mut cx, view, _) = asked(true);
        cx.update(gpui_kit::init);
        let shown = view.clone();
        let window = cx
            .open_window(gpui_kit::size(px(800.), px(600.)), |_, _| shown)
            .unwrap();
        let larger = |url: &str, cx: &mut HeadlessAppContext| {
            let p = Picture {
                url: url.into(),
                ..Picture::default()
            };
            cx.update_window(window.into(), |_, window, cx| {
                view.update(cx, |v, cx| v.open_larger(&p, window, cx))
            })
            .unwrap();
            view.update(cx, |v, _| v.larger)
        };
        // the menu was opened on it while it was the fourth
        view.update(&mut cx, |p, _| {
            let Some(Ok(found)) = &mut p.list_mut().found else {
                panic!("no pictures")
            };
            found.pictures.swap(3, 9);
        });
        assert_eq!(larger("any-3", &mut cx), Some(9));
        view.update(&mut cx, |p, cx| p.close_larger(cx));
        // and one that isn't there any more isn't another one
        assert_eq!(larger("gone", &mut cx), None);
    }

    #[test]
    fn pages_come_one_at_a_time_until_the_last() {
        let (mut cx, view, _) = asked(true);
        for count in [100, 120, 120] {
            view.update(&mut cx, |p, cx| {
                p.turn(cx);
                p.turn(cx);
            });
            cx.run_until_parked();
            view.update(&mut cx, |p, _| assert_eq!(p.pictures().len(), count));
        }
        // each page told of another language: that's all of them
        view.update(&mut cx, |p, _| {
            assert_eq!(p.list().languages.len(), 3);
            assert!(p.list().every_language);
        });
    }

    #[test]
    fn a_key_given_meanwhile_brings_the_pictures() {
        let (mut cx, view, key) = asked(false);
        view.update(&mut cx, |p, _| assert!(p.keyless && p.list().wants_key()));
        cx.advance_clock(KEY_LOOK);
        cx.run_until_parked();
        view.update(&mut cx, |p, _| assert!(p.keyless));
        key.set(true);
        cx.advance_clock(KEY_LOOK);
        cx.run_until_parked();
        view.update(&mut cx, |p, _| {
            assert!(!p.keyless);
            assert_eq!(p.pictures().len(), 50);
        });
    }

    #[test]
    fn the_tab_says_where_a_picture_is_from() {
        let now = |v: Value| -> Now { serde_json::from_value(v).unwrap() };
        let line = |v: Value| now(v).line();
        assert_eq!(
            line(json!({ "from": "hand", "picture": "/home/me/Pictures/doom.png" })),
            "Your file doom.png"
        );
        assert_eq!(
            line(json!({ "from": "hand", "picture": "https://x/a.png" })),
            "Picked by you"
        );
        let picked = "https://cdn2.steamgriddb.com/grid/a.png";
        assert_eq!(
            line(json!({ "from": "hand", "picture": picked })),
            "Picked by you, from SteamGridDB"
        );
        assert_eq!(
            line(json!({ "from": "store", "store": "epic", "picture": "/c.jpg" })),
            "From Epic Games"
        );
        assert!(line(json!({ "from": "store", "picture": null })).starts_with("None"));
        assert!(line(json!({ "from": "none", "picture": null })).contains("you chose"));
        let found = json!({ "from": "steam", "picture": "/l.png", "spare": true });
        assert!(line(found.clone()).starts_with("From Steam"));
        // only what was said by hand can be taken back
        assert!(!now(found).by_hand());
        assert!(now(json!({ "from": "none" })).by_hand());
        assert_eq!(
            page_of(Kind::Cover, 12).as_deref(),
            Some("https://www.steamgriddb.com/grid/12")
        );
        assert_eq!(page_of(Kind::Logo, 0), None);
    }

    #[test]
    fn a_tab_begins_with_the_kind_asked_for() {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx =
            HeadlessAppContext::with_platform(text, Arc::new(crate::assets::Assets), || Ok(None));
        let kind_of = |game: i64, cx: &mut HeadlessAppContext| {
            cx.update(|cx| {
                rehearse(|_, _| Some(Ok(json!({}))), cx);
                let engine = Arc::new(Engine::builder().build().unwrap());
                let view = cx.new(|cx| Pictures::new(engine, game, cx));
                view.read(cx).kind
            })
        };
        cx.update(|cx| cx.set_global(Begin(Some((7, Kind::Logo)))));
        // another game's isn't it; and it's for once
        assert_eq!(kind_of(7, &mut cx), Kind::Logo);
        assert_eq!(kind_of(7, &mut cx), Kind::Cover);
        cx.update(|cx| cx.set_global(Begin(Some((7, Kind::Logo)))));
        assert_eq!(kind_of(8, &mut cx), Kind::Cover);
    }

    #[test]
    fn a_picture_is_put_in_words() {
        let p = Picture {
            width: 600,
            height: 900,
            style: Some("no_logo".into()),
            mime: Some("image/png".into()),
            language: Some("it".into()),
            author: Some("Someone".into()),
            ..Picture::default()
        };
        assert_eq!(facts(&p), "No logo · 600 × 900 · PNG · Italian");
        assert_eq!(by(&p).as_deref(), Some("By Someone"));
        let moving = |mime: &str| {
            facts(&Picture {
                animated: true,
                mime: Some(mime.into()),
                ..Picture::default()
            })
        };
        assert_eq!(moving("image/webp"), "WebP · Animated");
        assert!(moving("image/png").ends_with("first frame"));
        assert_eq!(facts(&Picture::default()), "");
        assert_eq!(file_type("image/vnd.microsoft.icon"), "ICO");
    }
}
