//! Colours and sizes, in one place. Dark only for now; light mode and the system accent colour
//! (through the XDG settings portal) come with the theming work in milestone 1.

use gpui_kit::{Rgba, SharedString, rgb};
use std::sync::OnceLock;

/// The desktop's interface font: whatever fontconfig gives for `sans-serif` (Noto Sans on KDE,
/// Cantarell or Adwaita Sans on GNOME…). gpui's own default (".SystemUIFont") isn't a real font on
/// Linux: text then falls back to a font without its bold weights.
pub fn ui_font() -> SharedString {
    static FONT: OnceLock<SharedString> = OnceLock::new();
    FONT.get_or_init(|| {
        std::process::Command::new("fc-match")
            .args(["-f", "%{family[0]}", "sans-serif"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Noto Sans".to_string())
            .into()
    })
    .clone()
}

// Colours: neutral, Fluent-style dark greys (Windows 11 layering: ground, then islands, then cards,
// then controls, each a step lighter), with a pastel accent. They match the desktop palette Ludrift
// is developed on (the "Elpideus Dark" KDE theme).

/// The window's background, behind the islands (Fluent: the base layer).
pub fn ground() -> Rgba {
    rgb(0x0e0e0e)
}

/// An island: the rail, the library column, a page.
pub fn island() -> Rgba {
    rgb(0x171717)
}

/// A card on an island: the Play bar, the bento cards.
pub fn card() -> Rgba {
    rgb(0x1c1c1c)
}

/// Controls: the search box, buttons, inputs.
pub fn control() -> Rgba {
    rgb(0x252525)
}

/// Hover on islands, cards and controls.
pub fn hover() -> Rgba {
    rgb(0x2c2c2c)
}

/// Floating panels and popups (Fluent: a flyout).
pub fn flyout() -> Rgba {
    rgb(0x121212)
}

/// 1 px edges: around cards and floating panels.
pub fn edge() -> Rgba {
    rgb(0x2e2e2e)
}

pub fn text() -> Rgba {
    rgb(0xebebeb)
}

/// Secondary text: labels, hints.
pub fn text_dim() -> Rgba {
    rgb(0xa0a0a0)
}

/// The accent colour: mint for now. Milestone 1 follows the system accent (XDG settings portal).
pub fn accent() -> Rgba {
    rgb(0x8fd9a8)
}

/// Text on the accent colour.
pub fn on_accent() -> Rgba {
    rgb(0x0f1f15)
}

/// The rail's width.
pub const RAIL_WIDTH: f32 = 84.;
/// The library column's starting width (resizable later).
pub const LIBRARY_WIDTH: f32 = 340.;
/// A floating panel's width.
pub const PANEL_WIDTH: f32 = 420.;
