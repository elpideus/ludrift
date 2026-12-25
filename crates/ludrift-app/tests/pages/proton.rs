//! Proton and Wine: builds, "Latest", updating by themselves.

use crate::support::headless::View;
use crate::{DARK_FLYOUT, WINDOW_SIZE, draw, game_with, hex, scratch};
use image::RgbaImage;
use ludrift_app::shell::Panel;

/// The Proton picker in a game's settings, and where the tick is on the first lines of the list it
/// opens: GE-Proton's Latest, then its newest build.
const PICKER: (f32, f32) = (1080., 276.);
const LATEST_TICK: (f32, f32) = (1068., 412.);
const NEWEST_TICK: (f32, f32) = (1068., 442.);

/// Two GE-Proton builds, as Ludrift unpacks them (nothing runs them).
fn builds() {
    for build in ["GE-Proton9-1", "GE-Proton9-2"] {
        let folder = scratch().join("Games/Runtimes").join(build);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("proton"), "#!/bin/sh\n").unwrap();
    }
}

/// Whether something is drawn around a spot of the picker's list.
fn drawn(image: &RgbaImage, (x, y): (f32, f32)) -> bool {
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let around = |at: f32| (at as u32 - 6) * scale..(at as u32 + 6) * scale;
    around(x).any(|x| around(y).any(|y| hex(image, x, y) != DARK_FLYOUT))
}

#[test]
fn a_sources_builds_start_with_its_latest() {
    builds();
    let ticks = |id: &'static str, build: &str| {
        let image = game_with(
            id,
            &format!("runtime = \"{build}\""),
            "compat",
            Some(PICKER),
        )?;
        Some([LATEST_TICK, NEWEST_TICK].map(|at| drawn(&image, at)))
    };
    // following the source, or set to the very build that's its newest now
    let Some(latest) = ticks("follows-latest", "ge-proton") else {
        return;
    };
    assert_eq!(latest, [true, false]);
    let newest = ticks("names-newest", "GE-Proton9-2").unwrap();
    assert_eq!(newest, [false, true]);
}

#[test]
fn the_picker_finds_latest() {
    builds();
    let game = scratch().join("CONFIG/games/finds-latest.toml");
    std::fs::create_dir_all(game.parent().unwrap()).unwrap();
    let text = "[game]\nname = \"Cuphead\"\nstore = \"epic\"\nstore_id = \"finds-latest\"\n";
    std::fs::write(&game, text).unwrap();
    let drawn = draw(View {
        pretend: true,
        empty: true,
        tab: Some("compat"),
        store_id: Some("finds-latest"),
        drag: Some((PICKER, PICKER)),
        // Enter picks the first one found
        keys: &["l", "a", "t", "e", "s", "t", "enter"],
        ..View::default()
    });
    if drawn.is_err() {
        eprintln!("skipped: no headless renderer here");
        return;
    }
    let saved = std::fs::read_to_string(&game).unwrap();
    assert!(saved.contains("runtime = \"ge-proton\""), "{saved}");
}

/// Settings' search box; "sarek" leaves only the sources, DW-Proton the third, its Auto-update
/// switch at the end (the end of it that's filled when it's on).
const FIND: (f32, f32) = (300., 147.);
const DW_SWITCH: (f32, f32) = (1090., 413.);

#[test]
fn a_source_has_a_switch_for_updating_by_itself() {
    let page = |click: Option<(f32, f32)>| {
        let image = draw(View {
            empty: true,
            panel: Some(Panel::Settings),
            drag: Some((FIND, FIND)),
            keys: &["s", "a", "r", "e", "k"],
            then_click: click,
            ..View::default()
        })
        .ok()?;
        let scale = image.width() / WINDOW_SIZE.0 as u32;
        Some(hex(
            &image,
            DW_SWITCH.0 as u32 * scale,
            DW_SWITCH.1 as u32 * scale,
        ))
    };
    let kept = || {
        let prefs = std::fs::read_to_string(scratch().join("CONFIG/ludrift.toml"));
        prefs.is_ok_and(|text| text.contains("\"dw-proton\""))
    };
    let Some(off) = page(None) else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert!(!kept());
    assert_ne!(page(Some(DW_SWITCH)).unwrap(), off);
    assert!(kept());
}
