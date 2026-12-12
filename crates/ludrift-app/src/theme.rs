//! Colours and sizes, in one place. Dark only for now; light mode and the system accent colour
//! (through the XDG settings portal) come with the theming work in milestone 1.

use gpui_kit::{Rgba, SharedString, rgb};
use std::sync::OnceLock;

/// The desktop's interface font: whatever fontconfig gives for `sans-serif` (Noto Sans on KDE,
/// Cantarell or Adwaita Sans on GNOME…). gpui's own default (".SystemUIFont") isn't a real font on
/// Linux: text then falls back to a font without its bold weights.
pub fn ui_font() -> SharedString {
    static FONT: OnceLock<SharedString> = OnceLock::new();
    FONT.get_or_init(|| font_for("sans-serif", "Noto Sans"))
        .clone()
}

/// The desktop's monospaced font (commands, action names, values): fontconfig's `monospace`.
pub fn mono_font() -> SharedString {
    static FONT: OnceLock<SharedString> = OnceLock::new();
    FONT.get_or_init(|| font_for("monospace", "Noto Sans Mono"))
        .clone()
}

/// The font family fontconfig picks for a generic name.
fn font_for(generic: &str, fallback: &str) -> SharedString {
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", generic])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
        .into()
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

/// Applies Ludrift's colours and font to GPUI Kit's components (inputs, buttons, menus, lists):
/// dark mode first, then the palette above on top of it.
pub fn apply(cx: &mut gpui_kit::App) {
    use gpui_kit::component::{Theme, ThemeMode};
    let c = |rgba: Rgba| -> gpui_kit::Hsla { rgba.into() };
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        t.background = c(ground());
        t.foreground = c(text());
        t.border = c(edge());
        t.input = c(edge());
        t.primary = c(accent());
        t.primary_hover = c(rgb(0xa3e2b8));
        t.primary_active = c(rgb(0x7ccb97));
        t.primary_foreground = c(on_accent());
        // buttons have their own colours, apart from the ones above
        t.button_primary = c(accent());
        t.button_primary_hover = c(rgb(0xa3e2b8));
        t.button_primary_active = c(rgb(0x7ccb97));
        t.button_primary_foreground = c(on_accent());
        t.button = c(control());
        t.button_hover = c(hover());
        t.button_active = c(hover());
        t.button_foreground = c(text());
        t.button_secondary = c(control());
        t.button_secondary_hover = c(hover());
        t.button_secondary_active = c(hover());
        t.button_secondary_foreground = c(text());
        t.switch = c(accent());
        t.slider_bar = c(accent());
        t.slider_thumb = c(text());
        t.progress_bar = c(accent());
        t.link = c(accent());
        t.scrollbar_thumb = c(edge());
        t.scrollbar_thumb_hover = c(rgb(0x3a3a3a));
        t.secondary = c(control());
        t.secondary_hover = c(hover());
        t.secondary_active = c(hover());
        t.secondary_foreground = c(text());
        t.accent = c(hover());
        t.accent_foreground = c(text());
        t.muted = c(control());
        t.muted_foreground = c(text_dim());
        t.popover = c(flyout());
        t.popover_foreground = c(text());
        // `t.list` alone is the theme's list *settings*: the colour is on `colors`
        t.colors.list = c(island());
        t.list_even = c(island());
        t.list_head = c(card());
        t.list_hover = c(hover());
        t.list_active = c(control());
        t.list_active_border = c(accent());
        t.ring = c(accent());
        t.selection = c(rgb(0x2f4a39));
        t.caret = c(accent());
        t.font_family = ui_font();
        t.mono_font_family = mono_font();
    });
}

/// The rail's width.
pub const RAIL_WIDTH: f32 = 84.;
/// The library column's starting width (resizable later).
pub const LIBRARY_WIDTH: f32 = 340.;
/// A floating panel's width.
pub const PANEL_WIDTH: f32 = 420.;
/// A cover in the library column (2:3, Steam's capsule shape).
pub const COVER_W: f32 = 92.;
pub const COVER_H: f32 = 138.;
/// Covers per row in the library column.
pub const COVERS_PER_ROW: usize = 3;
