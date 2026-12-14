//! Ludrift's window program as a whole: its tray icon, its notifications, its main window, and when
//! it quits.
//!
//! Ludrift lives in the tray: its icon is there whenever it runs, and closing the window leaves it
//! there (its menu's Quit ends it). The notifications belong to the program, not to the window, so
//! they show with the window closed. A play session that has a notification and finds no Ludrift
//! running starts it windowless (`ludrift-gui --background`): that one leaves by itself once no game
//! plays, unless its window is opened. A click on the tray icon or on a toast opens the window
//! (at the toast's game); starting Ludrift again while it runs brings its window back (event
//! `window.show`). On a desktop with no tray, closing the window quits Ludrift unless a game plays.

use crate::WINDOW_SIZE;
use crate::asks::{Asked, Asks};
use crate::notices::{NoticeEvent, Notices};
use crate::shell::{self, Shell};
use crate::tray::TrayAsk;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, TitlebarOptions, WeakEntity,
    WindowBounds, WindowOptions, px, size,
};
use ludrift_core::Engine;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A program started windowless waits this long for its first notification before it may quit.
const FIRST_WAIT: Duration = Duration::from_secs(30);

/// With nothing left to do, Ludrift quits after this long.
const IDLE: Duration = Duration::from_secs(5);

/// How often the stores are asked again (new games, updates) while Ludrift runs, window open or not.
const ASK_STORES: Duration = Duration::from_secs(6 * 3600);

/// What the program keeps besides its windows.
pub struct LudriftApp {
    engine: Arc<Engine>,
    /// Ludrift's notifications: its toasts and the Alerts panel's list.
    pub notices: Entity<Notices>,
    /// What waits for the user's answer (AI changes, licenses to accept).
    pub asks: Entity<Asks>,
    /// The main window, while it's open.
    main: Option<(AnyWindowHandle, WeakEntity<Shell>)>,
    started: Instant,
    /// The tray icon, while it's up.
    tray: Option<Box<dyn std::any::Any>>,
    /// Ludrift stays (in the tray) until Quit: it was opened, not started for a notification alone.
    stays: bool,
}

impl Global for LudriftApp {}

/// What arrives for the program from its engine (on the engine's threads), until it takes it up.
pub struct Inbox(std::sync::mpsc::Receiver<Arrived>);

/// Listens to the engine for the program: call before the engine is served to other processes, so
/// a notification that started the program windowless isn't missed.
pub fn listen(engine: &Engine) -> Inbox {
    crate::play::listen(engine);
    let (sent, arrived) = std::sync::mpsc::channel::<Arrived>();
    let to_notices = std::sync::Mutex::new(sent.clone());
    engine.subscribe(ludrift_core::Notification::TOPIC, move |e| {
        if let Ok(n) = serde_json::from_value(e.data.clone()) {
            let _ = to_notices.lock().map(|tx| tx.send(Arrived::Note(n)));
        }
    });
    let to_window = std::sync::Mutex::new(sent);
    engine.subscribe("window.show", move |_| {
        let _ = to_window.lock().map(|tx| tx.send(Arrived::ShowWindow));
    });
    Inbox(arrived)
}

pub enum Arrived {
    Note(ludrift_core::Notification),
    ShowWindow,
}

/// Starts the program: its tray icon and notifications, then its main window unless `background`.
pub fn start(engine: Arc<Engine>, inbox: Inbox, background: bool, cx: &mut App) {
    // GPUI would quit with the last window; Ludrift decides (it stays in the tray)
    cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
    let notices =
        cx.new(|_| Notices::new(Some(ludrift_core::dirs::state().join("notifications.json"))));
    let (asked, tray_asks) = std::sync::mpsc::channel::<TrayAsk>();
    let tray = crate::tray::start(asked).map(|h| Box::new(h) as Box<dyn std::any::Any>);
    let stays = tray.is_some() && !background;
    let asks = crate::asks::follow(&engine, cx);
    cx.set_global(LudriftApp {
        engine: engine.clone(),
        notices: notices.clone(),
        asks: asks.clone(),
        main: None,
        started: Instant::now(),
        tray,
        stays,
    });
    // the engine's notifications (Steam's, told as Ludrift's), "show the window" requests and the
    // tray's clicks: the program takes them up here
    let arrived = inbox.0;
    let incoming = notices.clone();
    let stopping = engine.clone();
    cx.spawn(async move |cx| {
        let mut idle_since: Option<Instant> = None;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let new: Vec<Arrived> = arrived.try_iter().collect();
            let clicked: Vec<TrayAsk> = tray_asks.try_iter().collect();
            let quit = cx.update(|cx| {
                for a in new {
                    match a {
                        Arrived::Note(n) => incoming.update(cx, |list, cx| list.push(n, cx)),
                        Arrived::ShowWindow => show_window(None, None, cx),
                    }
                }
                let mut quit = false;
                for ask in clicked {
                    match ask {
                        TrayAsk::Show(token) => show_window(None, token, cx),
                        TrayAsk::Quit => quit = true,
                    }
                }
                (quit, done(cx))
            });
            // idle for a moment, not between two things (an install's answer on its way)
            let (quit, idle) = quit;
            idle_since = idle.then(|| idle_since.unwrap_or_else(Instant::now));
            if quit || idle_since.is_some_and(|t| t.elapsed() > IDLE) {
                log::debug!("quitting");
                end_work(&stopping, cx).await;
                cx.update(|cx| cx.quit());
                break;
            }
        }
    })
    .detach();
    let stores = engine.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(ASK_STORES).await;
            let engine = stores.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = engine.call(
                        ludrift_core::Caller::Window,
                        "library.refresh",
                        serde_json::Value::Null,
                    );
                })
                .await;
        }
    })
    .detach();
    // a question while the user isn't looking at the window: a toast, whose click opens it there
    let to_toast = notices.clone();
    cx.subscribe(&asks, move |_, asked: &Asked, cx| {
        if !looking(cx) {
            let n = ludrift_core::Notification {
                title: asked.title.clone(),
                body: asked.body.clone(),
                ..Default::default()
            };
            to_toast.update(cx, |list, cx| list.push(n, cx));
        }
    })
    .detach();
    // a click on a notification: the window, at its game
    cx.subscribe(&notices, |_, event: &NoticeEvent, cx| {
        let NoticeEvent::Open(game) = event;
        show_window(game.clone(), None, cx);
    })
    .detach();
    if !background {
        show_window(None, None, cx);
    }
}

