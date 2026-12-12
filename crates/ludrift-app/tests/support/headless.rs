//! Draws Ludrift's window with no screen and no compositor (gpui's headless renderer). Shared by
//! the render tests and the `shot` example (which includes this file with `#[path]`).

use gpui_kit::component::Root;
use gpui_kit::{AppContext, HeadlessAppContext, px, size};
use image::RgbaImage;
use ludrift_app::shell::{self, Page, Panel, Shell};
use ludrift_app::{WINDOW_SIZE, assets, theme};
use ludrift_core::{AiAccess, Caller};
use std::sync::Arc;
use std::time::Duration;

/// What to draw.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub page: Page,
    pub panel: Option<Panel>,
    /// The library loads nothing; else it reads the real library (or `LUDRIFT_LIBRARY`'s).
    pub empty: bool,
    /// Ctrl+K's palette is open.
    pub palette: bool,
    /// An AI assistant asks to change something (the approval dialog shows).
    pub ai_request: bool,
    /// The light colours (else dark, whatever the desktop says).
    pub light: bool,
}

/// Renders one view of the window. Err: no usable renderer here.
pub fn render(view: View) -> Result<RgbaImage, String> {
    // the colours are process-wide (dark or light): renders take turns
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let engine = Arc::new(ludrift_modules::engine().map_err(|e| e.to_string())?);
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::force(Some(view.light));
        theme::apply(cx);
        shell::init(cx);
    });
    let library = cx.update(|cx| shell::library_model(engine.clone(), view.empty, cx));
    let window = cx
        .open_window(size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), |window, cx| {
            let shell =
                cx.new(|cx| Shell::new(library, window, cx).with_view(view.page, view.panel));
            cx.new(|cx| Root::new(shell, window, cx))
        })
        .map_err(|e| e.to_string())?;
    if view.ai_request {
        engine.set_ai_access(AiAccess::Ask);
        let e = engine.clone();
        // waits for an answer that never comes; the program ends after the picture
        std::thread::spawn(move || {
            e.call(
                Caller::Ai,
                "game.favorite",
                serde_json::json!({ "game": "Syberia", "on": true }),
            )
        });
    }
    // let the library load, then the images it names (both happen off the UI thread); the
    // window's own timers (AI requests, library changes) run on the test clock
    let rounds = if view.empty && !view.ai_request {
        2
    } else {
        20
    };
    for _ in 0..rounds {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        cx.advance_clock(Duration::from_millis(250));
    }
    if view.palette {
        cx.update_window(window.into(), |_, window, cx| {
            window.dispatch_action(Box::new(ludrift_app::palette::TogglePalette), cx)
        })
        .map_err(|e| e.to_string())?;
        cx.run_until_parked();
    }
    cx.capture_screenshot(window.into())
        .map_err(|e| e.to_string())
}
