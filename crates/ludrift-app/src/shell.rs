//! The frame of the window: the rail on the left, the page area, and floating panels on top.
//!
//! The rail's items are either **pages**, which replace the page area (Library, Store, Clips), or
//! **panels**, which float over it (Stats, Downloads, Settings). Only one panel of each kind is open
//! at a time. See SPEC.md section 7.

use crate::approvals::{self, Pending};
use crate::data::Library;
use crate::game_settings::GameSettings;
use crate::jobs::{self, Jobs};
use crate::palette::{self, Cmd, TogglePalette};
use crate::prefs_panel::PrefsPanel;
use crate::setup::Setup;
use crate::{pages, panels, theme};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{Icon, IconName, IndexPath, Sizable as _};
use gpui_kit::{
    Context, Entity, FontWeight, IntoElement, SharedString, Subscription, Window, div, prelude::*,
    px,
};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

/// Something in the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailItem {
    Library,
    Store,
    Stats,
    Clips,
    Notifications,
    Downloads,
    Settings,
    BigPicture,
}

impl RailItem {
    pub fn label(self) -> &'static str {
        match self {
            RailItem::Library => "Library",
            RailItem::Store => "Store",
            RailItem::Stats => "Stats",
            RailItem::Clips => "Clips",
            RailItem::Notifications => "Alerts",
            RailItem::Downloads => "Downloads",
            RailItem::Settings => "Settings",
            RailItem::BigPicture => "Big Picture",
        }
    }

    fn icon(self) -> Icon {
        match self {
            RailItem::Library => Icon::new(Lucide::Library),
            RailItem::Store => Icon::new(Lucide::Store),
            RailItem::Stats => Icon::new(Lucide::ChartColumn),
            RailItem::Clips => Icon::new(Lucide::Clapperboard),
            RailItem::Notifications => Icon::new(Lucide::Bell),
            RailItem::Downloads => Icon::new(Lucide::Download),
            RailItem::Settings => Icon::new(IconName::Settings),
            RailItem::BigPicture => Icon::new(Lucide::Gamepad2),
        }
    }

    /// What clicking it opens.
    pub fn kind(self) -> Kind {
        match self {
            RailItem::Library => Kind::Page(Page::Library),
            RailItem::Store => Kind::Page(Page::Store),
            RailItem::Clips => Kind::Page(Page::Clips),
            RailItem::Stats => Kind::Panel(Panel::Stats),
            RailItem::Notifications => Kind::Panel(Panel::Notifications),
            RailItem::Downloads => Kind::Panel(Panel::Downloads),
            RailItem::Settings => Kind::Panel(Panel::Settings),
            RailItem::BigPicture => Kind::Unavailable,
        }
    }
}

const RAIL_TOP: [RailItem; 4] = [
    RailItem::Library,
    RailItem::Store,
    RailItem::Stats,
    RailItem::Clips,
];
const RAIL_BOTTOM: [RailItem; 4] = [
    RailItem::Notifications,
    RailItem::Downloads,
    RailItem::Settings,
    RailItem::BigPicture,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page(Page),
    Panel(Panel),
    /// Shown greyed out: comes later (Big Picture).
    Unavailable,
}

/// A page: fills the area right of the rail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Library,
    Store,
    Clips,
}

/// A floating panel, over the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Stats,
    /// Ludrift's notifications, newest first.
    Notifications,
    Downloads,
    Settings,
    /// The selected game's settings (opened from its Play bar, not from the rail).
    Game,
}

/// The game statuses, in the order the status menu shows them: (library key, label).
pub const STATUSES: [(&str, &str); 7] = [
    ("not-played", "Not played"),
    ("plan-to-play", "Plan to play"),
    ("playing", "Playing"),
    ("on-hold", "On hold"),
    ("beaten", "Beaten"),
    ("completed", "Completed"),
    ("abandoned", "Abandoned"),
];

/// The window's root view.
/// A question an install waits on (event `install.question`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct InstallQuestion {
    pub id: u64,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub url: String,
}

