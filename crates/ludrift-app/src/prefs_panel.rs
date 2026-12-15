//! Ludrift's own settings, in a floating panel (the rail's Settings): tabs down the left side, a
//! search over every setting above them, and the settings of the chosen tab on cards. The tabs:
//! the libraries (the games folders on every drive), the application menu and pictures;
//! downloads; what happens while a game runs; the stores (sign in or out, update, their own
//! windows); the Proton and Wine builds; sync; community profiles; how the window looks; what AI
//! assistants may do; and what this Ludrift is. Reads and changes them through actions, like every
//! front end.

use crate::data;
use crate::drag;
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::libraries::Place;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, DismissEvent, ElementId, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// The panel's width, floating (less when the window is narrower).
pub const WIDTH: f32 = 820.;
/// The tabs' column.
const SIDEBAR: f32 = 196.;

#[derive(Clone, Debug, Deserialize)]
struct Runtime {
    name: String,
    kind: String,
    source: String,
    version: Option<String>,
    removable: bool,
}

#[derive(Clone, Debug, Deserialize)]
struct Release {
    name: String,
    installed: bool,
    size_bytes: u64,
}

/// Where a build comes from, as people say it.
fn source_name(source: &str) -> &str {
    match source {
        "ludrift" => "Ludrift",
        "steam" => t("prefs-panel-source-steam"),
        "steam-system" => t("prefs-panel-source-steam-system"),
        "valve" => "Valve",
        "system" => t("prefs-panel-source-system"),
        other => other,
    }
}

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
}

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
const EPIC_SITE: &str = "https://store.epicgames.com/";
const GOG_SITE: &str = "https://www.gog.com/account";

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

    fn icon(self) -> gpui_kit::assets::IconName {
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

/// A group of settings: its tab, its heading, the words a search finds it by, and its rows.
struct Group {
    tab: Tab,
    title: SharedString,
    words: String,
    rows: AnyElement,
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
            words: all,
            rows: rows.into_any_element(),
        }
    }
}

/// Asks the window to show the launcher setup again (sign in, install, move games in).
pub struct OpenSetup;

