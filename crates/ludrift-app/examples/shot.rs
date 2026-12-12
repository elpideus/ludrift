//! Renders Ludrift's window to a PNG, with no screen and no compositor (gpui's headless renderer).
//! Used to check the look while someone else is using the PC, and for screenshots in docs.
//!
//!     cargo run -p ludrift-app --example shot -- OUT.png [library|store|clips] [stats|downloads|settings]

use gpui_kit::{AppContext, HeadlessAppContext, px, size};
use ludrift_app::WINDOW_SIZE;
use ludrift_app::shell::{Page, Panel, Shell};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = args
        .first()
        .cloned()
        .unwrap_or_else(|| "ludrift.png".into());
    let page = match args.get(1).map(String::as_str) {
        Some("store") => Page::Store,
        Some("clips") => Page::Clips,
        _ => Page::Library,
    };
    let panel = match args.get(2).map(String::as_str) {
        Some("stats") => Some(Panel::Stats),
        Some("downloads") => Some(Panel::Downloads),
        Some("settings") => Some(Panel::Settings),
        _ => None,
    };

    let engine = Arc::new(ludrift_modules::engine().expect("the engine builds"));
    let text_system = gpui_kit::platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(()),
        gpui_kit::platform::current_headless_renderer,
    );
    let window = cx
        .open_window(size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1)), |_, cx| {
            cx.new(|_| Shell::new(engine).with_view(page, panel))
        })
        .expect("the window opens");
    cx.run_until_parked();
    let image = cx
        .capture_screenshot(window.into())
        .expect("the window renders");
    image.save(&out).expect("the PNG is written");
    println!("{out}");
}
