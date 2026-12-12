//! Colours and sizes, in one place. Dark only for now; light mode and the system accent colour
//! (through the XDG settings portal) come with the theming work in milestone 1.

use gpui::{Rgba, rgb};

/// The window's background, behind the islands.
pub fn ground() -> Rgba {
    rgb(0x0d0d0f)
}

/// An island: the rail, the library column, a page.
pub fn island() -> Rgba {
    rgb(0x1b1b1e)
}

/// Something raised on an island: a card, a button, a floating panel.
pub fn raised() -> Rgba {
    rgb(0x25252a)
}

/// Hover on raised things.
pub fn hover() -> Rgba {
    rgb(0x303036)
}

/// Thin edges and dividers.
pub fn edge() -> Rgba {
    rgb(0x34343a)
}

pub fn text() -> Rgba {
    rgb(0xececec)
}

/// Secondary text: labels, hints.
pub fn text_dim() -> Rgba {
    rgb(0xa3a3aa)
}

/// The accent colour (later: the user's, or the system's).
pub fn accent() -> Rgba {
    rgb(0x56bcc5)
}

/// Text on the accent colour.
pub fn on_accent() -> Rgba {
    rgb(0x0d0d0f)
}

/// The rail's width.
pub const RAIL_WIDTH: f32 = 84.;
/// The library column's starting width (resizable later).
pub const LIBRARY_WIDTH: f32 = 340.;
/// A floating panel's width.
pub const PANEL_WIDTH: f32 = 420.;
