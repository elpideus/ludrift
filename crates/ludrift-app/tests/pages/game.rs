//! The game's page and its right-click menus.

use crate::support::headless::{View, render_in, turn};
use crate::{draw, scratch};
use image::RgbaImage;
use image::imageops::crop_imm;
use ludrift_app::theme;
use ludrift_core::Caller;
use serde_json::json;

/// The first two pretend games' covers, and from there "Remove from library…" in the menu.
const FIRST_COVER: (f32, f32) = (157., 194.);
const SECOND_COVER: (f32, f32) = (256., 194.);
const REMOVE: (f32, f32) = (100., 348.);

#[test]
fn a_covers_menu_acts_on_its_own_game_not_the_one_on_the_page() {
    let programs = scratch().join("programs");
    std::fs::create_dir_all(&programs).unwrap();
    // no other picture is drawn while the scratch library has games
    let turn = turn();
    // (another test leaves the first one's "It didn't start" on its page, behind the question)
    ludrift_app::play::forget_failure(1);
    let engine = ludrift_modules::engine().unwrap();
    // the pretend games, in the scratch library too: what the menu asks of them has an answer
    let games = ["Cuphead", "Syberia", "Warframe"];
    for (i, name) in games.iter().enumerate() {
        let program = programs.join(name);
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        let input = json!({ "name": name, "program": program });
        let added = engine.call(Caller::Window, "game.add", input).unwrap();
        assert_eq!(added["id"], json!(i + 1));
    }
    // the question "Remove from library…" asks, of a game while one's page shows
    let asked = |on_page: i64, cover: (f32, f32)| {
        let view = View {
            pretend: true,
            empty: true,
            select: Some(on_page),
            right: Some(cover),
            then_click: Some((cover.0 + REMOVE.0, cover.1 + REMOVE.1)),
            ..View::default()
        };
        let window = render_in(&turn, view);
        window.map(|w| -> RgbaImage { crop_imm(&w, 900, 600, 840, 480).to_image() })
    };
    let questions = [(1, SECOND_COVER), (2, SECOND_COVER), (1, FIRST_COVER)]
        .map(|(on_page, cover)| asked(on_page, cover));
    for name in games {
        let input = json!({ "game": name });
        engine.call(Caller::Window, "game.remove", input).unwrap();
    }
    let [Ok(second), Ok(second_on_page), Ok(first)] = questions else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    // it names the game clicked, whichever is on the page
    assert!(second == second_on_page);
    assert!(second != first);
}

/// The pretend game's shown picture, the first line of its menu from there, and a blank of the
/// rail, darker while the viewer is over the window.
const PICTURE: (f32, f32) = (714., 510.);
const VIEW_LARGE: (f32, f32) = (40., 18.);
const RAIL_BLANK: (f32, f32) = (50., 560.);

#[test]
fn a_pictures_menu_shows_it_large() {
    // the second game: another test leaves the first one's "It didn't start" over its page
    let menu = View {
        pretend: true,
        media: true,
        select: Some(2),
        right: Some(PICTURE),
        ..View::default()
    };
    let Ok(open) = draw(menu) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let large = draw(View {
        then_click: Some((PICTURE.0 + VIEW_LARGE.0, PICTURE.1 + VIEW_LARGE.1)),
        ..menu
    })
    .unwrap();
    let scale = open.width() / ludrift_app::WINDOW_SIZE.0 as u32;
    let rail =
        |w: &RgbaImage| *w.get_pixel(RAIL_BLANK.0 as u32 * scale, RAIL_BLANK.1 as u32 * scale);
    // a right click alone opens nothing over the window
    assert_ne!(rail(&open), rail(&large));
}

/// A pretend game's page scrolled past its big picture, over the page.
const PAST_THE_PICTURE: ((f32, f32), f32) = ((800., 300.), 420.);

#[test]
fn the_play_bar_stays_at_the_top_past_the_picture() {
    let page = View {
        pretend: true,
        media: true,
        // the third game: other tests leave marks on the first two's pages
        select: Some(3),
        // low, so the page is longer than the window
        size: (1320., 440.),
        ..View::default()
    };
    // the page beside the library column, down to under where the bar sticks
    let top = |w: &RgbaImage| {
        let scale = w.width() / 1320;
        let (left, right) = (450 * scale, 1000 * scale);
        crop_imm(w, left, 12 * scale, right - left, 70 * scale).to_image()
    };
    let accent = |w: &RgbaImage| {
        let gpui_kit::Rgba { r, g, b, .. } = theme::accent();
        let accent = [r, g, b].map(|c| (c * 255.).round() as u8);
        w.pixels().filter(|p| p.0[..3] == accent).count()
    };
    let Ok(still) = draw(page) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    let scrolled = draw(View {
        scroll: Some(PAST_THE_PICTURE),
        ..page
    })
    .unwrap();
    // its button, in the accent colour, is there only once the page is scrolled
    assert!(accent(&top(&scrolled)) > accent(&top(&still)) + 1000);
    // a page that fits the window doesn't scroll: its bar stays where it is
    let whole = View {
        size: (1320., 840.),
        ..page
    };
    let turned = draw(View {
        scroll: Some(PAST_THE_PICTURE),
        ..whole
    })
    .unwrap();
    assert!(top(&turned) == top(&draw(whole).unwrap()));
    // another game's page starts from its top
    let other = View {
        drag: Some((SECOND_COVER, SECOND_COVER)),
        ..page
    };
    let from_top = draw(other).unwrap();
    let after_scroll = draw(View {
        scroll: Some(PAST_THE_PICTURE),
        ..other
    })
    .unwrap();
    assert!(top(&from_top) == top(&after_scroll));
}
