//! Ludrift's own downloads in the window (links, torrents, installers: the `downloads` module): the
//! list ([`crate::downloads_view`] shows it), the dialog that adds one, the installers of a game to keep, and the
//! settings. The stores' installs are [`crate::jobs`].

use crate::controls::{self, Off as _};
use crate::data;
use crate::fade;
use crate::i18n::{t, tf};
use crate::jobs::Trace;
use crate::menus;
use crate::panels::modal;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DismissEvent, Entity, EventEmitter, IntoElement,
    ParentElement, Render, SharedString, Subscription, Task, Window, div, prelude::*, px, relative,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether something downloads or will by itself: Ludrift doesn't quit under it.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// One download (`downloads.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Link {
    pub id: u64,
    pub name: String,
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub speed: u64,
    pub folder: String,
    pub file: Option<String>,
    pub why: Option<String>,
    /// Unix seconds.
    pub finished: Option<u64>,
    pub from: Origin,
    /// The game it's for (`gog:1207660973`), for a game's installers.
    pub game: Option<String>,
}

/// Where a download comes from. A torrent's file or a store's own link have no address to show.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Origin {
    /// A web, FTP or magnet link.
    pub url: Option<String>,
}

impl Link {
    pub(crate) fn over(&self) -> bool {
        matches!(self.state.as_str(), "done" | "failed")
    }

    pub(crate) fn fraction(&self) -> f32 {
        match self.total {
            0 => 0.,
            t => (self.done as f64 / t as f64).min(1.) as f32,
        }
    }
}

/// `3 min`.
pub(crate) fn left(secs: u64) -> String {
    match secs {
        0..60 => tf("downloads-seconds", &[("seconds", secs.max(1).into())]),
        60..3600 => tf("downloads-minutes", &[("minutes", (secs / 60).into())]),
        _ => tf(
            "downloads-hours-minutes",
            &[
                ("hours", (secs / 3600).into()),
                ("minutes", (secs % 3600 / 60).into()),
            ],
        ),
    }
}

/// The list, as the window shows it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Links {
    pub items: Vec<Link>,
    /// Why they all wait now (the engine's words).
    pub waits: Option<String>,
    /// The same, as the engine names it.
    pub wait: serde_json::Value,
    /// How fast each goes, by its id.
    #[serde(skip)]
    pub(crate) traces: HashMap<u64, Trace>,
}

impl Links {
    /// How fast one goes.
    pub fn trace(&self, id: u64) -> Option<&Trace> {
        self.traces.get(&id)
    }

    /// Takes a newer list; the speeds go on.
    fn take(&mut self, newer: Links) {
        let mut traces = std::mem::take(&mut self.traces);
        traces.retain(|id, _| newer.items.iter().any(|i| i.id == *id && !i.over()));
        *self = Links { traces, ..newer };
    }

    /// Takes the speeds of this second. Whether anything changed.
    fn tick(&mut self, now: std::time::Instant) -> bool {
        let mut changed = false;
        for i in self.items.iter().filter(|i| i.state == "running") {
            let trace = self.traces.entry(i.id).or_default();
            changed |= trace.keep(now, i.speed as f32);
        }
        changed
    }

    /// Something goes on: a dot on the rail.
    pub fn busy(&self) -> bool {
        self.items
            .iter()
            .any(|i| matches!(i.state.as_str(), "waiting" | "running" | "offline"))
    }

    fn note(&self) {
        ACTIVE.store(self.busy(), Ordering::Relaxed);
    }
}

/// Keeps [`active`] right for the whole program, window open or not.
pub fn listen(engine: &Engine) {
    engine.subscribe("downloads.changed", |e| {
        if let Ok(l) = serde_json::from_value::<Links>(e.data.clone()) {
            l.note();
        }
    });
}

