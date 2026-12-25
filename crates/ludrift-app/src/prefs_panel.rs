//! Ludrift's own settings, in a window over the page (the rail's Settings): tabs down the left side,
//! a search over every setting above them, and the settings of the chosen tab on cards. The tabs:
//! the libraries (the games folders on every drive), the application menu and pictures;
//! downloads; what happens while a game runs; the stores (sign in or out, update, their own
//! windows); the Proton and Wine builds; sync; community profiles; how the window looks; what AI
//! assistants may do; and what this Ludrift is. Reads and changes them through actions, like every
//! front end.

use crate::controls::{self, Off as _, menu_item};
use crate::data;
use crate::fade;
use crate::float;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::libraries::Place;
use crate::menus;
use crate::more_settings::{note_shape, row_of, row_shape};
use crate::shell::Panel;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, DismissEvent, Div, ElementId, Entity, EventEmitter, FontWeight,
    IntoElement, ParentElement, Render, SharedString, Stateful, Subscription, Window, div,
    prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

/// What Ludrift does while a game runs (`gaming.show`), and what this PC has for it.
#[derive(Clone, Debug, Deserialize)]
struct Gaming {
    pause_downloads: bool,
    performance: bool,
    quiet: bool,
    gamemode: bool,
    has_performance: bool,
    has_quiet: bool,
    has_gamemode: bool,
    /// Running on battery, where the performance profile isn't used.
    #[serde(default)]
    on_battery: bool,
}

/// How this Ludrift updates itself (`update.status`).
#[derive(Clone, Debug, Deserialize)]
struct UpdateStatus {
    mode: String,
    installed: bool,
    why_not: Option<String>,
    latest: Option<LatestRelease>,
    newer: bool,
    ready: Option<String>,
    restart: Option<std::path::PathBuf>,
    checked: Option<u64>,
    error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct LatestRelease {
    version: String,
}

/// The update modes: (value, label, what it means); label and meaning are message ids.
const UPDATE_MODES: [(&str, &str, &str); 3] = [
    (
        "automatic",
        "prefs-panel-updates-automatic",
        "prefs-panel-updates-automatic-meaning",
    ),
    (
        "notify",
        "prefs-panel-updates-notify",
        "prefs-panel-updates-notify-meaning",
    ),
    (
        "off",
        "prefs-panel-updates-off",
        "prefs-panel-updates-off-meaning",
    ),
];

#[derive(Clone, Debug, Deserialize)]
struct Access {
    access: String,
    offered_actions: usize,
}

/// The AI access levels: (value, label, what it means); label and meaning are message ids.
const LEVELS: [(&str, &str, &str); 4] = [
    ("off", "prefs-panel-ai-off", "prefs-panel-ai-off-meaning"),
    (
        "read_only",
        "prefs-panel-ai-read-only",
        "prefs-panel-ai-read-only-meaning",
    ),
    ("ask", "prefs-panel-ai-ask", "prefs-panel-ai-ask-meaning"),
    (
        "allow",
        "prefs-panel-ai-allow",
        "prefs-panel-ai-allow-meaning",
    ),
];

/// The stores' own sites, where an account is looked after (Epic and GOG have no window of their
/// own here: Ludrift talks to them through legendary and gogdl).
const STEAM_SITE: &str = "https://store.steampowered.com/";
const EPIC_SITE: &str = "https://store.epicgames.com/";
const GOG_SITE: &str = "https://www.gog.com/account";

/// Puts a setting back to what it is before anyone chooses.
pub(crate) type Reset = Rc<dyn Fn(&mut App)>;

/// What [`menu_row`] offers for a setting that's `changed` from its default: `act` puts it back.
pub(crate) fn reset<T: 'static>(
    changed: bool,
    cx: &Context<T>,
    act: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Option<Reset> {
    let this = cx.entity().downgrade();
    changed.then(|| {
        Rc::new(move |cx: &mut App| {
            this.update(cx, |t, cx| act(t, cx)).ok();
        }) as Reset
    })
}

/// A setting's row with its right-click menu: back to its default (`reset`: none where it is the
/// default, or none is known), and its name.
pub(crate) fn menu_row(
    id: impl Into<SharedString>,
    row: impl IntoElement,
    name: &'static str,
    reset: Option<Reset>,
) -> AnyElement {
    let id: SharedString = id.into();
    menus::context(
        div().id(ElementId::from(id)).child(row),
        move |menu, _, _| {
            let menu = match reset.clone() {
                Some(reset) => menu.item(
                    menu_item(Icon::new(Lucide::RotateCcw), t("prefs-panel-reset"), false)
                        .on_click(move |_, _, cx| reset(cx)),
                ),
                None => menu,
            };
            menu.item(menus::copy_item(t("prefs-panel-copy-name"), name))
        },
    )
    .into_any_element()
}

/// The tabs down the left side, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Library,
    Downloads,
    Playing,
    Stores,
    Compatibility,
    Sync,
    Profiles,
    Appearance,
    Ai,
    About,
}

impl Tab {
    pub const ALL: [Tab; 10] = [
        Tab::Library,
        Tab::Downloads,
        Tab::Playing,
        Tab::Stores,
        Tab::Compatibility,
        Tab::Sync,
        Tab::Profiles,
        Tab::Appearance,
        Tab::Ai,
        Tab::About,
    ];

    pub fn label(self) -> &'static str {
        t(match self {
            Tab::Library => "prefs-tab-library",
            Tab::Downloads => "prefs-tab-downloads",
            Tab::Playing => "prefs-tab-playing",
            Tab::Stores => "prefs-tab-stores",
            Tab::Compatibility => "prefs-tab-compatibility",
            Tab::Sync => "prefs-tab-sync",
            Tab::Profiles => "prefs-tab-profiles",
            Tab::Appearance => "prefs-tab-appearance",
            Tab::Ai => "prefs-tab-ai",
            Tab::About => "prefs-tab-about",
        })
    }

    /// The messages listing more words its settings are searched by.
    pub(crate) fn find_words(self) -> &'static [&'static str] {
        match self {
            Tab::Library => &[
                "prefs-find-libraries",
                "prefs-find-menu",
                "prefs-find-pictures",
            ],
            Tab::Downloads => &["prefs-find-downloads"],
            Tab::Playing => &["prefs-find-playing"],
            Tab::Stores => &["prefs-find-stores"],
            Tab::Compatibility => &["prefs-find-compatibility"],
            Tab::Sync => &["prefs-find-sync"],
            Tab::Profiles => &["prefs-find-profiles"],
            Tab::Appearance => &["prefs-find-appearance"],
            Tab::Ai => &["prefs-find-ai"],
            Tab::About => &["prefs-find-about", "prefs-find-updates"],
        }
    }

    pub(crate) fn icon(self) -> gpui_kit::assets::IconName {
        use gpui_kit::assets::IconName as I;
        match self {
            Tab::Library => I::Library,
            Tab::Downloads => I::Download,
            Tab::Playing => I::Gamepad2,
            Tab::Stores => I::Store,
            Tab::Compatibility => I::Layers,
            Tab::Sync => I::FolderSync,
            Tab::Profiles => I::Users,
            Tab::Appearance => I::Palette,
            Tab::Ai => I::Bot,
            Tab::About => I::Info,
        }
    }
}

/// A setting every game has, by its name and what people also call it (`settings.names`).
#[derive(Clone, Debug, Deserialize)]
struct GameSetting {
    label: String,
    words: String,
    /// The tab of a game's settings that holds it.
    group: String,
}

/// Searched for and nowhere here: a word, and what is said about it.
const ANSWERS: [(&str, &str); 2] = [
    ("language", "prefs-search-language"),
    ("proxy", "prefs-search-proxy"),
];

