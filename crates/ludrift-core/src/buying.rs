//! What helps decide whether a game is worth buying: how many people play it (`game.players`),
//! videos about it (`game.videos`, played through `videos.stream`), what critics and players think
//! (`game.critics`), and its price over time (`prices.history`).

use serde::{Deserialize, Serialize};

/// How many people play a game on Steam (`game.players`). Everything is empty for a game Steam
/// doesn't sell.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Players {
    /// The Steam app id the counts are for.
    pub steam_id: Option<String>,
    /// Playing right now, as Steam counts them.
    pub now: Option<u64>,
    /// The most playing at once in the last 24 hours.
    pub peak_24h: Option<u64>,
    /// The most playing at once ever.
    pub all_time_peak: Option<u64>,
    /// One point per month over the game's whole life, oldest first: the month's average and peak.
    pub history: Vec<PlayerPoint>,
    /// One point per day over the last 30 days, oldest first, from the counts taken each hour: the
    /// day's average and peak. The last day is today, so far.
    pub recent: Vec<PlayerPoint>,
    /// The page the history comes from (SteamCharts).
    pub source_url: Option<String>,
}

/// Players over one month or one day.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlayerPoint {
    /// When the month or day starts (Unix seconds, UTC).
    pub at: i64,
    /// Playing at once, on average.
    pub average: u64,
    /// The most playing at once.
    pub peak: Option<u64>,
}

/// A YouTube video about a game (`game.videos`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Video {
    /// YouTube's id for it.
    pub id: String,
    /// `before_you_buy`, `trailer`, `gameplay` or `review`.
    pub kind: String,
    pub title: String,
    /// The channel's name.
    pub channel: String,
    /// YouTube has verified the channel.
    pub channel_verified: bool,
    /// How long it lasts, in seconds.
    pub length_secs: Option<u32>,
    pub views: Option<u64>,
    /// When it came out, as YouTube words it ("2 years ago", "6mo ago").
    pub published: Option<String>,
    /// Its picture (https).
    pub thumbnail: String,
    /// Opens it on YouTube.
    pub url: String,
}

/// What Ludrift's own player plays for a YouTube video (`videos.stream`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VideoStream {
    /// YouTube's id for the video.
    pub id: String,
    /// What the player opens (`ludrift_video::Player::open`): Ludrift's HLS playlist of the video,
    /// a file in its cache (`file://…`) naming YouTube's streams of the picture and of the sound.
    /// Rarely YouTube's own file, picture and sound in one (`https://…`).
    pub url: String,
    /// The best picture's size, in pixels; smaller ones are there for a slow connection.
    pub width: u32,
    pub height: u32,
    /// Its frames a second.
    pub fps: Option<f64>,
    /// It has sound.
    pub sound: bool,
    /// How long it lasts, in seconds.
    pub duration_secs: Option<f64>,
    /// When YouTube's addresses in it stop working (Unix seconds); ask again after that.
    pub expires: Option<i64>,
}

/// What reviewers and players think of a game (`game.critics`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Critics {
    /// Steam's first, then Metacritic's. A source that has nothing for the game is left out.
    pub scores: Vec<Score>,
    /// How long it takes to finish. None: no source for it yet.
    pub time_to_beat: Option<TimeToBeat>,
}

/// One source's score.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Score {
    /// Who gives it: `Steam`, `Metacritic`.
    pub source: String,
    /// `players` (from people who play it) or `critics` (from the press).
    pub kind: String,
    /// Only the last 30 days (Steam's recent reviews).
    pub recent: bool,
    /// The source's own words for it: "Very Positive", "Generally favorable".
    pub label: Option<String>,
    /// The score, out of `out_of`: 87 of 100 (Steam's percent positive), 7.4 of 10.
    pub score: f64,
    pub out_of: f64,
    /// How many reviews it comes from.
    pub count: Option<u64>,
    /// The source's page with the reviews.
    pub url: Option<String>,
}

/// Hours to finish a game.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TimeToBeat {
    /// The main story.
    pub main: Option<f64>,
    /// The main story and the extras.
    pub extra: Option<f64>,
    /// Everything.
    pub complete: Option<f64>,
    /// The source's page.
    pub url: Option<String>,
}

/// A game's price over time (`prices.history`): the cheapest official store and the cheapest key
/// shop, each as a step line (a point where the price changed; it holds until the next point of
/// the same line).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PriceHistory {
    /// Oldest first; official and key shop points mixed, told apart by `official`.
    pub points: Vec<PricePoint>,
    /// ISO 4217 code: EUR, USD.
    pub currency: String,
    /// The lowest price seen anywhere.
    pub lowest_ever: Option<PricePoint>,
    /// The lowest price seen in an official store.
    pub lowest_official: Option<PricePoint>,
    /// Where it comes from: `AllKeyShop`, `CheapShark`. Empty: no source knows the game.
    pub source: String,
    /// The source's page for the game.
    pub url: Option<String>,
}

/// The cheapest price on a day.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PricePoint {
    /// The day (Unix seconds, UTC midnight).
    pub at: i64,
    pub price: f64,
    /// The shop that had it, when the source says.
    pub shop: Option<String>,
    /// From the publisher's own store or one it authorizes (Steam, GOG, Humble…), not a key shop.
    pub official: bool,
}
