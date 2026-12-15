//! Ludrift's own settings, in a floating panel (the rail's Settings): its libraries (the games folders
//! on every drive), the games in the desktop's application menu, what happens
//! while a game runs, its launchers (sign out, update, the setup again), what AI assistants may do, the Proton and Wine builds
//! (Compatibility), and what this Ludrift is. Reads and changes them
//! through actions, like every front end.

use crate::data;
use crate::drag;
use crate::jobs::Jobs;
use crate::libraries::Place;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, IconName, Sizable as _};
use gpui_kit::{
    Context, DismissEvent, ElementId, Entity, EventEmitter, FontWeight, IntoElement, ParentElement,
    Render, SharedString, Subscription, Window, div, prelude::*, px,
};
use ludrift_core::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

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
        "steam" => "Ludrift's Steam",
        "steam-system" => "Steam (system)",
        "valve" => "Valve",
        "system" => "System",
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

/// The AI access levels: (value, label, what it means).
const LEVELS: [(&str, &str, &str); 4] = [
    ("off", "Off", "No access."),
    ("read_only", "Read only", "Can look. Can't change anything."),
    ("ask", "Ask", "Can look. Each change needs your approval."),
    (
        "allow",
        "Allow",
        "Can look and change. Until Ludrift closes.",
    ),
];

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
    _subscriptions: Vec<Subscription>,
}

impl drag::Movable for PrefsPanel {
    fn position(&mut self) -> &mut drag::Position {
        &mut self.position
    }
}

impl EventEmitter<DismissEvent> for PrefsPanel {}
impl EventEmitter<OpenSetup> for PrefsPanel {}

impl PrefsPanel {
    pub fn new(engine: Arc<Engine>, jobs: Entity<Jobs>, cx: &mut Context<Self>) -> PrefsPanel {
        let subscriptions = vec![cx.observe(&jobs, |_, _, cx| cx.notify())];
        let downloads = cx.new(|cx| crate::downloads::DownloadSettings::new(engine.clone(), cx));
        let panel = PrefsPanel {
            engine,
            downloads,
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

    /// The While a game runs section: a switch each, greyed out when this PC doesn't have it.
    fn while_playing(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let Some(g) = &self.gaming else {
            return Vec::new();
        };
        [
            (
                "pause_downloads",
                "Pause downloads",
                g.pause_downloads,
                true,
                "Installs and updates go on when it's closed.",
                "",
            ),
            (
                "performance",
                "Performance power profile",
                g.performance,
                g.has_performance,
                "Not on battery.",
                "This PC has no such profile.",
            ),
            (
                "quiet",
                "Do Not Disturb",
                g.quiet,
                g.has_quiet,
                "Other programs stay quiet. Ludrift's notifications still show.",
                "This desktop can't be kept quiet by a program.",
            ),
            (
                "gamemode",
                "GameMode",
                g.gamemode,
                g.has_gamemode,
                "Puts the game before other programs.",
                "It isn't installed (gamemode).",
            ),
        ]
        .into_iter()
        .map(|(key, label, on, has, what, why_not)| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when(!has, |d| d.opacity(0.55))
                        .child(div().text_sm().child(label))
                        .child(div().text_xs().text_color(theme::text_dim()).child(if has {
                            what
                        } else {
                            why_not
                        })),
                )
                .child(Switch::new(key).checked(on && has).disabled(!has).on_click(
                    cx.listener(move |this, on: &bool, _, cx| this.set_gaming(key, *on, cx)),
                ))
                .into_any_element()
        })
        .collect()
    }