/// The game setting a search asks after: the one whose name has its words, else the one also called
/// that, first where that comes earliest among its words (they're listed closest first).
fn game_setting<'a>(all: &'a [GameSetting], query: &str) -> Option<&'a GameSetting> {
    let query = query.trim().to_lowercase();
    if query.chars().count() < 3 {
        return None;
    }
    // how far into the words the last of the asked ones is
    let at = |words: &str| {
        let words = words.to_lowercase();
        let words: Vec<&str> = words.split([' ', '/']).collect();
        query
            .split_whitespace()
            .map(|q| words.iter().position(|w| w.starts_with(q)))
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .max()
    };
    all.iter().find(|s| at(&s.label).is_some()).or_else(|| {
        all.iter()
            .filter_map(|s| Some((at(&format!("{} {}", s.words, s.label))?, s)))
            .min_by_key(|(at, _)| *at)
            .map(|(_, s)| s)
    })
}

/// The tab of a game's settings that holds a group.
fn game_tab(group: &str) -> &'static str {
    ["compat", "graphics", "display"]
        .into_iter()
        .find(|tab| *tab == group)
        .unwrap_or("general")
}

/// A group of settings: its tab, its heading, the words a search finds it by, and its rows.
struct Group {
    tab: Tab,
    title: SharedString,
    /// The message that explains the heading, where its name needs a word (an (i) by it).
    help: Option<&'static str>,
    words: String,
    rows: AnyElement,
    /// About how many rows it has, to balance two columns of groups.
    length: usize,
}

impl Group {
    /// `find` is the message id of the extra words people may search it by; `words` are its rows'
    /// names and explanations.
    fn new(
        tab: Tab,
        title: &str,
        find: &'static str,
        words: &[&str],
        rows: impl IntoElement,
    ) -> Group {
        let mut all = format!("{} {title} {}", tab.label(), t(find));
        for w in words {
            all.push(' ');
            all.push_str(w);
        }
        Group {
            tab,
            title: SharedString::from(title.to_string()),
            help: None,
            words: all,
            rows: rows.into_any_element(),
            length: words.len().max(3),
        }
    }

    /// A long one (a list of builds, of sources), or one whose words aren't one to a row.
    fn long(mut self, rows: usize) -> Group {
        self.length = rows;
        self
    }

    /// Its heading explains itself: the message is searched too.
    fn about(mut self, help: &'static str) -> Group {
        self.words.push(' ');
        self.words.push_str(t(help));
        self.help = Some(help);
        self
    }

    /// The (i) that explains its heading.
    fn info(&self) -> Option<Label> {
        let id = self.help?;
        Some(Label::new(format!("group-{id}"), "").help(t(id)))
    }

    /// Its heading over its rows.
    fn show(self) -> AnyElement {
        let Some(info) = self.info() else {
            return help::group(self.title, self.rows);
        };
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_1()
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title),
                    )
                    .child(info),
            )
            .child(help::card().child(self.rows))
            .into_any_element()
    }
}

/// What the button under a search's answer does.
type Answer = Box<dyn Fn(&mut Window, &mut App)>;

/// What a tab's menu item does.
type TabAct = Box<dyn Fn(&mut PrefsPanel, &mut Window, &mut Context<PrefsPanel>)>;

/// Asks the window to show the launcher setup again (sign in, install, move games in).
pub struct OpenSetup;

/// What each launcher's status action said.
#[derive(Default)]
struct Launchers {
    steam: Option<Value>,
    epic: Option<Value>,
    gog: Option<Value>,
}

/// What's asked about before it's done.
#[derive(Clone)]
enum Ask {
    /// The library in this folder leaves Ludrift.
    RemoveLibrary(String),
    /// "epic" or "gog".
    SignOut(&'static str),
}

/// What a store's row does, for its menu.
type StoreAct = Rc<dyn Fn(&mut PrefsPanel, &mut Context<PrefsPanel>)>;

fn store_name(which: &str) -> &'static str {
    match which {
        "epic" => "Epic Games",
        _ => "GOG",
    }
}

pub struct PrefsPanel {
    engine: Arc<Engine>,
    places: Vec<Place>,
    /// What is in the desktop's application menu; none when this Ludrift can't put games there.
    menu: Option<data::Menu>,
    gaming: Option<Gaming>,
    downloads: Entity<crate::downloads::DownloadSettings>,
    sync: Entity<crate::more_settings::SyncSettings>,
    pictures: Entity<crate::more_settings::PictureSettings>,
    profiles: Entity<crate::more_settings::ProfileSettings>,
    /// A library being added or removed.
    places_busy: bool,
    /// The question over the window.
    asking: Option<Ask>,
    launchers: Launchers,
    /// What has answered since the window opened (until then, its shape stands for it).
    read: HashSet<&'static str>,
    /// A launcher action running (its button waits).
    launcher_busy: Option<&'static str>,
    access: Option<Access>,
    /// What a game's settings are called, for a search that asks after one of them here.
    game_settings: Vec<GameSetting>,
    version: String,
    /// How Ludrift updates itself, and an update action running ("check" or "install").
    update: Option<UpdateStatus>,
    update_busy: Option<&'static str>,
    error: Option<String>,
    /// Settings → Compatibility: the Proton builds.
    proton: Entity<crate::proton_builds::ProtonBuilds>,
    proton_sources: Entity<crate::proton_builds::ProtonSources>,
    /// The tab shown.
    pub tab: Tab,
    /// The search box (made on the first draw: an input needs the window), and what's in it.
    search: Option<Entity<InputState>>,
    query: String,
    /// In a window of its own (it fills it), not floating in Ludrift's.
    pub popped: bool,
    /// A group a message sent the user to: its heading, lit for a moment.
    lit: Option<SharedString>,
    /// The lit group is still to be scrolled to.
    reveal: std::rc::Rc<std::cell::Cell<bool>>,
    /// Scrolls the tab's groups (to the lit one).
    body: gpui_kit::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for PrefsPanel {}
impl EventEmitter<PopOut> for PrefsPanel {}

/// The panel asks to go into a window of its own.
pub struct PopOut;
impl EventEmitter<OpenSetup> for PrefsPanel {}

impl PrefsPanel {
    pub fn new(engine: Arc<Engine>, jobs: Entity<Jobs>, cx: &mut Context<Self>) -> PrefsPanel {
        let subscriptions = vec![cx.observe(&jobs, |_, _, cx| cx.notify())];
        let downloads = cx.new(|cx| crate::downloads::DownloadSettings::new(engine.clone(), cx));
        let sync = cx.new(|cx| crate::more_settings::SyncSettings::new(engine.clone(), cx));
        let pictures = cx.new(|cx| crate::more_settings::PictureSettings::new(engine.clone(), cx));
        let profiles = cx.new(|cx| crate::more_settings::ProfileSettings::new(engine.clone(), cx));
        let proton =
            cx.new(|cx| crate::proton_builds::ProtonBuilds::new(engine.clone(), jobs.clone(), cx));
        let proton_sources =
            cx.new(|cx| crate::proton_builds::ProtonSources::new(proton.clone(), cx));
        let panel = PrefsPanel {
            engine,
            downloads,
            sync,
            pictures,
            profiles,
            places: Vec::new(),
            menu: None,
            gaming: None,
            places_busy: false,
            asking: None,
            launchers: Launchers::default(),
            read: HashSet::new(),
            launcher_busy: None,
            access: None,
            game_settings: Vec::new(),
            version: String::new(),
            update: None,
            update_busy: None,
            error: None,
            proton,
            proton_sources,
            tab: Tab::Library,
            search: None,
            query: String::new(),
            lit: None,
            reveal: Default::default(),
            body: gpui_kit::ScrollHandle::new(),
            popped: false,
            _subscriptions: subscriptions,
        };
        panel.load(cx);
        panel.load_launchers(cx);
        panel.load_places(cx);
        panel.load_menu(cx);
        panel.load_gaming(cx);
        panel.load_update(cx);
        data::call(
            &panel.engine,
            "settings.names",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, names: Result<Vec<GameSetting>, String>, _| {
                this.game_settings = names.unwrap_or_default();
            },
        );
        data::call(
            &panel.engine,
            "ludrift.version",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, v: Result<String, String>, _| {
                this.version = v.unwrap_or_default();
            },
        );
        panel
    }

