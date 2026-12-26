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

/// Whether a spot of the picker's list has a pixel like this around it.
fn around(image: &RgbaImage, (x, y): (f32, f32), like: impl Fn(u32) -> bool) -> bool {
    let scale = image.width() / WINDOW_SIZE.0 as u32;
    let near = |at: f32| (at as u32 - 6) * scale..(at as u32 + 6) * scale;
    near(x).any(|x| near(y).any(|y| like(hex(image, x, y))))
}

/// Whether something is drawn there.
fn drawn(image: &RgbaImage, at: (f32, f32)) -> bool {
    around(image, at, |pixel| pixel != DARK_FLYOUT)
}

/// Whether it's a tick, in the accent's colour: a long name ends there too, in grey.
fn ticked(image: &RgbaImage, at: (f32, f32)) -> bool {
    around(image, at, |pixel| {
        let [_, r, g, b] = pixel.to_be_bytes();
        r.max(g).max(b) - r.min(g).min(b) > 40
    })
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

/// Under GE-Proton's two builds, Proton-CachyOS: its Latest, then the system package's build.
const PACKAGE_TICK: (f32, f32) = (1068., 566.);

#[test]
fn a_packages_build_is_ticked_by_its_folder_and_by_its_name() {
    builds();
    let package = scratch().join("SYSTEM/proton-cachyos-slr");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("proton"), "#!/bin/sh\n").unwrap();
    let name = "proton-cachyos-11.0-20261204 (steam linux runtime)";
    let vdf = format!("\"display_name\" \"{name}\"\n");
    std::fs::write(package.join("compatibilitytool.vdf"), vdf).unwrap();
    let picked = |id: &'static str, build: &str| {
        let set = format!("runtime = \"{build}\"");
        let image = game_with(id, &set, "compat", Some(PICKER))?;
        Some(ticked(&image, PACKAGE_TICK))
    };
    let Some(folder) = picked("names-folder", "proton-cachyos-slr") else {
        return;
    };
    assert!(folder);
    assert_eq!(picked("names-name", name), Some(true));
    // the source of nearly that name is another choice
    assert_eq!(picked("names-source", "proton-cachyos"), Some(false));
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

/// The first lines of the list where a game has a Linux version: that one, then the default build.
const FIRST_TICK: (f32, f32) = (1068., 349.);
const SECOND_TICK: (f32, f32) = (1068., 379.);
/// How far right of there they are where nothing is set: no button to undo it stands at the end.
const UNSET: f32 = 28.;

#[test]
fn a_linux_version_is_picked_above_the_builds() {
    builds();
    // Steam's app cache: 20 has a Linux version, 30 too and Valve picks Proton for it
    let steam = scratch().join("Games/Launchers/Steam/home/.local/share/Steam/appcache");
    std::fs::create_dir_all(&steam).unwrap();
    let cache = include_bytes!("../fixtures/steam-appinfo.vdf");
    std::fs::write(steam.join("appinfo.vdf"), cache).unwrap();
    let list = |app: &'static str, build: &str| {
        let games = scratch().join("CONFIG/games");
        std::fs::create_dir_all(&games).unwrap();
        let set = match build {
            "" => String::new(),
            build => format!("runtime = \"{build}\"\n"),
        };
        let text = format!("[game]\nname = \"Cuphead\"\nsteam = {app}\n[settings]\n{set}");
        std::fs::write(games.join("on-steam.toml"), text).unwrap();
        let image = draw(View {
            pretend: true,
            empty: true,
            tab: Some("compat"),
            steam: Some(app),
            drag: Some((PICKER, PICKER)),
            ..View::default()
        });
        let image = image.ok()?;
        let right = if build.is_empty() { UNSET } else { 0. };
        Some([FIRST_TICK, SECOND_TICK].map(|(x, y)| ticked(&image, (x + right, y))))
    };
    let (first, second) = (Some([true, false]), Some([false, true]));
    let Some(itself) = list("20", "") else {
        eprintln!("skipped: no headless renderer here");
        return;
    };
    assert_eq!(Some(itself), first);
    // asked for by its name: the same line
    assert_eq!(list("20", "native"), first);
    assert_eq!(list("20", "proton"), second);
    assert_eq!(list("30", ""), first);
    assert_eq!(list("30", "native"), second);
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