/// Before quitting: what's being installed or updated stops, a few seconds at most, so no download
/// goes on without Ludrift. What was downloaded stays.
async fn end_work(engine: &Arc<Engine>, cx: &mut gpui_kit::AsyncApp) {
    for game in crate::play::work() {
        let _ = engine.call(
            ludrift_core::Caller::Window,
            "game.cancel",
            serde_json::json!({ "game": game }),
        );
    }
    for _ in 0..80 {
        if crate::play::work().is_empty() {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
    }
}

/// Whether the user has the main window in front of them.
fn looking(cx: &mut App) -> bool {
    let Some((window, _)) = cx
        .try_global::<LudriftApp>()
        .and_then(|a| a.main.clone())
        .filter(|(_, shell)| shell.upgrade().is_some())
    else {
        return false;
    };
    window
        .update(cx, |_, window, _| window.is_window_active())
        .unwrap_or(false)
}

/// Nothing left to do: Ludrift doesn't stay in the tray, and has no window (a toast included), no
/// game playing through it, and (started windowless) has had its time for a first notification.
fn done(cx: &App) -> bool {
    let Some(app) = cx.try_global::<LudriftApp>() else {
        return cx.windows().is_empty();
    };
    if app.stays {
        return false;
    }
    let waited = app.main.is_some() || app.started.elapsed() >= FIRST_WAIT;
    cx.windows().is_empty()
        && waited
        && app.asks.read(cx).is_empty()
        && crate::play::work().is_empty()
        && !ludrift_core::playing::anyone()
}

/// Brings the main window forward (opening it when it's closed), at `game`'s page when given; with
/// the desktop's activation `token` when it gave one (a click on the tray icon).
pub fn show_window(game: Option<String>, token: Option<String>, cx: &mut App) {
    let open = cx.try_global::<LudriftApp>().and_then(|a| {
        a.main
            .as_ref()
            .and_then(|(w, s)| s.upgrade().map(|s| (*w, s)))
    });
    log::debug!(
        "main window: {} (game {game:?}, token: {})",
        if open.is_some() { "forward" } else { "opening" },
        token.is_some()
    );
    // its window opened: Ludrift stays in the tray from now on
    if let Some(app) = cx.try_global_mut_or_none() {
        app.stays |= app.tray.is_some();
    }
    if let Some((window, shell)) = open {
        let _ = window.update(cx, |_, window, cx| {
            crate::activation::bring_forward(window, token.as_deref());
            shell.update(cx, |s, cx| s.open_from_notice(game, window, cx))
        });
        return;
    }
    let Some(engine) = cx.try_global::<LudriftApp>().map(|a| a.engine.clone()) else {
        return;
    };
    let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
    let library = shell::library_model(engine, false, cx);
    let opening = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Ludrift".into()),
                ..Default::default()
            }),
            app_id: Some("ludrift".into()),
            window_min_size: Some(size(px(960.), px(620.))),
            ..Default::default()
        },
        cx,
        move |window, cx| {
            let shell = cx.new(|cx| Shell::new(library, window, cx));
            if game.is_some() {
                shell.update(cx, |s, cx| s.open_from_notice(game, window, cx));
            }
            shell
        },
    );
    cx.spawn(async move |cx| {
        if let Ok((window, shell)) = opening.await {
            cx.update(|cx| {
                if cx.has_global::<LudriftApp>() {
                    cx.global_mut::<LudriftApp>().main = Some((window, shell.downgrade()));
                }
                cx.activate(true);
                // the desktop's token, once the new window is on screen
                if let Some(token) = token {
                    let _ = window.update(cx, |_, window, _| {
                        crate::activation::bring_forward(window, Some(&token))
                    });
                }
            });
        }
    })
    .detach();
}

trait GlobalOrNone {
    fn try_global_mut_or_none(&mut self) -> Option<&mut LudriftApp>;
}

impl GlobalOrNone for App {
    fn try_global_mut_or_none(&mut self) -> Option<&mut LudriftApp> {
        if self.has_global::<LudriftApp>() {
            Some(self.global_mut::<LudriftApp>())
        } else {
            None
        }
    }
}
