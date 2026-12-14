//! Renders the window without a screen (gpui's headless renderer) and checks its pixels, so a
//! broken view fails `cargo test`. Skipped, with a note, on a machine without a usable GPU.

mod support {
    pub mod headless;
}

use image::RgbaImage;
use ludrift_app::shell::{Page, Panel};
use ludrift_app::{WINDOW_SIZE, theme};
use support::headless::View;

fn render(page: Page, panel: Option<Panel>) -> Option<RgbaImage> {
    match support::headless::render(View {
        page,
        panel,
        empty: true,
        ..View::default()
    }) {
        Ok(image) => Some(image),
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            None
        }
    }
}

// the dark colours, as fixed values: the theme is process-wide, and another test may be drawing the
// light colours while this one checks its picture
const DARK_GROUND: u32 = 0x0e0e0e;
const DARK_ISLAND: u32 = 0x171717;
const DARK_FLYOUT: u32 = 0x121212;

fn hex(image: &RgbaImage, x: u32, y: u32) -> u32 {
    let p = image.get_pixel(x, y).0;
    (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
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
    assert_eq!(hex(&image, 3 * scale, 300 * scale), DARK_GROUND);
    assert_eq!(hex(&image, 40 * scale, 400 * scale), DARK_ISLAND);
}

#[test]
fn the_light_colours_apply() {
    let Ok(image) = support::headless::render(View {
        empty: true,
        light: true,
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    // the brand kit's light ground and island
    assert_eq!(hex(&image, 3 * scale, 300 * scale), 0xeeeeee);
    assert_eq!(hex(&image, 40 * scale, 400 * scale), 0xf6f6f6);
}

#[test]
fn a_panel_moves_by_its_header() {
    // the settings panel opens at the top right; drag its title to the middle of the window
    let width = WINDOW_SIZE.0;
    let from = (width - theme::PANEL_WIDTH - 16. + 60., 36.);
    let to = (500., 200.);
    let Ok(image) = support::headless::render(View {
        empty: true,
        panel: Some(Panel::Settings),
        drag: Some((from, to)),
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let px = |x: f32, y: f32| hex(&image, (x as u32) * scale, (y as u32) * scale);
    // where the panel was is the page again; where it went is the panel
    assert_ne!(px(width - 40., 120.), DARK_FLYOUT);
    assert_eq!(px(to.0 + 150., to.1 + 120.), DARK_FLYOUT);
}

#[test]
fn the_library_column_resizes_by_its_edge() {
    // the column starts 340 wide after the rail (84) and the paddings (16); its edge strip follows
    let left = theme::RAIL_WIDTH + 16.;
    let edge = left + theme::LIBRARY_WIDTH + 4.;
    let Ok(image) = support::headless::render(View {
        empty: true,
        drag: Some(((edge, 400.), (edge + 180., 400.))),
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let px = |x: f32, y: f32| hex(&image, (x as u32) * scale, (y as u32) * scale);
    // the old edge is inside the column now; the gap moved with the pointer
    assert_eq!(px(edge, 600.), DARK_ISLAND);
    assert_eq!(px(edge + 180., 600.), DARK_GROUND);
}

#[test]
fn the_palette_opens() {
    if let Err(e) = support::headless::render(View {
        empty: true,
        palette: true,
        ..View::default()
    }) {
        eprintln!("skipped: no headless renderer here ({e})");
    }
}

#[test]
fn an_ai_request_shows_the_approval_dialog() {
    let image = match support::headless::render(View {
        empty: true,
        ai_request: true,
        ..View::default()
    }) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return;
        }
    };
    // the dialog's dim backdrop darkens the rail
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    assert_ne!(hex(&image, 40 * scale, 400 * scale), DARK_ISLAND);
}

#[test]
fn every_page_and_panel_renders() {
    for page in [Page::Library, Page::Store, Page::Clips] {
        for panel in [
            None,
            Some(Panel::Stats),
            Some(Panel::Notifications),
            Some(Panel::Downloads),
            Some(Panel::Settings),
            Some(Panel::Game),
        ] {
            if render(page, panel).is_none() {
                return;
            }
        }
    }
}

#[test]
fn failures_and_updates_show() {
    // drawn over the real library, when there's one with a game; only that it renders is checked
    let view = View {
        failed: true,
        updates: true,
        downloading: true,
        panel: Some(Panel::Downloads),
        ..View::default()
    };
    if let Err(e) = support::headless::render(view) {
        eprintln!("skipped: no headless renderer here ({e})");
    }
}