/// The list, following the engine.
pub fn follow<V: 'static>(engine: &Arc<Engine>, cx: &mut Context<V>) -> Entity<Links> {
    let links = cx.new(|_| Links::default());
    let (tx, rx) = std::sync::mpsc::channel::<Links>();
    let first = tx.clone();
    engine.subscribe("downloads.changed", move |e| {
        if let Ok(l) = serde_json::from_value(e.data.clone()) {
            tx.send(l).ok();
        }
    });
    let (model, engine) = (links.downgrade(), engine.clone());
    cx.spawn(async move |_, cx| {
        cx.background_executor()
            .spawn(async move {
                let list = engine.call(ludrift_core::Caller::Window, "downloads.list", Value::Null);
                if let Some(l) = list.ok().and_then(|v| serde_json::from_value(v).ok()) {
                    first.send(l).ok();
                }
            })
            .await;
        loop {
            // the newest is the whole list
            let news = rx.try_iter().last();
            let now = cx.background_executor().now();
            let alive = model
                .update(cx, |links, cx| {
                    let mut changed = news.is_some();
                    if let Some(l) = news {
                        links.take(l);
                    }
                    changed |= links.tick(now);
                    if changed {
                        cx.notify();
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
        }
    })
    .detach();
    links
}

/// Runs one of the downloads' actions for a button; what's wrong is told by the download itself.
pub(crate) fn act(engine: &Arc<Engine>, action: &'static str, input: Value, cx: &mut App) {
    let engine = engine.clone();
    cx.background_executor()
        .spawn(async move {
            if let Err(e) = engine.call(ludrift_core::Caller::Window, action, input) {
                log::warn!("{action}: {e}");
            }
        })
        .detach();
}

/// A folder as people write it.
pub(crate) fn short(folder: &Path) -> String {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    match folder.strip_prefix(&home) {
        Ok(rest) if home.components().count() > 1 => format!("~/{}", rest.display()),
        _ => folder.display().to_string(),
    }
}

/// Asks for one folder or file with the desktop's picker.
pub(crate) fn pick<V: 'static>(
    file: bool,
    prompt: &'static str,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Result<PathBuf, String>, &mut Context<V>) + 'static,
) {
    let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: file,
        directories: !file,
        multiple: false,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |this, cx| {
        let answer = match picked.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next().map(Ok),
            Ok(Err(e)) => Some(Err(tf(
                "downloads-picker-failed",
                &[("error", e.to_string().into())],
            ))),
            _ => None,
        };
        if let Some(answer) = answer {
            this.update(cx, |this, cx| {
                done(this, answer, cx);
                cx.notify();
            })
            .ok();
        }
    })
    .detach();
}

/// The settings, as `downloads.settings` gives them.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Chosen {
    folder: PathBuf,
    connections: u8,
    limit: u64,
    seed: bool,
    hours: Option<String>,
    has_aria2: bool,
}

// ---- adding one ----

/// The dialog that adds a link, a magnet link or a torrent's file.
pub struct Add {
    engine: Arc<Engine>,
    link: Entity<InputState>,
    folder: Option<PathBuf>,
    error: Option<String>,
    busy: bool,
    _typed: Subscription,
}

impl EventEmitter<DismissEvent> for Add {}

/// Something on the clipboard that is a link to download, not just any text.
fn is_link(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    t.len() < 8192
        && !t.contains(char::is_whitespace)
        && ["http://", "https://", "ftp://", "magnet:?"]
            .iter()
            .any(|s| t.starts_with(s))
}

