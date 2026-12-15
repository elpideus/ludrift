//! `ludrift-gui`: Ludrift's window. Usually started by `ludrift` with no arguments. The views are in
//! the `ludrift_app` library.
//!
//!     ludrift-gui                 the window (or, when Ludrift already runs, its window brought back)
//!     ludrift-gui --background    no window: for a game's notifications (a play session starts it)
//!     ludrift-gui --play GAME     starts a game, with no window (its entry in the application menu)
//!     ludrift-gui LINK            a ludrift:// link: a game's page (see the `open` module)

use gpui_kit::App;
use ludrift_app::{app, open::Open, shell, theme};
use std::sync::Arc;

fn main() {
    // gpui reports problems (a window that can't open, a GPU it can't use) through `log`: print
    // them. Warnings and errors by default; RUST_LOG=info or debug shows more.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // what the desktop gives a program it starts, to come forward with
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok());
    // the window's words, and the terminal's when the arguments are wrong
    ludrift_app::i18n::set_language(ludrift_app::looks::Looks::load().language.as_deref());
    let open = match Open::from_args(std::env::args().skip(1), token) {
        Ok(open) => open,
        Err(e) => {
            eprintln!("ludrift-gui: {e}");
            std::process::exit(2);
        }
    };
    let background = open.play.is_some() || std::env::args().skip(1).any(|a| a == "--background");

    // Without a display server gpui would run headless: no error, and no window. Say so instead.
    let has_screen = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if !has_screen {
        eprintln!(
            "ludrift-gui: no screen found (neither Wayland nor X11). Over SSH or in a terminal, use the `ludrift` command instead."
        );
        std::process::exit(1);
    }

    let engine = match ludrift_modules::engine() {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprintln!("ludrift-gui: {e}");
            std::process::exit(1);
        }
    };

    // listening first: a notification may be what started this program, and comes at once
    let inbox = app::listen(&engine);
    // serve this engine to the terminal, AI and play-session trackers while the window is open;
    // `_server` lives as long as `main`, which `run` below keeps busy until the app quits
    let _server = match ludrift_ipc::serve(engine.clone()) {
        Ok(server) => {
            log::info!(
                "serving the engine on {}",
                ludrift_ipc::socket_path().display()
            );
            Some(server)
        }
        Err(ludrift_ipc::ServeError::AlreadyRunning) => {
            // Ludrift runs (perhaps windowless, for a game's notifications): its window comes back,
            // or it starts the game
            if (!background || open.play.is_some())
                && let Some(mut running) = ludrift_ipc::Client::connect()
            {
                let show = serde_json::json!({ "topic": "window.show", "data": open });
                let _ = running.call(ludrift_core::Caller::Window, "events.emit", show);
            }
            std::process::exit(0);
        }
        Err(e) => {
            log::warn!("{e}: the terminal and AI will use their own engine");
            None
        }
    };

    gpui_kit::application()
        .with_assets(ludrift_app::assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            theme::force_from_env();
            theme::apply(cx);
            theme::follow_accent(cx);
            ludrift_app::looks::follow(cx);
            shell::init(cx);
            app::start(engine.clone(), inbox, background, open.clone(), cx);
        });
}
