//! What the library's actions take and return. Everything here is plain data with a JSON Schema,
//! so the window, the terminal and AI assistants all see the same shapes.

use ludrift_core::Art;
use ludrift_core::prefs::LogoPlace;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How far along you are with a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    #[default]
    NotPlayed,
    PlanToPlay,
    Playing,
    OnHold,
    Beaten,
    Completed,
    Abandoned,
}

impl Status {
    pub const ALL: [Status; 7] = [
        Status::NotPlayed,
        Status::PlanToPlay,
        Status::Playing,
        Status::OnHold,
        Status::Beaten,
        Status::Completed,
        Status::Abandoned,
    ];

    /// The word stored in the database (the same as the JSON form).
    pub fn key(self) -> &'static str {
        match self {
            Status::NotPlayed => "not-played",
            Status::PlanToPlay => "plan-to-play",
            Status::Playing => "playing",
            Status::OnHold => "on-hold",
            Status::Beaten => "beaten",
            Status::Completed => "completed",
            Status::Abandoned => "abandoned",
        }
    }

    pub fn from_key(key: &str) -> Status {
        Status::ALL
            .into_iter()
            .find(|s| s.key() == key)
            .unwrap_or_default()
    }

    /// Shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Status::NotPlayed => "Not played",
            Status::PlanToPlay => "Plan to play",
            Status::Playing => "Playing",
            Status::OnHold => "On hold",
            Status::Beaten => "Beaten",
            Status::Completed => "Completed",
            Status::Abandoned => "Abandoned",
        }
    }
}

/// How a list is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    Added,
}

/// Which games a list shows. Also what a smart collection is made of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// Words the game's name must contain (any order, case ignored).
    pub search: Option<String>,
    /// Only installed games (true) or only not installed ones (false).
    pub installed: Option<bool>,
    /// Only favourites.
    pub favorite: Option<bool>,
    /// Include hidden games (left out by default).
    pub include_hidden: bool,
    /// Only games with this status.
    pub status: Option<Status>,
    /// Only games with a version for Linux (true) or only those without one (false). One that runs
    /// well through Proton has none.
    pub linux: Option<bool>,
    /// Only games from this store (`steam`, `custom`…).
    pub store: Option<String>,
    /// Only games in this collection.
    pub collection: Option<String>,
    pub sort: Sort,
    /// At most this many games.
    pub limit: Option<usize>,
}

/// One game in a list.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameSummary {
    /// Ludrift's id for the game: `#12` in commands.
    pub id: i64,
    pub name: String,
    /// The stores you have it on.
    pub stores: Vec<String>,
    pub installed: bool,
    /// The newer version there is of an installed copy, as its store names it.
    #[serde(default)]
    pub update: Option<String>,
    /// One of its stores has a version for Linux.
    #[serde(default)]
    pub linux: bool,
    /// Total playtime in minutes: the stores' own, plus sessions Ludrift tracked.
    pub playtime_minutes: u64,
    /// Unix seconds.
    pub last_played: Option<i64>,
    pub status: Status,
    pub favorite: bool,
    pub hidden: bool,
    /// Your rating, out of 100.
    pub rating: Option<u8>,
    /// Unix seconds.
    pub added: i64,
    /// What its installed copies take on disk, where the stores tell.
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// The collections it's in, manual and smart, by name (only `library.list` tells).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_collections: Vec<String>,
    pub art: Art,
    /// The kinds of pictures (cover, hero, logo, icon) you said to show none of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<String>,
    /// Where its logo sits on its page, when you said it for this game (else as Settings says).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_place: Option<LogoPlace>,
    /// Its name stands at the bottom left while its logo is set to the middle, when you said it for
    /// this game (else as Settings says).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_with_logo: Option<bool>,
}

/// One store copy of a game.
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Copy {
    pub store: String,
    pub store_id: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub size_bytes: Option<u64>,
    /// The newer version there is, as the store names it.
    #[serde(default)]
    pub update: Option<String>,
    /// It has a version for Linux. None: the store doesn't say.
    #[serde(default)]
    pub linux: Option<bool>,
    pub playtime_minutes: u64,
    pub last_played: Option<i64>,
    /// Ludrift looks after its files: it updates, checks and moves them (`game.info` tells it).
    #[serde(default)]
    pub cared_for: bool,
}

/// Everything about one game, without anything that needs the network (see `game.details`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct GameInfo {
    #[serde(flatten)]
    pub summary: GameSummary,
    pub notes: String,
    /// The store a game owned on several stores starts from, when you picked one.
    pub preferred_store: Option<String>,
    pub copies: Vec<Copy>,
    pub collections: Vec<String>,
    /// Play sessions Ludrift tracked.
    pub sessions: u64,
    /// Minutes of those sessions.
    pub tracked_minutes: u64,
    /// How it starts and what it came in, for one of your own games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Own>,
    /// What you said it is, to look its information up by when no store has a page of it: a name, or
    /// a link to its page on Steam or the App Store. Empty: it isn't looked up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_as: Option<String>,
}

/// One of your own games (store `custom`), as Ludrift keeps it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Own {
    /// Its id in the store `custom`.
    pub store_id: String,
    /// What starts it; none: it isn't chosen yet.
    pub program: Option<PathBuf>,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    /// The installer Ludrift ran for it.
    pub installer: Option<PathBuf>,
    /// The folder that installer filled: uninstalling deletes it.
    pub folder: Option<PathBuf>,
}

/// A collection.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CollectionInfo {
    pub name: String,
    /// A smart collection fills itself from its rules.
    pub smart: bool,
    pub rules: Option<Filter>,
    pub games: usize,
}