impl Add {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Add {
        let copied = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|t| is_link(t));
        let link = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder(t("downloads-link-placeholder"));
            match copied {
                Some(t) => state.default_value(t.trim().to_string()),
                None => state,
            }
        });
        link.update(cx, |l, cx| l.focus(window, cx));
        let typed = cx.subscribe(&link, |this, _, e: &InputEvent, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.start(cx);
            }
        });
        data::call(
            &engine,
            "downloads.settings",
            Value::Null,
            cx,
            |this: &mut Add, r: Result<Chosen, String>, _| match r {
                Ok(c) if !c.has_aria2 => this.error = Some(t("downloads-need-aria2").into()),
                Ok(c) => {
                    this.folder.get_or_insert(c.folder);
                }
                Err(e) => this.error = Some(e),
            },
        );
        Add {
            engine,
            link,
            folder: None,
            error: None,
            busy: false,
            _typed: typed,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let link = self.link.read(cx).value().trim().to_string();
        self.add(link, cx);
    }

    fn add(&mut self, link: String, cx: &mut Context<Self>) {
        if self.busy || link.is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        data::call(
            &self.engine,
            "downloads.add",
            json!({ "link": link, "folder": self.folder }),
            cx,
            |this: &mut Add, r: Result<Value, String>, cx| {
                this.busy = false;
                match r {
                    Ok(_) => cx.emit(DismissEvent),
                    Err(e) => this.error = Some(e),
                }
            },
        );
        cx.notify();
    }
}

/// The folder a download goes in, with a button to change it. `asking`: which one isn't told yet.
fn folder_line(folder: Option<&Path>, asking: bool, change: Button) -> impl IntoElement + use<> {
    let shown = (!asking).then(|| {
        controls::line("folder", folder.map(short).unwrap_or_else(|| "…".into()))
            .path()
            .into_any_element()
    });
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_sm()
        .child(
            div()
                .flex_none()
                .text_color(theme::text_dim())
                .child(t("downloads-folder")),
        )
        .child(
            fade::swap("folder-answer", shown, || fade::lines(&[0.5]))
                .flex_1()
                .min_w_0(),
        )
        .child(change.ghost().small().label(t("downloads-change")))
}

/// What went wrong, in the colour of trouble and with its icon.
fn trouble(words: &str) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_start()
        .gap_2()
        .text_sm()
        .text_color(theme::danger())
        .child(
            div()
                .flex_none()
                .pt(px(3.))
                .child(Icon::new(Lucide::TriangleAlert).size(px(14.))),
        )
        .child(div().flex_1().min_w_0().child(words.to_string()))
}

pub(crate) fn error_line(error: Option<&String>) -> Option<AnyElement> {
    error.map(|e| {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(trouble(e))
            // one that asks for a setting or a sign-in: a button that goes there
            .children(crate::goto::fix_button("error-fix", e))
            .into_any_element()
    })
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.link.read(cx).value().trim().is_empty();
        modal(
            520.,
            t("downloads-add-title"),
            vec![
                Input::new(&self.link).into_any_element(),
                folder_line(
                    self.folder.as_deref(),
                    self.folder.is_none() && self.error.is_none(),
                    controls::button("add-folder").on_click(cx.listener(|_, _, _, cx| {
                        pick(
                            false,
                            t("downloads-here"),
                            cx,
                            |this: &mut Add, r, _| match r {
                                Ok(p) => this.folder = Some(p),
                                Err(e) => this.error = Some(e),
                            },
                        )
                    })),
                )
                .into_any_element(),
            ]
            .into_iter()
            .chain(error_line(self.error.as_ref()))
            .collect(),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::button("add-torrent")
                        .ghost()
                        .label(t("downloads-torrent-file"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            pick(
                                true,
                                t("downloads-open-torrent"),
                                cx,
                                |this: &mut Add, r, cx| match r {
                                    Ok(p) => this.add(p.display().to_string(), cx),
                                    Err(e) => this.error = Some(e),
                                },
                            )
                        })),
                )
                .child(div().flex_1())
                .child(
                    controls::button("add-cancel")
                        .ghost()
                        .label(t("downloads-dialog-cancel"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .child(
                    controls::button("add-ok")
                        .primary()
                        .label(t("downloads-download"))
                        .loading(self.busy)
                        .off(empty || self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                )
                .into_any_element(),
        )
    }
}

// ---- a game's installers ----

/// One installer or extra (`gog.installers`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Installer {
    name: String,
    kind: String,
    os: Option<String>,
    language: Option<String>,
    version: Option<String>,
    size_bytes: u64,
    links: Vec<String>,
}

impl Installer {
    fn extra(&self) -> bool {
        self.os.is_none()
    }

