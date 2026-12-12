//! Ludrift's window program as a whole: its notifications, its main window, and when it quits.
//!
//! The notifications belong to the program, not to the window: with the window closed while a game
//! plays through Ludrift, the program stays, windowless (no tray icon), and the game's notifications
//! still show; it quits once no game plays. A play session that has a notification and finds no
//! Ludrift running starts it windowless (`ludrift-gui --background`). A click on a toast with no
//! window open opens the window at the game; starting Ludrift again while it runs windowless brings
//! its window back (event `window.show`).

use crate::WINDOW_SIZE;
use crate::notices::{NoticeEvent, Notices};
use crate::shell::{self, Shell};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, TitlebarOptions, WeakEntity,
    WindowBounds, WindowOptions, px, size,
};
use ludrift_core::Engine;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A program started windowless waits this long for its first notification before it may quit.
const FIRST_WAIT: Duration = Duration::from_secs(30);

/// What the program keeps besides its windows.
pub struct LudriftApp {
    engine: Arc<Engine>,
    /// Ludrift's notifications: its toasts and the Alerts panel's list.
    pub notices: Entity<Notices>,
    /// The main window, while it's open.
    main: Option<(AnyWindowHandle, WeakEntity<Shell>)>,
    started: Instant,
}

impl Global for LudriftApp {}

/// What arrives for the program from its engine (on the engine's threads), until it takes it up.
pub struct Inbox(std::sync::mpsc::Receiver<Arrived>);

/// Listens to the engine for the program: call before the engine is served to other processes, so
/// a notification that started the program windowless isn't missed.
pub fn listen(engine: &Engine) -> Inbox {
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

/// Starts the program: its notifications, then its main window unless `background`.
pub fn start(engine: Arc<Engine>, inbox: Inbox, background: bool, cx: &mut App) {
    // GPUI would quit with the last window; Ludrift decides (it stays while a game plays)
    cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
    let notices =
        cx.new(|_| Notices::new(Some(ludrift_core::dirs::state().join("notifications.json"))));
    cx.set_global(LudriftApp {
        engine: engine.clone(),
        notices: notices.clone(),
        main: None,
        started: Instant::now(),
    });
    // the engine's notifications (Steam's, told as Ludrift's) and "show the window" requests: the
    // program takes them up here
    let arrived = inbox.0;
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let new: Vec<Arrived> = arrived.try_iter().collect();
            let quit = cx.update(|cx| {
                for a in new {
                    match a {
                        Arrived::Note(n) => notices.update(cx, |list, cx| list.push(n, cx)),
                        Arrived::ShowWindow => show_window(None, cx),
                    }
                }
                done(cx)
            });
            if quit {
                log::debug!("no window, no game playing: quitting");
                cx.update(|cx| cx.quit());
                break;
            }
        }
    })
    .detach();
    // a click on a notification: the window, at its game
    let clicks = cx.global::<LudriftApp>().notices.clone();
    cx.subscribe(&clicks, |_, event: &NoticeEvent, cx| {
        let NoticeEvent::Open(game) = event;
        show_window(game.clone(), cx);
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if done(cx) {
            log::debug!("last window closed, no game playing: quitting");
            cx.quit();
        }
    })
    .detach();
    if !background {
        show_window(None, cx);
    }
}

pub enum Arrived {
    Note(ludrift_core::Notification),
    ShowWindow,
}

/// Nothing left to do: no window (a toast included), no game playing through Ludrift, and a
/// program started windowless has had its time for a first notification.
fn done(cx: &App) -> bool {
    let Some(app) = cx.try_global::<LudriftApp>() else {
        return cx.windows().is_empty();
    };
    let waited = app.main.is_some() || app.started.elapsed() >= FIRST_WAIT;
    cx.windows().is_empty() && waited && !ludrift_core::playing::anyone()
}

/// Brings the main window forward (opening it when it's closed), at `game`'s page when given.
pub fn show_window(game: Option<String>, cx: &mut App) {
    let open = cx.try_global::<LudriftApp>().and_then(|a| {
        a.main
            .as_ref()
            .and_then(|(w, s)| s.upgrade().map(|s| (*w, s)))
    });
    log::debug!(
        "main window: {} (game {game:?})",
        if open.is_some() { "forward" } else { "opening" }
    );
    if let Some((window, shell)) = open {
        let _ = window.update(cx, |_, window, cx| {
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
            });
        }
    })
    .detach();
}