    fn load(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "ai.access",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Access, String>, _| {
                this.read.insert("access");
                match r {
                    Ok(a) => this.access = Some(a),
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    fn load_menu(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "shortcuts.list",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<data::Menu, String>, _| {
                this.read.insert("menu");
                this.menu = r.ok();
            },
        );
    }

    /// Every installed game in the desktop's application menu, or only those added one by one.
    fn set_menu_every(&mut self, on: bool, cx: &mut Context<Self>) {
        self.error = None;
        if let Some(m) = &mut self.menu {
            m.every = on;
        }
        data::call(
            &self.engine,
            "shortcuts.every",
            json!({ "on": on }),
            cx,
            |this: &mut PrefsPanel, r: Result<data::Menu, String>, cx| match r {
                Ok(m) => this.menu = Some(m),
                Err(e) => {
                    this.error = Some(e);
                    this.load_menu(cx);
                }
            },
        );
        cx.notify();
    }

    fn load_gaming(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "gaming.show",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Gaming, String>, _| {
                this.read.insert("gaming");
                this.gaming = r.ok();
            },
        );
    }

    fn set_gaming(&mut self, key: &'static str, on: bool, cx: &mut Context<Self>) {
        self.error = None;
        data::call(
            &self.engine,
            "gaming.set",
            json!({ key: on }),
            cx,
            |this: &mut PrefsPanel, r: Result<Gaming, String>, _| match r {
                Ok(g) => this.gaming = Some(g),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn load_places(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "libraries.list",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Vec<Place>, String>, _| {
                this.read.insert("places");
                match r {
                    Ok(places) => this.places = places,
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    /// Adds or removes a library, then reads them again.
    fn change_places(&mut self, action: &'static str, folder: String, cx: &mut Context<Self>) {
        self.error = None;
        self.places_busy = true;
        data::call(
            &self.engine,
            action,
            json!({ "folder": folder }),
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| {
                this.places_busy = false;
                this.error = r.err();
                this.load_places(cx);
            },
        );
        cx.notify();
    }

    /// Asks for a folder with the desktop's own folder picker, and makes a library there.
    fn pick_library(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t("prefs-panel-add-library-prompt").into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = picked.await;
            this.update(cx, |this, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.first() {
                        this.change_places("libraries.add", folder.display().to_string(), cx);
                    }
                }
                Ok(Err(e)) => {
                    this.error = Some(tf(
                        "prefs-panel-picker-failed",
                        &[("error", e.to_string().into())],
                    ));
                    cx.notify();
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    fn load_launchers(&self, cx: &mut Context<Self>) {
        for which in ["steam", "epic", "gog"] {
            let action = match which {
                "steam" => "steam.status",
                "epic" => "epic.status",
                _ => "gog.status",
            };
            data::call(
                &self.engine,
                action,
                Value::Null,
                cx,
                move |this: &mut PrefsPanel, r: Result<Value, String>, _| {
                    this.read.insert(which);
                    let v = r.ok();
                    match which {
                        "steam" => this.launchers.steam = v,
                        "epic" => this.launchers.epic = v,
                        _ => this.launchers.gog = v,
                    }
                },
            );
        }
    }

    /// Shows the window of Ludrift's Steam, then reads the launchers again.
    fn open_steam(&mut self, cx: &mut Context<Self>) {
        self.launcher_busy = Some("steam");
        self.error = None;
        data::call(
            &self.engine,
            "steam.open",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| {
                this.launcher_busy = None;
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load_launchers(cx);
            },
        );
        cx.notify();
    }

    /// Signs in to Epic or GOG, or out; the library then reads that store again.
    fn account(&mut self, which: &'static str, sign_in: bool, cx: &mut Context<Self>) {
        self.launcher_busy = Some(which);
        self.error = None;
        let action = match (which, sign_in) {
            ("epic", true) => "epic.sign-in",
            ("epic", false) => "epic.sign-out",
            (_, true) => "gog.sign-in",
            (_, false) => "gog.sign-out",
        };
        data::call(
            &self.engine,
            action,
            Value::Null,
            cx,
            move |this: &mut PrefsPanel, r: Result<Value, String>, cx| {
                this.launcher_busy = None;
                this.load_launchers(cx);
                if let Err(e) = r {
                    this.error = Some(e);
                    return;
                }
                // it tells the window's library itself
                data::call(
                    &this.engine,
                    "library.refresh",
                    json!({ "store": which }),
                    cx,
                    |_: &mut PrefsPanel, _: Result<Value, String>, _| {},
                );
            },
        );
        cx.notify();
    }

    /// Signs in, or asks before signing out.
    fn change_account(&mut self, which: &'static str, signed_in: bool, cx: &mut Context<Self>) {
        if signed_in {
            self.asking = Some(Ask::SignOut(which));
            cx.notify();
        } else {
            self.account(which, true, cx);
        }
    }

    fn load_update(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "update.status",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<UpdateStatus, String>, _| {
                this.read.insert("update");
                this.update = r.ok();
            },
        );
    }

    /// Looks for a newer Ludrift ("update.check"), or installs it ("update.install").
    fn update_action(&mut self, action: &'static str, cx: &mut Context<Self>) {
        self.error = None;
        self.update_busy = Some(action);
        data::call(
            &self.engine,
            action,
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<UpdateStatus, String>, cx| {
                this.update_busy = None;
                match r {
                    Ok(u) => this.update = Some(u),
                    Err(e) => {
                        this.error = Some(e);
                        this.load_update(cx);
                    }
                }
            },
        );
        cx.notify();
    }

    fn set_update_mode(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        self.error = None;
        data::call(
            &self.engine,
            "update.mode",
            json!({ "mode": mode }),
            cx,
            |this: &mut PrefsPanel, r: Result<UpdateStatus, String>, _| match r {
                Ok(u) => this.update = Some(u),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn set_access(&mut self, level: &'static str, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "ai.set-access",
            json!({ "access": level }),
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| match r {
                Ok(_) => {
                    this.error = None;
                    this.load(cx);
                }
                Err(e) => this.error = Some(e),
            },
        );
    }

    // The groups, tab by tab.

    /// Libraries: each games folder, its room and games, and adding one.
    fn libraries(&self, cx: &mut Context<Self>) -> Group {
        let mut names = Vec::new();
        let mut found: Vec<AnyElement> = Vec::new();
        for p in &self.places {
            let games = match p.games {
                0 => t("prefs-panel-no-games").to_string(),
                n => tf("prefs-panel-games", &[("count", n.into())]),
            };
            let detail = if p.there {
                tf(
                    "prefs-panel-library-free",
                    &[("size", data::size(p.free).into()), ("games", games.into())],
                )
            } else {
                t("prefs-panel-library-away").into()
            };
            let detail = if p.main {
                tf("prefs-panel-library-main", &[("detail", detail.into())])
            } else {
                detail
            };
            let folder = p.folder.clone();
            names.push(p.name());
            let kept = p.there && p.games > 0;
            let remove = (!p.main).then(|| {
                controls::button(SharedString::from(format!("rm-library-{folder}")))
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::X))
                    .off(kept || self.places_busy)
                    .tooltip(if kept {
                        t("prefs-panel-library-kept")
                    } else {
                        t("prefs-panel-library-remove")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.asking = Some(Ask::RemoveLibrary(folder.clone()));
                        cx.notify();
                    }))
            });
            // a folder that's there opens from here
            let name = if p.there {
                div()
                    .flex()
                    .child(crate::pages::folder_link("library-folder", &p.folder).text_sm())
                    .into_any_element()
            } else {
                controls::line("library-folder", p.name())
                    .path()
                    .text_sm()
                    .into_any_element()
            };
            let detail = controls::line("library-detail", detail)
                .text_xs()
                .text_color(theme::text_dim())
                .into_any_element();
            let row = row_of(vec![name, detail], div().children(remove));
            found.push(self.library_menu(p, !p.main && !kept, row, cx));
            if !p.there {
                found.push(help::advice(
                    SharedString::from(format!("library-away-{}", p.folder)),
                    t("prefs-panel-library-away-advice"),
                    None,
                ));
            }
        }
        let found = self
            .read
            .contains("places")
            .then(|| div().flex().flex_col().children(found).into_any_element());
        let mut rows: Vec<AnyElement> =
            vec![fade::swap("library-rows", found, || row_shape(true)).into_any_element()];
        rows.push(help::plain(
            controls::button("add-library")
                .outline()
                .small()
                .icon(IconName::Plus)
                .label(t("prefs-panel-add-library"))
                .tooltip(t("prefs-panel-add-library-tip"))
                .off(self.places_busy)
                .on_click(cx.listener(|this, _, _, cx| this.pick_library(cx))),
        ));
        let words: Vec<&str> = names.iter().map(String::as_str).collect();
        Group::new(
            Tab::Library,
            t("prefs-panel-libraries"),
            "prefs-find-libraries",
            &words,
            help::rows().children(rows),
        )
        .about("prefs-panel-libraries-help")
    }

    /// A library's right-click menu: open its folder, copy its path, take it out of Ludrift.
    fn library_menu(
        &self,
        p: &Place,
        removable: bool,
        row: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (folder, there) = (p.folder.clone(), p.there);
        let this = cx.entity().downgrade();
        menus::context(
            div()
                .id(SharedString::from(format!("library-{folder}")))
                .child(row),
            move |menu, _, _| {
                let menu = match there {
                    true => menu.item(menus::folder_item(folder.clone())),
                    false => menu,
                };
                let menu = menu.item(menus::copy_item(t("prefs-panel-copy-path"), folder.clone()));
                if !removable {
                    return menu;
                }
                let (this, folder) = (this.clone(), folder.clone());
                menu.item(PopupMenuItem::separator()).item(
                    menu_item(
                        Icon::new(Lucide::X),
                        t("prefs-panel-library-remove-item"),
                        true,
                    )
                    .on_click(move |_, _, cx| {
                        this.update(cx, |p, cx| {
                            p.asking = Some(Ask::RemoveLibrary(folder.clone()));
                            cx.notify();
                        })
                        .ok();
                    }),
                )
            },
        )
        .into_any_element()
    }

    /// The question before a library leaves Ludrift, or before signing out of a store.
    fn question(&self, ask: &Ask, cx: &mut Context<Self>) -> AnyElement {
        let (title, text, yes) = match ask {
            Ask::RemoveLibrary(folder) => (
                t("prefs-panel-remove-library-title").to_string(),
                tf(
                    "prefs-panel-remove-library-text",
                    &[("folder", crate::libraries::shown(folder).into())],
                ),
                t("prefs-panel-library-remove-yes"),
            ),
            Ask::SignOut(which) => (
                tf(
                    "prefs-panel-sign-out-title",
                    &[("store", store_name(which).into())],
                ),
                t("prefs-panel-sign-out-text").to_string(),
                t("prefs-panel-sign-out-yes"),
            ),
        };
        let body = div()
            .text_sm()
            .text_color(theme::text_soft())
            .child(text)
            .into_any_element();
        let ask = ask.clone();
        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                controls::button("prefs-ask-no")
                    .ghost()
                    .label(t("prefs-panel-cancel"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.asking = None;
                        cx.notify();
                    })),
            )
            .child(
                controls::button("prefs-ask-yes")
                    .danger()
                    .label(yes)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.asking = None;
                        match &ask {
                            Ask::RemoveLibrary(folder) => {
                                this.change_places("libraries.remove", folder.clone(), cx)
                            }
                            Ask::SignOut(which) => this.account(which, false, cx),
                        }
                    })),
            )
            .into_any_element();
        crate::panels::modal_over(!self.popped, 420., title, vec![body], buttons)
    }

    /// The application menu: a switch.
    fn application_menu(&self, cx: &mut Context<Self>) -> Option<Group> {
        if self.menu.is_none() && self.read.contains("menu") {
            return None;
        }
        let row = self.menu.as_ref().map(|menu| {
            let detail = match (menu.every, menu.games.len()) {
                (true, _) => t("prefs-panel-menu-every-on").to_string(),
                (_, 0) => t("prefs-panel-menu-none").into(),
                (_, n) => tf("prefs-panel-menu-added", &[("count", n.into())]),
            };
            let row = help::row(
                Label::new("menu-every", t("prefs-panel-menu-every"))
                    .detail(detail)
                    .help(t("prefs-panel-menu-every-help")),
                controls::switch("menu-every")
                    .checked(menu.every)
                    .on_click(cx.listener(|this, on: &bool, _, cx| this.set_menu_every(*on, cx))),
            );
            let off = reset(menu.every, cx, |p: &mut Self, cx| {
                p.set_menu_every(false, cx)
            });
            help::rows()
                .child(menu_row(
                    "menu-every-row",
                    row,
                    t("prefs-panel-menu-every"),
                    off,
                ))
                .into_any_element()
        });
        Some(
            Group::new(
                Tab::Library,
                t("prefs-panel-application-menu"),
                "prefs-find-menu",
                &[
                    t("prefs-panel-menu-every"),
                    t("prefs-panel-menu-every-help"),
                ],
                fade::swap("menu-row", row, || {
                    help::rows().child(row_shape(true)).into_any_element()
                }),
            )
            .about("prefs-panel-application-menu-help"),
        )
    }

    /// While a game runs: a switch each, greyed out when this PC doesn't have it.
    fn while_playing(&self, cx: &mut Context<Self>) -> Option<Group> {
        let g = self.gaming.as_ref();
        if g.is_none() && self.read.contains("gaming") {
            return None;
        }
        let is = |f: fn(&Gaming) -> bool| g.is_some_and(f);
        let list = [
            (
                "pause_downloads",
                t("prefs-panel-pause-downloads"),
                is(|g| g.pause_downloads),
                true,
                t("prefs-panel-pause-downloads-what"),
                "",
            ),
            (
                "performance",
                t("prefs-panel-performance"),
                is(|g| g.performance),
                is(|g| g.has_performance),
                t("prefs-panel-performance-what"),
                t("prefs-panel-performance-why-not"),
            ),
            (
                "quiet",
                t("prefs-panel-quiet"),
                is(|g| g.quiet),
                is(|g| g.has_quiet),
                t("prefs-panel-quiet-what"),
                t("prefs-panel-quiet-why-not"),
            ),
            (
                "gamemode",
                "GameMode",
                is(|g| g.gamemode),
                is(|g| g.has_gamemode),
                t("prefs-panel-gamemode-what"),
                t("prefs-panel-gamemode-why-not"),
            ),
        ];
        let words: Vec<&str> = list.iter().flat_map(|l| [l.1, l.4]).collect();
        let on_battery = is(|g| g.on_battery);
        let mut rows: Vec<AnyElement> = Vec::new();
        for (key, label, on, has, what, why_not) in list {
            let row = help::row(
                Label::new(format!("gaming-{key}"), label)
                    .detail(if has { "" } else { why_not })
                    .help(what)
                    .dim(!has),
                controls::switch(key).checked(on && has).off(!has).on_click(
                    cx.listener(move |this, on: &bool, _, cx| this.set_gaming(key, *on, cx)),
                ),
            );
            // each is on until turned off
            let back = reset(has && !on, cx, move |p: &mut Self, cx| {
                p.set_gaming(key, true, cx)
            });
            rows.push(menu_row(format!("gaming-row-{key}"), row, label, back));
            if key == "performance" && on && has && on_battery {
                rows.push(help::advice(
                    "performance-on-battery",
                    t("prefs-panel-performance-battery"),
                    None,
                ));
            }
        }
        let rows = g.map(|_| help::rows().children(rows).into_any_element());
        Some(
            Group::new(
                Tab::Playing,
                t("prefs-panel-while-playing"),
                "prefs-find-playing",
                &words,
                fade::swap("gaming-rows", rows, || {
                    help::rows()
                        .children((0..4).map(|_| row_shape(false)))
                        .into_any_element()
                }),
            )
            .long(4)
            .about("prefs-panel-while-playing-help"),
        )
    }

    /// The stores: where each stands, sign in or out, update, and each one's own window.
    fn stores(&self, cx: &mut Context<Self>) -> Group {
        let l = &self.launchers;
        let signed = |v: &Option<Value>| v.as_ref().is_some_and(|v| v["signed_in"] == true);
        let mut rows: Vec<AnyElement> = Vec::new();
        // a launcher's row, once it has said how it stands
        let arriving = |which: &str, row: AnyElement| {
            let id = SharedString::from(format!("store-row-{which}"));
            let row = self.read.contains(which).then_some(row);
            fade::swap(id, row, || row_shape(false)).into_any_element()
        };

        // Steam: Ludrift's own, out of sight; Open shows its window
        let steam_installed = l.steam.as_ref().is_some_and(|v| v["installed"] == true);
        let steam_in = l.steam.as_ref().is_some_and(|v| !v["account"].is_null());
        let steam = l.steam.as_ref().map(|_| match (steam_installed, steam_in) {
            (false, _) => t("prefs-panel-not-installed"),
            (true, false) => t("prefs-panel-signed-out"),
            (true, true) => t("prefs-panel-signed-in"),
        });
        let row = help::row(
            Label::new("store-steam", "Steam")
                .badge(steam, steam_installed && steam_in)
                .help(t("prefs-panel-steam-help")),
            open_button(
                "open-steam",
                t("prefs-panel-open-steam-tip"),
                !steam_installed || self.launcher_busy == Some("steam"),
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_steam(cx))),
        );
        let open = steam_installed.then(|| {
            let act: StoreAct = Rc::new(|p, cx| p.open_steam(cx));
            (Icon::new(Lucide::AppWindow), t("prefs-panel-open"), act)
        });
        let folder = l
            .steam
            .as_ref()
            .filter(|_| steam_installed)
            .and_then(|v| v["root"].as_str().map(str::to_string));
        let row = self.store_menu(row, "steam", open, folder, STEAM_SITE, cx);
        rows.push(arriving("steam", row));

        // Epic and GOG: through legendary and gogdl, no window of their own; their sites instead
        for (which, status, site, help) in [
            ("epic", &l.epic, EPIC_SITE, "prefs-panel-epic-help"),
            ("gog", &l.gog, GOG_SITE, "prefs-panel-gog-help"),
        ] {
            let on = signed(status);
            let text = status.as_ref().map(|_| match on {
                true => t("prefs-panel-signed-in"),
                false => t("prefs-panel-signed-out"),
            });
            let busy = self.launcher_busy == Some(which);
            let account = status.as_ref().map(|_| {
                let label = match (on, busy) {
                    (true, true) => t("prefs-panel-signing-out"),
                    (true, false) => t("prefs-panel-sign-out"),
                    (false, true) => t("prefs-panel-signing-in"),
                    (false, false) => t("prefs-panel-sign-in"),
                };
                controls::button(SharedString::from(format!("account-{which}")))
                    .outline()
                    .small()
                    .label(label)
                    .off(busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.change_account(which, on, cx)))
            });
            let row = help::row(
                Label::new(format!("store-{which}"), store_name(which))
                    .badge(text, on)
                    .help(t(help)),
                div().flex().gap_1().children(account).child(
                    controls::button(SharedString::from(format!("site-{which}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::ExternalLink))
                        .tooltip(t("prefs-panel-open-site"))
                        .on_click(move |_, _, _| crate::pages::open(site)),
                ),
            );
            let account = status.as_ref().map(|_| {
                let act: StoreAct = Rc::new(move |p, cx| p.change_account(which, on, cx));
                match on {
                    true => (Icon::new(Lucide::LogOut), t("prefs-panel-sign-out"), act),
                    false => (Icon::new(Lucide::LogIn), t("prefs-panel-sign-in"), act),
                }
            });
            let folder = status
                .as_ref()
                .and_then(|v| v["games_folder"].as_str().map(str::to_string));
            let row = self.store_menu(row, which, account, folder, site, cx);
            rows.push(arriving(which, row));
        }

        rows.push(help::plain(
            controls::button("open-setup")
                .outline()
                .small()
                .label(t("prefs-panel-set-up-launchers"))
                .tooltip(t("prefs-panel-set-up-launchers-tip"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenSetup))),
        ));
        Group::new(
            Tab::Stores,
            t("prefs-panel-launchers"),
            "prefs-find-stores",
            &[
                t("prefs-panel-steam-help"),
                t("prefs-panel-epic-help"),
                t("prefs-panel-gog-help"),
            ],
            help::rows().children(rows),
        )
        .about("prefs-panel-launchers-help")
    }

    /// A store's right-click menu: what its row's button does (`act`: icon, words, action), its
    /// folder on this PC and its site.
    fn store_menu(
        &self,
        row: AnyElement,
        which: &'static str,
        act: Option<(Icon, &'static str, StoreAct)>,
        folder: Option<String>,
        site: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let busy = self.launcher_busy == Some(which);
        menus::context(
            div()
                .id(SharedString::from(format!("store-menu-{which}")))
                .child(row),
            move |mut menu, _, _| {
                if let Some((icon, words, act)) = act.clone().filter(|_| !busy) {
                    let this = this.clone();
                    menu = menu.item(menu_item(icon, words, false).on_click(move |_, _, cx| {
                        this.update(cx, |p, cx| act(p, cx)).ok();
                    }));
                }
                if let Some(folder) = folder.clone().filter(|f| Path::new(f).is_dir()) {
                    menu = menu.item(menus::folder_item(folder));
                }
                menus::link_items(menu, site)
            },
        )
        .into_any_element()
    }

    /// Proton: the default build, updates, the builds here, the shared files; then each source's
    /// builds to get.
    fn compatibility(&self, cx: &mut Context<Self>) -> [Group; 2] {
        let words = self.proton.read(cx).words();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let more = self.proton.read(cx).source_words();
        let more: Vec<&str> = more.iter().map(String::as_str).collect();
        [
            Group::new(
                Tab::Compatibility,
                t("prefs-panel-compatibility"),
                "prefs-find-compatibility",
                &words,
                self.proton.clone(),
            ),
            Group::new(
                Tab::Compatibility,
                t("proton-builds-get-title"),
                "prefs-find-compatibility",
                &more,
                self.proton_sources.clone(),
            )
            .long(8),
        ]
    }

    /// How the window looks: its mode, how much it moves, how close together things are.
    fn appearance(&self, cx: &mut Context<Self>) -> Group {
        use crate::looks::Motion;
        let now = crate::looks::motion();
        // the element ids stay the English words, whatever the language
        let motion = |motion: Motion, id: &'static str, label: &'static str, tip| {
            controls::button(SharedString::from(format!("motion-{id}")))
                .small()
                .label(label)
                .tooltip(t(tip))
                .when(now == motion, |b| b.primary())
                .when(now != motion, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = crate::looks::set_motion(motion, true, cx) {
                        this.error = Some(tf(
                            "prefs-panel-not-saved",
                            &[("error", e.to_string().into())],
                        ));
                    }
                    cx.notify();
                }))
        };
        let compact = theme::is_dense();
        let density = |dense: bool, id: &'static str, label: &'static str, tip| {
            controls::button(id)
                .small()
                .label(label)
                .tooltip(t(tip))
                .when(compact == dense, |b| b.primary())
                .when(compact != dense, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = crate::looks::set_compact(dense, cx) {
                        this.error = Some(tf("prefs-panel-not-saved", &[("error", e.into())]));
                    }
                    cx.notify();
                }))
        };
        let mode = help::row(
            Label::new("theme-mode", t("prefs-panel-mode"))
                .detail(match theme::is_light() {
                    true => t("prefs-panel-mode-light"),
                    false => t("prefs-panel-mode-dark"),
                })
                .help(t("prefs-panel-mode-help")),
            div(),
        );
        let moving = help::row(
            Label::new("theme-motion", t("prefs-panel-motion")).help(t("prefs-panel-motion-help")),
            div()
                .flex()
                .gap_1()
                .child(motion(
                    Motion::Desktop,
                    "Like the desktop",
                    t("prefs-panel-like-desktop"),
                    "prefs-panel-like-desktop-tip",
                ))
                .child(motion(
                    Motion::Less,
                    "Less",
                    t("prefs-panel-motion-less"),
                    "prefs-panel-motion-less-tip",
                ))
                .child(motion(
                    Motion::Full,
                    "Full",
                    t("prefs-panel-motion-full"),
                    "prefs-panel-motion-full-tip",
                )),
        );
        let dense = help::row(
            Label::new("theme-density", t("prefs-panel-density"))
                .help(t("prefs-panel-density-help")),
            div()
                .flex()
                .gap_1()
                .child(density(
                    false,
                    "density-comfortable",
                    t("prefs-panel-comfortable"),
                    "prefs-panel-comfortable-tip",
                ))
                .child(density(
                    true,
                    "density-compact",
                    t("prefs-panel-compact"),
                    "prefs-panel-compact-tip",
                )),
        );
        let like_desktop = reset(now != Motion::Desktop, cx, |p: &mut Self, cx| {
            if let Err(e) = crate::looks::set_motion(Motion::Desktop, true, cx) {
                p.error = Some(tf(
                    "prefs-panel-not-saved",
                    &[("error", e.to_string().into())],
                ));
            }
            cx.notify();
        });
        let comfortable = reset(compact, cx, |p: &mut Self, cx| {
            if let Err(e) = crate::looks::set_compact(false, cx) {
                p.error = Some(tf("prefs-panel-not-saved", &[("error", e.into())]));
            }
            cx.notify();
        });
        let rows = help::rows()
            .child(menu_row("mode-row", mode, t("prefs-panel-mode"), None))
            .child(menu_row(
                "motion-row",
                moving,
                t("prefs-panel-motion"),
                like_desktop,
            ))
            .child(menu_row(
                "density-row",
                dense,
                t("prefs-panel-density"),
                comfortable,
            ));
        Group::new(
            Tab::Appearance,
            t("prefs-panel-theme"),
            "prefs-find-appearance",
            &[
                t("prefs-panel-mode"),
                t("prefs-panel-motion"),
                t("prefs-panel-density"),
                t("prefs-panel-mode-help"),
                t("prefs-panel-motion-help"),
                t("prefs-panel-density-help"),
            ],
            rows,
        )
        .long(3)
    }

