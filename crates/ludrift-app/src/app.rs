//! Ludrift's window program as a whole: its tray icon, its notifications, its main window, and when
//! it quits.
//!
//! Ludrift lives in the tray: its icon is there whenever it runs, and closing the window leaves it
//! there (its menu's Quit ends it). The notifications belong to the program, not to the window, so
//! they show with the window closed. A play session that has a notification and finds no Ludrift
//! running starts it windowless (`ludrift-gui --background`), and so does a game's entry in the
//! application menu (`--play`): that one leaves by itself once no game plays, unless its window is
//! opened. A click on the tray icon or on a toast opens the window
//! (at the toast's game); starting Ludrift again while it runs brings its window back (event
//! `window.show`). On a desktop with no tray, closing the window quits Ludrift unless a game plays.

use crate::WINDOW_SIZE;
use crate::asks::{Asked, Asks};
use crate::i18n::{t, tf};
use crate::notices::{NoticeEvent, Notices};
use crate::open::Open;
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
/// How often the library syncs with the other computers, when a sync folder is set.
const SYNC_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often the community's game profiles are downloaded again (first a minute after the start).
const PROFILES_EVERY: Duration = Duration::from_secs(12 * 3600);

/// Set to quit the program at its next moment (it restarts into a new version: the new one waits
/// for this one to end).
static QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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
    crate::downloads::listen(engine);
    let (sent, arrived) = std::sync::mpsc::channel::<Arrived>();
    let to_notices = std::sync::Mutex::new(sent.clone());
    engine.subscribe(ludrift_core::Notification::TOPIC, move |e| {
        if let Ok(n) = serde_json::from_value(e.data.clone()) {
            let _ = to_notices.lock().map(|tx| tx.send(Arrived::Note(n)));
        }
    });
    let to_window = std::sync::Mutex::new(sent);
    engine.subscribe("window.show", move |e| {
        let open = serde_json::from_value::<Option<Open>>(e.data.clone())
            .ok()
            .flatten()
            .unwrap_or_default();
        let _ = to_window
            .lock()
            .map(|tx| tx.send(Arrived::Open(open.into())));
    });
    Inbox(arrived)
}

pub enum Arrived {
    Note(ludrift_core::Notification),
    /// Started again: its window, at a game perhaps, or a game to play.
    Open(Box<Open>),
}