/// What each launcher's status action said.
#[derive(Default)]
struct Launchers {
    steam: Option<Value>,
    epic: Option<Value>,
    gog: Option<Value>,
    twintail: Option<Value>,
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
    launchers: Launchers,
    /// A launcher action running (its button waits).
    launcher_busy: Option<&'static str>,
    access: Option<Access>,
    version: String,
    error: Option<String>,
    position: drag::Position,
    runtimes: Vec<Runtime>,
    /// The newest GE-Proton, to offer.
    latest: Option<Release>,
    /// The bytes that files shared between Windows games save.
    shared: u64,
    /// A build being installed (its progress is in `jobs`).
    installing: Option<String>,
    jobs: Entity<Jobs>,
    /// The tab shown.
    pub tab: Tab,
    /// The search box (made on the first draw: an input needs the window), and what's in it.
    search: Option<Entity<InputState>>,
    query: String,
    /// In a window of its own (it fills it), not floating in Ludrift's.
    pub popped: bool,
    /// A group a message sent the user to: its heading, lit for a moment.
    lit: Option<SharedString>,
    /// Scrolls the tab's groups (to the lit one).
    body: gpui_kit::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl drag::Movable for PrefsPanel {
    fn position(&mut self) -> &mut drag::Position {
        &mut self.position
    }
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
            launchers: Launchers::default(),
            launcher_busy: None,
            access: None,
            version: String::new(),
            error: None,
            position: drag::Position::default(),
            runtimes: Vec::new(),
            latest: None,
            shared: 0,
            installing: None,
            jobs,
            tab: Tab::Library,
            search: None,
            query: String::new(),
            lit: None,
            body: gpui_kit::ScrollHandle::new(),
            popped: false,
            _subscriptions: subscriptions,
        };
        panel.load(cx);
        panel.load_runtimes(cx);
        panel.load_launchers(cx);
        panel.load_places(cx);
        panel.load_menu(cx);
        panel.load_gaming(cx);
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
            |this: &mut PrefsPanel, r: Result<Access, String>, _| match r {
                Ok(a) => this.access = Some(a),
                Err(e) => this.error = Some(e),
            },
        );
    }

    fn load_menu(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "shortcuts.list",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<data::Menu, String>, _| this.menu = r.ok(),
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
            |this: &mut PrefsPanel, r: Result<Gaming, String>, _| this.gaming = r.ok(),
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
            |this: &mut PrefsPanel, r: Result<Vec<Place>, String>, _| match r {
                Ok(places) => this.places = places,
                Err(e) => this.error = Some(e),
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
        for which in ["steam", "epic", "gog", "twintail"] {
            let action = match which {
                "steam" => "steam.status",
                "epic" => "epic.status",
                "gog" => "gog.status",
                _ => "twintail.status",
            };
            data::call(
                &self.engine,
                action,
                Value::Null,
                cx,
                move |this: &mut PrefsPanel, r: Result<Value, String>, _| {
                    let v = r.ok();
                    match which {
                        "steam" => this.launchers.steam = v,
                        "epic" => this.launchers.epic = v,
                        "gog" => this.launchers.gog = v,
                        _ => this.launchers.twintail = v,
                    }
                },
            );
        }
        // then whether Twintail has a newer release (GitHub, at most once an hour); offline, the
        // status stays as it was
        data::call(
            &self.engine,
            "twintail.check",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, _| {
                if let Ok(v) = r {
                    this.launchers.twintail = Some(v);
                }
            },
        );
    }

    /// Runs a launcher action (sign out, update, open its window), then reads the launchers again.
    fn launcher_action(
        &mut self,
        which: &'static str,
        action: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.launcher_busy = Some(which);
        self.error = None;
        data::call(
            &self.engine,
            action,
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

    fn load_runtimes(&self, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.list",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Vec<Runtime>, String>, _| {
                if let Ok(list) = r {
                    this.runtimes = list;
                }
            },
        );
        data::call(
            &self.engine,
            "runtimes.available",
            json!({ "source": "ge-proton" }),
            cx,
            |this: &mut PrefsPanel, r: Result<Vec<Release>, String>, _| {
                this.latest = r.ok().and_then(|l| l.into_iter().next());
            },
        );
        data::call(
            &self.engine,
            "prefix.shared",
            Value::Null,
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, _| {
                this.shared = r.ok().and_then(|v| v["saved_bytes"].as_u64()).unwrap_or(0);
            },
        );
    }

    fn install(&mut self, name: String, cx: &mut Context<Self>) {
        self.installing = Some(name.clone());
        self.error = None;
        data::call(
            &self.engine,
            "runtimes.install",
            json!({ "source": "ge-proton", "name": name }),
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| {
                this.installing = None;
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load_runtimes(cx);
            },
        );
        cx.notify();
    }

    fn remove(&mut self, name: String, cx: &mut Context<Self>) {
        data::call(
            &self.engine,
            "runtimes.remove",
            json!({ "name": name }),
            cx,
            |this: &mut PrefsPanel, r: Result<Value, String>, cx| {
                if let Err(e) = r {
                    this.error = Some(e);
                }
                this.load_runtimes(cx);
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
        let mut rows: Vec<AnyElement> = Vec::new();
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
            let remove = (!p.main).then(|| {
                let kept = p.there && p.games > 0;
                Button::new(SharedString::from(format!("rm-library-{folder}")))
                    .ghost()
                    .small()
                    .icon(IconName::Delete)
                    .disabled(kept || self.places_busy)
                    .tooltip(if kept {
                        t("prefs-panel-library-kept")
                    } else {
                        t("prefs-panel-library-remove")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_places("libraries.remove", folder.clone(), cx)
                    }))
            });
            rows.push(help::row(
                Label::new(format!("library-{}", p.folder), p.name()).detail(detail),
                div().children(remove),
            ));
        }
        rows.push(help::plain(
            Button::new("add-library")
                .small()
                .icon(IconName::Plus)
                .label(t("prefs-panel-add-library"))
                .tooltip(t("prefs-panel-add-library-tip"))
                .disabled(self.places_busy)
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
    }

    /// The application menu: a switch.
    fn application_menu(&self, cx: &mut Context<Self>) -> Option<Group> {
        let menu = self.menu.as_ref()?;
        let detail = match (menu.every, menu.games.len()) {
            (true, _) => t("prefs-panel-menu-every-on").to_string(),
            (_, 0) => t("prefs-panel-menu-none").into(),
            (_, n) => tf("prefs-panel-menu-added", &[("count", n.into())]),
        };
        let row = help::row(
            Label::new("menu-every", t("prefs-panel-menu-every"))
                .detail(detail)
                .help(t("prefs-panel-menu-every-help")),
            Switch::new("menu-every")
                .checked(menu.every)
                .on_click(cx.listener(|this, on: &bool, _, cx| this.set_menu_every(*on, cx))),
        );
        Some(Group::new(
            Tab::Library,
            t("prefs-panel-application-menu"),
            "prefs-find-menu",
            &[
                t("prefs-panel-menu-every"),
                t("prefs-panel-menu-every-help"),
            ],
            help::rows().child(row),
        ))
    }

    /// While a game runs: a switch each, greyed out when this PC doesn't have it.
    fn while_playing(&self, cx: &mut Context<Self>) -> Option<Group> {
        let g = self.gaming.as_ref()?;
        let list = [
            (
                "pause_downloads",
                t("prefs-panel-pause-downloads"),
                g.pause_downloads,
                true,
                t("prefs-panel-pause-downloads-what"),
                "",
            ),
            (
                "performance",
                t("prefs-panel-performance"),
                g.performance,
                g.has_performance,
                t("prefs-panel-performance-what"),
                t("prefs-panel-performance-why-not"),
            ),
            (
                "quiet",
                t("prefs-panel-quiet"),
                g.quiet,
                g.has_quiet,
                t("prefs-panel-quiet-what"),
                t("prefs-panel-quiet-why-not"),
            ),
            (
                "gamemode",
                "GameMode",
                g.gamemode,
                g.has_gamemode,
                t("prefs-panel-gamemode-what"),
                t("prefs-panel-gamemode-why-not"),
            ),
        ];
        let words: Vec<&str> = list.iter().flat_map(|l| [l.1, l.4]).collect();
        let rows = list
            .into_iter()
            .map(|(key, label, on, has, what, why_not)| {
                help::row(
                    Label::new(format!("gaming-{key}"), label)
                        .detail(if has { "" } else { why_not })
                        .help(what)
                        .dim(!has),
                    Switch::new(key).checked(on && has).disabled(!has).on_click(
                        cx.listener(move |this, on: &bool, _, cx| this.set_gaming(key, *on, cx)),
                    ),
                )
            });
        Some(Group::new(
            Tab::Playing,
            t("prefs-panel-while-playing"),
            "prefs-find-playing",
            &words,
            help::rows().children(rows),
        ))
    }

    /// The stores: where each stands, sign in or out, update, and each one's own window.
    fn stores(&self, cx: &mut Context<Self>) -> Group {
        let l = &self.launchers;
        let signed = |v: &Option<Value>| v.as_ref().is_some_and(|v| v["signed_in"] == true);
        let mut rows: Vec<AnyElement> = Vec::new();

        // Steam: Ludrift's own, out of sight; Open shows its window
        let steam_installed = l.steam.as_ref().is_some_and(|v| v["installed"] == true);
        let steam = match &l.steam {
            None => "…".to_string(),
            Some(v) if v["installed"] != true => t("prefs-panel-not-installed").into(),
            Some(v) if v["account"].is_null() => t("prefs-panel-installed-signed-out").into(),
            Some(_) => t("prefs-panel-signed-in").into(),
        };
        rows.push(help::row(
            Label::new("store-steam", "Steam")
                .detail(steam)
                .help(t("prefs-panel-steam-help")),
            open_button(
                "open-steam",
                t("prefs-panel-open-steam-tip"),
                !steam_installed || self.launcher_busy == Some("steam"),
            )
            .on_click(
                cx.listener(|this, _, _, cx| this.launcher_action("steam", "steam.open", cx)),
            ),
        ));

        // Epic and GOG: through legendary and gogdl, no window of their own; their sites instead
        for (name, which, status, sign_out, sign_in, site, help) in [
            (
                "Epic Games",
                "epic",
                &l.epic,
                "epic.sign-out",
                "epic.sign-in",
                EPIC_SITE,
                "prefs-panel-epic-help",
            ),
            (
                "GOG",
                "gog",
                &l.gog,
                "gog.sign-out",
                "gog.sign-in",
                GOG_SITE,
                "prefs-panel-gog-help",
            ),
        ] {
            let on = signed(status);
            let text = match status {
                None => "…",
                Some(_) if on => t("prefs-panel-signed-in"),
                Some(_) => t("prefs-panel-signed-out"),
            };
            let busy = self.launcher_busy == Some(which);
            let account = status.as_ref().map(|_| {
                let (label, act) = match (on, busy) {
                    (true, true) => (t("prefs-panel-signing-out"), sign_out),
                    (true, false) => (t("prefs-panel-sign-out"), sign_out),
                    (false, true) => (t("prefs-panel-signing-in"), sign_in),
                    (false, false) => (t("prefs-panel-sign-in"), sign_in),
                };
                Button::new(SharedString::from(format!("account-{which}")))
                    .ghost()
                    .small()
                    .label(label)
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.launcher_action(which, act, cx)),
                    )
            });
            rows.push(help::row(
                Label::new(format!("store-{which}"), name)
                    .detail(text)
                    .help(t(help)),
                div().flex().gap_1().children(account).child(
                    Button::new(SharedString::from(format!("site-{which}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::ExternalLink))
                        .tooltip(t("prefs-panel-open-site"))
                        .on_click(move |_, _, _| crate::pages::open(site)),
                ),
            ));
        }

        // Twintail: a launcher with a window of its own
        let twintail_installed = l.twintail.as_ref().is_some_and(|v| v["installed"] == true);
        // the newest release, when it isn't Ludrift's (none: it is, or it isn't known)
        let (twintail_current, twintail_newer) = match &l.twintail {
            Some(v) => match (v["version"].as_str(), v["newest"].as_str()) {
                (Some(have), Some(newest)) if have == newest => (true, None),
                (_, newest) => (false, newest.map(str::to_string)),
            },
            None => (false, None),
        };
        let twintail = match &l.twintail {
            None => "…".to_string(),
            Some(v) if v["installed"] != true => t("prefs-panel-not-installed").into(),
            Some(v) => {
                let mut parts = vec![
                    v["version"]
                        .as_str()
                        .unwrap_or(t("prefs-panel-installed"))
                        .to_string(),
                ];
                if twintail_current {
                    parts.push(t("prefs-panel-up-to-date").into());
                }
                parts.push(tf(
                    "prefs-panel-games",
                    &[("count", v["games"].as_u64().unwrap_or(0).into())],
                ));
                parts.join(" · ")
            }
        };
        let twintail_busy = self.launcher_busy == Some("twintail");
        rows.push(help::row(
            Label::new("store-twintail", "Twintail")
                .detail(twintail)
                .help(t("prefs-panel-twintail-help")),
            div()
                .flex()
                .gap_1()
                // nothing to update when it's the newest
                .when(twintail_installed && !twintail_current, |d| {
                    d.child(
                        Button::new("update-twintail")
                            .ghost()
                            .small()
                            .label(match (twintail_busy, &twintail_newer) {
                                (true, _) => t("prefs-panel-updating").to_string(),
                                (false, Some(newer)) => tf(
                                    "prefs-panel-update-to",
                                    &[("version", newer.clone().into())],
                                ),
                                (false, None) => t("prefs-panel-update").to_string(),
                            })
                            .disabled(twintail_busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.launcher_action("twintail", "twintail.install", cx)
                            })),
                    )
                })
                .child(
                    open_button(
                        "open-twintail",
                        t("prefs-panel-open-twintail-tip"),
                        !twintail_installed || twintail_busy,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.launcher_action("twintail", "twintail.open", cx)
                    })),
                ),
        ));
        rows.push(help::plain(
            Button::new("open-setup")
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
                t("prefs-panel-twintail-help"),
            ],
            help::rows().children(rows),
        )
    }

    /// Proton and Wine: the builds on this PC, the newest GE-Proton to get, the shared files.
    fn compatibility(&self, cx: &mut Context<Self>) -> Group {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for r in &self.runtimes {
            let name = r.name.clone();
            names.push(r.name.clone());
            let detail = match &r.version {
                Some(v) if v != &r.name => format!("{} · {} · {v}", source_name(&r.source), r.kind),
                _ => format!("{} · {}", source_name(&r.source), r.kind),
            };
            let remove = r.removable.then(|| {
                Button::new(ElementId::from(SharedString::from(format!(
                    "rm-{}",
                    r.name
                ))))
                .ghost()
                .small()
                .icon(IconName::Delete)
                .tooltip(t("prefs-panel-remove"))
                .on_click(cx.listener(move |this, _, _, cx| this.remove(name.clone(), cx)))
            });
            rows.push(help::row(
                Label::new(format!("runtime-{}", r.name), r.name.clone()).detail(detail),
                div().children(remove),
            ));
        }
        // the newest GE-Proton: get it, or see it downloading
        if let Some(l) = &self.latest {
            let job = self.jobs.read(cx).get(&l.name).cloned();
            if self.installing.as_deref() == Some(l.name.as_str()) {
                let fraction = job.as_ref().map_or(0.0, |j| j.fraction());
                rows.push(help::plain(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().child(tf(
                            "prefs-panel-installing",
                            &[
                                ("name", l.name.as_str().into()),
                                ("percent", (fraction * 100.0).round().into()),
                            ],
                        )))
                        .child(
                            div()
                                .h(px(6.))
                                .w_full()
                                .rounded_full()
                                .bg(theme::control())
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_full()
                                        .bg(theme::accent())
                                        .w(gpui_kit::relative(fraction)),
                                ),
                        ),
                ));
            } else if l.installed {
                rows.push(help::note(
                    tf(
                        "prefs-panel-newest-installed",
                        &[("name", l.name.as_str().into())],
                    ),
                    theme::text_dim(),
                ));
            } else {
                let name = l.name.clone();
                rows.push(help::plain(
                    Button::new("get-ge-proton")
                        .small()
                        .icon(IconName::Plus)
                        .label(tf(
                            "prefs-panel-get",
                            &[
                                ("name", l.name.as_str().into()),
                                ("size", data::size(l.size_bytes).into()),
                            ],
                        ))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.install(name.clone(), cx)),
                        ),
                ));
            }
        }
        // worth a line from a hundred megabytes on
        if self.shared > 100_000_000 {
            rows.push(help::row(
                Label::new("shared-files", t("prefs-panel-shared"))
                    .help(t("prefs-panel-shared-what")),
                div().text_xs().text_color(theme::text_dim()).child(tf(
                    "prefs-panel-shared-saved",
                    &[("size", data::size(self.shared).into())],
                )),
            ));
        }
        let mut words: Vec<&str> = names.iter().map(String::as_str).collect();
        words.push(t("prefs-panel-shared"));
        words.push(t("prefs-panel-shared-what"));
        Group::new(
            Tab::Compatibility,
            t("prefs-panel-compatibility"),
            "prefs-find-compatibility",
            &words,
            help::rows().children(rows),
        )
    }

    /// How the window looks: its mode, how much it moves, how close together things are.
    fn appearance(&self, cx: &mut Context<Self>) -> Group {
        use crate::looks::Motion;
        let now = crate::looks::motion();
        // the element ids stay the English words, whatever the language
        let motion = |motion: Motion, id: &'static str, label: &'static str| {
            Button::new(SharedString::from(format!("motion-{id}")))
                .small()
                .label(label)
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
        let density = |dense: bool, id: &'static str, label: &'static str| {
            Button::new(id)
                .small()
                .label(label)
                .when(compact == dense, |b| b.primary())
                .when(compact != dense, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = crate::looks::set_compact(dense, cx) {
                        this.error = Some(tf("prefs-panel-not-saved", &[("error", e.into())]));
                    }
                    cx.notify();
                }))
        };
        let rows = help::rows()
            .child(help::row(
                Label::new("theme-mode", t("prefs-panel-mode")).detail(t("prefs-panel-mode-value")),
                div(),
            ))
            .child(help::row(
                Label::new("theme-motion", t("prefs-panel-motion"))
                    .help(t("prefs-panel-motion-help")),
                div()
                    .flex()
                    .gap_1()
                    .child(motion(
                        Motion::Desktop,
                        "Like the desktop",
                        t("prefs-panel-like-desktop"),
                    ))
                    .child(motion(Motion::Less, "Less", t("prefs-panel-motion-less")))
                    .child(motion(Motion::Full, "Full", t("prefs-panel-motion-full"))),
            ))
            .child(help::row(
                Label::new("theme-density", t("prefs-panel-density"))
                    .help(t("prefs-panel-density-help")),
                div()
                    .flex()
                    .gap_1()
                    .child(density(
                        false,
                        "density-comfortable",
                        t("prefs-panel-comfortable"),
                    ))
                    .child(density(true, "density-compact", t("prefs-panel-compact"))),
            ));
        Group::new(
            Tab::Appearance,
            t("prefs-panel-theme"),
            "prefs-find-appearance",
            &[
                t("prefs-panel-mode"),
                t("prefs-panel-motion"),
                t("prefs-panel-density"),
                t("prefs-panel-motion-help"),
                t("prefs-panel-density-help"),
            ],
            rows,
        )
    }

    /// What AI assistants may do: one of four levels.
    fn ai(&self, cx: &mut Context<Self>) -> Group {
        let current = self.access.as_ref().map(|a| a.access.clone());
        let mut words = Vec::new();
        let mut rows: Vec<AnyElement> = LEVELS
            .iter()
            .map(|&(value, label, meaning)| {
                words.push(t(label));
                words.push(t(meaning));
                let on = current.as_deref() == Some(value);
                div()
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
                    .on_click(cx.listener(move |this, _, _, cx| this.set_access(value, cx)))
                    .into_any_element()
            })
            .collect();
        if let Some(a) = &self.access {
            rows.push(help::note(
                tf(
                    "prefs-panel-ai-offered",
                    &[("count", a.offered_actions.into())],
                ),
                theme::text_dim(),
            ));
        }
        Group::new(
            Tab::Ai,
            t("prefs-panel-ai"),
            "prefs-find-ai",
            &words,
            help::rows().children(rows),
        )
    }

    fn about(&self) -> Group {
        let prefs = ludrift_core::prefs::path().display().to_string();
        let rows = help::rows()
            .child(help::row(
                Label::new("about-version", t("prefs-panel-version")).detail(self.version.clone()),
                div(),
            ))
            .child(help::row(
                Label::new("about-prefs", t("prefs-panel-preferences")).detail(prefs.clone()),
                Button::new("about-prefs-copy")
                    .ghost()
                    .small()
                    .icon(IconName::Copy)
                    .tooltip(t("prefs-panel-copy-path"))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(prefs.clone()))
                    }),
            ));
        Group::new(
            Tab::About,
            t("prefs-panel-about"),
            "prefs-find-about",
            &[t("prefs-panel-version"), t("prefs-panel-preferences")],
            rows,
        )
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
        all.push(Group::new(
            Tab::Downloads,
            t("prefs-panel-downloads"),
            "prefs-find-downloads",
            &[],
            self.downloads.clone(),
        ));
        all.extend(self.while_playing(cx));
        all.push(self.stores(cx));
        all.push(self.compatibility(cx));
        all.push(Group::new(
            Tab::Sync,
            t("more-settings-sync-title"),
            "prefs-find-sync",
            &[],
            self.sync.clone(),
        ));
        all.push(Group::new(
            Tab::Profiles,
            t("more-settings-profiles-title"),
            "prefs-find-profiles",
            &[],
            self.profiles.clone(),
        ));
        all.push(self.appearance(cx));
        all.push(self.ai(cx));
        all.push(self.about());
        all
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