    /// `Windows · English · 1.0`.
    fn line(&self) -> String {
        if self.extra() {
            return self.name.clone();
        }
        let os = match self.os.as_deref() {
            Some("windows") => "Windows",
            Some("linux") => "Linux",
            Some("mac") => "Mac",
            other => other.unwrap_or_default(),
        };
        let patch = (self.kind != "installer").then(|| self.kind.clone());
        [
            Some(os.to_string()),
            self.language.clone(),
            patch,
            self.version.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

/// The ones worth showing: not the Mac's, and of many languages the user's, English, and any that
/// has nothing else. The installers first.
fn offered(all: Vec<Installer>, language: Option<&str>) -> Vec<Installer> {
    let mine = |i: &Installer| {
        i.language.as_deref().is_none_or(|l| {
            l == "English" || Some(l.to_lowercase()) == language.map(str::to_lowercase)
        })
    };
    let some = all.iter().any(|i| !i.extra() && mine(i));
    all.into_iter()
        .filter(|i| i.os.as_deref() != Some("mac") && (i.extra() || !some || mine(i)))
        .collect()
}

/// The language of the desktop, as its own speakers write it (GOG's names).
fn language() -> Option<&'static str> {
    Some(match data::steam_language()?.0 {
        "italian" => "italiano",
        "german" => "Deutsch",
        "french" => "français",
        "spanish" | "latam" => "español",
        "brazilian" => "Português do Brasil",
        "portuguese" => "português",
        "russian" => "русский",
        "polish" => "polski",
        "japanese" => "日本語",
        "koreana" => "한국어",
        "schinese" | "tchinese" => "中文(简体)",
        _ => return None,
    })
}

/// The dialog with a game's offline installers and extras on GOG: pick, and they're downloaded.
pub struct Installers {
    engine: Arc<Engine>,
    name: String,
    game: String,
    folder: PathBuf,
    list: Option<Vec<Installer>>,
    picked: BTreeSet<usize>,
    error: Option<String>,
    busy: bool,
}

impl EventEmitter<DismissEvent> for Installers {}

impl Installers {
    /// `id` is the game's GOG id.
    pub fn new(
        engine: Arc<Engine>,
        name: String,
        id: String,
        cx: &mut Context<Self>,
    ) -> Installers {
        data::call(
            &engine,
            "gog.installers",
            json!({ "id": id.parse::<u64>().unwrap_or(0) }),
            cx,
            |this: &mut Installers, r: Result<Vec<Installer>, String>, _| match r {
                Ok(all) => {
                    let list = offered(all, language());
                    // the first installer is what most want
                    this.picked = list.iter().position(|i| !i.extra()).into_iter().collect();
                    this.list = Some(list);
                }
                Err(e) => this.error = Some(e),
            },
        );
        Installers {
            folder: ludrift_core::prefs::Prefs::load()
                .folder()
                .join("Installers")
                .join(file_name(&name)),
            engine,
            name,
            game: format!("gog:{id}"),
            list: None,
            picked: BTreeSet::new(),
            error: None,
            busy: false,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let links: Vec<String> = self
            .list
            .iter()
            .flatten()
            .enumerate()
            .filter(|(n, _)| self.picked.contains(n))
            .flat_map(|(_, i)| i.links.clone())
            .collect();
        if links.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        let (engine, folder, game) = (self.engine.clone(), self.folder.clone(), self.game.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    for link in links {
                        engine
                            .call(
                                ludrift_core::Caller::Window,
                                "downloads.add",
                                json!({ "link": link, "folder": folder, "game": game }),
                            )
                            .map_err(|e| e.to_string())?;
                    }
                    Ok::<(), String>(())
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => cx.emit(DismissEvent),
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

/// A game's name as a folder's: nothing in it that means something in a path.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { ' ' } else { c })
        .collect();
    match clean.trim().trim_start_matches('.').trim() {
        "" => "Game".into(),
        n => n.to_string(),
    }
}

impl Render for Installers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size: u64 = self
            .list
            .iter()
            .flatten()
            .enumerate()
            .filter(|(n, _)| self.picked.contains(n))
            .map(|(_, i)| i.size_bytes)
            .sum();
        let mut body: Vec<AnyElement> = vec![
            div()
                .text_sm()
                .text_color(theme::text_soft())
                .child(t("downloads-installers-about"))
                .into_any_element(),
        ];
        let answer = match &self.list {
            None => None,
            Some(l) if l.is_empty() => Some(
                div()
                    .text_sm()
                    .child(t("downloads-no-installers"))
                    .into_any_element(),
            ),
            Some(list) => {
                let mut rows: Vec<AnyElement> = Vec::new();
                let mut extras = false;
                for (n, i) in list.iter().enumerate() {
                    if i.extra() && !extras {
                        extras = true;
                        rows.push(
                            div()
                                .pt_2()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(t("downloads-extras"))
                                .into_any_element(),
                        );
                    }
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().min_w_0().child(
                                    controls::checkbox(("installer", n))
                                        .label(i.line())
                                        .checked(self.picked.contains(&n))
                                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                            if *on {
                                                this.picked.insert(n);
                                            } else {
                                                this.picked.remove(&n);
                                            }
                                            cx.notify();
                                        })),
                                ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_sm()
                                    .text_color(theme::text_soft())
                                    .child(data::size(i.size_bytes)),
                            )
                            .into_any_element(),
                    );
                }
                let rows = div()
                    .id("installers-list")
                    .max_h(px(320.))
                    .overflow_y_scrollbar()
                    .child(div().flex().flex_col().gap_2().pr_3().children(rows));
                let folder = folder_line(
                    Some(&self.folder),
                    false,
                    controls::button("installers-folder").on_click(cx.listener(|_, _, _, cx| {
                        pick(
                            false,
                            t("downloads-here"),
                            cx,
                            |this: &mut Installers, r, _| match r {
                                Ok(p) => this.folder = p,
                                Err(e) => this.error = Some(e),
                            },
                        )
                    })),
                );
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(rows)
                        .child(folder)
                        .into_any_element(),
                )
            }
        };
        // (nothing is to come once asking went wrong)
        if answer.is_some() || self.error.is_none() {
            body.push(fade::swap("installers-answer", answer, installers_shape).into_any_element());
        }
        body.extend(error_line(self.error.as_ref()));
        modal(
            520.,
            tf(
                "downloads-installers-title",
                &[("game", (&self.name).into())],
            ),
            body,
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    controls::button("installers-cancel")
                        .ghost()
                        .label(t("downloads-dialog-cancel"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                )
                .child(
                    controls::button("installers-ok")
                        .primary()
                        .label(match size {
                            0 => t("downloads-download").to_string(),
                            s => tf("downloads-download-size", &[("size", data::size(s).into())]),
                        })
                        .loading(self.busy)
                        .off(self.picked.is_empty() || self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                )
                .into_any_element(),
        )
    }
}