    /// The Application menu section: a switch.
    fn application_menu(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let menu = self.menu.as_ref()?;
        let detail = match (menu.every, menu.games.len()) {
            (true, _) => "Your desktop's menu starts them too.".to_string(),
            (_, 0) => "Or add a game from its ⋯ menu.".into(),
            (_, 1) => "1 game added from its ⋯ menu.".into(),
            (_, n) => format!("{n} games added from their ⋯ menus."),
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child("Every installed game"))
                        .child(div().text_xs().text_color(theme::text_dim()).child(detail)),
                )
                .child(
                    Switch::new("menu-every").checked(menu.every).on_click(
                        cx.listener(|this, on: &bool, _, cx| this.set_menu_every(*on, cx)),
                    ),
                )
                .into_any_element(),
        )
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
            prompt: Some("Add library".into()),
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
                    this.error = Some(format!("The folder picker didn't open: {e}"));
                    cx.notify();
                }
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// The Libraries section: each games folder, its room and games, and adding one.
    fn libraries(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let mut rows: Vec<_> = self
            .places
            .iter()
            .map(|p| {
                let games = match p.games {
                    0 => "no games".to_string(),
                    1 => "1 game".to_string(),
                    n => format!("{n} games"),
                };
                let detail = if p.there {
                    format!("{} free · {games}", data::size(p.free))
                } else {
                    "Its drive isn't connected.".into()
                };
                let folder = p.folder.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().truncate().child(p.name()))
                            .child(div().text_xs().text_color(theme::text_dim()).child(
                                if p.main {
                                    format!("Main · {detail}")
                                } else {
                                    detail
                                },
                            )),
                    )
                    .when(!p.main, |d| {
                        let kept = p.there && p.games > 0;
                        d.child(
                            Button::new(SharedString::from(format!("rm-library-{folder}")))
                                .ghost()
                                .small()
                                .icon(IconName::Delete)
                                .disabled(kept || self.places_busy)
                                .tooltip(if kept {
                                    "Move or uninstall its games first"
                                } else {
                                    "Remove from Ludrift (the folder stays)"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_places("libraries.remove", folder.clone(), cx)
                                })),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        rows.push(
            div()
                .pt_1()
                .child(
                    Button::new("add-library")
                        .small()
                        .icon(IconName::Plus)
                        .label("Add library…")
                        .tooltip("A folder for games, on another drive")
                        .disabled(self.places_busy)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_library(cx))),
                )
                .into_any_element(),
        );
        rows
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
    }

    /// Runs a launcher action (sign out, update), then reads the launchers again.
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

    /// The Launchers section: where each stands, sign out or update, and the setup again.
    fn launchers(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let l = &self.launchers;
        let signed = |v: &Option<Value>| v.as_ref().is_some_and(|v| v["signed_in"] == true);
        let steam = match &l.steam {
            None => "…".to_string(),
            Some(v) if v["installed"] != true => "Not installed.".into(),
            Some(v) if v["account"].is_null() => "Installed. Not signed in.".into(),
            Some(_) => "Signed in.".into(),
        };
        let twintail = match &l.twintail {
            None => "…".to_string(),
            Some(v) if v["installed"] != true => "Not installed.".into(),
            Some(v) => format!(
                "{} · {} games",
                v["version"].as_str().unwrap_or("Installed"),
                v["games"].as_u64().unwrap_or(0)
            ),
        };
        let mut rows = vec![launcher_line("Steam", steam, None)];
        for (name, which, status, action, sign_in) in [
            (
                "Epic Games",
                "epic",
                &l.epic,
                "epic.sign-out",
                "epic.sign-in",
            ),
            ("GOG", "gog", &l.gog, "gog.sign-out", "gog.sign-in"),
        ] {
            let on = signed(status);
            let text = match status {
                None => "…",
                Some(_) if on => "Signed in.",
                Some(_) => "Not signed in.",
            };
            let busy = self.launcher_busy == Some(which);
            let button = status.as_ref().map(|_| {
                let (label, act) = if on {
                    (if busy { "Signing out…" } else { "Sign out" }, action)
                } else {
                    (if busy { "Signing in…" } else { "Sign in" }, sign_in)
                };
                Button::new(SharedString::from(format!("account-{which}")))
                    .ghost()
                    .xsmall()
                    .label(label)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.launcher_action(which, act, cx)),
                    )
                    .into_any_element()
            });
            rows.push(launcher_line(name, text.to_string(), button));
        }
        let update = l
            .twintail
            .as_ref()
            .is_some_and(|v| v["installed"] == true)
            .then(|| {
                Button::new("update-twintail")
                    .ghost()
                    .xsmall()
                    .label(if self.launcher_busy == Some("twintail") {
                        "Updating…"
                    } else {
                        "Update"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.launcher_action("twintail", "twintail.install", cx)
                    }))
                    .into_any_element()
            });
        rows.push(launcher_line("Twintail", twintail, update));
        rows.push(
            div()
                .pt_1()
                .child(
                    Button::new("open-setup")
                        .small()
                        .label("Set up launchers…")
                        .tooltip("Install, sign in, move games in")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenSetup))),
                )
                .into_any_element(),
        );
        rows.into_iter().map(|r| r.into_any_element()).collect()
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

    /// The Compatibility section: the builds on this PC, and the newest GE-Proton to get.
    fn compatibility(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let mut out = Vec::new();
        for r in &self.runtimes {
            let name = r.name.clone();
            let detail = match &r.version {
                Some(v) if v != &r.name => format!("{} · {} · {v}", source_name(&r.source), r.kind),
                _ => format!("{} · {}", source_name(&r.source), r.kind),
            };
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().truncate().child(r.name.clone()))
                            .child(div().text_xs().text_color(theme::text_dim()).child(detail)),
                    )
                    .when(r.removable, |d| {
                        d.child(
                            Button::new(ElementId::from(SharedString::from(format!(
                                "rm-{}",
                                r.name
                            ))))
                            .ghost()
                            .small()
                            .icon(IconName::Delete)
                            .tooltip("Remove")
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove(name.clone(), cx)),
                            ),
                        )
                    })
                    .into_any_element(),
            );
        }
        // the newest GE-Proton: get it, or see it downloading
        if let Some(l) = &self.latest {
            let job = self.jobs.read(cx).get(&l.name).cloned();
            if self.installing.as_deref() == Some(l.name.as_str()) {
                let fraction = job.as_ref().map_or(0.0, |j| j.fraction());
                out.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().child(format!(
                            "Installing {}: {}%",
                            l.name,
                            (fraction * 100.0).round()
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
                        )
                        .into_any_element(),
                );
            } else if l.installed {
                out.push(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(format!("{}: installed. Newest GE-Proton.", l.name))
                        .into_any_element(),
                );
            } else {
                let name = l.name.clone();
                out.push(
                    Button::new("get-ge-proton")
                        .small()
                        .icon(IconName::Plus)
                        .label(format!("Get {} ({})", l.name, data::size(l.size_bytes)))
                        .on_click(cx.listener(move |this, _, _, cx| this.install(name.clone(), cx)))
                        .into_any_element(),
                );
            }
        }
        // worth a line from a hundred megabytes on
        if self.shared > 100_000_000 {
            out.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child("Shared files"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::text_dim())
                                    .child("What Windows games have in common is stored once."),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(format!("{} saved", data::size(self.shared))),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// How much the window moves: as the desktop asks, less, or full.
    fn motion(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        use crate::looks::Motion;
        let now = crate::looks::motion();
        let choice = |motion: Motion, label: &'static str| {
            Button::new(SharedString::from(format!("motion-{label}")))
                .small()
                .label(label)
                .when(now == motion, |b| b.primary())
                .when(now != motion, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(e) = crate::looks::set_motion(motion, true, cx) {
                        this.error = Some(format!("not saved: {e}"));
                    }
                    cx.notify();
                }))
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .w(px(110.))
                    .flex_none()
                    .text_color(theme::text_dim())
                    .child("Motion"),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(choice(Motion::Desktop, "Like the desktop"))
                    .child(choice(Motion::Less, "Less"))
                    .child(choice(Motion::Full, "Full")),
            )
            .into_any_element()
    }

    /// The window's language: the desktop's, or one Ludrift speaks.
    fn language(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let chosen = crate::looks::Looks::load().language;
        let choice = |code: Option<&'static str>, label: &'static str| {
            Button::new(SharedString::from(format!(
                "language-{}",
                code.unwrap_or("desktop")
            )))
            .small()
            .label(label)
            .when(chosen.as_deref() == code, |b| b.primary())
            .when(chosen.as_deref() != code, |b| b.ghost())
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Err(e) = crate::looks::set_language(code, cx) {
                    this.error = Some(format!("not saved: {e}"));
                }
                cx.notify();
            }))
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .child(choice(None, "Like the desktop"));
        for (code, name) in crate::i18n::LANGUAGES {
            row = row.child(choice(Some(code), name));
        }
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .w(px(110.))
                    .flex_none()
                    .text_color(theme::text_dim())
                    .child("Language"),
            )
            .child(row)
            .into_any_element()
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
}

