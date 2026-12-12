//! Stores: where games come from (Steam, Epic, GOG, Twintail…).
//!
//! A store module implements [`Store`] and registers it with [`crate::Registrar::store`]. The
//! library module then reads every registered store through this trait, without knowing any of
//! them: adding or removing a store never touches the library.

use crate::runner::LaunchCommand;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A game as one store knows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StoreGame {
    /// The store's own id for it (Steam app id, Epic app name, GOG product id…).
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub size_bytes: Option<u64>,
    /// Playtime the store recorded, in minutes.
    pub playtime_minutes: u64,
    /// When the store last started it (Unix seconds).
    pub last_played: Option<u64>,
    pub art: Art,
}

/// A game's artwork: local file paths, or https URLs.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Art {
    /// portrait box art
    pub cover: Option<String>,
    /// the wide background behind the game's page
    pub hero: Option<String>,
    /// the title as a transparent image
    pub logo: Option<String>,
    /// a small square icon
    pub icon: Option<String>,
}

/// What a store tells about a game beyond the basics, for its page. Fetching it may use the network,
/// so stores should cache it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct GameDetails {
    /// "game", "dlc", "music", "demo"… as the store says.
    pub kind: Option<String>,
    /// Plain text (paragraphs separated by blank lines).
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    /// As the store writes it ("19 May, 2011").
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    /// Plain text.
    pub requirements_minimum: Option<String>,
    /// Plain text.
    pub requirements_recommended: Option<String>,
    /// Image URLs.
    pub screenshots: Vec<String>,
    pub trailers: Vec<Trailer>,
    pub website: Option<String>,
}

/// A trailer, streamed (never saved).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Trailer {
    pub name: String,
    /// An HLS (or DASH) stream URL.
    pub stream: String,
    pub thumbnail: Option<String>,
}

/// A store.
pub trait Store: Send + Sync {
    /// Lowercase id, also used in the library: `steam`, `epic`, `gog`, `twintail`.
    fn id(&self) -> &'static str;
    /// Shown to people: "Steam".
    fn name(&self) -> &'static str;
    /// The store's games: installed ones, and owned or played ones it knows about.
    fn games(&self) -> Result<Vec<StoreGame>, String>;
    /// More about one game, for its page. `Ok(None)` when the store has nothing more.
    fn details(&self, _id: &str) -> Result<Option<GameDetails>, String> {
        Ok(None)
    }
    /// The command that starts one of its games, before the game's settings are applied.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String>;
    /// The command that uninstalls one of its games (the store may ask the user to confirm).
    /// `Ok(None)`: this store can't uninstall from Ludrift.
    fn uninstall(&self, _id: &str) -> Result<Option<LaunchCommand>, String> {
        Ok(None)
    }
}