    /// What AI assistants may do: one of four levels.
    fn ai(&self, cx: &mut Context<Self>) -> Group {
        let current = self.access.as_ref().map(|a| a.access.clone());
        let mut words = Vec::new();
        let mut rows: Vec<AnyElement> = Vec::new();
        for &(value, label, meaning) in &LEVELS {
            words.push(t(label));
            words.push(t(meaning));
            let on = current.as_deref() == Some(value);
            let row = div()
                .id(ElementId::from(SharedString::from(format!("ai-{value}"))))
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(44.))
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(theme::edge())
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover()))
                .child(crate::panels::radio(on))
                .child(Label::new(format!("ai-level-{value}"), t(label)).detail(t(meaning)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_access(value, cx)));
            // Ask is where it starts
            let ask = reset(
                current.as_deref().is_some_and(|c| c != "ask"),
                cx,
                |p: &mut Self, cx| p.set_access("ask", cx),
            );
            rows.push(menu_row(format!("ai-row-{value}"), row, t(label), ask));
            if on && value == "allow" {
                let this = cx.entity().downgrade();
                rows.push(help::advice(
                    "ai-allow-advice",
                    t("prefs-panel-ai-allow-advice"),
                    Some((
                        t("prefs-panel-ai-ask").into(),
                        Box::new(move |_, cx| {
                            this.update(cx, |p, cx| p.set_access("ask", cx)).ok();
                        }),
                    )),
                ));
            }
        }
        if self.access.is_some() || !self.read.contains("access") {
            let offered = self.access.as_ref().map(|a| {
                help::note(
                    tf(
                        "prefs-panel-ai-offered",
                        &[("count", a.offered_actions.into())],
                    ),
                    theme::text_dim(),
                )
            });
            rows.push(fade::swap("ai-offered", offered, note_shape).into_any_element());
        }
        Group::new(
            Tab::Ai,
            t("prefs-panel-ai"),
            "prefs-find-ai",
            &words,
            help::rows().children(rows),
        )
        .long(4)
        .about("prefs-panel-ai-help")
    }

    /// Ludrift's own updates: where it stands, a button for what can be done (check, install,
    /// restart into the new version), and how it updates.
    fn updates(&self, cx: &mut Context<Self>) -> Option<Group> {
        let mut words = vec![
            t("prefs-panel-updates-label"),
            t("prefs-panel-updates-about"),
        ];
        words.extend(
            UPDATE_MODES
                .iter()
                .flat_map(|&(_, name, meaning)| [t(name), t(meaning)]),
        );
        let group = |rows: Option<AnyElement>| {
            Group::new(
                Tab::About,
                t("prefs-panel-updates"),
                "prefs-find-updates",
                &words,
                fade::swap("update-rows", rows, updates_shape),
            )
        };
        let Some(u) = self.update.as_ref() else {
            return (!self.read.contains("update")).then(|| group(None));
        };
        let latest = u
            .latest
            .as_ref()
            .map(|l| l.version.clone())
            .unwrap_or_default();
        let version = |id: &str, v: &str| tf(id, &[("version", v.to_string().into())]);
        let detail = match (self.update_busy, &u.ready) {
            (Some("install"), _) => version("prefs-panel-updates-installing", &latest),
            (Some(_), _) => t("prefs-panel-updates-checking").to_string(),
            (None, Some(ready)) => version("prefs-panel-updates-ready", ready),
            (None, None) if !u.installed => u.why_not.clone().unwrap_or_default(),
            (None, None) if u.newer => version("prefs-panel-updates-out", &latest),
            (None, None) => match (&u.error, u.checked) {
                (Some(e), _) => tf("prefs-panel-updates-error", &[("error", e.clone().into())]),
                (None, Some(at)) => tf(
                    "prefs-panel-updates-up-to-date",
                    &[(
                        "when",
                        crate::notices::ago(at, crate::notices::now()).into(),
                    )],
                ),
                (None, None) => t("prefs-panel-updates-not-checked").to_string(),
            },
        };
        let busy = self.update_busy.is_some();
        let button = match (&u.ready, &u.restart) {
            (Some(_), Some(program)) => {
                let program = program.clone();
                controls::button("update-restart")
                    .primary()
                    .small()
                    .label(t("prefs-panel-updates-restart"))
                    .tooltip(t("prefs-panel-updates-restart-tip"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        crate::app::restart(&program, false, cx);
                    }))
            }
            _ if u.installed && u.newer => controls::button("update-install")
                .primary()
                .small()
                .label(t("prefs-panel-updates-install"))
                .off(busy)
                .on_click(cx.listener(|this, _, _, cx| this.update_action("update.install", cx))),
            _ => controls::button("update-check")
                .outline()
                .small()
                .label(t("prefs-panel-updates-check"))
                .off(busy)
                .on_click(cx.listener(|this, _, _, cx| this.update_action("update.check", cx))),
        };
        // what's new in the newest release, on GitHub
        let notes = (u.newer || u.ready.is_some()).then(|| {
            let page = format!(
                "https://github.com/elpideus/ludrift/releases/tag/v{}",
                u.ready.clone().unwrap_or(latest.clone())
            );
            controls::button("update-notes")
                .ghost()
                .small()
                .icon(Icon::new(gpui_kit::assets::IconName::ExternalLink))
                .tooltip(t("prefs-panel-updates-notes"))
                .on_click(move |_, _, _| crate::pages::open(&page))
        });
        let label = Label::new("updates-state", t("prefs-panel-updates-label"))
            .detail(detail)
            .help(t("prefs-panel-updates-about"));
        let mut rows: Vec<AnyElement> = vec![help::row(
            label,
            div().flex().gap_1().children(notes).child(button),
        )];
        for &(value, name, meaning) in &UPDATE_MODES {
            let on = u.mode == value;
            let row = div()
                .id(ElementId::from(SharedString::from(format!(
                    "update-{value}"
                ))))
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(44.))
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(theme::edge())
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover()))
                .child(crate::panels::radio(on))
                .child(Label::new(format!("update-mode-{value}"), t(name)).detail(t(meaning)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_update_mode(value, cx)));
            let automatic = reset(u.mode != "automatic", cx, |p: &mut Self, cx| {
                p.set_update_mode("automatic", cx)
            });
            rows.push(menu_row(
                format!("update-row-{value}"),
                row,
                t(name),
                automatic,
            ));
        }
        Some(group(Some(help::rows().children(rows).into_any_element())))
    }

    fn about(&self) -> Group {
        let prefs = ludrift_core::prefs::path().display().to_string();
        let name = |id: &'static str, label: &'static str, help: &'static str| {
            div()
                .flex()
                .child(Label::new(id, label).help(help))
                .into_any_element()
        };
        let under = |id: &'static str, text: String| {
            controls::line(id, text)
                .text_xs()
                .text_color(theme::text_dim())
        };
        let version = (!self.version.is_empty()).then(|| {
            div()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(self.version.clone())
                .into_any_element()
        });
        let version = fade::swap("about-version-swap", version, || {
            div()
                .flex()
                .items_center()
                .h(px(20.))
                .child(fade::bone().w(px(36.)).h(px(11.)).rounded_sm())
                .into_any_element()
        });
        let version_row = help::row(
            Label::new("about-version", t("prefs-panel-version"))
                .help(t("prefs-panel-version-help")),
            version,
        );
        let number = self.version.clone();
        let version_row = menus::context(
            div().id("about-version-row").child(version_row),
            move |menu, _, _| {
                menu.item(menus::copy_item(
                    t("prefs-panel-copy-version"),
                    number.clone(),
                ))
            },
        )
        .into_any_element();
        let path = prefs.clone();
        let prefs_row = row_of(
            vec![
                name(
                    "about-prefs",
                    t("prefs-panel-preferences"),
                    t("prefs-panel-preferences-help"),
                ),
                under("about-prefs-path", crate::libraries::shown(&prefs))
                    .path()
                    .into_any_element(),
            ],
            controls::button("about-prefs-copy")
                .ghost()
                .small()
                .icon(IconName::Copy)
                .tooltip(t("prefs-panel-copy-path"))
                .on_click(move |_, _, cx| menus::copy(prefs.clone(), cx)),
        );
        let prefs_row = menus::context(
            div().id("about-prefs-row").child(prefs_row),
            move |menu, _, _| {
                menu.item(menus::folder_item(path.clone()))
                    .item(menus::copy_item(t("prefs-panel-copy-path"), path.clone()))
            },
        )
        .into_any_element();
        let rows = help::rows().child(version_row).child(prefs_row);
        Group::new(
            Tab::About,
            t("prefs-panel-about"),
            "prefs-find-about",
            &[
                t("prefs-panel-version"),
                t("prefs-panel-preferences"),
                t("prefs-panel-preferences-help"),
            ],
            rows,
        )
        .long(2)
    }

    /// Every group, in the tabs' order.
    fn groups(&self, cx: &mut Context<Self>) -> Vec<Group> {
        let mut all = vec![self.libraries(cx)];
        all.extend(self.application_menu(cx));
        all.push(Group::new(
            Tab::Library,
            t("more-settings-pictures-title"),
            "prefs-find-pictures",
            &[],
            self.pictures.clone(),
        ));
        all.push(
            Group::new(
                Tab::Downloads,
                t("prefs-panel-downloads"),
                "prefs-find-downloads",
                &crate::downloads::SETTINGS_WORDS.map(t),
                self.downloads.clone(),
            )
            .long(5),
        );
        all.extend(self.while_playing(cx));
        all.push(self.stores(cx));
        all.extend(self.compatibility(cx));
        all.push(
            Group::new(
                Tab::Sync,
                t("more-settings-sync-title"),
                "prefs-find-sync",
                &crate::more_settings::SYNC_WORDS.map(t),
                self.sync.clone(),
            )
            .long(2),
        );
        all.push(
            Group::new(
                Tab::Profiles,
                t("more-settings-profiles-title"),
                "prefs-find-profiles",
                &crate::more_settings::PROFILE_WORDS.map(t),
                self.profiles.clone(),
            )
            .long(3)
            .about("more-settings-profiles-title-help"),
        );
        all.push(self.appearance(cx));
        all.push(self.ai(cx));
        all.push(self.about());
        all.extend(self.updates(cx));
        all
    }

    /// What a search says above what it found: what it asked after that isn't Ludrift's, or that
    /// nothing has its words.
    fn search_answers(&self, found: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let asked = self.query.to_lowercase();
        let mut said: Vec<AnyElement> = Vec::new();
        if let Some(setting) = game_setting(&self.game_settings, &self.query) {
            let name = setting.label.clone();
            let tab = game_tab(&setting.group);
            let which = match found {
                true => "prefs-search-game-also",
                false => "prefs-search-game",
            };
            let game = crate::goto::shell(cx)
                .and_then(|s| s.upgrade())
                .and_then(|s| {
                    let library = s.read(cx).library.read(cx);
                    library.selected_game().map(|g| g.name.clone())
                });
            let open = game.map(|game| {
                let label = tf("prefs-search-game-open", &[("game", game.into())]);
                let act: Answer = Box::new(move |_, cx| {
                    if let Some(shell) = crate::goto::shell(cx) {
                        shell.update(cx, |s, cx| s.game_settings_at(tab, cx)).ok();
                    }
                });
                (SharedString::from(label), act)
            });
            said.push(
                help::card()
                    .child(help::advice(
                        "search-game",
                        tf(which, &[("name", name.into())]),
                        open,
                    ))
                    .into_any_element(),
            );
        }
        let answer = ANSWERS
            .iter()
            .find(|(word, _)| asked.split_whitespace().any(|w| w.starts_with(word)));
        if let Some((_, message)) = answer {
            said.push(
                help::card()
                    .child(help::note(t(message), theme::text_soft()))
                    .into_any_element(),
            );
        }
        if found {
            return said;
        }
        let clear = controls::button("prefs-search-clear")
            .outline()
            .small()
            .label(t("prefs-search-clear"))
            .on_click(cx.listener(|this, _, window, cx| this.show_tab(this.tab, window, cx)));
        said.push(match said.is_empty() {
            true => crate::downloads_view::empty(
                Lucide::Search,
                tf("prefs-no-match", &[("query", self.query.as_str().into())]),
                t("prefs-no-match-hint"),
                Some(clear),
            ),
            false => div()
                .flex()
                .justify_center()
                .child(clear)
                .into_any_element(),
        });
        said
    }

    /// A tab's right-click menu: show it, take Settings to a window of its own, close them.
    fn tab_menu(&self, tab: Tab, row: Stateful<Div>, cx: &mut Context<Self>) -> AnyElement {
        let (this, popped) = (cx.entity().downgrade(), self.popped);
        menus::context(row, move |menu, _, _| {
            let item = |icon: Lucide, words: &'static str, run: TabAct| {
                let this = this.clone();
                menu_item(Icon::new(icon), words, false).on_click(move |_, window, cx| {
                    this.update(cx, |p, cx| run(p, window, cx)).ok();
                })
            };
            let menu = menu.item(item(
                tab.icon(),
                t("prefs-tab-menu-open"),
                Box::new(move |p, window, cx| p.show_tab(tab, window, cx)),
            ));
            let menu = match popped {
                true => menu,
                false => menu.item(item(
                    Lucide::ExternalLink,
                    t("prefs-panel-pop-out"),
                    Box::new(move |p, window, cx| {
                        p.show_tab(tab, window, cx);
                        cx.emit(PopOut);
                    }),
                )),
            };
            menu.item(PopupMenuItem::separator()).item(item(
                Lucide::X,
                t("prefs-tab-menu-close"),
                Box::new(|_, _, cx| cx.emit(DismissEvent)),
            ))
        })
        .into_any_element()
    }

    /// The search box, made the first time it's drawn.
    fn search_box(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(s) = &self.search {
            return s.clone();
        }
        let state = cx.new(|cx| InputState::new(window, cx).placeholder(t("prefs-search")));
        let sub = cx.subscribe(&state, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = state.read(cx).value().trim().to_string();
                cx.notify();
            }
        });
        self._subscriptions.push(sub);
        self.search = Some(state.clone());
        state
    }

    /// Shows a group of settings a message sent the user to: its tab, scrolled to it, lit for a
    /// moment.
    pub fn go_to(
        &mut self,
        tab: Tab,
        group: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tab(tab, window, cx);
        let title = SharedString::from(t(group).to_string());
        self.lit = Some(title.clone());
        self.reveal.set(true);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2400))
                .await;
            this.update(cx, |p, cx| {
                if p.lit.as_ref() == Some(&title) {
                    p.lit = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows a tab, leaving the search.
    pub fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if !self.query.is_empty() {
            self.query.clear();
            if let Some(s) = &self.search {
                s.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
        cx.notify();
    }
}

/// The updates group while it's asked: where Ludrift stands, then the three modes.
fn updates_shape() -> AnyElement {
    let mode = || {
        div()
            .flex()
            .items_center()
            .gap_3()
            .h(px(61.))
            .px_3()
            .border_t_1()
            .border_color(theme::edge())
            .child(fade::bone().size(px(14.)).flex_none().rounded_full())
            .child(div().flex_1().child(fade::lines(&[0.2, 0.45])))
    };
    help::rows()
        .child(row_shape(true))
        .children((0..UPDATE_MODES.len()).map(|_| mode()))
        .into_any_element()
}

/// A button that opens a store's own window.
fn open_button(id: &'static str, tip: &'static str, disabled: bool) -> Button {
    controls::button(id)
        .outline()
        .small()
        .icon(Icon::new(gpui_kit::assets::IconName::AppWindow))
        .label(t("prefs-panel-open"))
        .tooltip(tip)
        .off(disabled)
}

impl Render for PrefsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shape = help::shape(float::room(Panel::Settings, self.popped, window, cx).0);
        let search = self.search_box(window, cx);
        let searching = !self.query.is_empty();
        let groups = self.groups(cx);
        let shown: Vec<Group> = groups
            .into_iter()
            .filter(|g| match searching {
                true => help::matches(&self.query, &format!("{} {}", g.title, g.words)),
                false => g.tab == self.tab,
            })
            .collect();

        let bar = float::Bar::new(
            Panel::Settings,
            gpui_kit::assets::IconName::Settings,
            t("prefs-panel-title"),
            self.popped,
        )
        .draw(
            cx.listener(|_, _, _, cx| cx.emit(PopOut)),
            cx.listener(|_, _, _, cx| cx.emit(DismissEvent)),
            cx,
        );

        let tabs = Tab::ALL
            .into_iter()
            .map(|tab| {
                let found = !searching || shown.iter().any(|g| g.tab == tab);
                let row = help::tab(
                    format!("prefs-tab-{tab:?}"),
                    tab.icon(),
                    tab.label(),
                    !searching && self.tab == tab,
                    found,
                    0,
                    shape.narrow,
                )
                .on_click(cx.listener(move |this, _, window, cx| this.show_tab(tab, window, cx)));
                self.tab_menu(tab, row, cx)
            })
            .collect();

        let mut body: Vec<AnyElement> = Vec::new();
        if let Some(e) = self.error.clone() {
            body.push(
                help::card()
                    .child(help::rows().children(crate::downloads::error_note(Some(&e))))
                    .into_any_element(),
            );
        }
        if searching {
            body.extend(self.search_answers(!shown.is_empty(), cx));
            // each tab's name over its groups
            let mut by_tab: Vec<(Tab, Vec<(usize, AnyElement)>)> = Vec::new();
            for g in shown {
                if by_tab.last().is_none_or(|(tab, _)| *tab != g.tab) {
                    by_tab.push((g.tab, Vec::new()));
                }
                if let Some((_, groups)) = by_tab.last_mut() {
                    groups.push((g.length, g.show()));
                }
            }
            for (tab, groups) in by_tab {
                // whose tab the results below are in; a click goes there
                let heading = div()
                    .id(SharedString::from(format!("prefs-found-{tab:?}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme::text_soft())
                    .hover(|s| s.text_color(theme::text()))
                    .child(Icon::new(tab.icon()).size(px(14.)))
                    .child(tab.label())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.show_tab(tab, window, cx)),
                    );
                let tip = tf("prefs-search-open-tab", &[("tab", tab.label().into())]);
                body.push(
                    div()
                        .flex()
                        .child(help::hover(heading, tip))
                        .into_any_element(),
                );
                body.push(help::flow(groups, shape.body));
            }
        } else {
            // a tab with one group of its own name says it once
            let named = shown.len() == 1 && shown[0].title.as_ref() == self.tab.label();
            let info = shown.first().filter(|_| named).and_then(Group::info);
            body.push(
                div()
                    .flex()
                    .items_center()
                    .child(help::title(self.tab.label()))
                    .children(info)
                    .into_any_element(),
            );
            let groups: Vec<(usize, AnyElement)> = shown
                .into_iter()
                .map(|g| {
                    let lit = self.lit.as_ref() == Some(&g.title);
                    let length = g.length;
                    let group = match named {
                        true => help::card().child(g.rows).into_any_element(),
                        false => g.show(),
                    };
                    let group = match lit {
                        true => div()
                            .rounded_xl()
                            .p_1()
                            .border_2()
                            .border_color(theme::accent())
                            .relative()
                            .child(help::reveal(&self.reveal, &self.body))
                            .child(group)
                            .into_any_element(),
                        false => group,
                    };
                    (length, group)
                })
                .collect();
            body.push(help::flow(groups, shape.body));
        }
        let window_body = float::filled(
            self.popped,
            bar,
            help::window_body("prefs-body", shape, &search, tabs, &self.body, body),
        );
        let question = self.asking.as_ref().map(|ask| self.question(ask, cx));
        div()
            .size_full()
            .relative()
            .child(window_body)
            .children(question)
    }
}

#[cfg(test)]
mod tests {
    use super::{GameSetting, game_setting, game_tab};
    use ludrift_core::Caller;
    use serde_json::Value;

    /// The settings as their module names them.
    fn all() -> Vec<GameSetting> {
        let engine = ludrift_modules::engine().unwrap();
        let names = engine.call(Caller::Window, "settings.names", Value::Null);
        serde_json::from_value(names.unwrap()).unwrap()
    }

    #[test]
    fn a_search_for_a_games_setting_names_it_and_its_tab() {
        let all = all();
        let found = |query| game_setting(&all, query).map(|s| (&*s.label, game_tab(&s.group)));
        assert_eq!(found("vsync"), Some(("VSync", "graphics")));
        assert_eq!(found("vrr"), Some(("Adaptive sync", "display")));
        assert_eq!(found("adaptive"), Some(("Adaptive sync", "display")));
        assert_eq!(found("Launch options"), Some(("Game arguments", "compat")));
        // Ludrift's own words, and too little to tell from
        assert_eq!(found("libraries"), None);
        assert_eq!(found("vs"), None);
    }

    #[test]
    fn every_games_setting_has_a_tab_to_open() {
        for s in all() {
            assert_ne!(game_tab(&s.group), "general", "{}", s.label);
        }
    }
}
