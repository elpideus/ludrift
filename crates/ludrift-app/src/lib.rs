//! Ludrift's window (GPUI): one of the front ends over the engine's actions.
//!
//! The window is only a front end: it shows what the engine's actions return and calls actions when
//! you click, exactly like the terminal and the MCP server do. It holds no feature logic of its own.
//!
//! - [`data`]: what the library's actions return, loaded in the background.
//! - [`theme`]: colours and sizes, in one place.
//! - [`shell`]: the frame (rail, page area, floating panels) and which page or panel is open.
//! - [`pages`]: the Library page and the game page.
//! - [`store`]: the Store page: Steam's shop window, categories, search, each game's page.
//! - [`offers`]: a price list (a game's page, the Store).
//! - [`rich`]: rich text (store descriptions, news posts) with pictures and clips.
//! - [`remote`]: pictures and site icons from the web, kept for the whole program.
//! - [`help`]: settings' rows, cards, tabs and explanations (tips and the (i)).
//! - [`column`]: the library column's menus, its line over the games, their marks; [`finding`]: the
//!   search, the filters and the order; [`reloading`]: asking the stores again.
//! - [`clips`]: the Clips page (screenshots and recordings per game, a viewer).
//! - [`panels`]: the floating panels (Stats, Downloads, Settings).
//! - [`game_settings`]: a game's settings, in a floating panel built from `settings view`
//!   ([`game_page`]), with presets and profiles over them ([`game_presets`]).
//! - [`game_tabs`]: the tabs there that aren't settings: [`game_general`] ([`ways`], [`game_program`],
//!   [`play_times`], [`game_info`]), [`pictures`], [`versions`] and [`game_files`] ([`backups`]).
//! - [`game_about`]: the game that window is about, as the library has it.
//! - [`prefs_panel`]: Ludrift's own settings (AI access), in the rail's Settings panel.
//! - [`downloads`]: Ludrift's own downloads (links, torrents, installers): the list, adding, settings.
//! - [`add_game`]: adding your own game, from its program or its installer; [`redeem`]: redeeming a
//!   code for one.
//! - [`controls`]: buttons, switches and lines of text, as the whole window has them.
//! - [`fade`]: how things arrive: shapes while something loads, pictures that fade in.
//! - [`shapes`]: the shapes of a game page's cards while they load.
//! - [`drag`]: moving floating panels by their header.
//! - [`jobs`]: long jobs and their progress, from the engine's `.progress` events.
//! - [`libraries`]: which library a game goes to, when there's a choice.
//! - [`open`]: what starting Ludrift asks for: `ludrift://` links, a menu entry's game.
//! - [`palette`]: the command palette (Ctrl+K).
//! - [`setup`]: the first-start setup (stores found, main folder, system check).
//! - [`approvals`]: AI changes waiting for your approval, shown as a dialog.
//! - [`video`]: a video inside the window (trailers, store clips), with its controls.
//!
//! The views live in this library so that tools can use them without a screen: the `shot` example
//! renders any page to a PNG, and the tests in `tests/` render the window and check its pixels.

pub mod activation;
pub mod add_game;
pub mod app;
pub mod approvals;
pub mod asks;
pub mod assets;
pub mod backups;
pub mod clips;
pub mod column;
pub mod controls;
pub mod data;
pub mod downloads;
pub mod downloads_view;
pub mod drag;
pub mod fade;
pub mod finding;
pub mod float;
pub mod game_about;
pub mod game_cards;
pub mod game_files;
pub mod game_general;
pub mod game_info;
pub mod game_menu;
pub mod game_page;
pub mod game_presets;
pub mod game_program;
pub mod game_settings;
pub mod game_tabs;
pub mod goto;
pub mod help;
pub mod hero;
pub mod i18n;
pub mod jobs;
pub mod keys;
pub mod layout;
pub mod libraries;
pub mod looks;
pub mod menus;
pub mod more_settings;
pub mod notices;
pub mod offers;
pub mod open;
pub mod page_menus;
pub mod pages;
pub mod palette;
pub mod panel_window;
pub mod panels;
pub mod picture_filters;
pub mod pictures;
pub mod play;
pub mod play_times;
pub mod prefs_panel;
pub mod proton;
pub mod proton_builds;
pub mod proton_picker;
pub mod proton_updates;
pub mod redeem;
pub mod reloading;
pub mod remote;
pub mod rich;
pub mod setup;
pub mod shapes;
pub mod shell;
pub mod sift;
pub mod store;
pub mod store_game;
mod store_sift;
pub mod theme;
pub mod tint;
pub mod tray;
pub mod updates;
pub mod versions;
pub mod video;
pub mod voices;
pub mod watch;
pub mod ways;
pub mod your_rating;

/// The window's starting size, in logical pixels.
pub const WINDOW_SIZE: (f32, f32) = (1320., 840.);