/// Starts the program: its tray icon and notifications, then its main window unless `background`,
/// and what it was started for. `tray`: it stays in the tray although started without its window
/// (a restart into a new version while out of sight).
pub fn start(
    engine: Arc<Engine>,
    inbox: Inbox,
    background: bool,
    tray: bool,
    open: Open,
    cx: &mut App,
) {
    // GPUI would quit with the last window; Ludrift decides (it stays in the tray)
    cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
    let notices =
        cx.new(|_| Notices::new(Some(ludrift_core::dirs::state().join("notifications.json"))));
    let (asked, tray_asks) = std::sync::mpsc::channel::<TrayAsk>();
    let stays_in_tray = tray;
    let tray = crate::tray::start(asked).map(|h| Box::new(h) as Box<dyn std::any::Any>);
    let stays = tray.is_some() && (!background || stays_in_tray);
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
                        Arrived::Open(open) => take_up(*open, cx),
                    }
                }
                let mut quit = false;
                for ask in clicked {
                    match ask {
                        TrayAsk::Show(token) => show_window(
                            Open {
                                token,
                                ..Open::default()
                            },
                            cx,
                        ),
                        TrayAsk::Quit => quit = true,
                    }
                }
                (
                    quit || QUIT.load(std::sync::atomic::Ordering::SeqCst),
                    done(cx),
                )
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
                    // what Windows games have in common is stored once, now and then
                    let _ = engine.call(
                        ludrift_core::Caller::Window,
                        "prefix.share",
                        serde_json::json!({ "if_new": true }),
                    );
                })
                .await;
        }
    })
    .detach();
    // the library and the other computers, through the sync folder: soon after the start, then now and
    // then (nothing happens without a folder)
    let syncing = engine.clone();
    cx.spawn(async move |cx| {
        let mut wait = Duration::from_secs(20);
        loop {
            cx.background_executor().timer(wait).await;
            wait = SYNC_EVERY;
            let engine = syncing.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = engine.call(
                        ludrift_core::Caller::Window,
                        "sync.now",
                        serde_json::Value::Null,
                    ) {
                        log::warn!("sync: {e}");
                    }
                })
                .await;
        }
    })
    .detach();
    // the community's game profiles: a minute after the start, then twice a day (never while a game
    // starts: launches don't wait for this). Updates that wait for the user get a notification.
    let profiles = engine.clone();
    let told = notices.clone();
    cx.spawn(async move |cx| {
        let mut wait = Duration::from_secs(60);
        loop {
            cx.background_executor().timer(wait).await;
            wait = PROFILES_EVERY;
            let engine = profiles.clone();
            let got = cx
                .background_executor()
                .spawn(async move {
                    engine.call(
                        ludrift_core::Caller::Window,
                        "profiles.update",
                        serde_json::Value::Null,
                    )
                })
                .await;
            let waiting: Vec<String> = match got {
                Ok(v) if v["taken"] == false => v["updates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|n| n.as_str().map(String::from))
                    .collect(),
                Ok(_) => Vec::new(),
                Err(e) => {
                    log::info!("profiles: {e}");
                    Vec::new()
                }
            };
            if !waiting.is_empty() {
                let n = ludrift_core::Notification {
                    title: t("app-profile-updates").into(),
                    body: tf(
                        "app-profile-updates-body",
                        &[("names", waiting.join(", ").into())],
                    ),
                    ..Default::default()
                };
                let told = told.clone();
                cx.update(|cx| told.update(cx, |list, cx| list.push(n, cx)));
            }
        }
    })
    .detach();
    // Ludrift's own updates: a look a few minutes after the start, then every few hours. A ready
    // version gets one notification, and Ludrift restarts into it once it's in the tray with
    // nothing going on.
    let updating = engine.clone();
    let told_update = notices.clone();
    cx.spawn(async move |cx| {
        let mut wait = crate::updates::first();
        let mut told: Option<String> = None;
        loop {
            cx.background_executor().timer(wait).await;
            wait = crate::updates::EVERY;
            let engine = updating.clone();
            let found = cx
                .background_executor()
                .spawn(async move { crate::updates::look(&engine) })
                .await;
            let news = match (&found.ready, &found.out) {
                (Some((v, _)), _) => Some((v.clone(), "app-update-ready", "app-update-ready-body")),
                (None, Some(v)) => Some((v.clone(), "app-update-out", "app-update-out-body")),
                _ => None,
            };
            if let Some((version, title, body)) = news
                && told.as_deref() != Some(&version)
            {
                let n = ludrift_core::Notification {
                    title: tf(title, &[("version", version.clone().into())]),
                    body: t(body).into(),
                    ..Default::default()
                };
                told = Some(version);
                let told_update = told_update.clone();
                cx.update(|cx| told_update.update(cx, |list, cx| list.push(n, cx)));
            }
            let by_itself = !crate::updates::RESTARTED.load(std::sync::atomic::Ordering::SeqCst);
            if let Some((_, program)) = found.ready.filter(|_| by_itself) {
                // once Ludrift can restart into it out of sight (its notification seen first)
                loop {
                    cx.background_executor()
                        .timer(crate::updates::RESTART_LOOK)
                        .await;
                    if cx.update(|cx| out_of_sight_and_idle(cx)) {
                        cx.update(|cx| restart(&program, true, cx));
                        break;
                    }
                }
            }
        }
    })
    .detach();
    // Proton builds with Auto-update on: a few times a day
    crate::proton_updates::start(&engine, notices.clone(), cx);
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
        show_window(Open::game(game.clone()), cx);
    })
    .detach();
    follow_library(&engine, cx);
    go_on(&engine);
    // a game that ended badly can have left the mouse slow
    let mouse = engine.clone();
    std::thread::spawn(move || {
        let nothing = serde_json::Value::Null;
        let _ = mouse.call(ludrift_core::Caller::Window, "mouse.restore", nothing);
    });
    // Ludrift's own downloads are worked on here for as long as it runs
    let downloads = engine.clone();
    std::thread::spawn(move || {
        loop {
            // another Ludrift (a command in the terminal) may be at it: after it
            match downloads.call(
                ludrift_core::Caller::Window,
                "downloads.host",
                serde_json::Value::Null,
            ) {
                Ok(v) if v["worked"] == false => std::thread::sleep(Duration::from_secs(3)),
                _ => break,
            }
        }
    });
    if !background || open.play.is_some() {
        take_up(open, cx);
    }
}

/// What Ludrift was started (again) for: the game to play, else its window.
fn take_up(open: Open, cx: &mut App) {
    match open.play.clone() {
        Some(game) => play(game, cx),
        None => show_window(open, cx),
    }
}

/// Starts a game from outside the window (its entry in the application menu). A toast says so at
/// once, as it can take a while to appear; one that can't start is told with why.
fn play(game: String, cx: &mut App) {
    let Some((engine, notices)) = cx
        .try_global::<LudriftApp>()
        .map(|a| (a.engine.clone(), a.notices.clone()))
    else {
        return;
    };
    cx.spawn(async move |cx| {
        let asked = serde_json::json!({ "game": game });
        let started = cx
            .background_executor()
            .spawn(async move { engine.call(ludrift_core::Caller::Window, "game.launch", asked) })
            .await;
        cx.update(|cx| {
            notices.update(cx, |list, cx| match started {
                Ok(v) => list.say(
                    ludrift_core::Notification {
                        title: v["game"].as_str().unwrap_or("Ludrift").to_string(),
                        body: t("app-starting").into(),
                        game: Some(game),
                        ..Default::default()
                    },
                    cx,
                ),
                Err(e) => list.push(
                    ludrift_core::Notification {
                        title: t("app-not-started").into(),
                        body: e.to_string(),
                        game: Some(game),
                        ..Default::default()
                    },
                    cx,
                ),
            })
        });
    })
    .detach();
}

