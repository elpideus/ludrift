//! `ludrift-gui`: Ludrift's window. Usually started by `ludrift` with no arguments. The views are in
//! the `ludrift_app` library.

use gpui_kit::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use ludrift_app::{WINDOW_SIZE, shell, theme};
use std::sync::Arc;

fn main() {
    // gpui reports problems (a window that can't open, a GPU it can't use) through `log`: print
    // them. Warnings and errors by default; RUST_LOG=info or debug shows more.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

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
            eprintln!("ludrift-gui: Ludrift is already open");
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
            shell::init(cx);
            cx.on_window_closed(|cx, _window| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), cx);
            let library = shell::library_model(engine.clone(), false, cx);
            gpui_kit::open_window(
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
                move |window, cx| cx.new(|cx| shell::Shell::new(library, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
