//! What Linux players report on ProtonDB (protondb.com) for one Steam game: the answer of
//! `protondb.reports`.

use serde::{Deserialize, Serialize};

/// One page of a game's ProtonDB reports, newest first, with ProtonDB's rating.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtonReports {
    /// ProtonDB's rating from all its reports; None when it has none for the game.
    pub summary: Option<ProtonSummary>,
    /// This page's reports, newest first.
    pub reports: Vec<ProtonReport>,
    /// This page, from 0.
    pub page: u32,
    /// A later page has more reports.
    pub more: bool,
    /// The game's page on protondb.com.
    pub url: String,
}

/// ProtonDB's rating for a game. Tiers: "platinum", "gold", "silver", "bronze", "borked";
/// "pending" while it has too few reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtonSummary {
    pub tier: String,
    /// The tier of the recent reports.
    pub trending_tier: String,
    /// The best tier any report gives.
    pub best_tier: String,
    /// How sure ProtonDB is: "strong", "good", "moderate", "low", "inadequate".
    pub confidence: String,
    /// 0 to 1.
    pub score: f64,
    /// Reports in all.
    pub total: u32,
}

/// One player's report.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtonReport {
    /// ProtonDB's id for it; `<url>#<id>` opens it on the site.
    pub id: String,
    /// When it was written, in Unix seconds.
    pub at: i64,
    /// "platinum", "gold", "silver", "bronze" or "borked". Older reports give their own medal.
    /// Newer ones answer questions instead, and the medal comes from the answers as ProtonDB
    /// defines its medals: borked, it didn't start; bronze, the player doesn't recommend it;
    /// silver, recommended with problems; gold, perfect after tweaks; platinum, perfect as it is.
    pub rating: String,
    /// The player recommends it. None: an older report, which doesn't say.
    pub recommended: Option<bool>,
    /// It works without tweaks. None: not tried, or not said.
    pub works_out_of_the_box: Option<bool>,
    /// The Proton used: "Proton 9.0-4", "Proton Experimental", "GE-Proton9-20", "Native"…
    pub proton: Option<String>,
    /// Steam's launch options the player set, as written (`PROTON_USE_WINED3D=1 %command%`).
    pub launch_options: Option<String>,
    /// What else the player changed, in short words ("Winetricks", "PROTON_USE_WINED3D=1",
    /// "Launcher: Lutris"); the Proton build is in `proton`.
    pub tweaks: Vec<String>,
    /// What went wrong. Each topic's own words, if any, are in `notes` under the same topic.
    pub faults: Vec<ProtonFault>,
    /// The player's own words, grouped as ProtonDB groups them, in its order.
    pub notes: Vec<ProtonNote>,
    /// "pc", "steam-deck" or "chrome-os".
    pub device: Option<String>,
    pub gpu: Option<String>,
    /// The graphics driver.
    pub driver: Option<String>,
    pub cpu: Option<String>,
    pub ram: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
}

/// A problem: its topic ("Audio", "Graphics", "Stability"…; "Installing", "Opening", "Playing"
/// for a game that didn't start) and the player's picks ("crackling", "occasionally"…).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtonFault {
    pub topic: String,
    pub details: Vec<String>,
}

/// A player's words on one topic: "Summary", "Tweaks", "Controls", a fault's topic ("Audio"…),
/// "More" for the closing notes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtonNote {
    pub topic: String,
    pub text: String,
}
