//! Renders the window without a screen (gpui's headless renderer) and checks its pixels, so a
//! broken view fails `cargo test`. Skipped, with a note, on a machine without a usable GPU.

mod support {
    pub mod headless;
}

// each part of the window has its tests in a file of its own
#[path = "pages/advice.rs"]
mod advice;
#[path = "pages/game.rs"]
mod game;
#[path = "pages/library.rs"]
mod library;
#[path = "pages/lists.rs"]
mod lists;
#[path = "pages/media.rs"]
mod media;
#[path = "pages/proton.rs"]
mod proton;
#[path = "pages/settings.rs"]
mod settings;
#[path = "pages/store.rs"]
mod store;
#[path = "pages/windows.rs"]
mod windows;

use image::RgbaImage;
use ludrift_app::shell::{Page, Panel};
use ludrift_app::{WINDOW_SIZE, theme};
use support::headless::View;

/// Draws a view with Ludrift's folders in a scratch place, so a test never reads the library, the
/// settings or the games of whoever runs it.
fn draw(view: View) -> Result<RgbaImage, String> {
    scratch();
    support::headless::render(view)
}

/// The scratch place Ludrift's folders are in while tests draw.
fn scratch() -> &'static std::path::Path {
    static SCRATCH: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    SCRATCH
        .get_or_init(|| {
            let d = tempfile::tempdir().expect("a temporary folder");
            for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
                // SAFETY: every test draws through here, so none reads the environment before this
                unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
            }
            // SAFETY: as above
            unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
            // no Proton of this PC's packages (SAFETY: as above)
            let system = d.path().join("SYSTEM");
            unsafe { std::env::set_var("LUDRIFT_SYSTEM_TOOLS_DIR", system) };
            // no picture arrives while a test draws (SAFETY: as above)
            unsafe { std::env::set_var("LUDRIFT_OFFLINE", "1") };
            // the same screen on every PC: a game's settings advise by it (SAFETY: as above)
            unsafe { std::env::set_var("LUDRIFT_SCREENS", "1920x1080@60") };
            d
        })
        .path()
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