/// Keeps the application menu in step with the library: at the start, and when games come and go.
fn follow_library(engine: &Arc<Engine>, cx: &mut App) {
    let (changed, changes) = std::sync::mpsc::channel::<()>();
    let _ = changed.send(());
    let changed = std::sync::Mutex::new(changed);
    engine.subscribe("library.changed", move |_| {
        let _ = changed.lock().map(|tx| tx.send(()));
    });
    let engine = engine.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            // many changes in a row are one
            if changes.try_iter().count() == 0 {
                continue;
            }
            let engine = engine.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = engine.call(
                        ludrift_core::Caller::Window,
                        "shortcuts.sync",
                        serde_json::Value::Null,
                    ) {
                        log::warn!("the application menu: {e}");
                    }
                })
                .await;
        }
    })
    .detach();
}

/// What was in the line of downloads when Ludrift was closed goes on, in the same order; what the user
/// had paused stays so.
fn go_on(engine: &Arc<Engine>) {
    use ludrift_core::line;
    for place in line::keep() {
        // links have a list of their own, that says so
        let Some((action, input)) = place.again else {
            continue;
        };
        if !matches!(
            action.as_str(),
            "game.install" | "game.update" | "game.repair" | "game.ahead" | "versions.switch"
        ) {
            line::leave(place.item);
            continue;
        }
        let engine = engine.clone();
        std::thread::spawn(move || {
            if let Err(e) = engine.call(ludrift_core::Caller::Window, &action, input) {
                log::warn!("{}: {e}", place.name);
            }
            // it never came to stand in the line: it doesn't hold the others up
            line::leave(place.item);
            line::tell(&engine);
        });
    }
}

/// Before quitting: what's being installed or updated stops, a few seconds at most, so no download
/// goes on without Ludrift. What was downloaded stays, and goes on at the next start.
async fn end_work(engine: &Arc<Engine>, cx: &mut gpui_kit::AsyncApp) {
    ludrift_core::line::settle();
    let downloads = engine.clone();
    cx.background_executor()
        .spawn(async move {
            let _ = downloads.call(
                ludrift_core::Caller::Window,
                "downloads.leave",
                serde_json::Value::Null,
            );
        })
        .await;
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
        && !crate::play::busy()
        && !crate::downloads::active()
        && !ludrift_core::playing::anyone()
}

/// Ludrift is in the tray, out of sight, with nothing going on: no window (a toast included), no
/// question waiting, no work, no game playing. Only then does it restart by itself into a new
/// version. A Ludrift that doesn't stay in the tray quits by itself instead.
fn out_of_sight_and_idle(cx: &App) -> bool {
    let Some(app) = cx.try_global::<LudriftApp>() else {
        return false;
    };
    app.stays
        && cx.windows().is_empty()
        && app.asks.read(cx).is_empty()
        && !crate::play::busy()
        && !crate::downloads::active()
        && !ludrift_core::playing::anyone()
}

/// Restarts Ludrift into the version that's ready: `program`, its window program, starts once this
/// one has quit (`tray`: in the tray, without its window). What's being installed stops, as at any
/// quit; what was downloaded stays.
pub fn restart(program: &std::path::Path, tray: bool, _cx: &mut App) {
    if crate::updates::start_after_this(program, tray) {
        QUIT.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Brings the main window forward (opening it when it's closed), at a game's page when asked; with
/// the desktop's activation token when it gave one (a click on the tray icon).
pub fn show_window(at: Open, cx: &mut App) {
    let token = at.token.clone();
    let open = cx.try_global::<LudriftApp>().and_then(|a| {
        a.main
            .as_ref()
            .and_then(|(w, s)| s.upgrade().map(|s| (*w, s)))
    });
    log::debug!(
        "main window: {} (game {:?}, token: {})",
        if open.is_some() { "forward" } else { "opening" },
        at.game,
        token.is_some()
    );
    // its window opened: Ludrift stays in the tray from now on
    if let Some(app) = cx.try_global_mut_or_none() {
        app.stays |= app.tray.is_some();
    }
    if let Some((window, shell)) = open {
        let _ = window.update(cx, |_, window, cx| {
            crate::activation::bring_forward(window, token.as_deref());
            shell.update(cx, |s, cx| s.open_at(at, window, cx))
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
            if at.game.is_some() || at.add.is_some() {
                shell.update(cx, |s, cx| s.open_at(at, window, cx));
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
