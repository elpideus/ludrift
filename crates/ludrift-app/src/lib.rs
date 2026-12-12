//! Ludrift's window (GPUI): one of the front ends over the engine's actions.
//!
//! The window is only a front end: it shows what the engine's actions return and calls actions when
//! you click, exactly like the terminal and the MCP server do. It holds no feature logic of its own.
//!
//! - [`data`]: what the library's actions return, loaded in the background.
//! - [`theme`]: colours and sizes, in one place.
//! - [`shell`]: the frame (rail, page area, floating panels) and which page or panel is open.
//! - [`pages`]: what each page shows (Library, Store, Clips).
//! - [`panels`]: the floating panels (Stats, Downloads, Settings).
//!
//! The views live in this library so that tools can use them without a screen: the `shot` example
//! renders any page to a PNG, and the tests in `tests/` render the window and check its pixels.

pub mod assets;
pub mod data;
pub mod pages;
pub mod panels;
pub mod shell;
pub mod theme;

/// The window's starting size, in logical pixels.
pub const WINDOW_SIZE: (f32, f32) = (1320., 840.);