/// The library column's width in the window as Ludrift first opens.
fn library_width() -> f32 {
    let page = WINDOW_SIZE.0 - theme::RAIL_WIDTH - 16.;
    ludrift_app::layout::list_width(theme::LIBRARY_SHARE, page)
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

/// Where Settings first opens in a window of the first size, in the middle: left, top, right, bottom.
const SETTINGS: (f32, f32, f32, f32) = (170., 70., 1150., 770.);

/// Settings after a drag, as a way to look at a spot of it.
fn settings_dragged(from: (f32, f32), to: (f32, f32)) -> Option<impl Fn(f32, f32) -> u32> {
    let Ok(image) = draw(View {
        empty: true,
        panel: Some(Panel::Settings),
        drag: Some((from, to)),
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return None;
    };
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    Some(move |x: f32, y: f32| hex(&image, (x as u32) * scale, (y as u32) * scale))
}

#[test]
fn a_window_over_the_page_moves_by_its_title() {
    let (left, top, right, _) = SETTINGS;
    let from = (left + 300., top + 26.);
    let Some(px) = settings_dragged(from, (from.0 + 100., from.1 + 40.)) else {
        return;
    };
    // its empty margins: where the left one was is the page again, the right one is further right
    assert_ne!(px(left + 5., 400.), DARK_FLYOUT);
    // (a drag starts a few pixels after the press)
    assert_eq!(px(right + 75., 500.), DARK_FLYOUT);
}

#[test]
fn a_window_over_the_page_never_covers_all_of_it() {
    let (left, top, right, bottom) = SETTINGS;
    let (width, height) = ludrift_app::float::largest(WINDOW_SIZE);
    // its corner pulled as far as the pointer goes
    let corner = (right - 1., bottom - 1.);
    let Some(px) = settings_dragged(corner, (WINDOW_SIZE.0 - 1., WINDOW_SIZE.1 - 1.)) else {
        return;
    };
    assert_eq!(px(left + width - 8., 500.), DARK_FLYOUT);
    assert_ne!(px(left + width + 4., 500.), DARK_FLYOUT);
    // and made as large as it gets, by its button
    let button = (1096., top + 26.);
    let px = settings_dragged(button, button).unwrap();
    let edge = ((WINDOW_SIZE.0 - width) / 2., (WINDOW_SIZE.1 - height) / 2.);
    assert_eq!(px(edge.0 + 5., 700.), DARK_FLYOUT);
    assert_eq!(px(edge.0 + width - 8., 700.), DARK_FLYOUT);
    assert_ne!(px(edge.0 - 5., 700.), DARK_FLYOUT);
    // the rail stays free
    assert_eq!(px(RAIL_BLANK.0, RAIL_BLANK.1), DARK_ISLAND);
}

#[test]
fn the_library_column_resizes_by_its_edge() {
    // the column starts after the rail (84) and the paddings (16); its edge strip follows
    let edge = theme::RAIL_WIDTH + 16. + library_width() + 4.;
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

/// The pretend game's shown picture and its ‹, in the page as Ludrift first opens (logical
/// pixels); the picture viewer's ‹; a blank of the rail, darker while the viewer is open.
const MEDIA_MAIN: (f32, f32) = (714., 510.);
const MEDIA_PREV: (f32, f32) = (482., 510.);
const VIEWER_PREV: (f32, f32) = (36., 436.);
const RAIL_BLANK: (f32, f32) = (50., 560.);

/// Where the library column's "Checking stores…" shows, beside the number of games (logical
/// pixels: left, top, right, bottom).
const CHECKING_MARK: (u32, u32, u32, u32) = (300, 66, 430, 82);

#[test]
fn the_library_column_shows_when_the_stores_are_checked() {
    // no store is asked here (an empty library): only the mark differs
    let quiet = View {
        pretend: true,
        empty: true,
        ..View::default()
    };
    let Ok(without) = draw(quiet) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let with = draw(View {
        checking: true,
        ..quiet
    })
    .unwrap();
    let scale = with.width() / WINDOW_SIZE.0 as u32;
    let (left, top, right, bottom) = CHECKING_MARK;
    let differs = (left * scale..right * scale)
        .any(|x| (top * scale..bottom * scale).any(|y| hex(&with, x, y) != hex(&without, x, y)));
    assert!(differs, "no mark while the stores are checked");
    // the games stay: the covers are drawn the same
    assert_eq!(
        hex(&with, 290 * scale, 180 * scale),
        hex(&without, 290 * scale, 180 * scale)
    );
}

#[test]
fn a_picture_opens_on_a_click_and_the_arrows_only_move() {
    // the second game: another test leaves the first one's "It didn't start" over its page
    let media = View {
        pretend: true,
        media: true,
        select: Some(2),
        ..View::default()
    };
    // a click on the shown picture shows it over the window
    let Ok(open) = draw(View {
        drag: Some((MEDIA_MAIN, MEDIA_MAIN)),
        ..media
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = open.width() / WINDOW_SIZE.0 as u32;
    let px =
        |image: &RgbaImage, (x, y): (f32, f32)| hex(image, (x as u32) * scale, (y as u32) * scale);
    assert_ne!(px(&open, RAIL_BLANK), DARK_ISLAND);
    // the viewer's ‹ moves on, and the viewer stays (the click isn't the dark's around it)
    let moved = draw(View {
        drag: Some((MEDIA_MAIN, MEDIA_MAIN)),
        then_click: Some(VIEWER_PREV),
        ..media
    })
    .unwrap();
    assert_ne!(px(&moved, RAIL_BLANK), DARK_ISLAND);
    // the page's ‹ (it shows while the pointer is on the picture) moves on and opens nothing
    let page = draw(View {
        hover: Some(MEDIA_MAIN),
        drag: Some((MEDIA_PREV, MEDIA_PREV)),
        ..media
    })
    .unwrap();
    assert_eq!(px(&page, RAIL_BLANK), DARK_ISLAND);
    // the last picture is shown: its thumbnail has the frame, the first's doesn't
    let (first, last) = ((459., 697.), (697., 697.));
    assert_eq!(px(&page, first), px(&page, (first.0 + 50., first.1)));
    assert_ne!(px(&page, last), px(&page, (last.0 + 50., last.1)));
}

/// The Delete of what a stopped install left, under the Play bar.
const LEFTOVER_DELETE: (f32, f32) = (1256., 335.);

#[test]
fn what_a_stopped_install_left_is_deleted_only_after_asking() {
    // the second game: another test leaves the first one's "It didn't start" over its page
    let left = View {
        pretend: true,
        leftover: true,
        select: Some(2),
        drag: Some((LEFTOVER_DELETE, LEFTOVER_DELETE)),
        ..View::default()
    };
    let Ok(asked) = draw(left) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = asked.width() / WINDOW_SIZE.0 as u32;
    let px =
        |image: &RgbaImage, (x, y): (f32, f32)| hex(image, (x as u32) * scale, (y as u32) * scale);
    // "Delete what was downloaded?" darkens the window
    assert_ne!(px(&asked, RAIL_BLANK), DARK_ISLAND);
    // nothing left: no line, and the same click asks nothing
    let nothing = draw(View {
        leftover: false,
        ..left
    })
    .unwrap();
    assert_eq!(px(&nothing, RAIL_BLANK), DARK_ISLAND);
}

/// Your Rating's slider in a game's Scores: its start, two places before four fifths along, there, and
/// one after it.
const RATING: (f32, f32) = (1099., 590.);
const RATED: [(f32, f32); 2] = [(1120., 590.), (1200., 590.)];
const RATING_80: (f32, f32) = (1231., 590.);
const NOT_RATED: (f32, f32) = (1255., 590.);

#[test]
fn your_rating_is_dragged_in_the_scores() {
    let unrated = View {
        pretend: true,
        select: Some(2),
        ..View::default()
    };
    let Ok(before) = draw(unrated) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let after = draw(View {
        drag: Some((RATING, RATING_80)),
        ..unrated
    })
    .unwrap();
    let scale = before.width() / WINDOW_SIZE.0 as u32;
    let px =
        |image: &RgbaImage, (x, y): (f32, f32)| hex(image, (x as u32) * scale, (y as u32) * scale);
    // a good score's colour fills it up to there
    let filled = px(&after, RATED[0]);
    assert_eq!(px(&after, RATED[1]), filled);
    assert_ne!(px(&after, NOT_RATED), filled);
    assert_ne!(px(&before, RATED[0]), filled);
}

/// "Don't stop", in "Stop installing?".
const DONT_STOP: (f32, f32) = (549., 470.);

#[test]
fn stopping_an_install_asks_and_dont_stop_only_closes() {
    let asking = View {
        pretend: true,
        cancelling: true,
        select: Some(2),
        ..View::default()
    };
    let Ok(asked) = draw(asking) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = asked.width() / WINDOW_SIZE.0 as u32;
    let px =
        |image: &RgbaImage, (x, y): (f32, f32)| hex(image, (x as u32) * scale, (y as u32) * scale);
    assert_ne!(px(&asked, RAIL_BLANK), DARK_ISLAND);
    let closed = draw(View {
        drag: Some((DONT_STOP, DONT_STOP)),
        ..asking
    })
    .unwrap();
    assert_eq!(px(&closed, RAIL_BLANK), DARK_ISLAND);
}

/// The ⋯ beside Play, "Settings…" in the game's menu, and an empty spot of the page the settings lie
/// over.
const MORE: (f32, f32) = (651., 273.);
const MORE_SETTINGS: (f32, f32) = (700., 466.);
const OVER_THE_PAGE: (f32, f32) = (1140., 700.);

#[test]
fn the_more_menu_opens_the_games_settings() {
    let page = View {
        pretend: true,
        empty: true,
        select: Some(2),
        ..View::default()
    };
    let Ok(closed) = draw(page) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let open = draw(View {
        drag: Some((MORE, MORE)),
        then_click: Some(MORE_SETTINGS),
        ..page
    })
    .unwrap();
    let scale = open.width() / WINDOW_SIZE.0 as u32;
    let at = |i: &RgbaImage| {
        let (x, y) = OVER_THE_PAGE;
        hex(i, x as u32 * scale, y as u32 * scale)
    };
    assert_ne!(at(&closed), DARK_FLYOUT);
    assert_eq!(at(&open), DARK_FLYOUT);
}

/// The Files tab of an installed game's settings, and Uninstall… in it when the settings have a window
/// of their own.
const FILES_TAB: (f32, f32) = (300., 294.);
const UNINSTALL: (f32, f32) = (826., 516.);

#[test]
fn a_game_with_nothing_here_has_no_files_tab() {
    let files = |leftover| {
        draw(View {
            pretend: true,
            empty: true,
            select: Some(2),
            tab: Some("files"),
            leftover,
            ..View::default()
        })
    };
    let (Ok(installed), Ok(not)) = (files(false), files(true)) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = not.width() / WINDOW_SIZE.0 as u32;
    let at = |i: &RgbaImage| {
        let (x, y) = FILES_TAB;
        hex(i, x as u32 * scale, y as u32 * scale)
    };
    // the chosen tab has a ground of its own
    assert_ne!(at(&installed), DARK_FLYOUT);
    assert_eq!(at(&not), DARK_FLYOUT);
}

#[test]
fn uninstalling_from_the_settings_own_window_asks_there() {
    let own = View {
        pretend: true,
        empty: true,
        select: Some(2),
        tab: Some("files"),
        popped: Some("game"),
        ..View::default()
    };
    let Ok(before) = draw(own) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let asked = draw(View {
        last_click: Some(UNINSTALL),
        ..own
    })
    .unwrap();
    // the question darkens the window around it
    assert_eq!(hex(&before, 8, 8), DARK_FLYOUT);
    assert_ne!(hex(&asked, 8, 8), DARK_FLYOUT);
}

/// The Preset button in a game's settings, its "Save these settings as a preset…", and a spot of
/// the name box that item opens (right of where the menu was).
const PRESET_BUTTON: (f32, f32) = (485., 147.);
const PRESET_SAVE: (f32, f32) = (550., 215.);
const PRESET_NAME: (f32, f32) = (900., 187.);

#[test]
fn every_game_has_presets_and_a_new_one_is_named_first() {
    // a game with no presets yet: the button is there all the same
    let open = View {
        pretend: true,
        select: Some(2),
        tab: Some("compat"),
        ..View::default()
    };
    let Ok(plain) = draw(open) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = plain.width() / WINDOW_SIZE.0 as u32;
    let px =
        |image: &RgbaImage, (x, y): (f32, f32)| hex(image, (x as u32) * scale, (y as u32) * scale);
    assert_ne!(px(&plain, PRESET_BUTTON), DARK_FLYOUT);
    assert_eq!(px(&plain, PRESET_NAME), DARK_FLYOUT);
    // its menu's Save asks the name under it
    let named = draw(View {
        drag: Some((PRESET_BUTTON, PRESET_BUTTON)),
        then_click: Some(PRESET_SAVE),
        ..open
    })
    .unwrap();
    assert_ne!(px(&named, PRESET_NAME), DARK_FLYOUT);
}

// "Get it now", on the line saying the game's Proton build isn't on this PC
const GET_BUILD: (f32, f32) = (1053., 187.);

#[test]
fn a_build_the_game_names_that_isnt_here_can_be_fetched() {
    // the third pretend game (the others' panels are checked without it) names a build no PC has
    let games = scratch().join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(
        games.join("warframe.toml"),
        "[game]\nname = \"Warframe\"\nstore = \"epic\"\nstore_id = \"warframe\"\n\
         [settings]\nruntime = \"GE-Proton0-1\"\n",
    )
    .unwrap();
    let Ok(image) = draw(View {
        pretend: true,
        select: Some(3),
        tab: Some("compat"),
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let (x, y) = GET_BUILD;
    assert_ne!(hex(&image, x as u32 * scale, y as u32 * scale), DARK_FLYOUT);
}

/// Where "Wine" of "Proton / Wine" is in a game's settings while the name has its room, under the
/// line saying the build isn't on this PC (logical pixels: left, top, right, bottom). That line takes two
/// with a wide font (DejaVu Sans, on GitHub), and the name is then 15 pixels lower: both are in here.
const RUNTIME_NAME_END: (u32, u32, u32, u32) = (462, 310, 501, 338);

#[test]
fn a_long_proton_name_leaves_its_setting_readable() {
    // a game of its own, whose build has a long name (as Steam names its tools)
    let games = scratch().join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(
        games.join("long-proton-name.toml"),
        "[game]\nname = \"Cuphead\"\nstore = \"epic\"\nstore_id = \"long-proton-name\"\n\
         [settings]\nruntime = \"proton-cachyos-11.0-20261015 (steam linux runtime)\"\n",
    )
    .unwrap();
    let Ok(image) = draw(View {
        pretend: true,
        empty: true,
        tab: Some("compat"),
        store_id: Some("long-proton-name"),
        ..View::default()
    }) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the name reads on one line (the value goes under it), not a letter to a line beside it
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let (left, top, right, bottom) = RUNTIME_NAME_END;
    let ground = hex(&image, left * scale, top * scale);
    let written = (left * scale..right * scale)
        .any(|x| (top * scale..bottom * scale).any(|y| hex(&image, x, y) != ground));
    assert!(written, "the setting's name is squeezed");
}

/// A spot right under Gamescope's row in the Display and input tab.
const UNDER_GAMESCOPE: (f32, f32) = (800., 308.);

/// A game of its own with these settings, its settings open at `tab`; `click` first.
fn game_with(
    id: &'static str,
    settings: &str,
    tab: &'static str,
    click: Option<(f32, f32)>,
) -> Option<RgbaImage> {
    let games = scratch().join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(
        games.join(format!("{id}.toml")),
        format!(
            "[game]\nname = \"Cuphead\"\nstore = \"epic\"\nstore_id = \"{id}\"\n\
             [settings]\n{settings}\n"
        ),
    )
    .unwrap();
    draw(View {
        pretend: true,
        empty: true,
        tab: Some(tab),
        store_id: Some(id),
        drag: click.map(|c| (c, c)),
        ..View::default()
    })
    .map_err(|_| eprintln!("skipped: no headless renderer here"))
    .ok()
}

#[test]
fn settings_show_once_what_they_need_is_on() {
    let Some(off) = game_with("no-gamescope", "mangohud = true", "display", None) else {
        return;
    };
    let on = game_with("with-gamescope", "gamescope = true", "display", None).unwrap();
    let scale = on.width() / WINDOW_SIZE.0 as u32;
    let at = |i: &RgbaImage| {
        let (x, y) = UNDER_GAMESCOPE;
        hex(i, x as u32 * scale, y as u32 * scale)
    };
    // its card ends there, or goes on with what Gamescope can do
    assert_eq!(at(&off), DARK_FLYOUT);
    assert_ne!(at(&on), DARK_FLYOUT);
}

/// The menu of vkd3d-proton's options in the Graphics tab, its "Custom…", and where its box is.
const VKD3D_MENU: (f32, f32) = (1080., 514.);
const VKD3D_CUSTOM: (f32, f32) = (920., 743.);
const VKD3D_BOX: (f32, f32) = (900., 514.);

#[test]
fn an_option_ludrift_doesnt_list_can_be_typed() {
    let view = View {
        pretend: true,
        empty: true,
        tab: Some("graphics"),
        store_id: Some("types-its-own"),
        ..View::default()
    };
    let Ok(listed) = draw(view) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let typed = draw(View {
        then_click: Some(VKD3D_MENU),
        last_click: Some(VKD3D_CUSTOM),
        ..view
    })
    .unwrap();
    let scale = typed.width() / WINDOW_SIZE.0 as u32;
    let at = |i: &RgbaImage, (x, y): (f32, f32)| hex(i, x as u32 * scale, y as u32 * scale);
    // the menu is gone, and a box is there to type in
    assert_eq!(at(&listed, UNDER_VKD3D), at(&typed, UNDER_VKD3D));
    assert_ne!(at(&listed, VKD3D_BOX), at(&typed, VKD3D_BOX));
}

/// Between the cards under it, where its menu was.
const UNDER_VKD3D: (f32, f32) = (1000., 545.);

/// The Proton picker in a game's settings, and a spot of the window its list opens over.
const PROTON_PICKER: (f32, f32) = (1080., 276.);
const UNDER_PICKER: (f32, f32, f32, f32) = (900., 320., 1100., 460.);

#[test]
fn the_proton_picker_opens_its_list() {
    let Some(closed) = game_with("picks-proton", "", "compat", None) else {
        return;
    };
    let open = game_with("picks-proton", "", "compat", Some(PROTON_PICKER)).unwrap();
    let scale = open.width() / WINDOW_SIZE.0 as u32;
    let (left, top, right, bottom) = UNDER_PICKER;
    let changed = (left as u32 * scale..right as u32 * scale)
        .flat_map(|x| (top as u32 * scale..bottom as u32 * scale).map(move |y| (x, y)))
        .filter(|&(x, y)| hex(&closed, x, y) != hex(&open, x, y))
        .count();
    let all = ((right - left) * (bottom - top)) as usize * (scale * scale) as usize;
    assert!(changed > all / 2, "{changed} of {all} pixels changed");
}

// Settings' search box; "sarek" leaves only the "Get a build" card, whose second source is UMU-Proton
const SETTINGS_FIND: (f32, f32) = (300., 147.);
const UMU_SOURCE: (f32, f32) = (525., 352.);
// the next source's mark, or the source's releases once it folds out
const UNDER_UMU: (f32, f32) = (454., 424.);

#[test]
fn a_source_folds_out_to_its_releases() {
    // two releases, kept as if fetched a moment ago: nothing asks the network
    let cache = scratch().join("CACHE/runtimes");
    std::fs::create_dir_all(&cache).unwrap();
    let release = |n: u32| {
        serde_json::json!({
            "tag_name": format!("UMU-Proton-11.0-{n}"),
            "published_at": "2026-12-01T00:00:00Z",
            "assets": [{
                "name": format!("UMU-Proton-11.0-{n}.tar.gz"),
                "size": 500_000_000u64,
                "browser_download_url": "https://example.invalid/umu-proton.tar.gz",
            }],
        })
    };
    std::fs::write(
        cache.join("umu-proton.30.json"),
        serde_json::json!([release(2), release(1)]).to_string(),
    )
    .unwrap();
    let under = |open: bool| {
        let image = draw(View {
            empty: true,
            panel: Some(Panel::Settings),
            drag: Some((SETTINGS_FIND, SETTINGS_FIND)),
            keys: &["s", "a", "r", "e", "k"],
            then_click: open.then_some(UMU_SOURCE),
            ..View::default()
        })
        .ok()?;
        let scale = image.width() / WINDOW_SIZE.0 as u32;
        let (x, y) = UNDER_UMU;
        Some(hex(&image, x as u32 * scale, y as u32 * scale))
    };
    let Some(folded) = under(false) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert_ne!(under(true).unwrap(), folded);
}

// searching settings for a build leaves the Compatibility card: the default, an update, then the
// builds here, the newest first; the second's Remove, and the next row's title under it
const USED_BUILD_REMOVE: (f32, f32) = (1107., 449.);
const UNDER_USED_BUILD: ((f32, f32), (f32, f32)) = ((500., 485.), (900., 530.));

#[test]
fn removing_a_build_a_game_uses_asks_where_the_game_goes() {
    let root = scratch();
    let runtimes = root.join("Games/Runtimes");
    for build in ["GE-Proton9-1", "GE-Proton9-2"] {
        std::fs::create_dir_all(runtimes.join(build)).unwrap();
        std::fs::write(runtimes.join(build).join("proton"), "#!/bin/sh\n").unwrap();
    }
    // the source's releases, kept as if fetched a moment ago: nothing asks the network
    let cache = root.join("CACHE/runtimes");
    std::fs::create_dir_all(&cache).unwrap();
    let release = |n: u32| {
        serde_json::json!({
            "tag_name": format!("GE-Proton9-{n}"),
            "published_at": "2026-12-01T00:00:00Z",
            "assets": [{
                "name": format!("GE-Proton9-{n}.tar.gz"),
                "size": 500_000_000u64,
                "browser_download_url": "https://example.invalid/ge-proton.tar.gz",
            }],
        })
    };
    std::fs::write(
        cache.join("ge-proton.30.json"),
        serde_json::json!([release(3), release(2), release(1)]).to_string(),
    )
    .unwrap();
    let games = root.join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    std::fs::write(
        games.join("proton-test.toml"),
        "[game]\nname = \"Testgame\"\n[settings]\nruntime = \"GE-Proton9-1\"\n",
    )
    .unwrap();
    let under = |remove: bool| {
        let image = draw(View {
            empty: true,
            panel: Some(Panel::Settings),
            drag: Some((SETTINGS_FIND, SETTINGS_FIND)),
            keys: &["p", "r", "o", "t", "o", "n", "9"],
            then_click: remove.then_some(USED_BUILD_REMOVE),
            ..View::default()
        })
        .ok()?;
        let scale = image.width() / WINDOW_SIZE.0 as u32;
        let ((x0, y0), (x1, y1)) = UNDER_USED_BUILD;
        let mut sum = 0u64;
        for y in (y0 as u32 * scale)..(y1 as u32 * scale) {
            for x in (x0 as u32 * scale)..(x1 as u32 * scale) {
                sum = sum.wrapping_mul(31).wrapping_add(hex(&image, x, y) as u64);
            }
        }
        Some(sum)
    };
    let Some(before) = under(false) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the question takes the next row's place, and nothing is removed before it's answered
    assert_ne!(under(true).unwrap(), before);
    assert!(runtimes.join("GE-Proton9-1").join("proton").is_file());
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
fn a_games_voices_are_asked_with_its_library() {
    let draw = |voices| {
        draw(View {
            empty: true,
            choosing: true,
            voices,
            ..View::default()
        })
    };
    let (Ok(without), Ok(with)) = (draw(false), draw(true)) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the dialog is taller by the languages: over its top edge there was only the darkened page
    let scale = without.height() / WINDOW_SIZE.1 as u32;
    let x = WINDOW_SIZE.0 as u32 / 2;
    let top = |i: &RgbaImage| {
        let ground = hex(i, x, 4 * scale);
        (4..WINDOW_SIZE.1 as u32 / 2).find(|y| hex(i, x, y * scale) != ground)
    };
    assert!(
        top(&with) <= top(&without),
        "{:?} {:?}",
        top(&with),
        top(&without)
    );
    assert_ne!(with, without);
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
fn uninstalling_your_own_game_offers_to_drop_it_from_the_library() {
    let draw = |own| {
        draw(View {
            empty: true,
            pretend: true,
            uninstalling: Some(""),
            own,
            ..View::default()
        })
    };
    let (Ok(store), Ok(own)) = (draw(false), draw(true)) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert!(store != own, "only your own games have the box");
}

#[test]
fn uninstall_offers_the_prefix_unless_another_game_uses_it() {
    let draw = |other, click| {
        draw(View {
            empty: true,
            pretend: true,
            uninstalling: Some(other),
            then_click: click,
            ..View::default()
        })
    };
    let (w, h) = WINDOW_SIZE;
    // the checkbox: at the question's left, a little under the window's middle
    let spot = Some((w / 2. - 182., h / 2. + 14.));
    let (Ok(off), Ok(on), Ok(shared), Ok(still)) = (
        draw("", None),
        draw("", spot),
        draw("Tidewater", None),
        draw("Tidewater", spot),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert!(off != on, "the checkbox can be turned on");
    assert!(shared == still, "a shared prefix has none");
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
    // what downloads now has a card at the top, where an empty window has nothing
    let scale = none.width() / WINDOW_SIZE.0 as u32;
    let at = |i: &RgbaImage| hex(i, 255 * scale, 300 * scale);
    assert_eq!(at(&none), DARK_FLYOUT);
    assert_ne!(at(&list), DARK_FLYOUT);
    // the dialog darkens the window around it
    assert_ne!(hex(&add, 4, 4), DARK_GROUND);
}

#[test]
fn downloads_are_paused_and_put_elsewhere_by_hand() {
    use ludrift_core::line::{self, Item};
    // what the page shows is pretended; what its buttons do reaches the real line
    let stands = [Item::Game(2), Item::Game(3), Item::Link(5), Item::Link(4)];
    for item in stands {
        line::join(line::Place {
            item,
            name: String::new(),
            paused: false,
            again: None,
        });
    }
    let view = || View {
        empty: true,
        panel: Some(Panel::Downloads),
        downloading: true,
        speeds: true,
        links: true,
        ..View::default()
    };
    // the third of those that wait, dropped on the first
    let dragged = draw(View {
        drag: Some(((600., 713.), (600., 573.))),
        ..view()
    });
    let order: Vec<Item> = line::places().iter().map(|p| p.item).collect();
    let paused = draw(View {
        then_click: Some((984., 390.)),
        ..view()
    });
    let held = (line::paused(Item::Game(2)), line::held());
    stands.into_iter().for_each(line::leave);
    if dragged.is_err() || paused.is_err() {
        eprintln!("skipped: no headless renderer here");
        return;
    }
    assert_eq!(
        order,
        [Item::Game(2), Item::Link(4), Item::Game(3), Item::Link(5)]
    );
    assert_eq!(held, (true, true));
}

#[test]
fn ways_to_start_show() {
    let view = |ways| View {
        empty: true,
        pretend: true,
        ways,
        ..View::default()
    };
    let (Ok(one), Ok(several)) = (draw(view(false)), draw(view(true))) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the arrow is there only with more than one way to start
    assert_ne!(one.as_raw(), several.as_raw());
}

#[test]
fn adding_a_game_shows_what_a_file_is() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("Cave Story.sh");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    let file: &'static str = Box::leak(format!("add-game:{}", script.display()).into_boxed_str());
    let view = |dialog| View {
        empty: true,
        pretend: true,
        dialog,
        ..View::default()
    };
    let (Ok(none), Ok(ask), Ok(program)) = (
        draw(view(None)),
        draw(view(Some("add-game"))),
        draw(view(Some(file))),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the dialog darkens the window around it
    assert_eq!(hex(&none, 4, 4), DARK_GROUND);
    assert_ne!(hex(&ask, 4, 4), DARK_GROUND);
    // a dropped file is looked at: the dialog asks for its name
    assert_ne!(ask.as_raw(), program.as_raw());
}

#[test]
fn adding_a_game_leads_to_the_makers_games() {
    let view = |dialog, page, drag| View {
        empty: true,
        pretend: true,
        size: (1200., 800.),
        page,
        dialog,
        drag,
        ..View::default()
    };
    // the line above the place for a file
    let line = Some(((600., 293.), (600., 293.)));
    let (Ok(library), Ok(store), Ok(led)) = (
        draw(view(None, Page::Library, None)),
        draw(view(None, Page::Store, None)),
        draw(view(Some("add-game"), Page::Library, line)),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the dialog is gone, and the Store is there: its whole row, not its front page
    assert_eq!(hex(&led, 4, 4), DARK_GROUND);
    assert_ne!(led.as_raw(), library.as_raw());
    assert_ne!(led.as_raw(), store.as_raw());
}

#[test]
fn a_code_is_redeemed_in_a_dialog() {
    let view = |dialog| View {
        empty: true,
        pretend: true,
        dialog,
        ..View::default()
    };
    let steps = [
        None,
        Some("redeem"),
        Some("redeem:AAAAA-BBBBB-CCCCC-DDDDD"),
        Some("redeem:out"),
        Some("redeem:failed"),
        Some("redeem:added"),
        Some("redeem:two"),
        Some("redeem:unsure"),
        Some("redeem:page"),
        Some("redeem:wallet"),
    ];
    let drawn: Result<Vec<_>, _> = steps.into_iter().map(|d| draw(view(d))).collect();
    let Ok(drawn) = drawn else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert_eq!(hex(&drawn[0], 4, 4), DARK_GROUND);
    assert_ne!(hex(&drawn[1], 4, 4), DARK_GROUND);
    // each step has something of its own to say
    for (n, one) in drawn.iter().enumerate() {
        let same = drawn[..n].iter().any(|o| o.as_raw() == one.as_raw());
        assert!(!same, "{:?} looks like another", steps[n]);
    }
}

#[test]
fn a_games_pictures_are_narrowed_and_seen_larger() {
    let view = |dialog| View {
        empty: true,
        pretend: true,
        dialog: Some(dialog),
        ..View::default()
    };
    let pictures = view("pictures");
    let click = |x, y| Some(((x, y), (x, y)));
    // the button on the second picture, which shows while the pointer is over it
    let larger = |keys| View {
        hover: Some((580., 500.)),
        drag: click(618., 572.),
        keys,
        ..pictures
    };
    let all = [
        view("pictures-loading"),
        view("pictures-no-key"),
        pictures,
        // "Style", then "Blurred"
        View {
            drag: click(432., 396.),
            then_click: Some((450., 541.)),
            ..pictures
        },
        larger(&[]),
        larger(&["right"]),
        larger(&["escape"]),
        larger(&["escape", "escape"]),
    ];
    let mut drawn = Vec::new();
    for view in all {
        let Ok(image) = draw(view) else {
            eprintln!("skipped: no headless renderer here");
            return;
        };
        drawn.push(image);
    }
    let [loading, keyless, list, blurred, large, next, back, closed] = &drawn[..] else {
        unreachable!()
    };
    // (in the third picture's place: a shape, nothing, a picture)
    let at = |image| hex(image, 1403, 1029);
    assert_ne!(at(loading), at(keyless));
    assert_ne!(at(loading), at(list));
    assert_ne!(at(list), at(blurred));
    // the larger one covers the window; Esc closes it first, and then the settings
    assert_ne!(hex(large, 1320, 400), hex(back, 1320, 400));
    assert_ne!(hex(large, 1320, 1000), hex(next, 1320, 1000));
    // (the settings alone: another test may leave a note on the page behind them)
    let settings =
        |image| image::imageops::crop_imm::<RgbaImage>(image, 350, 250, 1920, 1270).to_image();
    assert!(
        settings(back) == settings(list),
        "the list isn't as it was before the larger one"
    );
    // (under the tabs' names)
    assert_ne!(hex(back, 500, 1400), hex(closed, 500, 1400));
}

#[test]
fn an_installers_music_has_a_button() {
    let view = |dialog| View {
        empty: true,
        pretend: true,
        dialog: Some(dialog),
        ..View::default()
    };
    let (Ok(heard), Ok(muted)) = (draw(view("installing")), draw(view("installing-muted"))) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the button shows which it is
    assert_ne!(heard.as_raw(), muted.as_raw());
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
    // only what the keys change: the games, and the top of Downloads (the game's details
    // below load from the network, at their own pace)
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
        theme::RAIL_WIDTH + 16. + library_width(),
        500.,
    );
    // Downloads' title bar, right of its title
    let panel = (600., 94., 1080., 138.);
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
    let scale = image.height() / 720;
    assert!(scale >= 1);
    assert_eq!(image.width(), 900 * scale);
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
