//! The other windows of a game, and adding one.

use crate::draw;
use crate::support::headless::View;
use image::RgbaImage;

/// Where the beta branch's row and the search box are on the Steam game's Versions tab.
const BETA_ROW: (f32, f32) = (220., 415.);
const SEARCH: (f32, f32) = (466., 230.);

fn versions(view: View) -> Result<RgbaImage, String> {
    draw(View {
        dialog: Some("versions:steam"),
        ..view
    })
}

#[test]
fn a_branchs_row_has_a_menu() {
    let left = versions(View {
        then_click: Some(BETA_ROW),
        ..View::default()
    });
    let right = versions(View {
        right: Some(BETA_ROW),
        ..View::default()
    });
    let (Ok(left), Ok(right)) = (left, right) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // the pointer is at the same place in both: only the menu differs
    assert!(left != right, "a right click opens the branch's menu");
}

#[test]
fn the_search_narrows_the_versions() {
    let typed = |keys| {
        versions(View {
            then_click: Some(SEARCH),
            keys,
            ..View::default()
        })
    };
    let (Ok(all), Ok(some), Ok(none)) = (typed(&[]), typed(&["b", "e"]), typed(&["q", "q"])) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // under the box: every list, the ones left, the card that says nothing matches
    let under = |image: &RgbaImage| {
        let scale = image.width() / ludrift_app::WINDOW_SIZE.0 as u32;
        let top = (SEARCH.1 as u32 + 30) * scale;
        image::imageops::crop_imm(image, 0, top, image.width(), image.height() - top).to_image()
    };
    assert!(under(&all) != under(&some));
    assert!(under(&some) != under(&none));
}

#[test]
fn tab_stays_in_a_dialog() {
    let pressed = |keys| {
        draw(View {
            pretend: true,
            dialog: Some("proton:#1"),
            keys,
            ..View::default()
        })
    };
    let (Ok(none), Ok(few), Ok(back)) = (
        pressed(&[]),
        pressed(&["tab", "tab", "tab", "tab", "tab", "tab", "tab"]),
        pressed(&["shift-tab"]),
    ) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // beside the dialog: the rail and the library's games, where the focus would show
    let beside = |image: &RgbaImage| {
        let wide = 250 * image.width() / ludrift_app::WINDOW_SIZE.0 as u32;
        image::imageops::crop_imm(image, 0, 0, wide, image.height()).to_image()
    };
    assert!(beside(&none) == beside(&few), "Tab leaves the dialog");
    assert!(
        beside(&none) == beside(&back),
        "Shift+Tab leaves the dialog"
    );
    assert!(none != back, "Shift+Tab goes to something in the dialog");
}
