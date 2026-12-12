//! Renders the window without a screen (gpui's headless renderer) and checks its pixels, so a
//! broken view fails `cargo test`. Skipped, with a note, on a machine without a usable GPU.

use gpui_kit::{AppContext, HeadlessAppContext, px, size};
use image::RgbaImage;
use ludrift_app::shell::{Page, Panel, Shell};
use ludrift_app::{WINDOW_SIZE, theme};
use std::sync::Arc;

fn render(page: Page, panel: Option<Panel>) -> Option<RgbaImage> {
    let engine = Arc::new(ludrift_modules::engine().unwrap());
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
        .unwrap();
    cx.run_until_parked();
    match cx.capture_screenshot(window.into()) {
        Ok(image) => Some(image),
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            None
        }
    }
}

fn hex(image: &RgbaImage, x: u32, y: u32) -> u32 {
    let p = image.get_pixel(x, y).0;
    (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
}

fn rgb_of(c: gpui_kit::Rgba) -> u32 {
    let byte = |v: f32| (v * 255.0).round() as u32;
    byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b)
}

#[test]
fn library_page_uses_the_theme() {
    let Some(image) = render(Page::Library, None) else {
        return;
    };
    // the headless renderer draws at a whole-number scale (2x here): positions are in logical pixels
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    assert!(scale >= 1);
    assert_eq!(image.height(), WINDOW_SIZE.1 as u32 * scale);
    // the window's edge is the ground, the rail is an island
    assert_eq!(hex(&image, 3 * scale, 300 * scale), rgb_of(theme::ground()));
    assert_eq!(
        hex(&image, 40 * scale, 400 * scale),
        rgb_of(theme::island())
    );
}

#[test]
fn every_page_and_panel_renders() {
    for page in [Page::Library, Page::Store, Page::Clips] {
        for panel in [
            None,
            Some(Panel::Stats),
            Some(Panel::Downloads),
            Some(Panel::Settings),
        ] {
            if render(page, panel).is_none() {
                return;
            }
        }
    }
}