/// The installers to come: a few of them, each with its box, name and size, then the folder.
fn installers_shape() -> AnyElement {
    let row = |wide: f32| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(20.))
            .child(fade::bone().size(px(16.)).flex_none().rounded_sm())
            .child(fade::bone().h(px(11.)).w(relative(wide)).rounded_sm())
            .child(div().flex_1())
            .child(fade::bone().h(px(11.)).w(px(48.)).rounded_sm())
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                // (the list keeps room for its scrollbar)
                .pr_3()
                .children([0.45, 0.35, 0.5].map(row)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .h(px(24.))
                .child(fade::bone().h(px(11.)).w(relative(0.5)).rounded_sm()),
        )
        .into_any_element()
}

// ---- the settings ----

/// How often the clock is looked at while downloads have hours.
const CLOCK: std::time::Duration = std::time::Duration::from_secs(20);

/// The Downloads section of Ludrift's settings.
pub struct DownloadSettings {
    engine: Arc<Engine>,
    chosen: Option<Chosen>,
    /// When downloads go on, while the chosen hours hold them; and the next look at the clock.
    waits_until: Option<String>,
    looks: Option<Task<()>>,
    /// They couldn't be read: nothing is to come.
    unread: bool,
    error: Option<String>,
}

/// The words the settings' search finds the section by: its rows' names and explanations.
pub(crate) const SETTINGS_WORDS: [&str; 10] = [
    "downloads-links-folder",
    "downloads-links-folder-about",
    "downloads-hours",
    "downloads-hours-about",
    "downloads-speed",
    "downloads-speed-about",
    "downloads-connections",
    "downloads-connections-about",
    "downloads-seed",
    "downloads-seed-about",
];

