//! Renders the window without a screen (gpui's headless renderer) and checks its pixels, so a
//! broken view fails `cargo test`. Skipped, with a note, on a machine without a usable GPU.

mod support {
    pub mod headless;
}

use image::RgbaImage;
use ludrift_app::shell::{Page, Panel};
use ludrift_app::{WINDOW_SIZE, theme};
use support::headless::View;

/// Draws a view with Ludrift's folders in a scratch place, so a test never reads the library, the
/// settings or the games of whoever runs it.
fn draw(view: View) -> Result<RgbaImage, String> {
    static SCRATCH: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    SCRATCH.get_or_init(|| {
        let d = tempfile::tempdir().expect("a temporary folder");
        for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
            // SAFETY: every test draws through here, so none reads the environment before this
            unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
        }
        // SAFETY: as above
        unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
        d
    });
    support::headless::render(view)
}

fn render(page: Page, panel: Option<Panel>) -> Option<RgbaImage> {
    match draw(View {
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
    let Ok(image) = draw(View {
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
    let Ok(image) = draw(View {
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
    // in the panel's empty margin, left of what it holds: where it was is the page again, where it
    // went is the panel
    let there = width - theme::PANEL_WIDTH - 16. + 8.;
    assert_ne!(px(there, 156.), DARK_FLYOUT);
    assert_eq!(px(to.0 + 5., to.1 + 120.), DARK_FLYOUT);
}

#[test]
fn the_library_column_resizes_by_its_edge() {
    // the column starts 340 wide after the rail (84) and the paddings (16); its edge strip follows
    let left = theme::RAIL_WIDTH + 16.;
    let edge = left + theme::LIBRARY_WIDTH + 4.;
    let Ok(image) = draw(View {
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
    if let Err(e) = draw(View {
        empty: true,
        palette: true,
        ..View::default()
    }) {
        eprintln!("skipped: no headless renderer here ({e})");
    }
}

#[test]
fn an_ai_request_shows_the_approval_dialog() {
    let image = match draw(View {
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
fn which_library_is_asked_over_everything() {
    let draw = |choosing, moving| {
        draw(View {
            empty: true,
            choosing,
            moving,
            ..View::default()
        })
    };
    let (Ok(plain), Ok(install), Ok(moving)) =
        (draw(false, false), draw(true, false), draw(false, true))
    else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let middle = (WINDOW_SIZE.0 as u32 / 2, WINDOW_SIZE.1 as u32 / 2);
    assert_eq!(hex(&plain, middle.0, middle.1), DARK_ISLAND);
    for asked in [install, moving] {
        // the dialog's own colours in the middle, the window darkened around it
        assert_ne!(hex(&asked, middle.0, middle.1), DARK_ISLAND);
        assert_ne!(hex(&asked, 4, 4), DARK_GROUND);
    }
}

#[test]
fn the_question_answers_to_clicks() {
    let click = |at: (f32, f32)| {
        draw(View {
            empty: true,
            choosing: true,
            drag: Some((at, at)),
            ..View::default()
        })
    };
    let (second, cancel) = ((700., 436.), (767., 532.));
    let (Ok(before), Ok(picked), Ok(closed)) = (click((700., 300.)), click(second), click(cancel))
    else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = before.width() / WINDOW_SIZE.0 as u32;
    let px = |i: &RgbaImage, x: f32, y: f32| hex(i, (x * scale as f32) as u32, (y as u32) * scale);
    // the second library's row is the bright one now, the first isn't any more
    assert_ne!(px(&before, 560., 426.), px(&picked, 560., 426.));
    assert_ne!(px(&before, 560., 378.), px(&picked, 560., 378.));
    // Cancel: the window is as it was
    assert_eq!(px(&closed, 4., 4.), DARK_GROUND);
    assert_ne!(px(&picked, 4., 4.), DARK_GROUND);
}

#[test]
fn a_link_asks_before_it_starts_a_game() {
    let draw = |linked| {
        draw(View {
            empty: true,
            pretend: true,
            linked,
            ..View::default()
        })
    };
    let (Ok(page), Ok(asked)) = (draw(false), draw(true)) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the question's margin in the middle, the window darkened around it
    assert_eq!(hex(&page, 4, 4), DARK_GROUND);
    assert_ne!(hex(&asked, 4, 4), DARK_GROUND);
}

#[test]
fn downloads_show_and_can_be_added() {
    let draw = |links, adding| {
        draw(View {
            empty: true,
            panel: Some(Panel::Downloads),
            links,
            adding,
            ..View::default()
        })
    };
    let (Ok(none), Ok(list), Ok(add)) = (draw(false, false), draw(true, false), draw(false, true))
    else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the list makes the panel longer: its margin reaches further down
    let scale = none.width() / WINDOW_SIZE.0 as u32;
    let margin = WINDOW_SIZE.0 - theme::PANEL_WIDTH - 16. + 8.;
    let at = |i: &RgbaImage| hex(i, margin as u32 * scale, 250 * scale);
    assert_ne!(at(&none), DARK_FLYOUT);
    assert_eq!(at(&list), DARK_FLYOUT);
    // the dialog darkens the window around it
    assert_ne!(hex(&add, 4, 4), DARK_GROUND);
}

#[test]
fn ways_to_start_show() {
    let view = |ways, managing| View {
        empty: true,
        pretend: true,
        ways,
        managing,
        ..View::default()
    };
    let (Ok(one), Ok(several), Ok(dialog)) = (
        draw(view(false, false)),
        draw(view(true, false)),
        draw(view(true, true)),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the arrow is there only with more than one way to start
    assert_ne!(one.as_raw(), several.as_raw());
    // the dialog darkens the window around it
    assert_eq!(hex(&several, 4, 4), DARK_GROUND);
    assert_ne!(hex(&dialog, 4, 4), DARK_GROUND);
}

#[test]
fn the_window_answers_the_keyboard() {
    let pretend = |focus_games, select, keys, panel| View {
        empty: true,
        pretend: true,
        focus_games,
        select,
        keys,
        panel,
        ..View::default()
    };
    let draw_all = || -> Result<Vec<RgbaImage>, String> {
        Ok(vec![
            // an arrow in the games chooses the next one (from the first, or back from the last)
            draw(pretend(true, None, &["right"], None))?,
            draw(pretend(true, Some(3), &["left"], None))?,
            draw(pretend(false, None, &[], None))?,
            // Ctrl+J opens Downloads, Escape closes it again
            draw(pretend(false, None, &["ctrl-j"], None))?,
            draw(pretend(false, None, &[], Some(Panel::Downloads)))?,
            draw(pretend(false, None, &["ctrl-j", "escape"], None))?,
        ])
    };
    let shots = match draw_all() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return;
        }
    };
    if let Ok(dir) = std::env::var("KEYS_SHOTS") {
        for (i, s) in shots.iter().enumerate() {
            s.save(format!("{dir}/keys-{i}.png")).unwrap();
        }
    }
    // only what the keys change: the games, and the top of the panels' place (the game's
    // details below load from the network, at their own pace)
    let scale = shots[0].width() / WINDOW_SIZE.0 as u32;
    let part = |i: usize, (x0, y0, x1, y1): (f32, f32, f32, f32)| {
        let img = &shots[i];
        let mut out = Vec::new();
        for y in (y0 as u32 * scale)..(y1 as u32 * scale) {
            for x in (x0 as u32 * scale)..(x1 as u32 * scale) {
                out.extend(img.get_pixel(x, y).0);
            }
        }
        out
    };
    let games = (
        theme::RAIL_WIDTH + 16.,
        0.,
        theme::RAIL_WIDTH + 16. + theme::LIBRARY_WIDTH,
        500.,
    );
    let panel = (
        WINDOW_SIZE.0 - theme::PANEL_WIDTH,
        16.,
        WINDOW_SIZE.0 - 24.,
        120.,
    );
    assert!(
        part(0, games) == part(1, games),
        "Right and Left chose the second game"
    );
    assert!(part(0, games) != part(2, games));
    assert!(part(3, panel) == part(4, panel), "Ctrl+J opened Downloads");
    assert!(part(3, panel) != part(2, panel));
    assert!(part(5, panel) == part(2, panel), "Escape closed it");
}

#[test]
fn settings_go_into_a_window_of_their_own() {
    let image = match draw(View {
        empty: true,
        popped: Some("settings"),
        ..View::default()
    }) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("skipped: no headless renderer here ({e})");
            return;
        }
    };
    // its own window's size, filled by the panel's colour
    let scale = image.height() / 760;
    assert!(scale >= 1);
    assert_eq!(image.width(), 480 * scale);
    assert_eq!(hex(&image, 4, image.height() - 4), DARK_FLYOUT);
}

#[test]
fn downloads_and_alerts_go_into_windows_of_their_own() {
    for which in ["downloads", "alerts"] {
        let image = match draw(View {
            empty: true,
            downloading: true,
            popped: Some(which),
            ..View::default()
        }) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("skipped: no headless renderer here ({e})");
                return;
            }
        };
        let scale = image.height() / 620;
        assert_eq!(image.width(), 460 * scale, "{which}");
        assert_eq!(hex(&image, 4, image.height() - 4), DARK_FLYOUT, "{which}");
    }
}

#[test]
fn a_new_language_reaches_the_search_box() {
    let draw_all = || -> Result<Vec<RgbaImage>, String> {
        Ok(vec![
            draw(View {
                empty: true,
                ..View::default()
            })?,
            draw(View {
                empty: true,
                switch_to: Some("it"),
                ..View::default()
            })?,
        ])
    };
    let Ok(shots) = draw_all() else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the search box's hint: "Search games…" became "Cerca giochi…"
    let scale = shots[0].width() / WINDOW_SIZE.0 as u32;
    let hint = |i: &RgbaImage| {
        let mut out = Vec::new();
        for y in 22 * scale..44 * scale {
            for x in
                (theme::RAIL_WIDTH as u32 + 40) * scale..(theme::RAIL_WIDTH as u32 + 160) * scale
            {
                out.extend(i.get_pixel(x, y).0);
            }
        }
        out
    };
    assert_ne!(hint(&shots[0]), hint(&shots[1]));
}

#[test]
fn failures_and_updates_show() {
    let view = View {
        empty: true,
        pretend: true,
        failed: true,
        updates: true,
        downloading: true,
        panel: Some(Panel::Downloads),
        ..View::default()
    };
    if let Err(e) = draw(view) {
        eprintln!("skipped: no headless renderer here ({e})");
    }
}