pub struct Shell {
    pub(crate) library: Entity<Library>,
    pub(crate) search: Entity<InputState>,
    pub(crate) status: Entity<SelectState<Vec<SharedString>>>,
    /// The game and status the status menu shows, to update it only when they change.
    status_shown: Option<(i64, String)>,
    page: Page,
    panel: Option<Panel>,
    /// The game settings panel, while it's open.
    game_settings: Option<(Entity<GameSettings>, Subscription)>,
    /// Ludrift's settings panel, while it's open.
    prefs: Option<(Entity<PrefsPanel>, Vec<Subscription>)>,
    /// AI changes waiting for your answer, oldest first.
    approvals: VecDeque<Pending>,
    /// Questions installs wait on (a game's license), oldest first.
    questions: VecDeque<InstallQuestion>,
    /// The command palette, while it's open.
    palette: Option<Entity<CommandState>>,
    focus: gpui_kit::FocusHandle,
    /// Long jobs and their progress.
    jobs: Entity<Jobs>,
    /// The first-start setup: wanted (setup isn't done), and its view once shown.
    setup_wanted: bool,
    setup: Option<(Entity<Setup>, Subscription)>,
    /// Never show the setup (tests, pictures).
    setup_skipped: bool,
    /// The Clips page, once opened.
    clips: Option<Entity<crate::clips::ClipsPage>>,
    /// The Store page, once opened.
    store: Option<Entity<crate::store::StorePage>>,
    /// Ludrift's own notifications: its toasts and the Notifications panel.
    pub(crate) notices: Entity<crate::notices::Notices>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // dark or light, as the desktop says (and again whenever it changes)
        if theme::follow_window(window.appearance()) {
            theme::apply(cx);
        }
        let jobs = jobs::follow(&library.read(cx).engine().clone(), cx);
        // the first-start setup, when it isn't done
        crate::data::call(
            &library.read(cx).engine().clone(),
            "setup.status",
            serde_json::Value::Null,
            cx,
            |this: &mut Shell, r: Result<serde_json::Value, String>, _| {
                let done = r.ok().and_then(|v| v["done"].as_bool()).unwrap_or(true);
                if !done && !this.setup_skipped {
                    this.setup_wanted = true;
                }
            },
        );
        // installs ask here (a game's license to accept): the engine's events come over a channel
        let (asked, questions) = std::sync::mpsc::channel::<InstallQuestion>();
        let asked = std::sync::Mutex::new(asked);
        library
            .read(cx)
            .engine()
            .subscribe("install.question", move |e| {
                if let Ok(q) = serde_json::from_value::<InstallQuestion>(e.data.clone()) {
                    let _ = asked.lock().map(|tx| tx.send(q));
                }
            });
        // Ludrift's own notifications (Steam's, told as Ludrift's): its toasts, and its panel
        let notices = cx.new(|_| {
            crate::notices::Notices::new(Some(
                ludrift_core::dirs::state().join("notifications.json"),
            ))
        });
        let (noted, notes) = std::sync::mpsc::channel::<ludrift_core::Notification>();
        let noted = std::sync::Mutex::new(noted);
        library
            .read(cx)
            .engine()
            .subscribe(ludrift_core::Notification::TOPIC, move |e| {
                if let Ok(n) = serde_json::from_value(e.data.clone()) {
                    let _ = noted.lock().map(|tx| tx.send(n));
                }
            });
        let arriving = notices.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let new: Vec<ludrift_core::Notification> = notes.try_iter().collect();
                if this.upgrade().is_none() {
                    break;
                }
                for n in new {
                    arriving.update(cx, |list, cx| list.push(n, cx));
                }
            }
        })
        .detach();
        // AI changes wait here for an answer while the window is open
        let requests = approvals::install(library.read(cx).engine());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let new: Vec<Pending> = requests.try_iter().collect();
                let asked: Vec<InstallQuestion> = questions.try_iter().collect();
                if new.is_empty() && asked.is_empty() {
                    if this.upgrade().is_none() {
                        break;
                    }
                    continue;
                }
                let shown = this.update(cx, |shell, cx| {
                    shell.approvals.extend(new);
                    shell.questions.extend(asked);
                    cx.notify();
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search games…"));
        let labels: Vec<SharedString> = STATUSES
            .iter()
            .map(|(_, l)| SharedString::from(*l))
            .collect();
        let status = cx.new(|cx| SelectState::new(labels, None, window, cx));
        let subscriptions = vec![
            cx.observe(&jobs, |_, _, cx| cx.notify()),
            cx.observe(&notices, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &notices,
                window,
                |this, _, event: &crate::notices::NoticeEvent, window, cx| {
                    let crate::notices::NoticeEvent::Open(game) = event;
                    this.open_from_notice(game.clone(), window, cx);
                },
            ),
            cx.observe_window_appearance(window, |_, window, cx| {
                if theme::follow_window(window.appearance()) {
                    theme::apply(cx);
                }
            }),
            cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    let text = state.read(cx).value().to_string();
                    this.library.update(cx, |l, cx| {
                        l.search = text;
                        cx.notify();
                    });
                }
            }),
            cx.subscribe_in(
                &status,
                window,
                |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let Some((key, _)) = STATUSES.iter().find(|(_, l)| *l == label.as_ref()) else {
                        return;
                    };
                    let Some(id) = this.library.read(cx).selected else {
                        return;
                    };
                    this.status_shown = Some((id, key.to_string()));
                    this.library.update(cx, |l, cx| l.set_status(id, key, cx));
                },
            ),
            // show the selected game's status in the status menu
            cx.observe_in(&library, window, |this, library, window, cx| {
                let shown = library
                    .read(cx)
                    .selected_game()
                    .map(|g| (g.id, g.status.clone()));
                if shown != this.status_shown {
                    let index = shown
                        .as_ref()
                        .and_then(|(_, s)| STATUSES.iter().position(|(k, _)| k == s))
                        .map(IndexPath::new);
                    this.status
                        .update(cx, |s, cx| s.set_selected_index(index, window, cx));
                    this.status_shown = shown;
                }
                cx.notify();
            }),
        ];
        Shell {
            library,
            search,
            status,
            status_shown: None,
            page: Page::Library,
            panel: None,
            game_settings: None,
            prefs: None,
            approvals: VecDeque::new(),
            questions: VecDeque::new(),
            palette: None,
            focus,
            jobs,
            setup_wanted: false,
            setup: None,
            setup_skipped: false,
            clips: None,
            store: None,
            notices,
            _subscriptions: subscriptions,
        }
    }

    /// Never shows the first-start setup (for tests and pictures).
    pub fn skip_setup(mut self) -> Shell {
        self.setup_skipped = true;
        self
    }

    /// The setup view, made when it's first shown.
    fn setup_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if !self.setup_wanted {
            return None;
        }
        if self.setup.is_none() {
            let engine = self.library.read(cx).engine().clone();
            let view = cx.new(|cx| Setup::new(engine, window, cx));
            let sub = cx.subscribe(&view, |this, _, _: &gpui_kit::DismissEvent, cx| {
                this.setup_wanted = false;
                this.setup = None;
                cx.notify();
            });
            self.setup = Some((view, sub));
        }
        self.setup
            .as_ref()
            .map(|(v, _)| v.clone().into_any_element())
    }

    /// Opens on a given page, with a panel open or not (for tools, tests and startup options).
    pub fn with_view(mut self, page: Page, panel: Option<Panel>) -> Shell {
        self.page = page;
        self.panel = panel;
        self
    }

    fn store_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<crate::store::StorePage> {
        let engine = self.library.read(cx).engine().clone();
        self.store
            .get_or_insert_with(|| cx.new(|cx| crate::store::StorePage::new(engine, window, cx)))
            .clone()
    }

    /// Opens the Store page on a game's prices.
    pub fn compare_prices(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Store;
        let store = self.store_page(window, cx);
        store.update(cx, |s, cx| s.show(name, window, cx));
        cx.notify();
    }

    /// A click on one of Ludrift's notifications (its toast, or its line in the panel): the window
    /// comes forward, at the game's page when the notification was about one in the library. The
    /// click on Ludrift's own toast is what lets the desktop give the window the focus.
    pub fn open_from_notice(
        &mut self,
        game: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!("notification opened (game {game:?})");
        window.activate_window();
        let Some(game) = game else {
            return;
        };
        let engine = self.library.read(cx).engine().clone();
        crate::data::call(
            &engine,
            "game.info",
            serde_json::json!({ "game": game }),
            cx,
            |this: &mut Shell, r: Result<serde_json::Value, String>, cx| {
                let Some(id) = r.ok().and_then(|v| v["id"].as_i64()) else {
                    return;
                };
                log::debug!("notification opens game #{id}");
                this.page = Page::Library;
                // a panel open over it (another game's settings, Ludrift's) closes
                this.panel = None;
                this.game_settings = None;
                this.prefs = None;
                this.library.update(cx, |l, cx| {
                    l.select(id, cx);
                    cx.notify();
                });
                cx.notify();
            },
        );
    }

    /// Opens the selected game's settings (or closes them, when they're open).
    pub fn toggle_game_settings(&mut self) {
        if self.panel == Some(Panel::Game) {
            self.panel = None;
        } else {
            self.panel = Some(Panel::Game);
        }
        self.game_settings = None;
    }

    /// The game settings panel, made when it's first shown (for the game selected then).
    fn game_settings(&mut self, cx: &mut Context<Self>) -> Option<Entity<GameSettings>> {
        if let Some((panel, _)) = &self.game_settings {
            return Some(panel.clone());
        }
        let library = self.library.read(cx);
        let info = library.info.clone()?;
        let engine = library.engine().clone();
        let panel = cx.new(|cx| GameSettings::new(engine, &info, cx));
        let sub = cx.subscribe(&panel, |this, _, _: &gpui_kit::DismissEvent, cx| {
            this.panel = None;
            this.game_settings = None;
            cx.notify();
        });
        self.game_settings = Some((panel.clone(), sub));
        Some(panel)
    }

    /// Ludrift's settings panel, made when it's first shown.
    fn prefs(&mut self, cx: &mut Context<Self>) -> Entity<PrefsPanel> {
        if let Some((panel, _)) = &self.prefs {
            return panel.clone();
        }
        let engine = self.library.read(cx).engine().clone();
        let jobs = self.jobs.clone();
        let panel = cx.new(|cx| PrefsPanel::new(engine, jobs, cx));
        let subs = vec![
            cx.subscribe(&panel, |this, _, _: &gpui_kit::DismissEvent, cx| {
                this.panel = None;
                this.prefs = None;
                cx.notify();
            }),
            // Settings → Launchers → "Set up launchers": the setup again
            cx.subscribe(&panel, |this, _, _: &crate::prefs_panel::OpenSetup, cx| {
                this.panel = None;
                this.prefs = None;
                this.setup_wanted = true;
                cx.notify();
            }),
        ];
        self.prefs = Some((panel.clone(), subs));
        panel
    }

    fn toggle_palette(&mut self, _: &TogglePalette, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |s, cx| s.focus(window, cx));
        self.palette = Some(state);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Runs a palette command.
    fn run(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Refresh => self.library.update(cx, |l, cx| l.reload(true, cx)),
            Cmd::Play(id) => self.library.update(cx, |l, cx| l.launch(id, cx)),
            Cmd::Game(id) => self.library.update(cx, |l, cx| l.select(id, cx)),
            Cmd::GameSettings => {
                self.panel = Some(Panel::Game);
                self.game_settings = None;
            }
            Cmd::Settings => {
                self.panel = Some(Panel::Settings);
                self.prefs = None;
            }
            Cmd::InstalledOnly => self.library.update(cx, |l, cx| {
                l.installed_only = !l.installed_only;
                cx.notify();
            }),
            Cmd::FavoritesOnly => self.library.update(cx, |l, cx| {
                l.favorites_only = !l.favorites_only;
                cx.notify();
            }),
            Cmd::ToggleColumn => self.library.update(cx, |l, cx| {
                l.folded = !l.folded;
                cx.notify();
            }),
        }
        self.close_palette(window, cx);
    }

    /// The palette, over everything but AI requests.
    fn palette_view(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let state = self.palette.as_ref()?;
        let (commands, games) = palette::entries(self.library.read(cx));
        let item = |e: &palette::Entry| {
            CommandItem::new()
                .label(e.label.clone())
                .icon(e.icon.clone())
                .checked(e.checked)
                .keywords(e.keywords.clone())
        };
        let groups = std::rc::Rc::new(vec![
            commands.iter().map(|e| e.cmd).collect::<Vec<_>>(),
            games.iter().map(|e| e.cmd).collect::<Vec<_>>(),
        ]);
        let shell = cx.entity().downgrade();
        let cancel = shell.clone();
        let command = Command::new(state)
            .placeholder("Command or game")
            .max_h(px(420.))
            .group(
                CommandGroup::new()
                    .label("Commands")
                    .items(commands.iter().map(item)),
            )
            .group(
                CommandGroup::new()
                    .label("Games")
                    .items(games.iter().map(item)),
            )
            .on_confirm(move |ix, window, cx| {
                let Some(cmd) = groups.get(ix.section).and_then(|g| g.get(ix.row)).copied() else {
                    return;
                };
                shell.update(cx, |s, cx| s.run(cmd, window, cx)).ok();
            })
            .on_cancel(move |window, cx| {
                cancel.update(cx, |s, cx| s.close_palette(window, cx)).ok();
            });
        Some(
            div()
                .id("palette-scrim")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .pt(px(80.))
                .bg(gpui_kit::rgba(0x00000080))
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
                .child(
                    div()
                        .id("palette")
                        .w(px(560.))
                        .h_auto()
                        .max_h(px(480.))
                        .p_2()
                        .rounded_2xl()
                        .bg(theme::flyout())
                        .border_1()
                        .border_color(theme::edge())
                        .shadow_lg()
                        // clicks inside the palette don't close it
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(command),
                )
                .into_any_element(),
        )
    }

    /// Answers the oldest AI request.
    /// Answers the oldest install question (accept or decline the license).
    fn answer_question(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some(q) = self.questions.pop_front() else {
            return;
        };
        let engine = self.library.read(cx).engine().clone();
        crate::data::call(
            &engine,
            "install.answer",
            serde_json::json!({ "id": q.id, "accept": accept }),
            cx,
            |_: &mut Shell, _: Result<serde_json::Value, String>, _| {},
        );
        cx.notify();
    }

    /// "Uninstall <game>?": Ludrift asks before a game's files go.
    fn confirm_uninstall(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        let library = self.library.read(cx);
        let id = library.confirm_uninstall?;
        let name = library
            .games
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "this game".into());
        let close = |accept: bool| {
            move |this: &mut Shell,
                  _: &gpui_kit::ClickEvent,
                  _: &mut Window,
                  cx: &mut Context<Shell>| {
                this.library.update(cx, |l, cx| {
                    l.confirm_uninstall = None;
                    if accept {
                        l.uninstall(id, cx);
                    }
                    cx.notify();
                });
            }
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::rgba(0x000000aa))
                .occlude()
                .child(
                    div()
                        .w(px(420.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_2xl()
                        .bg(theme::flyout())
                        .border_1()
                        .border_color(theme::edge())
                        .shadow_lg()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::BOLD)
                                .child(format!("Uninstall {name}?")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme::text_dim())
                                .child("Its files are deleted. Cloud saves stay."),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("uninstall-cancel")
                                        .ghost()
                                        .label("Cancel")
                                        .on_click(cx.listener(close(false))),
                                )
                                .child(
                                    Button::new("uninstall-ok")
                                        .danger()
                                        .label("Uninstall")
                                        .on_click(cx.listener(close(true))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The oldest install question: a game's license, its text, Accept or Decline.
    fn question(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::scroll::ScrollableElement as _;
        let q = self.questions.front()?;
        let text = if q.text.trim().is_empty() {
            format!(
                "The license text couldn't be loaded. Read it at:\n{}",
                q.url
            )
        } else {
            q.text.clone()
        };
        let paragraphs: Vec<_> = text
            .split("\n\n")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| div().text_sm().child(p.to_string()))
            .collect();
        let url = q.url.clone();
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::rgba(0x000000aa))
                .occlude()
                .child(
                    div()
                        .w(px(640.))
                        .max_h(px(620.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_2xl()
                        .bg(theme::flyout())
                        .border_1()
                        .border_color(theme::edge())
                        .shadow_lg()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::BOLD)
                                .child(q.title.clone()),
                        )
                        .child(div().text_xs().text_color(theme::text_dim()).child(format!(
                            "{} asks you to accept this before installing.",
                            q.game
                        )))
                        .child(
                            div()
                                .id("license-text")
                                .flex_1()
                                .min_h(px(120.))
                                .p_3()
                                .rounded_lg()
                                .bg(theme::card())
                                .border_1()
                                .border_color(theme::edge())
                                .overflow_y_scrollbar()
                                .child(div().flex().flex_col().gap_2().children(paragraphs)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("license-url")
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(theme::text()))
                                        .child(q.url.clone())
                                        .on_click(move |_, _, _| crate::pages::open(&url)),
                                )
                                .child(
                                    Button::new("license-decline")
                                        .ghost()
                                        .label("Decline")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer_question(false, cx)
                                        })),
                                )
                                .child(
                                    Button::new("license-accept")
                                        .primary()
                                        .label("Accept")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer_question(true, cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn answer(&mut self, allow: bool) {
        if let Some(p) = self.approvals.pop_front() {
            p.answer(allow);
        }
    }

    /// The oldest AI request, as a dialog over everything.
    fn approval(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        let p = self.approvals.front()?;
        let info = &p.request.action;
        let lines: Vec<String> = p
            .request
            .input
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| match v {
                        serde_json::Value::String(s) => format!("{k}: {s}"),
                        other => format!("{k}: {other}"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let waiting = self.approvals.len() - 1;
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::rgba(0x000000aa))
                .occlude()
                .child(
                    div()
                        .w(px(460.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_2xl()
                        .bg(theme::flyout())
                        .border_1()
                        .border_color(theme::edge())
                        .shadow_lg()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::BOLD)
                                .child("AI request"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .font_family(theme::mono_font())
                                        .text_sm()
                                        .text_color(theme::accent())
                                        .child(info.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme::text_dim())
                                        .child(info.summary.clone()),
                                ),
                        )
                        .when(!lines.is_empty(), |d| {
                            d.child(
                                div()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(theme::control())
                                    .font_family(theme::mono_font())
                                    .text_xs()
                                    .flex()
                                    .flex_col()
                                    .children(lines.into_iter().map(|l| div().child(l))),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .when(waiting > 0, |d| {
                                            d.child(format!("{waiting} more waiting."))
                                        }),
                                )
                                .child(Button::new("ai-deny").ghost().label("Reject").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.answer(false);
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    Button::new("ai-allow").primary().label("Approve").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.answer(true);
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn click(&mut self, item: RailItem) {
        match item.kind() {
            Kind::Page(p) => self.page = p,
            // a second click on the same panel closes it
            Kind::Panel(p) => {
                self.panel = if self.panel == Some(p) { None } else { Some(p) };
                self.prefs = None;
            }
            Kind::Unavailable => {}
        }
    }

    fn is_active(&self, item: RailItem) -> bool {
        match item.kind() {
            Kind::Page(p) => self.page == p,
            Kind::Panel(p) => self.panel == Some(p),
            Kind::Unavailable => false,
        }
    }

    fn rail_item(&self, item: RailItem, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = self.is_active(item);
        // something downloading, or a notification not looked at yet: a dot
        let busy = match item {
            RailItem::Downloads => !self.jobs.read(cx).running.is_empty(),
            RailItem::Notifications => self.notices.read(cx).unread() > 0,
            _ => false,
        };
        let available = item.kind() != Kind::Unavailable;
        div()
            .id(item.label())
            .w_full()
            .py_1p5()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .rounded_lg()
            .when(active, |d| d.bg(theme::control()))
            .when(available && !active, |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::hover()))
            })
            .when(!available, |d| d.opacity(0.4))
            .relative()
            .when(busy, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(18.))
                        .size(px(8.))
                        .rounded_full()
                        .bg(theme::accent()),
                )
            })
            .child(item.icon().with_size(px(20.)).text_color(if active {
                theme::accent()
            } else {
                theme::text_dim()
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(if active {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(item.label()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.click(item);
                // the Clips page reads its folders again each time it opens
                if item.kind() == Kind::Page(Page::Clips)
                    && let Some(clips) = &this.clips
                {
                    clips.update(cx, |c, cx| c.reload(cx));
                }
                cx.notify();
            }))
    }

    /// Ludrift's notifications, newest first: each opens its game; Clear empties the list. Looking at
    /// them marks them read.
    fn notifications_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let notices = self.notices.clone();
        if notices.read(cx).unread() > 0 {
            // after this frame: the dot on the rail goes
            let n = notices.clone();
            cx.defer(move |cx| n.update(cx, |n, cx| n.mark_read(cx)));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let list = notices.read(cx).list.clone();
        let rows: Vec<_> = list
            .into_iter()
            .map(|n| {
                let id = n.id;
                let opener = notices.clone();
                div()
                    .id(("notice", id as usize))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .p_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .on_click(move |_, _, cx| opener.update(cx, |list, cx| list.open(id, cx)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .text_sm()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::BOLD)
                                    .child(n.heading()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme::text_dim())
                                    .child(crate::notices::ago(n.at, now)),
                            ),
                    )
                    .when(!n.body.is_empty(), |d| {
                        d.child(
                            div()
                                .text_sm()
                                .text_color(theme::text_dim())
                                .max_h(px(40.))
                                .overflow_hidden()
                                .child(n.body.clone()),
                        )
                    })
            })
            .collect();
        let empty = rows.is_empty();
        let clearer = notices.clone();
        div()
            .absolute()
            .top(px(16.))
            .right(px(16.))
            .w(px(theme::PANEL_WIDTH))
            .max_h(px(560.))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_2xl()
            .bg(theme::flyout())
            .border_1()
            .border_color(theme::edge())
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Notifications"),
                    )
                    .when(!empty, |d| {
                        d.child(
                            Button::new("notices-clear")
                                .ghost()
                                .small()
                                .label("Clear")
                                .on_click(move |_, _, cx| clearer.update(cx, |n, cx| n.clear(cx))),
                        )
                    })
                    .child(
                        Button::new("panel-close")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.panel = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(if empty {
                div()
                    .text_sm()
                    .text_color(theme::text_dim())
                    .child("Nothing yet.")
                    .into_any_element()
            } else {
                div()
                    .id("notices")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            })
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let top: Vec<_> = RAIL_TOP.iter().map(|&i| self.rail_item(i, cx)).collect();
        let bottom: Vec<_> = RAIL_BOTTOM.iter().map(|&i| self.rail_item(i, cx)).collect();
        div()
            .w(px(theme::RAIL_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .p_2()
            .rounded_2xl()
            .bg(theme::island())
            // Ludrift's symbol, in the accent colour (the brand kit: the logo follows the accent)
            .child(
                div().py_2().child(
                    gpui_kit::svg()
                        .path(crate::assets::SYMBOL)
                        .size(px(28.))
                        .text_color(theme::accent()),
                ),
            )
            .children(top)
            .child(div().flex_1())
            .children(bottom)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Library => pages::library(self, window, cx).into_any_element(),
            Page::Store => self.store_page(window, cx).into_any_element(),
            Page::Clips => {
                let engine = self.library.read(cx).engine().clone();
                self.clips
                    .get_or_insert_with(|| cx.new(|cx| crate::clips::ClipsPage::new(engine, cx)))
                    .clone()
                    .into_any_element()
            }
        };
        let panel = match self.panel {
            Some(Panel::Game) => self.game_settings(cx).map(|p| p.into_any_element()),
            Some(Panel::Settings) => Some(self.prefs(cx).into_any_element()),
            Some(Panel::Notifications) => Some(self.notifications_panel(cx).into_any_element()),
            Some(p) => Some(
                panels::floating(
                    p,
                    self.jobs.read(cx),
                    cx.listener(move |this, _, _, cx| {
                        this.panel = None;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            ),
            None => None,
        };
        div()
            .track_focus(&self.focus)
            .key_context("Shell")
            .on_action(cx.listener(Self::toggle_palette))
            .size_full()
            .relative()
            .flex()
            .gap_2()
            .p_2()
            .bg(theme::ground())
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .child(self.rail(cx))
            .child(div().flex_1().min_w_0().h_full().flex().gap_2().child(page))
            .children(panel)
            .children(self.palette_view(cx))
            .children(self.setup_view(window, cx))
            .children(self.confirm_uninstall(cx))
            .children(self.question(cx))
            .children(self.approval(cx))
    }
}

/// Sets up the window's keys (Ctrl+K: the command palette). Call once, at startup.
pub fn init(cx: &mut gpui_kit::App) {
    cx.bind_keys([gpui_kit::KeyBinding::new("ctrl-k", TogglePalette, None)]);
}

/// The library's model, for a window: loads the real library, or nothing with `empty`.
pub fn library_model(
    engine: Arc<ludrift_core::Engine>,
    empty: bool,
    cx: &mut gpui_kit::App,
) -> Entity<Library> {
    if empty {
        cx.new(|_| Library::empty(engine))
    } else {
        cx.new(|cx| Library::new(engine, cx))
    }
}
