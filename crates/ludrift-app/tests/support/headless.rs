//! Draws Ludrift's window with no screen and no compositor (gpui's headless renderer). Shared by
//! the render tests and the `shot` example (which includes this file with `#[path]`).

use gpui_kit::component::Root;
use gpui_kit::{AppContext, HeadlessAppContext, px, size};
use image::RgbaImage;
use ludrift_app::shell::{self, Page, Panel, Shell};
use ludrift_app::{WINDOW_SIZE, assets, theme};
use std::sync::Arc;

/// Renders one view of the window. With `empty`, the library loads nothing; else it reads the
/// real library (or the one `LUDRIFT_LIBRARY` points at). Err: no usable renderer here.
pub fn render(page: Page, panel: Option<Panel>, empty: bool) -> Result<RgbaImage, String> {
    let engine = Arc::new(ludrift_modules::engine().map_err(|e| e.to_string())?);
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
    });
    let library = cx.update(|cx| shell::library_model(engine, empty, cx));
    let window = cx
        .open_window(size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), |window, cx| {
            let view = cx.new(|cx| Shell::new(library, window, cx).with_view(page, panel));
            cx.new(|cx| Root::new(view, window, cx))
        })
        .map_err(|e| e.to_string())?;
    // let the library load, then the images it names (both happen off the UI thread)
    let rounds = if empty { 2 } else { 20 };
    for _ in 0..rounds {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    cx.capture_screenshot(window.into())
        .map_err(|e| e.to_string())
}
