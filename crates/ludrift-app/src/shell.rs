//! The frame of the window: the rail on the left, the page area, and floating panels on top.
//!
//! The rail's items are either **pages**, which replace the page area (Library, Store), or
//! **panels**, windows over it that move and resize ([`crate::float`]: Stats, Downloads, Settings).
//! One is open at a time. See SPEC.md section 7.

use crate::asks::Asks;
use crate::controls::{self, menu_item};
use crate::data::Library;
use crate::finding::Filter;
use crate::game_menu::{beside, line};
use crate::game_settings::GameSettings;
use crate::i18n::{t, tf};
use crate::jobs::{self, Jobs};
use crate::menus;
use crate::palette::{self, Cmd, TogglePalette};
use crate::prefs_panel::PrefsPanel;
use crate::setup::Setup;
use crate::video::{Setup as VideoSetup, VideoEvent, VideoView};
use crate::{downloads_view, fade, float, help, keys, pages, panels, theme, watch};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{Icon, IconName, IndexPath, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, SharedString, Stateful,
    Subscription, Window, div, prelude::*, px,
};
use std::sync::Arc;

/// What a rail menu's item does.
type RailAct = Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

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
    /// Every one, in the rail's order.
    pub(crate) fn all() -> impl Iterator<Item = RailItem> {
        RAIL_TOP.into_iter().chain(RAIL_BOTTOM)
    }

    /// Its element id: the same in every language.
    fn id(self) -> &'static str {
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

    /// What it says under its icon.
    pub fn label(self) -> &'static str {
        match self {
            RailItem::Library => t("shell-library"),
            RailItem::Store => t("shell-store"),
            RailItem::Stats => t("shell-stats"),
            RailItem::Clips => t("shell-clips"),
            RailItem::Notifications => t("shell-alerts"),
            RailItem::Downloads => t("shell-downloads"),
            RailItem::Settings => t("shell-settings"),
            RailItem::BigPicture => t("shell-big-picture"),
        }
    }

    /// Its tip: its name and key, and what it holds (or why it's dimmed).
    fn tip(self) -> &'static str {
        match self {
            RailItem::Library => t("shell-tip-library"),
            RailItem::Store => t("shell-tip-store"),
            RailItem::Stats => t("shell-tip-stats"),
            RailItem::Clips => t("shell-tip-clips"),
            RailItem::Notifications => t("shell-tip-alerts"),
            RailItem::Downloads => t("shell-tip-downloads"),
            RailItem::Settings => t("shell-tip-settings"),
            RailItem::BigPicture => t("shell-tip-big-picture"),
        }
    }

    pub(crate) fn icon(self) -> Icon {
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
            // not built yet: `Kind::Page(Page::Clips)` here brings the page back to the rail (its
            // code stays; a key for it would go in `keys` again)
            RailItem::Clips => Kind::Unavailable,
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
    /// Shown greyed out: comes later (Clips, Big Picture).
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

/// What a window over the page holds.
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

/// The game statuses, in the order the status menu shows them: (library key, its label's message).
pub const STATUSES: [(&str, &str); 7] = [
    ("not-played", "shell-status-not-played"),
    ("plan-to-play", "shell-status-plan-to-play"),
    ("playing", "shell-status-playing"),
    ("on-hold", "shell-status-on-hold"),
    ("beaten", "shell-status-beaten"),
    ("completed", "shell-status-completed"),
    ("abandoned", "shell-status-abandoned"),
];

/// The window's root view.
pub struct Shell {
    pub(crate) library: Entity<Library>,
    pub(crate) search: Entity<InputState>,
    pub(crate) status: Entity<SelectState<Vec<SharedString>>>,
    /// The game and status the status menu shows, to update it only when they change.
    status_shown: Option<(i64, String)>,
    page: Page,
    panel: Option<Panel>,
    /// The game settings panel, while it's open.
    game_settings: Option<(Entity<GameSettings>, Vec<Subscription>)>,
    /// Ludrift's settings panel, while it's open.
    prefs: Option<(Entity<PrefsPanel>, Vec<Subscription>)>,
    /// What waits for your answer: AI changes, licenses to accept.
    asks: Entity<Asks>,
    /// The command palette, while it's open.
    palette: Option<Entity<CommandState>>,
    focus: gpui_kit::FocusHandle,
    /// The games, as one stop of Tab: the arrows move through them.
    pub(crate) games_focus: gpui_kit::FocusHandle,
    /// The selected game's Play button, where Enter in the games goes.
    pub(crate) play_focus: gpui_kit::FocusHandle,
    /// Each item of the rail, a stop of Tab.
    rail_focus: Vec<(RailItem, gpui_kit::FocusHandle)>,
    /// The game page's scroll: past its background picture, the Play bar stays at the top.
    pub(crate) details_scroll: gpui_kit::ScrollHandle,
    /// The picture shown over the window, for its keys.
    pub(crate) lightbox_focus: gpui_kit::FocusHandle,
    /// Something stands over the window (a dialog, a question…), and the focus of the topmost.
    covered: bool,
    over_focus: gpui_kit::FocusHandle,
    /// The games' list (its scroll, the heights of its lines): scrolls to the one chosen by the
    /// arrows.
    pub(crate) games_list: gpui_kit::ListState,
    /// The column's lines as last drawn: headings and rows of games.
    pub(crate) game_rows: std::cell::RefCell<Vec<crate::data::Row>>,
    /// The shape of those lines, to measure them again only when it changes.
    pub(crate) rows_shape: std::cell::Cell<u64>,
    /// How many covers a row holds, as last drawn.
    pub(crate) per_row: std::cell::Cell<usize>,
    /// How wide each of those covers is.
    pub(crate) cover_width: std::cell::Cell<f32>,
    /// Long jobs and their progress.
    pub(crate) jobs: Entity<Jobs>,
    /// Ludrift's own downloads: links, torrents, installers.
    pub(crate) links: Entity<crate::downloads::Links>,
    /// What Downloads and Alerts list while a right-click menu is open (see [`still`]).
    pub(crate) still_downloads: Option<(Jobs, crate::downloads::Links)>,
    still_notices: Option<Vec<crate::notices::Notice>>,
    /// The dialog over everything, while one of these is open: adding a download, a game's
    /// installers.
    dialog: Option<(gpui_kit::AnyView, Subscription)>,
    /// The dialog that redeems a code, kept when it's closed while a store is asked.
    redeem: Option<Entity<crate::redeem::Redeem>>,
    /// The first-start setup: wanted (setup isn't done), and its view once shown.
    setup_wanted: bool,
    setup: Option<(Entity<Setup>, Subscription)>,
    /// Never show the setup (tests, pictures).
    setup_skipped: bool,
    /// The Clips page, once opened.
    clips: Option<Entity<crate::clips::ClipsPage>>,
    /// The Store page, once opened.
    store: Option<Entity<crate::store::StorePage>>,
    /// Scrolls a Store game's page (its buy bar sticks past the banner).
    pub(crate) store_scroll: gpui_kit::ScrollHandle,
    /// Ludrift's own notifications: its toasts and the Notifications panel.
    pub notices: Entity<crate::notices::Notices>,
    /// The trailer playing in the game page's media, while that item is shown.
    pub(crate) trailer: Option<Trailer>,
    /// A YouTube video playing over the window.
    pub(crate) watching: Option<crate::watch::Watching>,
    /// The clips of the game page's texts (store description, a news post) by address, and
    /// whether this drawing used them: those it didn't are dropped after it (they stop).
    pub(crate) clip_players: std::cell::RefCell<crate::rich::Clips>,
    _subscriptions: Vec<Subscription>,
}

/// What a list shows while a right-click menu is open: what it had when the menu opened, read with
/// `now`. A row that moved would take its menu with it, and the click would land on what's under it.
pub(crate) fn still<T>(kept: &mut Option<T>, now: impl FnOnce() -> T) {
    match menus::open() {
        true => {
            kept.get_or_insert_with(now);
        }
        false => *kept = None,
    }
}

/// A trailer in the media: which game and item it belongs to, its player, its shape once known.
pub(crate) struct Trailer {
    pub game: i64,
    pub item: usize,
    pub state: watch::State,
    pub ratio: Option<f32>,
    /// Its picture, while it loads.
    still: Option<String>,
    /// Its page, for one on YouTube.
    pub youtube: Option<String>,
    /// Asked again for fresh addresses already.
    retried: bool,
}

impl Shell {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // dark or light, as the desktop says (and again whenever it changes)
        if theme::follow_window(window.appearance()) {
            theme::apply(cx);
        }
        // videos: GStreamer starts and checks its plugins in the background
        crate::video::warm_up();
        // pictures and site icons from the web, kept for the whole program
        crate::remote::init(library.read(cx).engine().clone(), cx);
        crate::remote::follow(cx);
        // where the windows over the page were put
        crate::float::init(cx);
        // messages that ask for a setting open Settings there
        crate::goto::init(cx.entity().downgrade(), cx);
        let jobs = jobs::follow(&library.read(cx).engine().clone(), cx);
        let links = crate::downloads::follow(&library.read(cx).engine().clone(), cx);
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
        // Ludrift's notifications belong to the program (they outlive the window): its list here
        let notices = match cx.try_global::<crate::app::LudriftApp>() {
            Some(app) => app.notices.clone(),
            // drawn alone (tests, pictures): a list of its own, kept nowhere
            None => cx.new(|_| crate::notices::Notices::new(None)),
        };
        // so do the questions waiting for an answer (AI changes, licenses to accept)
        let engine = library.read(cx).engine().clone();
        let asks = match cx.try_global::<crate::app::LudriftApp>() {
            Some(app) => app.asks.clone(),
            None => crate::asks::follow(&engine, cx),
        };
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("shell-search-games")));
        // a choice is found among the words the menu shows
        let labels = status_labels();
        let status = cx.new(|cx| SelectState::new(labels, None, window, cx));
        let subscriptions = vec![
            cx.observe(&jobs, |_, _, cx| cx.notify()),
            cx.observe(&links, |_, _, cx| cx.notify()),
            cx.observe(&notices, |_, _, cx| cx.notify()),
            cx.observe(&asks, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                if theme::follow_window(window.appearance()) {
                    theme::apply(cx);
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => {
                            let text = state.read(cx).value().to_string();
                            this.library.update(cx, |l, cx| {
                                l.look_for(text);
                                cx.notify();
                            });
                        }
                        // to the best answer, with the arrows among the others
                        InputEvent::PressEnter { .. } => {
                            this.library.update(cx, |l, cx| {
                                if let Some(id) = l.visible().first().map(|g| g.id) {
                                    l.select(id, cx);
                                }
                            });
                            this.games_focus.focus(window, cx);
                        }
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(
                &status,
                window,
                move |this, _, event: &SelectEvent<Vec<SharedString>>, _, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let Some((key, _)) = status_labels()
                        .iter()
                        .position(|l| l == label)
                        .and_then(|i| STATUSES.get(i))
                    else {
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
                    // another game: its page from the top
                    let id = |s: &Option<(i64, String)>| s.as_ref().map(|(id, _)| *id);
                    if id(&shown) != id(&this.status_shown) {
                        this.details_scroll
                            .set_offset(gpui_kit::point(px(0.), px(0.)));
                    }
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
            still_downloads: None,
            still_notices: None,
            search,
            status,
            status_shown: None,
            page: Page::Library,
            panel: None,
            game_settings: None,
            prefs: None,
            asks,
            palette: None,
            focus,
            games_focus: cx.focus_handle().tab_stop(true),
            play_focus: cx.focus_handle().tab_stop(true),
            rail_focus: RAIL_TOP
                .iter()
                .chain(RAIL_BOTTOM.iter())
                .map(|&i| (i, cx.focus_handle().tab_stop(true)))
                .collect(),
            lightbox_focus: cx.focus_handle(),
            covered: false,
            over_focus: cx.focus_handle(),
            games_list: gpui_kit::ListState::new(0, gpui_kit::ListAlignment::Top, px(600.)),
            game_rows: Default::default(),
            rows_shape: Default::default(),
            details_scroll: gpui_kit::ScrollHandle::new(),
            store_scroll: gpui_kit::ScrollHandle::new(),
            per_row: std::cell::Cell::new(1),
            cover_width: std::cell::Cell::new(1.),
            jobs,
            links,
            dialog: None,
            redeem: None,
            setup_wanted: false,
            setup: None,
            setup_skipped: false,
            clips: None,
            store: None,
            trailer: None,
            watching: None,
            clip_players: Default::default(),
            notices,
            _subscriptions: subscriptions,
        }
    }

    /// Opens Settings on a place a message asked for (or the launcher setup), closing the dialog
    /// that asked.
    pub fn open_setting(
        &mut self,
        to: crate::goto::Goto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog = None;
        match to.place() {
            None => {
                self.panel = None;
                self.prefs = None;
                self.setup_wanted = true;
            }
            Some((tab, group)) => {
                self.panel = Some(Panel::Settings);
                let panel = self.prefs(cx);
                panel.update(cx, |p, cx| p.go_to(tab, group, window, cx));
            }
        }
        cx.notify();
    }

    /// Opens Settings in a window of its own (for tests and pictures; the panel's button does it
    /// otherwise).
    pub fn pop_out_settings(&mut self, cx: &mut Context<Self>) {
        let panel = self.prefs(cx);
        self.panel = None;
        self.prefs = None;
        pop_out(panel, crate::i18n::t("prefs-panel-window-title").into(), cx);
        cx.notify();
    }

    /// The games' place in the keyboard's focus (for tests and pictures).
    pub fn games_focus(&self) -> gpui_kit::FocusHandle {
        self.games_focus.clone()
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
        if let Some(store) = &self.store {
            return store.clone();
        }
        let engine = self.library.read(cx).engine().clone();
        let library = self.library.clone();
        let store = cx.new(|cx| crate::store::StorePage::new(engine, library, window, cx));
        // "Show" on a game the library has: its page there
        cx.subscribe(
            &store,
            |this, _, crate::store::ShowInLibrary(id): &crate::store::ShowInLibrary, cx| {
                this.show_in_library(*id, cx);
            },
        )
        .detach();
        self.store = Some(store.clone());
        store
    }

    /// A library game's page (from the Store).
    pub(crate) fn show_in_library(&mut self, id: i64, cx: &mut Context<Self>) {
        self.page = Page::Library;
        self.library.update(cx, |l, cx| l.select(id, cx));
        cx.notify();
    }

    /// Opens the Store page on a game's prices.
    pub fn compare_prices(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Store;
        let store = self.store_page(window, cx);
        store.update(cx, |s, cx| s.show(name, window, cx));
        cx.notify();
    }

    /// Opens the Store page on the games that come straight from their makers.
    pub fn makers_games(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Store;
        let store = self.store_page(window, cx);
        store.update(cx, |s, cx| s.show_makers(window, cx));
        cx.notify();
    }

    /// What opens the window from outside: a click on one of Ludrift's notifications (its toast, or
    /// its line in the panel), a link. The game's page, when it's about one in the library; a link
    /// to play it asks first. The program brings the window forward (`app::show_window`).
    pub fn open_at(&mut self, at: crate::open::Open, window: &mut Window, cx: &mut Context<Self>) {
        log::debug!("opened at {at:?}");
        if at.add.is_some() {
            return self.add_game(at.add, window, cx);
        }
        let Some(game) = at.game else {
            return;
        };
        let link = at.link;
        let engine = self.library.read(cx).engine().clone();
        crate::data::call(
            &engine,
            "game.info",
            serde_json::json!({ "game": game }),
            cx,
            move |this: &mut Shell, r: Result<serde_json::Value, String>, cx| {
                let found = r.ok().and_then(|v| {
                    let installed = v["installed"] == true;
                    v["id"].as_i64().map(|id| (id, installed))
                });
                let Some((id, installed)) = found else {
                    if link {
                        this.notices.update(cx, |n, cx| {
                            n.say(
                                ludrift_core::Notification {
                                    title: t("shell-link-not-here").into(),
                                    body: t("shell-link-not-here-text").into(),
                                    ..Default::default()
                                },
                                cx,
                            )
                        });
                    }
                    return;
                };
                this.page = Page::Library;
                // a panel open over it (another game's settings, Ludrift's) closes
                this.panel = None;
                this.game_settings = None;
                this.prefs = None;
                this.library.update(cx, |l, cx| {
                    l.select(id, cx);
                    // one that's installed and not already playing
                    if at.ask && installed && l.play.of(id, None) == crate::play::State::Idle {
                        l.confirm_start = Some(id);
                    }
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

    /// Puts the open game's settings into a window of their own.
    pub fn pop_out_game(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        if let Some((panel, _)) = self.game_settings.take() {
            let name = panel.read(cx).name.clone();
            pop_out(panel, name, cx);
        }
        cx.notify();
    }

    /// Opens the game's settings at one of their tabs.
    pub fn game_settings_at(&mut self, tab: &'static str, cx: &mut Context<Self>) {
        self.panel = Some(Panel::Game);
        self.game_settings = None;
        if let Some(panel) = self.game_settings(cx) {
            panel.update(cx, |p, cx| p.open_tab(tab, cx));
        }
        cx.notify();
    }

    /// Opens any game's settings at one of their tabs; the page under them stays.
    pub(crate) fn settings_of(
        &mut self,
        game: (i64, String),
        tab: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::Game);
        let panel = self.settings_panel(game, cx);
        panel.update(cx, |p, cx| p.open_tab(tab, cx));
        cx.notify();
    }

    /// The game's settings, made when they're first shown: for the game selected then, whose details
    /// may still be on their way.
    fn game_settings(&mut self, cx: &mut Context<Self>) -> Option<Entity<GameSettings>> {
        if let Some((panel, _)) = &self.game_settings {
            return Some(panel.clone());
        }
        let library = self.library.read(cx);
        let info = library.info.as_ref().map(|i| &i.game);
        let game = library.selected_game().or(info)?;
        Some(self.settings_panel((game.id, game.name.clone()), cx))
    }

    fn settings_panel(
        &mut self,
        game: (i64, String),
        cx: &mut Context<Self>,
    ) -> Entity<GameSettings> {
        let (library, shell) = (self.library.clone(), cx.entity().downgrade());
        let panel = cx.new(|cx| GameSettings::new(game, &library, shell, cx));
        let subs = vec![
            cx.subscribe(&panel, |this, _, _: &gpui_kit::DismissEvent, cx| {
                this.panel = None;
                this.game_settings = None;
                cx.notify();
            }),
            // into a window of its own
            cx.subscribe(&panel, |this, _, _: &crate::prefs_panel::PopOut, cx| {
                this.pop_out_game(cx)
            }),
        ];
        self.game_settings = Some((panel.clone(), subs));
        panel
    }

    /// Shows a dialog until it's dismissed; then the Downloads panel, where what it added is.
    fn show_dialog<D>(&mut self, dialog: Entity<D>, cx: &mut Context<Self>)
    where
        D: Render + gpui_kit::EventEmitter<gpui_kit::DismissEvent>,
    {
        let sub = cx.subscribe(&dialog, |this, _, _: &gpui_kit::DismissEvent, cx| {
            this.dialog = None;
            cx.notify();
        });
        self.dialog = Some((dialog.into(), sub));
        cx.notify();
    }

    /// The dialog that adds a link or a torrent.
    pub fn add_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let engine = self.library.read(cx).engine().clone();
        let dialog = cx.new(|cx| crate::downloads::Add::new(engine, window, cx));
        self.show_dialog(dialog, cx);
    }

    /// The dialog that redeems a code for a game: the one a store is still answering, if any.
    pub fn redeem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::redeem::{Answered, Redeem, ReloadGames, ShowGame};
        if let Some(asking) = self.redeem.clone().filter(|r| r.read(cx).asking()) {
            return self.show_dialog(asking, cx);
        }
        let engine = self.library.read(cx).engine().clone();
        let dialog = cx.new(|cx| Redeem::new(engine, window, cx));
        cx.subscribe(&dialog, |this, _, show: &ShowGame, cx| {
            this.page = Page::Library;
            this.panel = None;
            this.library.update(cx, |l, cx| {
                l.select(show.0, cx);
                l.reload(false, cx);
            });
            cx.notify();
        })
        .detach();
        cx.subscribe(&dialog, |this, _, _: &ReloadGames, cx| {
            this.library.update(cx, |l, cx| l.ask_again(cx))
        })
        .detach();
        // closed meanwhile: a notification says it
        cx.subscribe(&dialog, |this, dialog, said: &Answered, cx| {
            let shown = |(d, _): &(gpui_kit::AnyView, _)| d.entity_id() == dialog.entity_id();
            if !this.dialog.as_ref().is_some_and(shown) {
                let note = said.0.clone();
                this.notices.update(cx, |n, cx| n.say(note, cx));
            }
        })
        .detach();
        self.redeem = Some(dialog.clone());
        self.show_dialog(dialog, cx);
    }

    /// The same dialog at one of its steps (for pictures of it).
    #[doc(hidden)]
    pub fn redeem_at(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.redeem(window, cx);
        if let Some(dialog) = &self.redeem {
            dialog.update(cx, |d, cx| d.rehearse(step, window, cx));
        }
    }

    /// The dialog that adds your own game; `file`: the one dropped on the window.
    pub fn add_game(
        &mut self,
        file: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.library.read(cx).engine().clone();
        let jobs = self.jobs.clone();
        let dialog = cx.new(|cx| crate::add_game::AddGame::new(engine, jobs, file, window, cx));
        cx.subscribe_in(
            &dialog,
            window,
            |this, _, _: &crate::add_game::SeeMakers, window, cx| this.makers_games(window, cx),
        )
        .detach();
        self.show_add_game(dialog, cx);
    }

    /// The same dialog with an install at work (for pictures of it).
    #[doc(hidden)]
    pub fn game_at_work(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let engine = self.library.read(cx).engine().clone();
        let jobs = self.jobs.clone();
        let dialog = cx.new(|cx| crate::add_game::AddGame::at_work(engine, jobs, name, window, cx));
        self.show_add_game(dialog, cx);
    }

    /// Which program starts one of your own games.
    pub fn program_of(
        &mut self,
        game: (i64, String),
        now: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.library.read(cx).engine().clone();
        let jobs = self.jobs.clone();
        let dialog =
            cx.new(|cx| crate::add_game::AddGame::program_of(engine, jobs, game, now, window, cx));
        self.show_add_game(dialog, cx);
    }

    /// Shows it; the game it adds is the one shown after.
    fn show_add_game(&mut self, dialog: Entity<crate::add_game::AddGame>, cx: &mut Context<Self>) {
        cx.subscribe(&dialog, |this, _, added: &crate::add_game::Added, cx| {
            this.page = Page::Library;
            this.library.update(cx, |l, cx| {
                l.select(added.0, cx);
                l.reload(false, cx);
            });
        })
        .detach();
        self.show_dialog(dialog, cx);
    }

    /// What players report on ProtonDB about a game (`#12`, `steam:46500`).
    pub fn proton_reports(&mut self, game: String, name: String, cx: &mut Context<Self>) {
        let engine = self.library.read(cx).engine().clone();
        let dialog = cx.new(|cx| crate::proton::ProtonDb::new(engine, game, name, cx));
        self.show_dialog(dialog, cx);
    }

    /// The installers and extras of a game owned on GOG (its id there).
    pub fn installers(&mut self, name: String, id: String, cx: &mut Context<Self>) {
        let engine = self.library.read(cx).engine().clone();
        self.panel = Some(Panel::Downloads);
        let dialog = cx.new(|cx| crate::downloads::Installers::new(engine, name, id, cx));
        self.show_dialog(dialog, cx);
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
            // into a window of its own: this window's panel closes, the panel goes on there
            cx.subscribe(&panel, |this, panel, _: &crate::prefs_panel::PopOut, cx| {
                this.panel = None;
                this.prefs = None;
                pop_out(panel, crate::i18n::t("prefs-panel-window-title").into(), cx);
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
            Cmd::Refresh => self.library.update(cx, |l, cx| l.ask_again(cx)),
            Cmd::Play(id) => self.library.update(cx, |l, cx| l.launch(id, cx)),
            Cmd::Game(id) => self.library.update(cx, |l, cx| l.select(id, cx)),
            Cmd::GameSettings(tab) => self.game_settings_at(tab, cx),
            Cmd::AddGame => self.add_game(None, window, cx),
            Cmd::Redeem => self.redeem(window, cx),
            Cmd::Open(item) => self.show(item, cx),
            Cmd::SettingsTab(tab) => self.settings_tab(tab, window, cx),
            Cmd::InstalledOnly => self.library.update(cx, |l, cx| {
                l.filter(Filter::Installed);
                cx.notify();
            }),
            Cmd::FavoritesOnly => self.library.update(cx, |l, cx| {
                l.filter(Filter::Favourite);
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
        let palette::Entries {
            commands,
            places,
            games,
            settings,
        } = palette::entries(self.library.read(cx));
        let item = |e: &palette::Entry| {
            let item = CommandItem::new()
                .label(e.label.clone())
                .icon(e.icon.clone())
                .checked(e.checked)
                .keywords(e.keywords.clone());
            match &e.key {
                Some(action) => item.action(action.boxed_clone()),
                None => item,
            }
        };
        // each row's command, and whether its key's action does it
        let rows = |entries: &[palette::Entry]| {
            entries
                .iter()
                .map(|e| (e.cmd, e.key.is_some()))
                .collect::<Vec<_>>()
        };
        let groups = std::rc::Rc::new(vec![
            rows(&commands),
            rows(&places),
            rows(&games),
            rows(&settings),
        ]);
        // the games on their way: their places (a row can't be picked)
        let coming = if pages::awaited(self.library.read(cx)) {
            3
        } else {
            0
        };
        let shell = cx.entity().downgrade();
        let cancel = shell.clone();
        let command = Command::new(state)
            .placeholder(t("shell-palette-placeholder"))
            .max_h(px(420.))
            .group(
                CommandGroup::new()
                    .label(t("shell-palette-commands"))
                    .items(commands.iter().map(item)),
            )
            .group(
                CommandGroup::new()
                    .label(t("shell-palette-places"))
                    .items(places.iter().map(item)),
            )
            .group(
                CommandGroup::new()
                    .label(t("shell-palette-games"))
                    .items(games.iter().map(item))
                    .items((0..coming).map(|_| {
                        CommandItem::new()
                            .disabled(true)
                            .child(|_, _| fade::lines(&[0.4]))
                    })),
            )
            .group(
                CommandGroup::new()
                    .label(t("shell-palette-settings"))
                    .items(settings.iter().map(item)),
            )
            .empty(|state, _, cx| {
                let query = state.query(cx).to_string();
                div()
                    .py_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .text_sm()
                    .child(tf("shell-palette-nothing", &[("query", query.into())]))
                    .child(
                        div()
                            .text_color(theme::text_soft())
                            .child(t("shell-palette-nothing-hint")),
                    )
            })
            .on_confirm(move |ix, window, cx| {
                let Some((cmd, keyed)) =
                    groups.get(ix.section).and_then(|g| g.get(ix.row)).copied()
                else {
                    return;
                };
                shell
                    .update(cx, |s, cx| match keyed {
                        // its action has run already
                        true => s.close_palette(window, cx),
                        false => s.run(cmd, window, cx),
                    })
                    .ok();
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
                .cursor_pointer()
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
                        .cursor_default()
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
        let Some(q) = self.asks.update(cx, |a, _| a.questions.pop_front()) else {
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

    /// The question before something is lost (uninstalling a game, stopping a running one), and
    /// before a link starts a game.
    /// Also over a panel in a window of its own, where its Stop asks.
    pub(crate) fn confirm(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        #[derive(Clone, Copy, PartialEq)]
        enum Ask {
            Stop,
            Uninstall,
            Discard,
            CancelInstall,
            Start,
            Remove,
        }
        let library = self.library.read(cx);
        let (id, ask) = [
            (library.confirm_stop, Ask::Stop),
            (library.confirm_uninstall, Ask::Uninstall),
            (library.confirm_discard, Ask::Discard),
            (library.confirm_cancel, Ask::CancelInstall),
            (library.confirm_start, Ask::Start),
            (library.confirm_remove, Ask::Remove),
        ]
        .into_iter()
        .find_map(|(id, ask)| id.map(|id| (id, ask)))?;
        let name = library
            .game(id)
            .map(|g| g.name.clone())
            .unwrap_or_else(|| t("shell-this-game").into());
        let left = library.leftovers.get(&id).cloned().flatten();
        let rest = library
            .rest
            .clone()
            .filter(|(of, _)| *of == id && matches!(ask, Ask::Uninstall | Ask::Remove))
            .map(|(_, r)| r);
        let rest_goes = library.rest_goes;
        let entry_goes = library.entry_goes;
        // only for your own games: whether it's in no store besides
        let own = library
            .about(id)
            .filter(|i| ask == Ask::Uninstall && i.uninstalls_own())
            .map(|i| i.only_own());
        let (title, text, yes) = match ask {
            Ask::Stop => (
                tf("shell-stop-title", &[("game", name.into())]),
                t("shell-stop-text").to_string(),
                t("shell-stop"),
            ),
            Ask::Uninstall => (
                tf("shell-uninstall-title", &[("game", name.into())]),
                t("shell-uninstall-text").to_string(),
                t("shell-uninstall"),
            ),
            Ask::Discard => (
                tf("shell-discard-title", &[("game", name.into())]),
                left.map_or_else(
                    || t("shell-discard-text-plain").to_string(),
                    |l| {
                        tf(
                            "shell-discard-text",
                            &[
                                ("size", crate::data::size(l.bytes).into()),
                                ("folder", l.folder.into()),
                            ],
                        )
                    },
                ),
                t("shell-discard"),
            ),
            Ask::CancelInstall => (
                tf("shell-cancel-install-title", &[("game", name.into())]),
                t("shell-cancel-install-text").to_string(),
                t("shell-cancel-install-delete"),
            ),
            Ask::Start => (
                tf("shell-start-title", &[("game", name.into())]),
                t("shell-start-text").to_string(),
                t("shell-play"),
            ),
            Ask::Remove => (
                tf("shell-remove-title", &[("game", name.into())]),
                t("shell-remove-text").to_string(),
                t("shell-remove"),
            ),
        };
        // the answers: no, the middle one (an install's "keep"), yes
        #[derive(Clone, Copy, PartialEq)]
        enum Answer {
            No,
            Keep,
            Yes,
        }
        let close = |answer: Answer| {
            move |this: &mut Shell,
                  _: &gpui_kit::ClickEvent,
                  _: &mut Window,
                  cx: &mut Context<Shell>| {
                this.library.update(cx, |l, cx| {
                    l.confirm_stop = None;
                    l.confirm_uninstall = None;
                    l.confirm_discard = None;
                    l.confirm_cancel = None;
                    l.confirm_start = None;
                    l.confirm_remove = None;
                    match ask {
                        _ if answer == Answer::No => {}
                        Ask::Stop => l.stop(id, cx),
                        Ask::Uninstall => l.uninstall(id, cx),
                        Ask::Discard => l.discard(id, cx),
                        Ask::CancelInstall => l.stop_work(id, answer == Answer::Yes, cx),
                        Ask::Start => l.launch(id, cx),
                        Ask::Remove => l.remove(id, cx),
                    }
                    cx.notify();
                });
            }
        };
        let soft = |text: String| div().text_sm().text_color(theme::text_soft()).child(text);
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
                        // a panel's own window can be narrower
                        .max_w(gpui_kit::relative(0.94))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .rounded_2xl()
                        .bg(theme::flyout())
                        .border_1()
                        .border_color(theme::edge())
                        .shadow_lg()
                        .child(div().text_lg().font_weight(FontWeight::BOLD).child(title))
                        .child(soft(text))
                        .children(rest.map(|r| {
                            if !r.shared_with.is_empty() {
                                let games = r.shared_with.join(", ");
                                return soft(tf("shell-prefix-shared", &[("games", games.into())]));
                            }
                            let size = crate::data::size(r.size_bytes);
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    controls::checkbox("confirm-prefix")
                                        .label(tf("shell-delete-prefix", &[("size", size.into())]))
                                        .checked(rest_goes)
                                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                                            let on = *on;
                                            this.library.update(cx, |l, cx| {
                                                l.rest_goes = on;
                                                cx.notify();
                                            });
                                        })),
                                )
                                .child(soft(t("shell-delete-prefix-text").to_string()).pl_6())
                        }))
                        .when_some(own, |d, only| {
                            let entry = div().flex().flex_col().gap_1().child(
                                controls::checkbox("confirm-entry")
                                    .label(t("shell-remove-too"))
                                    .checked(entry_goes)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        let on = *on;
                                        this.library.update(cx, |l, cx| {
                                            l.entry_goes = on;
                                            cx.notify();
                                        });
                                    })),
                            );
                            d.child(entry.when(only, |d| {
                                d.child(soft(t("shell-remove-too-text").to_string()).pl_6())
                            }))
                        })
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    controls::button("confirm-cancel")
                                        .ghost()
                                        .label(match ask {
                                            Ask::CancelInstall => t("shell-dont-stop"),
                                            _ => t("shell-cancel"),
                                        })
                                        .on_click(cx.listener(close(Answer::No))),
                                )
                                .when(ask == Ask::CancelInstall, |d| {
                                    d.child(
                                        controls::button("confirm-keep")
                                            .outline()
                                            .label(t("shell-cancel-install-keep"))
                                            .on_click(cx.listener(close(Answer::Keep))),
                                    )
                                })
                                .child(
                                    controls::button("confirm-ok")
                                        .map(|b| match ask {
                                            Ask::Start => b.primary(),
                                            _ => controls::danger(b),
                                        })
                                        .label(yes)
                                        .on_click(cx.listener(close(Answer::Yes))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The oldest install question: a game's license, its text, Accept or Decline.
    fn question(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::ButtonVariants as _;
        use gpui_kit::component::scroll::ScrollableElement as _;
        let q = self.asks.read(cx).questions.front()?.clone();
        let text = if q.text.trim().is_empty() {
            tf("shell-license-unread", &[("url", q.url.as_str().into())])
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
                        .child(div().text_sm().text_color(theme::text_soft()).child(tf(
                            "shell-license-asks",
                            &[("game", q.game.as_str().into())],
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
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(theme::text()))
                                        .child(controls::line("url", q.url.clone()))
                                        .on_click(move |_, _, _| crate::pages::open(&url)),
                                )
                                .child(
                                    controls::button("license-decline")
                                        .ghost()
                                        .label(t("shell-decline"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer_question(false, cx)
                                        })),
                                )
                                .child(
                                    controls::button("license-accept")
                                        .primary()
                                        .label(t("shell-accept"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer_question(true, cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn answer(&mut self, allow: bool, cx: &mut Context<Self>) {
        if let Some(p) = self.asks.update(cx, |a, _| a.approvals.pop_front()) {
            p.answer(allow);
        }
    }

    /// The oldest AI request, as a dialog over everything.
    fn approval(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::component::button::ButtonVariants as _;
        let asks = self.asks.read(cx);
        let request = asks.approvals.front()?.request.clone();
        let waiting = asks.approvals.len() - 1;
        let info = &request.action;
        let lines = request.input.as_object().into_iter().flatten();
        let lines: Vec<(String, String)> = lines
            .map(|(k, v)| match v {
                serde_json::Value::String(s) => (k.clone(), s.clone()),
                other => (k.clone(), other.to_string()),
            })
            .collect();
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
                                .child(t("shell-ai-request")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(info.summary.clone()),
                                )
                                .child(
                                    div()
                                        .font_family(theme::mono_font())
                                        .text_xs()
                                        .text_color(theme::text_dim())
                                        .child(info.name.clone()),
                                ),
                        )
                        .when(!lines.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("ai-input")
                                    .max_h(px(280.))
                                    .overflow_y_scroll()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(theme::card())
                                    .border_1()
                                    .border_color(theme::edge())
                                    .font_family(theme::mono_font())
                                    .text_xs()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(lines.into_iter().map(|(name, value)| {
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_color(theme::text_dim())
                                                    .child(name),
                                            )
                                            .child(div().flex_1().min_w_0().child(value))
                                    })),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().text_xs().text_color(theme::text_dim()).when(
                                    waiting > 0,
                                    |d| {
                                        d.child(tf(
                                            "shell-ai-waiting",
                                            &[("count", waiting.into())],
                                        ))
                                    },
                                ))
                                .child(
                                    controls::button("ai-deny")
                                        .ghost()
                                        .label(t("shell-ai-reject"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer(false, cx);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    controls::button("ai-allow")
                                        .primary()
                                        .label(t("shell-ai-approve"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.answer(true, cx);
                                            cx.notify();
                                        })),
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

    fn rail_item(
        &self,
        item: RailItem,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = self.is_active(item);
        let focus = self
            .rail_focus
            .iter()
            .find(|(i, _)| *i == item)
            .map(|(_, f)| f.clone());
        let ringed = focus
            .as_ref()
            .is_some_and(|f| f.is_focused(window) && window.last_input_was_keyboard());
        // what downloads now: how fast, and how far it is
        let now = (item == RailItem::Downloads)
            .then(|| downloads_view::now(self.jobs.read(cx), self.links.read(cx)))
            .flatten();
        // nothing downloads: because the user paused it, or because it waits
        let stands = (item == RailItem::Downloads && now.is_none())
            .then(|| {
                let (jobs, links) = (self.jobs.read(cx), self.links.read(cx));
                match jobs.line.held {
                    true => Some(t("jobs-paused-plain")),
                    false => (!jobs.running.is_empty() || links.busy()).then(|| t("jobs-waiting")),
                }
            })
            .flatten();
        // the notifications not looked at yet
        let unread = match item {
            RailItem::Notifications => self.notices.read(cx).unread(),
            _ => 0,
        };
        let label = now
            .as_ref()
            .and_then(|n| match (n.speed, n.far) {
                (Some(speed), _) => Some(downloads_view::per_second(speed)),
                (None, Some(far)) => Some(format!("{}%", (far * 100.).floor())),
                _ => None,
            })
            .or_else(|| stands.map(str::to_string))
            .map_or_else(|| SharedString::from(item.label()), SharedString::from);
        let available = item.kind() != Kind::Unavailable;
        let entry = div()
            .id(item.id())
            .w_full()
            .py_1p5()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .rounded_lg()
            .when(active, |d| d.bg(theme::control()))
            .when(available, |d| d.cursor_pointer())
            .when(available && !active, |d| d.hover(|s| s.bg(theme::hover())))
            .when(!available, |d| d.opacity(0.4))
            .when_some(focus.filter(|_| available), |d, f| d.track_focus(&f))
            .when(ringed, |d| d.border_2().border_color(theme::accent()))
            .on_key_down(cx.listener(move |this, e: &gpui_kit::KeyDownEvent, _, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    this.open_rail(item, cx);
                    cx.stop_propagation();
                }
            }))
            .relative()
            .when(unread > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(38.))
                        .h(px(16.))
                        .min_w(px(16.))
                        .px_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme::accent())
                        .text_color(theme::on_accent())
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(unread.to_string()),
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
                        theme::text_soft()
                    })
                    .whitespace_nowrap()
                    .child(label),
            )
            .children(now.map(|n| {
                div()
                    .absolute()
                    .bottom(px(1.))
                    .left(px(12.))
                    .right(px(12.))
                    .child(downloads_view::bar(
                        n.far.unwrap_or(0.),
                        3.,
                        theme::accent(),
                    ))
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.open_rail(item, cx)));
        let entry = help::hover(entry, self.rail_tip(item, stands.is_some(), unread, cx));
        match available {
            true => self.rail_menu(item, entry, cx),
            // what isn't built yet offers nothing
            false => entry.into_any_element(),
        }
    }

    /// A rail item's tip; under its name, what there is to know now: how many notifications are new,
    /// why the downloads wait (`stands`).
    fn rail_tip(
        &self,
        item: RailItem,
        stands: bool,
        unread: usize,
        cx: &Context<Self>,
    ) -> SharedString {
        let news = if unread > 0 {
            Some(tf("shell-tip-alerts-new", &[("count", unread.into())]))
        } else if stands {
            let (jobs, links) = (self.jobs.read(cx), self.links.read(cx));
            (jobs.running.iter().map(|j| j.why_words()))
                .find(|why| !why.is_empty())
                .or_else(|| jobs::wait_words(&links.wait))
                .or_else(|| links.waits.clone())
        } else {
            None
        };
        match (news, item.tip().lines().next()) {
            (Some(news), Some(name)) => format!("{name}\n{news}").into(),
            _ => item.tip().into(),
        }
    }

    /// A rail item's right-click menu: what a click does, then what else its page or panel offers.
    fn rail_menu(
        &self,
        item: RailItem,
        entry: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shell = cx.entity().downgrade();
        let shown = self.is_active(item) && matches!(item.kind(), Kind::Panel(_));
        let held = self.jobs.read(cx).line.held;
        let going = !self.jobs.read(cx).running.is_empty() || self.links.read(cx).busy();
        let engine = self.library.read(cx).engine().clone();
        menus::context(entry, move |menu, window, cx| {
            // a menu item that does something with the window's frame
            let with = {
                let shell = shell.clone();
                move |icon: Icon, words: &'static str, run: RailAct| {
                    let shell = shell.clone();
                    line(icon, words, false).on_click(move |_, window, cx| {
                        shell.update(cx, |s, cx| run(s, window, cx)).ok();
                    })
                }
            };
            let mut menu = menu.item(with(
                item.icon(),
                t("shell-menu-open"),
                Box::new(move |s, _, cx| s.show(item, cx)),
            ));
            if let Kind::Panel(p) = item.kind() {
                menu = menu.item(with(
                    Icon::new(Lucide::ExternalLink),
                    t("prefs-panel-pop-out"),
                    Box::new(move |s, _, cx| match p {
                        Panel::Settings => s.pop_out_settings(cx),
                        p => s.pop_out_panel(p, cx),
                    }),
                ));
            }
            if shown {
                menu = menu.item(with(
                    Icon::new(Lucide::X),
                    t("shell-menu-close"),
                    Box::new(|s, _, cx| s.close_panel(cx)),
                ));
            }
            match item {
                RailItem::Library => menu
                    .item(PopupMenuItem::separator())
                    .item(with(
                        Icon::new(Lucide::RefreshCw),
                        t("palette-refresh"),
                        Box::new(|s, window, cx| s.reload(&keys::Reload, window, cx)),
                    ))
                    .item(with(
                        Icon::new(IconName::Plus),
                        t("palette-add-game"),
                        Box::new(|s, window, cx| s.add_game(None, window, cx)),
                    ))
                    .item(with(
                        Icon::new(Lucide::KeyRound),
                        t("redeem-title"),
                        Box::new(|s, window, cx| s.redeem(window, cx)),
                    )),
                RailItem::Store => menu.item(PopupMenuItem::separator()).item(with(
                    Icon::new(Lucide::KeyRound),
                    t("redeem-title"),
                    Box::new(|s, window, cx| s.redeem(window, cx)),
                )),
                RailItem::Downloads if held || going => {
                    let (icon, words, action) = match held {
                        true => (
                            Icon::new(IconName::Play),
                            t("shell-menu-resume-all"),
                            "downloads.resume",
                        ),
                        false => (
                            Icon::new(IconName::Pause),
                            t("shell-menu-pause-all"),
                            "downloads.pause",
                        ),
                    };
                    let engine = engine.clone();
                    menu.item(PopupMenuItem::separator())
                        .item(line(icon, words, false).on_click(move |_, _, cx| {
                            crate::downloads::act(&engine, action, serde_json::json!({}), cx)
                        }))
                }
                RailItem::Settings => {
                    let shell = shell.clone();
                    menu.item(PopupMenuItem::separator()).submenu_with_icon(
                        Some(beside(Icon::new(Lucide::SlidersHorizontal))),
                        t("shell-menu-go-to"),
                        window,
                        cx,
                        move |mut menu, _, _| {
                            for tab in crate::prefs_panel::Tab::ALL {
                                let shell = shell.clone();
                                menu = menu.item(
                                    menu_item(Icon::new(tab.icon()), tab.label(), false).on_click(
                                        move |_, window, cx| {
                                            shell
                                                .update(cx, |s, cx| s.settings_tab(tab, window, cx))
                                                .ok();
                                        },
                                    ),
                                );
                            }
                            menu
                        },
                    )
                }
                _ => menu,
            }
        })
        .into_any_element()
    }

    /// Opens Settings at one of its tabs.
    fn settings_tab(
        &mut self,
        tab: crate::prefs_panel::Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::Settings);
        let prefs = self.prefs(cx);
        prefs.update(cx, |p, cx| p.show_tab(tab, window, cx));
        cx.notify();
    }

    /// What a click on a rail item does.
    fn open_rail(&mut self, item: RailItem, cx: &mut Context<Self>) {
        self.click(item);
        if self.panel == Some(Panel::Notifications) {
            self.notices.update(cx, |n, _| n.opens());
        }
        // the Clips page reads its folders again each time it opens
        if item.kind() == Kind::Page(Page::Clips)
            && let Some(clips) = &self.clips
        {
            clips.update(cx, |c, cx| c.reload(cx));
        }
        cx.notify();
    }

    // ---- the keys (crate::keys) ----

    fn next_focus(&mut self, _: &keys::NextFocus, window: &mut Window, cx: &mut Context<Self>) {
        self.move_focus(Window::focus_next, window, cx);
    }

    /// Moves the focus by `step`. While something stands over the window it stays in there: what's
    /// under it can't be reached.
    fn move_focus(
        &self,
        step: fn(&mut Window, &mut gpui_kit::App),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        step(window, cx);
        if !self.covered {
            return;
        }
        let first = window.focused(cx);
        while !self.over_focus.contains_focused(window, cx) {
            step(window, cx);
            // once around: nothing in there takes the focus
            if window.focused(cx) == first {
                break;
            }
        }
    }

    fn previous_focus(
        &mut self,
        _: &keys::PreviousFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_focus(Window::focus_prev, window, cx);
    }

    pub(crate) fn find_game(
        &mut self,
        _: &keys::FindGame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // the Store has a search of its own, at its top
        if let (Page::Store, Some(store)) = (self.page, &self.store) {
            store.update(cx, |s, cx| s.focus_search(window, cx));
            return;
        }
        self.page = Page::Library;
        self.library.update(cx, |l, _| {
            l.folded = false;
        });
        self.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn show(&mut self, item: RailItem, cx: &mut Context<Self>) {
        match item.kind() {
            // a panel that's open stays open
            Kind::Panel(p) if self.panel == Some(p) => {}
            _ => self.open_rail(item, cx),
        }
    }

    /// Escape: closes what's on top, one thing at a time. An AI's request and a license wait for
    /// an answer.
    fn close_top(&mut self, _: &keys::CloseTop, window: &mut Window, cx: &mut Context<Self>) {
        let confirming = {
            let l = self.library.read(cx);
            l.confirm_stop.is_some()
                || l.confirm_uninstall.is_some()
                || l.confirm_discard.is_some()
                || l.confirm_cancel.is_some()
                || l.confirm_start.is_some()
                || l.confirm_remove.is_some()
                || l.choice.is_some()
        };
        if self.library.read(cx).reading.is_some() {
            self.library.update(cx, |l, cx| {
                l.reading = None;
                cx.notify();
            });
        } else if self.library.read(cx).lightbox.is_some() {
            self.library.update(cx, |l, cx| {
                l.lightbox = None;
                cx.notify();
            });
        } else if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.dialog.is_some() {
            self.dialog = None;
        } else if confirming {
            self.library.update(cx, |l, cx| {
                l.confirm_stop = None;
                l.confirm_uninstall = None;
                l.confirm_discard = None;
                l.confirm_cancel = None;
                l.confirm_start = None;
                l.confirm_remove = None;
                l.choice = None;
                cx.notify();
            });
        } else if self.panel.is_some() {
            self.panel = None;
            self.prefs = None;
            self.game_settings = None;
        } else if self.page == Page::Library && !self.library.read(cx).search.is_empty() {
            // (what has the focus keeps it: the search box, or the games)
            self.clear_search(window, cx);
            return;
        } else {
            return;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn reload(&mut self, _: &keys::Reload, _: &mut Window, cx: &mut Context<Self>) {
        self.library.update(cx, |l, cx| l.ask_again(cx));
    }

    /// Empties the search box over the games.
    pub(crate) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.library.update(cx, |l, cx| {
            l.look_for(String::new());
            cx.notify();
        });
    }

    /// The arrows, Home and End in the games.
    /// Plays a trailer of the selected game where its picture is, in the media.
    pub(crate) fn play_trailer(
        &mut self,
        game: i64,
        item: usize,
        trailer: usize,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .library
            .read(cx)
            .details
            .get(&game)
            .and_then(|d| d.as_ref())
            .and_then(|d| d.trailers.get(trailer))
            .cloned();
        let Some(t) = found else { return };
        if let Some(page) = &t.youtube
            && !crate::video::supported()
        {
            pages::open(page);
            return;
        }
        let still = t.thumbnail.filter(|p| !p.starts_with("http"));
        let state = match t.youtube {
            Some(_) => watch::State::Asking,
            None => self.trailer_player(t.stream, still.clone(), cx),
        };
        self.trailer = Some(Trailer {
            game,
            item,
            state,
            ratio: None,
            still,
            youtube: t.youtube,
            retried: false,
        });
        self.ask_trailer(false, cx);
        cx.notify();
    }

    /// Asks what to play for the trailer, when it's on YouTube (`fresh`: not from the cache). The
    /// media waits meanwhile.
    fn ask_trailer(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(page) = self.trailer.as_ref().and_then(|t| t.youtube.clone()) else {
            return;
        };
        self.library.update(cx, |l, _| l.media_playing = true);
        let engine = self.library.read(cx).engine().clone();
        let input = serde_json::json!({ "url": page, "fresh": fresh });
        crate::data::call(
            &engine,
            "videos.stream",
            input,
            cx,
            move |this: &mut Shell, result: Result<ludrift_core::VideoStream, String>, cx| {
                // another item, game or page meanwhile
                let asked = this.trailer.as_ref().filter(|t| {
                    t.youtube.as_ref() == Some(&page) && matches!(t.state, watch::State::Asking)
                });
                let Some(still) = asked.map(|t| t.still.clone()) else {
                    return;
                };
                let state = match result {
                    Ok(stream) => this.trailer_player(stream.url, still, cx),
                    Err(why) => {
                        this.library.update(cx, |l, _| l.media_playing = false);
                        watch::State::Failed(why)
                    }
                };
                if let Some(t) = &mut this.trailer {
                    t.state = state;
                }
                cx.notify();
            },
        );
    }

    /// A trailer's player, playing.
    fn trailer_player(
        &mut self,
        stream: String,
        still: Option<String>,
        cx: &mut Context<Self>,
    ) -> watch::State {
        let mut setup = VideoSetup::trailer();
        if let Some(still) = still {
            setup = setup.with_poster(still);
        }
        let view = cx.new(|cx| VideoView::new(stream, setup, cx));
        view.update(cx, |v, cx| v.play(cx));
        let events = cx.subscribe(&view, |this, _, e: &VideoEvent, cx| match e {
            VideoEvent::Playing(on) => {
                let on = *on;
                this.library.update(cx, |l, _| l.media_playing = on);
            }
            VideoEvent::Ended => {
                // the media moves on again from here
                this.library.update(cx, |l, _| {
                    l.media_playing = false;
                    l.media_moved = std::time::Instant::now();
                });
            }
            VideoEvent::Aspect(a) => {
                if let Some(t) = &mut this.trailer {
                    t.ratio = Some(*a);
                }
                cx.notify();
            }
            VideoEvent::Failed(why) => {
                this.library.update(cx, |l, _| l.media_playing = false);
                // (the view itself says why a store's can't play)
                let Some(t) = this.trailer.as_mut().filter(|t| t.youtube.is_some()) else {
                    return;
                };
                if t.retried {
                    t.state = watch::State::Failed(why.clone());
                } else {
                    // YouTube's addresses ran out or follow another connection: fresh ones
                    t.retried = true;
                    t.state = watch::State::Asking;
                    this.ask_trailer(true, cx);
                }
                cx.notify();
            }
        });
        watch::State::Playing {
            view,
            _events: events,
        }
    }

    /// A trailer stops when its item isn't shown any more (another item, game or page); the
    /// Store's clips stop when it isn't shown.
    fn settle_trailer(&mut self, cx: &mut Context<Self>) {
        let l = self.library.read(cx);
        let here = (l.current(), l.screenshot);
        let gone = self.trailer.as_ref().is_some_and(|t| {
            !matches!(self.page, Page::Library | Page::Store)
                || here != (Some(t.game), t.item)
                || l.lightbox.is_some()
        });
        if gone {
            self.trailer = None;
            self.library.update(cx, |l, _| l.media_playing = false);
        }
    }

    /// The media item shown over the window, with the keys on it.
    fn lightbox_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        let view = crate::watch::overlay(self, cx)
            .or_else(|| pages::news_reader(self, cx))
            .or_else(|| pages::lightbox(self, cx))?;
        if !self.lightbox_focus.contains_focused(window, cx) {
            self.lightbox_focus.focus(window, cx);
        }
        Some(view)
    }

    pub(crate) fn move_in_games(&mut self, key: keys::Move, cx: &mut Context<Self>) {
        let rows = self.game_rows.borrow().clone();
        let selected = self.library.read(cx).selected;
        let lens: Vec<usize> = rows
            .iter()
            .map(|r| match r {
                crate::data::Row::Games(ids) => ids.len(),
                crate::data::Row::Heading { .. } => 0,
            })
            .collect();
        // a game in two stores can be in two rows: the one last chosen in, or the nearest to it
        let last = self.library.read(cx).row.get();
        let at = selected.and_then(|s| {
            rows.iter()
                .enumerate()
                .filter_map(|(r, row)| match row {
                    crate::data::Row::Games(ids) => {
                        ids.iter().position(|i| *i == s).map(|c| (r, c))
                    }
                    crate::data::Row::Heading { .. } => None,
                })
                .min_by_key(|(r, _)| r.abs_diff(last))
        });
        let Some((r, c)) = keys::step(&lens, at, key) else {
            return;
        };
        let crate::data::Row::Games(ids) = &rows[r] else {
            return;
        };
        let id = ids[c];
        self.library.update(cx, |l, cx| {
            l.row.set(r);
            l.select(id, cx);
        });
        self.games_list.scroll_to_reveal_item(r);
        cx.notify();
    }

    /// Enter in the games: to the selected game's Play button.
    pub(crate) fn go_to_play(
        &mut self,
        _: &keys::ToPlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let grid = self.library.read(cx).layout == crate::data::Layout::Grid;
        if grid {
            // the details, where Play is, aren't shown in Grid
            self.library.update(cx, |l, cx| {
                l.layout = crate::data::Layout::Covers;
                cx.notify();
            });
        }
        window.focus(&self.play_focus, cx);
        cx.notify();
    }

    /// What the window of Downloads, Stats or Alerts holds: over the page, or (`popped`) in a window of
    /// its own.
    pub(crate) fn panel_element(
        &mut self,
        p: Panel,
        popped: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        match p {
            Panel::Notifications => Some(self.notifications_panel(popped, cx).into_any_element()),
            Panel::Downloads => Some(self.downloads_window(popped, window, cx)),
            Panel::Stats => {
                let bar = float::Bar::new(p, Lucide::ChartColumn, panels::title(p), popped).draw(
                    cx.listener(move |this, _, _, cx| this.pop_out_panel(p, cx)),
                    cx.listener(|this, _, _, cx| this.close_panel(cx)),
                    cx,
                );
                Some(
                    float::filled(
                        popped,
                        bar,
                        panels::nothing(Lucide::ChartColumn, t("panels-stats-soon")),
                    )
                    .into_any_element(),
                )
            }
            Panel::Game | Panel::Settings => None,
        }
    }

    /// Closes the window over the page.
    pub(crate) fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.panel = None;
        self.prefs = None;
        self.game_settings = None;
        cx.notify();
    }

    /// Puts Downloads, Stats or Alerts in a window of its own.
    pub fn pop_out_panel(&mut self, p: Panel, cx: &mut Context<Self>) {
        use gpui_kit::{TitlebarOptions, WindowOptions, size};
        if p == Panel::Notifications && self.panel != Some(p) {
            self.notices.update(cx, |n, _| n.opens());
        }
        self.panel = None;
        cx.notify();
        let shell = cx.entity().downgrade();
        let (jobs, links, notices, library) = (
            self.jobs.clone(),
            self.links.clone(),
            self.notices.clone(),
            self.library.clone(),
        );
        let bounds = gpui_kit::Bounds::centered(None, size(px(460.), px(620.)), cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("Ludrift · {}", crate::panels::title(p)).into()),
                    ..Default::default()
                }),
                app_id: Some("ludrift".into()),
                window_min_size: Some(size(px(360.), px(300.))),
                ..Default::default()
            },
            cx,
            move |_, cx| {
                cx.new(|cx| {
                    crate::panel_window::PanelWindow::new(
                        shell,
                        p,
                        (jobs, links, notices, library),
                        cx,
                    )
                })
            },
        )
        .detach();
    }

    /// Ludrift's notifications, newest first: each opens its game; Clear empties the list. Looking at
    /// them marks them read.
    fn notifications_panel(
        &mut self,
        popped: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let notices = self.notices.clone();
        if notices.read(cx).unread() > 0 {
            // after this frame: the dot on the rail goes
            let n = notices.clone();
            cx.defer(move |cx| n.update(cx, |n, cx| n.mark_read(cx)));
        }
        let empty = notices.read(cx).kept().next().is_none();
        let clearer = notices.clone();
        let bar = float::Bar::new(
            Panel::Notifications,
            Lucide::Bell,
            panels::title(Panel::Notifications),
            popped,
        )
        .extra((!empty).then(|| {
            controls::button("notices-clear")
                .ghost()
                .small()
                .label(t("notices-clear"))
                .on_click(move |_, _, cx| clearer.update(cx, |n, cx| n.clear(cx)))
                .into_any_element()
        }))
        .draw(
            cx.listener(|this, _, _, cx| this.pop_out_panel(Panel::Notifications, cx)),
            cx.listener(|this, _, _, cx| this.close_panel(cx)),
            cx,
        );
        still(&mut self.still_notices, || {
            notices.read(cx).kept().cloned().collect()
        });
        let still = self.still_notices.as_deref();
        float::filled(popped, bar, crate::notices::panel(&notices, still, cx))
    }

    fn rail(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let top: Vec<_> = RAIL_TOP
            .iter()
            .map(|&i| self.rail_item(i, window, cx))
            .collect();
        let bottom: Vec<_> = RAIL_BOTTOM
            .iter()
            .map(|&i| self.rail_item(i, window, cx))
            .collect();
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
        // the Store's game page is drawn as the library's: its data comes as a library game's
        let store_game = match (&self.page, &self.store) {
            (Page::Store, Some(store)) => store
                .read(cx)
                .game_shown()
                .and_then(|item| crate::data::store_id(&item).map(|id| (id, item))),
            _ => None,
        };
        let shown = store_game
            .as_ref()
            .map(|(id, item)| (*id, item.name.clone()));
        if self.library.read(cx).store_game != shown {
            // another game: its page from the top
            self.store_scroll
                .set_offset(gpui_kit::point(px(0.), px(0.)));
            self.library
                .update(cx, |l, cx| l.show_store_game(shown, cx));
        }
        self.settle_trailer(cx);
        // drawn first: what's under them waits
        self.clip_players.borrow_mut().covered = false;
        let over = [
            self.lightbox_view(window, cx),
            self.palette_view(cx),
            self.setup_view(window, cx),
            self.confirm(cx),
            crate::libraries::question(self, cx),
            self.dialog
                .as_ref()
                .map(|(d, _)| d.clone().into_any_element()),
            self.question(cx),
            self.approval(cx),
        ];
        let mut over: Vec<_> = over.into_iter().flatten().collect();
        let top = over.pop();
        self.covered = top.is_some();
        self.clip_players.borrow_mut().covered = self.covered;
        let page = match self.page {
            Page::Library => pages::library(self, window, cx).into_any_element(),
            Page::Store => match store_game {
                Some((id, item)) => {
                    let store = self.store_page(window, cx);
                    crate::store_game::page(self, &store, &item, id, window, cx)
                }
                None => self.store_page(window, cx).into_any_element(),
            },
            Page::Clips => {
                let engine = self.library.read(cx).engine().clone();
                self.clips
                    .get_or_insert_with(|| cx.new(|cx| crate::clips::ClipsPage::new(engine, cx)))
                    .clone()
                    .into_any_element()
            }
        };
        self.clip_players.borrow_mut().sweep();
        let held = match self.panel {
            Some(Panel::Game) => self.game_settings(cx).map(|p| p.into_any_element()),
            Some(Panel::Settings) => Some(self.prefs(cx).into_any_element()),
            Some(p) => self.panel_element(p, false, window, cx),
            None => None,
        };
        let panel = self
            .panel
            .zip(held)
            .map(|(p, held)| float::window(p, held, window, cx).into_any_element());
        let root =
            div()
                .track_focus(&self.focus)
                .key_context(keys::SHELL)
                .on_action(cx.listener(Self::toggle_palette))
                .on_action(cx.listener(Self::next_focus))
                .on_action(cx.listener(Self::previous_focus))
                .on_action(cx.listener(Self::find_game))
                .on_action(cx.listener(Self::close_top))
                .on_action(cx.listener(Self::reload))
                .on_action(cx.listener(|this, _: &keys::ShowLibrary, _, cx| {
                    this.show(RailItem::Library, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &keys::ShowStore, _, cx| this.show(RailItem::Store, cx)),
                )
                .on_action(cx.listener(|this, _: &keys::ShowSettings, _, cx| {
                    this.show(RailItem::Settings, cx)
                }))
                .on_action(cx.listener(|this, _: &keys::ShowDownloads, _, cx| {
                    this.show(RailItem::Downloads, cx)
                }))
                // a program or an installer dropped on the window is a game to add
                .on_drop(
                    cx.listener(|this, dropped: &gpui_kit::ExternalPaths, window, cx| {
                        if let Some(file) = dropped.paths().first() {
                            this.add_game(Some(file.clone()), window, cx);
                        }
                    }),
                )
                .size_full()
                .relative()
                .flex()
                .gap_2()
                .p_2()
                .bg(theme::ground())
                .font_family(theme::ui_font())
                .text_color(theme::text())
                .child(self.rail(window, cx))
                .child(div().flex_1().min_w_0().h_full().flex().gap_2().child(page))
                .children(panel)
                .children(over)
                .children(top.map(|top| {
                    div()
                        .absolute()
                        .inset_0()
                        .track_focus(&self.over_focus)
                        .child(top)
                }));
        float::follow(root, cx)
    }
}

/// A panel that can go into a window of its own.
trait Poppable: gpui_kit::Render {
    fn set_popped(&mut self);
}

impl Poppable for PrefsPanel {
    fn set_popped(&mut self) {
        self.popped = true;
    }
}

impl Poppable for GameSettings {
    fn set_popped(&mut self) {
        self.popped = true;
    }
}

/// Puts a panel into a window of its own (Wayland doesn't let a program say where), titled `title`.
fn pop_out<P: Poppable + 'static>(panel: Entity<P>, title: String, cx: &mut gpui_kit::App) {
    use gpui_kit::{TitlebarOptions, WindowOptions, size};
    let bounds = gpui_kit::Bounds::centered(None, size(px(900.), px(720.)), cx);
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                ..Default::default()
            }),
            app_id: Some("ludrift".into()),
            window_min_size: Some(size(px(640.), px(420.))),
            ..Default::default()
        },
        cx,
        move |_, cx| {
            panel.update(cx, |p, cx| {
                p.set_popped();
                cx.notify();
            });
            panel
        },
    )
    .detach();
}

/// Sets up the window's keys (Ctrl+K: the command palette; the rest: [`keys`]). Call once, at
/// startup.
pub fn init(cx: &mut gpui_kit::App) {
    cx.bind_keys([gpui_kit::KeyBinding::new("ctrl-k", TogglePalette, None)]);
    keys::bind(cx);
}

/// The statuses, as the status menu shows them.
fn status_labels() -> Vec<SharedString> {
    STATUSES
        .iter()
        .map(|(_, l)| SharedString::from(t(l)))
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_its_words() {
        // a message that isn't there comes back as its id
        for (key, message) in STATUSES {
            assert_ne!(t(message), message, "{key}");
        }
    }
}
