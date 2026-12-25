//! A game's settings: advice and explanations.

use crate::support::headless::View;
use crate::{draw, scratch};

// in the Graphics tab: Frame cap's row, and under it the advice's button and ×
const CAP_ROW: (f32, f32) = (800., 326.);
const CAP_ADVICE: (f32, f32) = (1080., 372.);
const CAP_ADVICE_AWAY: (f32, f32) = (1114., 372.);
// the first line of the menu a right click there opens
const FIRST_OF_MENU: (f32, f32) = (880., 343.);

/// A cap the 60 Hz test screen can't reach, with VSync on (whose own advice is waved away, so the
/// rows stand where they always do).
const CAPPED: &str = "[settings]\nvsync = \"on\"\nframe_cap = 90\n\n[advice]\nvsync-own = false\n";

/// Opens a game's Graphics tab, clicks, and gives its settings file as it is then.
fn after(id: &'static str, clicks: View) -> Option<String> {
    let games = scratch().join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    let file = games.join(format!("{id}.toml"));
    let game = format!("[game]\nname = \"Cuphead\"\nstore = \"epic\"\nstore_id = \"{id}\"\n\n");
    std::fs::write(&file, game + CAPPED).unwrap();
    let view = View {
        pretend: true,
        empty: true,
        tab: Some("graphics"),
        store_id: Some(id),
        ..clicks
    };
    if draw(view).is_err() {
        eprintln!("skipped: no headless renderer here");
        return None;
    }
    Some(std::fs::read_to_string(file).unwrap())
}

#[test]
fn an_advices_button_makes_its_change() {
    let Some(file) = after(
        "takes-advice",
        View {
            then_click: Some(CAP_ADVICE),
            ..View::default()
        },
    ) else {
        return;
    };
    assert!(!file.contains("frame_cap = 90"), "{file}");
    assert!(file.contains("vsync = \"on\""), "{file}");
}

#[test]
fn advice_waved_away_stays_away_for_the_game() {
    let Some(file) = after(
        "waves-advice-away",
        View {
            then_click: Some(CAP_ADVICE_AWAY),
            ..View::default()
        },
    ) else {
        return;
    };
    assert!(file.contains("cap-over = false"), "{file}");
    assert!(file.contains("frame_cap = 90"), "{file}");
}

#[test]
fn a_right_click_on_a_setting_resets_it() {
    let Some(file) = after(
        "resets-a-setting",
        View {
            right: Some(CAP_ROW),
            then_click: Some(FIRST_OF_MENU),
            ..View::default()
        },
    ) else {
        return;
    };
    assert!(!file.contains("frame_cap"), "{file}");
    assert!(file.contains("vsync = \"on\""), "{file}");
}