/// The most connections a link uses to one server, and how many unless chosen otherwise.
const CONNECTIONS: u8 = 16;

/// The speed limits offered, in KB/s (0: none).
const LIMITS: [u64; 8] = [
    0,
    1024,
    2 * 1024,
    5 * 1024,
    10 * 1024,
    25 * 1024,
    50 * 1024,
    100 * 1024,
];

/// A speed limit as the menu says it: "No limit", "5 MB/s".
fn limit_words(kb: u64) -> String {
    match kb {
        0 => t("downloads-no-limit").into(),
        kb => format!("{}/s", data::size(kb * 1024)),
    }
}

/// The hours offered ("": any time).
const HOURS: [&str; 5] = [
    "",
    "22:00-07:00",
    "23:00-07:00",
    "00:00-08:00",
    "01:00-06:00",
];

/// Hours as the menu says them: "At any time", "22:00 to 07:00".
fn hours_words(hours: &str) -> String {
    if hours.is_empty() {
        return t("downloads-any-time").into();
    }
    match hours.split_once('-') {
        Some((from, to)) => tf(
            "downloads-hours-range",
            &[("from", from.into()), ("to", to.into())],
        ),
        None => hours.to_string(),
    }
}

impl DownloadSettings {
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> DownloadSettings {
        data::call(
            &engine,
            "downloads.settings",
            Value::Null,
            cx,
            |this: &mut DownloadSettings, r: Result<Chosen, String>, cx| match r {
                Ok(c) => this.take(c, cx),
                Err(_) => this.unread = true,
            },
        );
        DownloadSettings {
            engine,
            waits_until: None,
            looks: None,
            chosen: None,
            unread: false,
            error: None,
        }
    }

    fn set(&mut self, change: Value, cx: &mut Context<Self>) {
        self.error = None;
        data::call(
            &self.engine,
            "downloads.set",
            change,
            cx,
            |this: &mut DownloadSettings, r: Result<Chosen, String>, cx| match r {
                Ok(c) => this.take(c, cx),
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// What's chosen now, and whether the hours hold downloads.
    fn take(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        self.chosen = Some(chosen);
        self.look(cx);
    }

    /// Whether the hours hold downloads now; while they're chosen, the clock is looked at again, for
    /// they open and close by themselves.
    fn look(&mut self, cx: &mut Context<Self>) {
        let hours = self.chosen.as_ref().is_some_and(|c| c.hours.is_some());
        self.waits_until = match ludrift_core::waiting::now() {
            Some(ludrift_core::waiting::Wait::Until(at)) if hours => {
                Some(ludrift_core::waiting::clock(at))
            }
            _ => None,
        };
        self.looks = hours.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CLOCK).await;
                this.update(cx, |this, cx| {
                    this.look(cx);
                    cx.notify();
                })
                .ok();
            })
        });
    }

    /// `−  16  +`.
    fn stepper(
        &self,
        key: &'static str,
        value: u8,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let to =
            |v: u8| cx.listener(move |this: &mut Self, _, _, cx| this.set(json!({ key: v }), cx));
        let (down, up) = (
            to(value.saturating_sub(1).max(1)),
            to((value + 1).min(CONNECTIONS)),
        );
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                controls::button(SharedString::from(format!("{key}-down")))
                    .ghost()
                    .small()
                    .icon(IconName::Minus)
                    .tooltip(t("downloads-fewer"))
                    .off(value <= 1)
                    .on_click(down),
            )
            .child(
                div()
                    .w(px(24.))
                    .text_center()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .child(value.to_string()),
            )
            .child(
                controls::button(SharedString::from(format!("{key}-up")))
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip(t("downloads-more"))
                    .off(value >= CONNECTIONS)
                    .on_click(up),
            )
    }
}

