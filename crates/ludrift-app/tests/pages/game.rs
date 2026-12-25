//! The game's page and its right-click menus.

use crate::scratch;
use crate::support::headless::{View, render_in, turn};
use image::RgbaImage;
use image::imageops::crop_imm;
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
