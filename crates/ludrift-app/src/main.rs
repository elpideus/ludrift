//! `ludrift-gui`: Ludrift's window. Usually started by `ludrift` with no arguments.
//!
//! The window is only a front end: it shows what the engine's actions return and calls actions when
//! you click, exactly like the terminal and the MCP server do. It holds no feature logic of its own.
//!
//! - [`theme`]: colours and sizes, in one place.
//! - [`shell`]: the frame (rail, page area, floating panels) and which page or panel is open.
//! - [`pages`]: what each page shows (Library, Store, Clips).
//! - [`panels`]: the floating panels (Stats, Downloads, Settings).

mod pages;
mod panels;
mod shell;
mod theme;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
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

    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _window| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1320.), px(840.)), cx);
        cx.open_window(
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
            move |_, cx| cx.new(|_| shell::Shell::new(engine.clone())),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