/// One setting on a settings card: its name, a line on where it stands, what it is (a tip and an
/// (i)), its control.
pub(crate) fn setting(
    label: &'static str,
    detail: impl Into<SharedString>,
    help: impl Into<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    crate::help::row(
        crate::help::Label::new(label, label)
            .detail(detail)
            .help(help),
        control,
    )
}

/// An error, as a line on a settings card.
pub(crate) fn error_note(error: Option<&String>) -> Option<AnyElement> {
    error.map(|e| crate::help::plain(trouble(e)))
}

impl Render for DownloadSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = crate::help::rows();
        let Some(c) = self.chosen.clone() else {
            let nothing = self.unread.then(|| list.into_any_element());
            return fade::swap("download-settings", nothing, settings_shape);
        };
        let this = cx.entity().downgrade();
        let choose = move |key: &'static str, value: Value| {
            let this = this.clone();
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                let change = json!({ key: value });
                this.update(cx, |t, cx| t.set(change, cx)).ok();
            }
        };
        let limit = limit_words(c.limit);
        let hours = c.hours.clone().unwrap_or_default();
        let hours_shown = hours_words(&hours);
        // each row's right click: back to what it is before anyone chooses
        let back = |changed: bool, change: Value| {
            crate::prefs_panel::reset(changed, cx, move |p: &mut Self, cx| {
                p.set(change.clone(), cx)
            })
        };
        let resets = [
            back(true, json!({ "folder": "" })),
            back(c.hours.is_some(), json!({ "hours": "" })),
            back(c.limit != 0, json!({ "limit": 0 })),
            back(
                c.connections != CONNECTIONS,
                json!({ "connections": CONNECTIONS }),
            ),
            back(c.seed, json!({ "seed": false })),
        ];
        let [
            folder_back,
            hours_back,
            limit_back,
            connections_back,
            seed_back,
        ] = resets;
        let folder = setting(
            t("downloads-links-folder"),
            short(&c.folder),
            t("downloads-links-folder-about"),
            controls::button("downloads-folder")
                .outline()
                .small()
                .label(t("downloads-change"))
                .on_click(cx.listener(|_, _, _, cx| {
                    pick(
                        false,
                        t("downloads-here"),
                        cx,
                        |this: &mut DownloadSettings, r, cx| match r {
                            Ok(p) => this.set(json!({ "folder": p }), cx),
                            Err(e) => this.error = Some(e),
                        },
                    )
                })),
        );
        let folder = {
            let (path, back) = (c.folder.display().to_string(), folder_back);
            menus::context(
                div().id("downloads-folder-row").child(folder),
                move |menu, _, _| {
                    let menu = menu
                        .item(menus::folder_item(path.clone()))
                        .item(menus::copy_item(t("prefs-panel-copy-path"), path.clone()));
                    match back.clone() {
                        Some(back) => menu.item(
                            controls::menu_item(
                                Icon::new(Lucide::RotateCcw),
                                t("prefs-panel-reset"),
                                false,
                            )
                            .on_click(move |_, _, cx| back(cx)),
                        ),
                        None => menu,
                    }
                },
            )
        };
        let row = |name: &'static str, row: AnyElement, back| {
            crate::prefs_panel::menu_row(format!("{name}-row"), row, name, back)
        };
        let hours_row = setting(t("downloads-hours"), "", t("downloads-hours-about"), {
            let choose = choose.clone();
            controls::button("downloads-hours")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(hours_shown)
                .dropdown_menu(move |mut menu, _, _| {
                    for value in HOURS {
                        menu = menu.item(
                            controls::menu_choice(hours_words(value), value == hours)
                                .on_click(choose("hours", value.into())),
                        );
                    }
                    menu
                })
        });
        let speed_row = setting(t("downloads-speed"), "", t("downloads-speed-about"), {
            let (choose, now) = (choose.clone(), c.limit);
            controls::button("downloads-limit")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(limit)
                .dropdown_menu(move |mut menu, _, _| {
                    for value in LIMITS {
                        menu = menu.item(
                            controls::menu_choice(limit_words(value), value == now)
                                .on_click(choose("limit", value.into())),
                        );
                    }
                    menu
                })
        });
        let connections_row = setting(
            t("downloads-connections"),
            "",
            t("downloads-connections-about"),
            self.stepper("connections", c.connections, cx),
        );
        let seed_row = setting(
            t("downloads-seed"),
            "",
            t("downloads-seed-about"),
            controls::switch("downloads-seed").checked(c.seed).on_click(
                cx.listener(|this, on: &bool, _, cx| this.set(json!({ "seed": on }), cx)),
            ),
        );
        let held = self.waits_until.clone().map(|at| {
            let this = cx.entity().downgrade();
            crate::help::advice(
                "downloads-hours-held",
                tf("downloads-hours-held", &[("time", at.into())]),
                Some((
                    t("downloads-any-time").into(),
                    Box::new(move |_, cx| {
                        this.update(cx, |t, cx| t.set(json!({ "hours": "" }), cx))
                            .ok();
                    }),
                )),
            )
        });
        let rows = list
            .children(error_note(self.error.as_ref()))
            .when(!c.has_aria2, |d| {
                d.child(crate::help::plain(trouble(t("downloads-links-need-aria2"))))
            })
            .child(folder)
            .child(row(t("downloads-hours"), hours_row, hours_back))
            .children(held)
            .child(row(t("downloads-speed"), speed_row, limit_back))
            .child(row(
                t("downloads-connections"),
                connections_row,
                connections_back,
            ))
            .child(row(t("downloads-seed"), seed_row, seed_back));
        fade::swap(
            "download-settings",
            Some(rows.into_any_element()),
            settings_shape,
        )
    }
}