fn section(title: &'static str) -> gpui_kit::Div {
    div()
        .pt_3()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::accent())
        .child(title)
}

/// One launcher: its name, where it stands, and a button when there's something to do.
fn launcher_line(
    name: &'static str,
    state: String,
    button: Option<gpui_kit::AnyElement>,
) -> gpui_kit::AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(24.))
        .text_xs()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_color(theme::text_dim())
                .child(name),
        )
        .child(div().flex_1().min_w_0().truncate().child(state))
        .children(button)
        .into_any_element()
}

fn line(label: &'static str, value: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .flex()
        .gap_2()
        .text_xs()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_color(theme::text_dim())
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value.into()))
}

impl Render for PrefsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let at = drag::place(&self.position, theme::PANEL_WIDTH, window);
        let current = self.access.as_ref().map(|a| a.access.clone());
        let levels: Vec<_> = LEVELS
            .iter()
            .map(|&(value, label, meaning)| {
                let on = current.as_deref() == Some(value);
                div()
                    .id(ElementId::from(SharedString::from(format!("ai-{value}"))))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if on { theme::accent() } else { theme::edge() })
                    .when(on, |d| d.bg(theme::card()))
                    .hover(|s| s.bg(theme::hover()))
                    .child(crate::panels::radio(on))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_sm().child(label))
                            .child(div().text_xs().text_color(theme::text_dim()).child(meaning)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_access(value, cx)))
            })
            .collect();
        let offered = self
            .access
            .as_ref()
            .map(|a| {
                format!(
                    "{} actions offered to AI. Connect with: ludrift mcp",
                    a.offered_actions
                )
            })
            .unwrap_or_default();

        let header = drag::handle(
            div()
                .id("prefs-header")
                .flex()
                .items_center()
                .cursor_grab()
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("Settings"),
                )
                .child(
                    Button::new("prefs-close")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip("Close")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                ),
            gpui_kit::point(px(16.), px(16.)),
            cx,
        );
        let compatibility = self.compatibility(cx);
        let launchers = self.launchers(cx);
        let libraries = self.libraries(cx);
        let menu = self.application_menu(cx);
        let while_playing = self.while_playing(cx);
        let max_h = window.viewport_size().height - at.y - px(16.);
        let root = div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(theme::PANEL_WIDTH))
            .max_h(max_h)
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded_2xl()
            .bg(theme::flyout())
            .border_1()
            .border_color(theme::edge())
            .shadow_lg()
            .occlude()
            .child(header)
            .children(self.error.clone().map(|e| {
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(theme::card())
                    .text_xs()
                    .child(e)
            }))
            .child(
                div()
                    .id("prefs-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .pr_2()
                            .child(section("Libraries"))
                            .children(libraries)
                            .when(!while_playing.is_empty(), |d| {
                                d.child(section("While a game runs"))
                                    .children(while_playing)
                            })
                            .child(section("Downloads"))
                            .child(self.downloads.clone())
                            .when_some(menu, |d, menu| {
                                d.child(section("Application menu")).child(menu)
                            })
                            .child(section("Launchers"))
                            .children(launchers)
                            .child(section("AI assistants"))
                            .children(levels)
                            .child(div().text_xs().text_color(theme::text_dim()).child(offered))
                            .child(section("Compatibility"))
                            .children(compatibility)
                            .child(section("Theme"))
                            .child(line(
                                "Mode",
                                "Follows the desktop: dark or light, and its accent colour.",
                            ))
                            .child(self.motion(cx))
                            .child(self.language(cx))
                            .child(section("About"))
                            .child(line("Version", self.version.clone()))
                            .child(line(
                                "Preferences",
                                ludrift_core::prefs::path().display().to_string(),
                            )),
                    ),
            );
        drag::follow(root, false, cx)
    }
}
