//! The library column: reading the stores again, filters, sorting.

use crate::support::headless::View;
use crate::*;
use ludrift_app::data::Layout;

/// Three pretend games in a list, 1320 × 840.
fn games() -> View {
    View {
        pretend: true,
        empty: true,
        layout: Layout::List,
        ..View::default()
    }
}

/// The library column's left and right edges.
fn column() -> (f32, f32) {
    let left = theme::RAIL_WIDTH + 16.;
    (left, left + library_width())
}

/// The column's games: what's under its two lines.
fn rows() -> (f32, f32, f32, f32) {
    let (left, right) = column();
    (left, 90., right, 820.)
}

/// Whether two pictures are the same there (left, top, right, bottom).
fn same(a: &RgbaImage, b: &RgbaImage, (l, t, r, d): (f32, f32, f32, f32)) -> bool {
    let scale = a.width() / WINDOW_SIZE.0 as u32;
    (l as u32 * scale..r as u32 * scale)
        .all(|x| (t as u32 * scale..d as u32 * scale).all(|y| hex(a, x, y) == hex(b, x, y)))
}

/// Draws them all, or none without a headless renderer.
fn all<const N: usize>(views: [View; N]) -> Option<[RgbaImage; N]> {
    let mut images = Vec::new();
    for view in views {
        match draw(view) {
            Ok(image) => images.push(image),
            Err(e) => {
                eprintln!("skipped: no headless renderer here ({e})");
                return None;
            }
        }
    }
    images.try_into().ok()
}

#[test]
fn a_search_narrows_the_games_and_escape_brings_them_back() {
    let typed = |keys: &'static [&'static str]| View { keys, ..games() };
    let Some([plain, found, back]) = all([
        games(),
        typed(&["ctrl-f", "s", "y", "b"]),
        typed(&["ctrl-f", "s", "y", "b", "escape"]),
    ]) else {
        return;
    };
    assert!(!same(&plain, &found, rows()), "the search showed all games");
    assert!(
        same(&plain, &back, rows()),
        "Escape didn't empty the search"
    );
}

#[test]
fn a_reload_says_what_came_without_moving_the_games() {
    let reloaded = |which| View {
        reloaded: Some(which),
        ..games()
    };
    let Some([plain, nothing, new, out]) = all([
        games(),
        reloaded("nothing"),
        reloaded("new"),
        reloaded("out"),
    ]) else {
        return;
    };
    let (left, right) = column();
    let line = (left, 60., right, 86.);
    assert!(!same(&plain, &nothing, line), "it doesn't say there's none");
    assert!(same(&plain, &nothing, rows()), "the games moved");
    // two games came: they're marked
    assert!(!same(&nothing, &new, line), "it doesn't say what came");
    assert!(!same(&plain, &new, rows()), "the new games aren't marked");
    // two stores couldn't be asked: they say so over the games
    assert!(!same(&plain, &out, (left, 90., right, 200.)));
}

#[test]
fn a_filter_in_use_shows_over_the_games() {
    let (left, right) = column();
    // the filters' button, the fourth from the right, then "Not installed"
    let button = (right - 12. - 32. * 3.5 - 8. * 3., 36.);
    let picked = View {
        then_click: Some(button),
        last_click: Some((button.0 + 30., 111.)),
        ..games()
    };
    let Some([plain, filtered]) = all([games(), picked]) else {
        return;
    };
    // its chip, where the line with the number of games was
    let chips = (left + 12., 60., left + 130., 90.);
    assert!(!same(&plain, &filtered, chips), "no chip");
    // every pretend game is installed: none is left, and the column says so
    assert!(!same(&plain, &filtered, rows()));
    let first = (left + 20., 130., right - 20., 200.);
    assert!(!same(&plain, &filtered, first));
}

#[test]
fn a_right_click_on_the_column_opens_its_menu() {
    let (left, _) = column();
    let Some([plain, menu]) = all([
        games(),
        View {
            right: Some((left + 60., 600.)),
            ..games()
        },
    ]) else {
        return;
    };
    let beside = (left + 70., 610., left + 150., 700.);
    assert!(!same(&plain, &menu, beside), "no menu opened");
    let scale = menu.width() / WINDOW_SIZE.0 as u32;
    let (x, y) = ((left + 64.) as u32 * scale, 604 * scale);
    assert_eq!(hex(&menu, x, y), DARK_FLYOUT);
}

#[test]
fn a_game_under_two_stores_is_chosen_under_both() {
    let (left, _) = column();
    let click = |y: f32| View {
        then_click: Some((left + 120., y)),
        by_store: true,
        ..games()
    };
    // Syberia, the second game under Steam and under Epic
    let Some([plain, first, second]) = all([
        View {
            by_store: true,
            ..games()
        },
        click(191.),
        click(360.),
    ]) else {
        return;
    };
    let page = (left + 400., 20., WINDOW_SIZE.0 - 20., 300.);
    assert!(!same(&plain, &first, page), "it isn't on the page");
    assert!(same(&first, &second, page), "the second didn't answer");
}

#[test]
fn an_open_menu_keeps_the_games_in_their_places() {
    let (left, right) = column();
    let menu = |comes: bool| View {
        right: Some((left + 100., 120.)),
        comes,
        ..games()
    };
    let Some([still, came, closed]) = all([
        menu(false),
        menu(true),
        View {
            // beside the menu: it closes
            then_click: Some((right + 500., 700.)),
            ..menu(true)
        },
    ]) else {
        return;
    };
    // the first games, and the menu over them
    let there = (left, 90., right, 500.);
    assert!(same(&still, &came, there), "the menu's game moved");
    // then the new one is there, first
    let under = (left, 230., right, 270.);
    assert!(!same(&came, &closed, under), "the new game didn't come");
}