/// The settings to come: a row for each, the folder's with its line under the name.
fn settings_shape() -> AnyElement {
    crate::help::rows()
        .children([true, false, false, false, false].map(|under| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .h(px(if under { 61. } else { 48. }))
                .px_3()
                .border_t_1()
                .border_color(theme::edge())
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fade::bone().h(px(11.)).w(px(96.)).rounded_sm())
                        .when(under, |d| {
                            d.child(fade::bone().h(px(9.)).w(px(130.)).rounded_sm())
                        }),
                )
                .child(fade::bone().h(px(24.)).w(px(72.)))
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_the_time_left() {
        assert_eq!(left(3 * 3600 + 120), "3 h 2 min");
        assert_eq!(left(0), "1 s");
        assert!(is_link(" https://example.com/x.zip "));
        assert!(!is_link("see https://example.com") && !is_link("hello"));
    }

    #[test]
    fn the_installers_worth_showing() {
        let i = |os: Option<&str>, language: Option<&str>| Installer {
            os: os.map(str::to_string),
            language: language.map(str::to_string),
            kind: "installer".into(),
            ..Installer::default()
        };
        let all = vec![
            i(Some("windows"), Some("Deutsch")),
            i(Some("mac"), Some("English")),
            i(Some("windows"), Some("English")),
            i(Some("windows"), Some("italiano")),
            i(Some("linux"), Some("English")),
            i(None, None),
        ];
        let lines = |l: Vec<Installer>| l.iter().map(Installer::line).collect::<Vec<_>>();
        assert_eq!(
            lines(offered(all.clone(), Some("italiano"))),
            [
                "Windows · English",
                "Windows · italiano",
                "Linux · English",
                ""
            ]
        );
        // only in a language that isn't the user's: better than nothing
        assert_eq!(
            lines(offered(all[..1].to_vec(), None)),
            ["Windows · Deutsch"]
        );
        assert_eq!(file_name("AC/DC: ../Live"), "AC DC: .. Live");
    }
}