/// A button that opens a store's own window.
fn open_button(id: &'static str, tip: &'static str, disabled: bool) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(gpui_kit::assets::IconName::AppWindow))
        .label(t("prefs-panel-open"))
        .tooltip(tip)
        .disabled(disabled)
}

impl Render for PrefsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = px(WIDTH).min(viewport.width - px(32.));
        let at = drag::place(&self.position, f32::from(width), window);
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

        let header = drag::handle(
            div()
                .id("prefs-header")
                .flex()
                .items_center()
                .gap_1()
                .cursor_grab()
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child(t("prefs-panel-title")),
                )
                .when(!self.popped, |d| {
                    d.child(
                        Button::new("prefs-pop-out")
                            .ghost()
                            .small()
                            .icon(Icon::new(gpui_kit::assets::IconName::ExternalLink))
                            .tooltip(t("prefs-panel-pop-out"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PopOut))),
                    )
                })
                .child(
                    Button::new("prefs-close")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip(t("prefs-panel-close"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.popped {
                                window.remove_window();
                            } else {
                                cx.emit(DismissEvent)
                            }
                        })),
                ),
            gpui_kit::point(px(16.), px(16.)),
            cx,
        );

        let sidebar = div()
            .w(px(SIDEBAR))
            .flex_none()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(help::search_box(&search))
            .children(Tab::ALL.into_iter().map(|tab| {
                let found = !searching || shown.iter().any(|g| g.tab == tab);
                help::tab(
                    format!("prefs-tab-{tab:?}"),
                    tab.icon(),
                    tab.label(),
                    !searching && self.tab == tab,
                    found,
                    None,
                )
                .on_click(cx.listener(move |this, _, window, cx| this.show_tab(tab, window, cx)))
            }));

        let mut body: Vec<AnyElement> = Vec::new();
        if searching {
            if shown.is_empty() {
                body.push(
                    div()
                        .pt_8()
                        .flex()
                        .justify_center()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(tf(
                            "prefs-no-match",
                            &[("query", self.query.as_str().into())],
                        ))
                        .into_any_element(),
                );
            }
            let mut last = None;
            for g in shown {
                // each tab's name over its groups
                if last != Some(g.tab) {
                    last = Some(g.tab);
                    body.push(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_1()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(Icon::new(g.tab.icon()).size(px(14.)))
                            .child(g.tab.label())
                            .into_any_element(),
                    );
                }
                body.push(help::group(g.title, g.rows));
            }
        } else {
            body.push(
                div()
                    .px_1()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .child(self.tab.label())
                    .into_any_element(),
            );
            for g in shown {
                let lit = self.lit.as_ref() == Some(&g.title);
                if lit {
                    // after the heading of the tab
                    self.body.scroll_to_item(body.len());
                }
                let group = help::group(g.title, g.rows);
                body.push(if lit {
                    div()
                        .rounded_xl()
                        .p_1()
                        .border_2()
                        .border_color(theme::accent())
                        .child(group)
                        .into_any_element()
                } else {
                    group
                });
            }
        }

        let root = div()
            .map(|d| match self.popped {
                // its own window: it fills it
                true => d.size_full(),
                false => d
                    .absolute()
                    .left(at.x.max(px(16.)))
                    .top(px(16.))
                    .bottom(px(16.))
                    .w(width)
                    .rounded_2xl()
                    .border_1()
                    .border_color(theme::edge())
                    .shadow_lg(),
            })
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme::flyout())
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .occlude()
            .child(header)
            .children(self.error.clone().map(|e| {
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(theme::card())
                    .text_xs()
                    .text_color(theme::danger())
                    .child(e)
            }))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap_4()
                    .child(sidebar)
                    .child(
                        div()
                            .id("prefs-body")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .track_scroll(&self.body)
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .pr_3()
                            .pb_2()
                            .children(body),
                    ),
            );
        drag::follow(root, true, cx)
    }
}
