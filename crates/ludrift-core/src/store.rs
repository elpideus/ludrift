//! Stores: where games come from (Steam, Epic, GOG, their makers…).
//!
//! A store module implements [`Store`] and registers it with [`crate::Registrar::store`]. The
//! library module then reads every registered store through this trait, without knowing any of
//! them: adding or removing a store never touches the library.

use crate::codes::{Redeemed, Redeems};
use crate::known::SitePage;
use crate::rich::Block;
use crate::runner::LaunchCommand;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What long work says when the user stopped it.
pub const STOPPED: &str = "Stopped.";

/// How long work on a game's files tells how far it is, and hears that the user stopped it.
pub struct Progress<'a> {
    at: &'a dyn Fn(u64, u64),
    stopped: &'a dyn Fn() -> bool,
    speeds: Option<&'a dyn Fn(Speeds)>,
}

/// How fast a store's own program says it goes, in bytes a second; what it doesn't say is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speeds {
    /// What comes from the network.
    pub network: Option<u64>,
    /// What is written to the drive: more than that where it comes packed.
    pub disk: Option<u64>,
}

impl Speeds {
    /// From a line legendary and gogdl write every second:
    /// `+ Disk - 87.18 MiB/s (write) / 0.00 MiB/s (read)`, and the same for `+ Download`.
    fn from_line(line: &str) -> Option<Speeds> {
        let of = |what: &str| {
            let (_, rest) = line.split_once(what)?;
            let (n, _) = rest.split_once("MiB/s")?;
            let n: f64 = n.trim().trim_start_matches('-').trim().parse().ok()?;
            Some((n * 1024. * 1024.) as u64)
        };
        let s = Speeds {
            network: of("+ Download"),
            disk: of("+ Disk"),
        };
        (s != Speeds::default()).then_some(s)
    }
}

impl<'a> Progress<'a> {
    pub fn new(at: &'a dyn Fn(u64, u64), stopped: &'a dyn Fn() -> bool) -> Progress<'a> {
        Progress {
            at,
            stopped,
            speeds: None,
        }
    }

    /// `speeds` hears how fast it goes, before how far it is.
    pub fn with_speeds(self, speeds: &'a dyn Fn(Speeds)) -> Progress<'a> {
        Progress {
            speeds: Some(speeds),
            ..self
        }
    }

    /// It goes this fast.
    pub fn speeds(&self, s: Speeds) {
        if let Some(f) = self.speeds {
            f(s)
        }
    }

    /// A line legendary or gogdl wrote: it may say how fast it goes.
    pub fn line(&self, line: &str) {
        if let Some(s) = Speeds::from_line(line) {
            self.speeds(s)
        }
    }

    /// So much is done (total 0: not known).
    pub fn at(&self, done: u64, total: u64) {
        (self.at)(done, total)
    }

    /// The user stopped it: end it soon, with the error [`STOPPED`].
    pub fn stopped(&self) -> bool {
        (self.stopped)()
    }
}

/// A game as one store knows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StoreGame {
    /// The store's own id for it (Steam app id, Epic app name, GOG product id…).
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub size_bytes: Option<u64>,
    /// The newer version there is of an installed game, as the store names it.
    #[serde(default)]
    pub update: Option<String>,
    /// It has a version for Linux. None: the store doesn't say.
    #[serde(default)]
    pub linux: Option<bool>,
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
#[serde(default)]
pub struct GameDetails {
    /// The game's name, as the store writes it.
    pub title: Option<String>,
    /// "game", "dlc", "music", "demo"… as the store says.
    pub kind: Option<String>,
    /// Plain text (paragraphs separated by blank lines).
    pub description: Option<String>,
    /// The same description with its headings, styles, links, pictures and videos.
    pub about: Vec<Block>,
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
    /// The store's wide banner picture (Steam's 460×215 header).
    pub header_image: Option<String>,
    /// The picture behind the store's page.
    pub background: Option<String>,
    /// What players think, on Ludrift's scale (SPEC.md section 7).
    #[serde(default)]
    pub player_rating: Option<Rating>,
    /// ProtonDB's tier for it ("platinum", "gold"…), when the store's id is a Steam app id.
    #[serde(default)]
    pub protondb_tier: Option<String>,
    /// Where the logo sits on the wide art (`hero`), as the game's maker placed it.
    pub logo_spot: Option<LogoSpot>,
    /// The game's title as a transparent picture (an https URL), for a page of a game that isn't
    /// in the library.
    pub logo: Option<String>,
    /// The store sells a Linux version.
    #[serde(default)]
    pub native_linux: bool,
    /// The sites this comes from, for a game no store of the user's has a page of; the description's
    /// first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<SitePage>,
}

/// Where a game's logo sits on its wide art: the art leaves room for it there.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LogoSpot {
    /// `BottomLeft`, `UpperCenter`, `CenterCenter` or `BottomCenter` (Steam's names).
    pub pinned: String,
    /// The logo's size, in percent of the art's width and height.
    pub width_pct: f32,
    pub height_pct: f32,
}

/// A rating on Ludrift's one scale: 0 to 5 stars in half-star steps.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Rating {
    pub stars: f32,
    /// The store's own words for it ("Very Positive"), when it has them.
    pub summary: Option<String>,
    /// How many reviews it comes from.
    pub reviews: u64,
}

impl Rating {
    /// From a share of positive reviews (0 to 100): 87 % becomes 4.5 stars.
    pub fn from_percent(percent: f64, reviews: u64, summary: Option<String>) -> Rating {
        let stars = ((percent.clamp(0.0, 100.0) / 100.0 * 10.0).round() / 2.0) as f32;
        Rating {
            stars,
            summary,
            reviews,
        }
    }
}

/// One player's review.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Review {
    /// Recommends the game.
    pub positive: bool,
    /// Plain text.
    pub text: String,
    /// The reviewer's playtime when they wrote it, in minutes.
    pub playtime_minutes: u64,
    /// How many people found it helpful.
    pub helpful: u64,
    /// When it was written (Unix seconds).
    pub date: Option<i64>,
    pub language: Option<String>,
}

/// Something a store needs the user to answer while installing: a game's license to accept.
/// Ludrift shows it in its own window; the store waits for the answer.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Question {
    /// The game it's about.
    pub game: String,
    /// "Cuphead: End User License Agreement".
    pub title: String,
    /// The text to read (plain).
    pub text: String,
    /// Where the text is from.
    pub url: String,
}

/// Which players' reviews to show (`game.reviews`). The default: every review, most helpful
/// first, review bombs left out.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ReviewQuery {
    /// Only positive (true) or only negative (false) reviews.
    pub positive: Option<bool>,
    /// Only reviews in this language, as Steam names it ("english", "italian").
    pub language: Option<String>,
    /// Newest first, instead of most helpful.
    pub newest: bool,
    /// Keep reviews written during review bombs (off-topic floods).
    pub with_bombs: bool,
    /// Only reviewers who had played at least this many hours.
    pub min_hours: Option<u32>,
    /// The next page: the cursor the last page gave.
    pub cursor: Option<String>,
}

/// One page of reviews.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ReviewPage {
    pub reviews: Vec<Review>,
    /// Gives the next page; None: no more.
    pub cursor: Option<String>,
}

/// A news post about a game (`game.news`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct News {
    pub title: String,
    /// Opens the post in the browser.
    pub url: String,
    /// When it was posted (Unix seconds).
    pub date: Option<i64>,
    /// Who posted it: "Community Announcements", "PC Gamer"…
    pub source: String,
    /// The start of the post, plain text.
    pub summary: String,
    /// The post's first picture.
    #[serde(default)]
    pub image: Option<String>,
    /// Posted by the game's developers or publisher (Steam: its announcements), not the press.
    #[serde(default)]
    pub official: bool,
    /// The whole post. Empty unless asked for (`game.news` with `body`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<Block>,
}

/// What a game costs in every store (`prices.compare`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Prices {
    /// The game's name at the source.
    pub title: String,
    /// Where the prices come from: AllKeyShop or CheapShark.
    pub source: String,
    /// The source's page for this game.
    pub page: String,
    /// ISO 4217 code: EUR, USD.
    pub currency: String,
    /// One offer per seller, cheapest first. Empty: nobody sells it.
    pub offers: Vec<Offer>,
    /// The lowest price the source has seen, when it says.
    pub lowest_ever: Option<f64>,
}

/// One seller's price.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Offer {
    pub seller: String,
    pub price: f64,
    /// The price without a discount, when the source says.
    pub regular: Option<f64>,
    /// Opens the offer, or the source's page when it has no link per offer.
    pub url: String,
    /// The seller's home page (for its icon), when Ludrift knows the seller.
    #[serde(default)]
    pub site: Option<String>,
    /// The publisher's own store or one it authorizes (Steam, GOG, Humble…), not a key marketplace.
    #[serde(default)]
    pub official: bool,
    /// The edition sold: "Standard", "Deluxe", "GOTY"…
    #[serde(default)]
    pub edition: Option<String>,
    /// Where and how the key works: "Steam Gift EU", "GOG Global"…
    #[serde(default)]
    pub region: Option<String>,
    /// A code to enter at the seller: the price counts it.
    #[serde(default)]
    pub coupon: Option<String>,
}

/// A trailer, streamed (never saved).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Trailer {
    pub name: String,
    /// An HLS (or DASH) stream URL. Empty for one on YouTube.
    pub stream: String,
    pub thumbnail: Option<String>,
    /// The whole trailer as one file, when the store gives one (Steam's answers no longer do).
    #[serde(default)]
    pub mp4: Option<String>,
    #[serde(default)]
    pub webm: Option<String>,
    /// A few seconds of it, silent, as one file: Steam's preview for a hover.
    #[serde(default)]
    pub preview_mp4: Option<String>,
    #[serde(default)]
    pub preview_webm: Option<String>,
    /// Its page on YouTube, when that's where it is: `videos.stream` says what to play for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube: Option<String>,
}

/// One way a store starts an installed game: the game itself, its editor, another graphics mode.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StoreWay {
    /// What the store calls it. No two of a game have the same.
    pub name: String,
    /// The program and its arguments, for people.
    pub detail: String,
}

/// A game's extra content in one store (`game.dlc`): what its row shows, and whether you have it.
/// Prices are the user's region's, as the store gives them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dlc {
    /// `steam`, `epic` or `gog`.
    pub store: String,
    /// The store's own id for it (Steam app id, Epic catalog id, GOG product id).
    pub id: String,
    pub name: String,
    /// Wide picture (an https URL): Steam's 460×215 header, GOG's tile, Epic's wide art.
    pub picture: Option<String>,
    /// What it costs now, in the currency's units. None: free, not sold, or not known.
    pub price: Option<f64>,
    /// The price before the discount. None: no discount.
    pub regular: Option<f64>,
    /// The discount in percent; 0: none.
    pub discount: u8,
    /// ISO 4217 code of the prices: EUR, USD.
    pub currency: Option<String>,
    pub free: bool,
    /// Not out yet.
    pub coming_soon: bool,
    /// When it came out or comes out, as the store writes it ("3 Sep, 2019", "Coming soon").
    pub release: Option<String>,
    /// A soundtrack (Steam sells those as DLC).
    pub soundtrack: bool,
    /// The account has it (Steam: also when a family member shares it). None: can't tell.
    pub owned: Option<bool>,
    /// It's on this PC with the game. None: can't tell.
    pub installed: Option<bool>,
    /// Its page in the store.
    pub url: Option<String>,
}

/// A store.
pub trait Store: Send + Sync {
    /// Lowercase id, also used in the library: `steam`, `epic`, `gog`, `twintail` (games straight from
    /// their makers).
    fn id(&self) -> &'static str;
    /// Shown to people: "Steam".
    fn name(&self) -> &'static str;
    /// The store's games: installed ones, and owned or played ones it knows about.
    fn games(&self) -> Result<Vec<StoreGame>, String>;
    /// Asks the account anew what it has, so that [`Store::games`] lists a game bought a minute ago:
    /// for a store whose `games` answers from what it kept. Blocks until it's done, which can take a
    /// minute. The default: `games` asks every time.
    fn ask_account(&self) -> Result<(), String> {
        Ok(())
    }
    /// Nobody is signed in to it, so it can't tell which games the account has. A store without
    /// accounts: false.
    fn signed_out(&self) -> bool {
        false
    }
    /// Where its codes for games are redeemed. `None`: it has no codes.
    fn redeems(&self) -> Option<Redeems> {
        None
    }
    /// Redeems a code ([`crate::codes::tidy`]) for the account signed in, or says which of the
    /// store's pages does it. A code that isn't taken is an error, in words. `ask` puts a question to
    /// the user (the store's own agreement) as in [`Store::install`]. Afterwards [`Store::games`]
    /// lists what it gave. Blocks until it's done, which can take a minute.
    fn redeem(&self, _code: &str, _ask: &dyn Fn(&Question) -> bool) -> Result<Redeemed, String> {
        Err(format!("{} has no codes to redeem.", self.name()))
    }
    /// The games it can get for anyone, without an account, for the Store. Their pictures may ask the
    /// network. Empty: none.
    fn offers(&self) -> Vec<StoreItem> {
        Vec::new()
    }
    /// Puts one of its [`Store::offers`] in its library, to be installed. Gives the game's id there:
    /// that of the one that's there already, when it is.
    fn take(&self, _game: &str) -> Result<String, String> {
        Err(format!("{} has no games to add.", self.name()))
    }
    /// More about one game, for its page. `Ok(None)` when the store has nothing more.
    fn details(&self, _id: &str) -> Result<Option<GameDetails>, String> {
        Ok(None)
    }
    /// The store has pages about its games ([`Store::details`]). One that has none (a launcher of
    /// other companies' games) or tells little more than their names (Epic): Ludrift looks its games
    /// up elsewhere, by their names, and what the store tells fills in what isn't found.
    fn has_pages(&self) -> bool {
        true
    }
    /// The command that starts one of its games, before the game's settings are applied.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String>;
    /// The ways an installed game can be started, the one [`Store::launch`] takes first. Empty: only
    /// that one.
    fn ways(&self, _id: &str) -> Vec<StoreWay> {
        Vec::new()
    }
    /// The command that starts a game in one of its [`Store::ways`], by its name.
    fn launch_way(&self, id: &str, _way: &str) -> Result<LaunchCommand, String> {
        self.launch(id)
    }
    /// Before a game starts: what the user has to accept first (a license they haven't seen in
    /// Ludrift), put to them with `ask` as in [`Store::install`]. An error keeps it from starting.
    fn before_start(&self, _id: &str, _ask: &dyn Fn(&Question) -> bool) -> Result<(), String> {
        Ok(())
    }
    /// The Proton build an installed Windows game starts with when the player picks none: a release
    /// by its name (`GE-Proton10-34`), or a source by its id (`dw-proton`), for its newest. `None`:
    /// Ludrift's default.
    fn runtime(&self, _id: &str) -> Option<String> {
        None
    }
    /// Whether [`Store::runtime`] can be told now: what says so was read. While it can't, no build is
    /// taken away.
    fn runtime_known(&self, _id: &str) -> bool {
        true
    }
    /// Something has to run once in an installed Windows game's folder ("prefix") before it starts
    /// there ([`Store::setup`]): what tells one time from another (the game's build). `None`: nothing.
    /// `prepared`: the prefix has Visual C++ and DirectX already.
    fn setup_key(&self, _id: &str, _prepared: bool) -> Option<String> {
        None
    }
    /// What has to run there, in its order, each to its end: the game's own setup steps, components
    /// it needs. They may be downloaded first. `prepared`: the prefix has Visual C++ and DirectX
    /// already.
    fn setup(&self, _id: &str, _prepared: bool) -> Result<Vec<LaunchCommand>, String> {
        Ok(Vec::new())
    }
    /// A page of players' reviews of a game, as the query asks. Empty when the store has none.
    fn reviews(&self, _id: &str, _query: &ReviewQuery) -> Result<ReviewPage, String> {
        Ok(ReviewPage::default())
    }
    /// News posts about a game, newest first. Empty when the store has none.
    fn news(&self, _id: &str) -> Result<Vec<News>, String> {
        Ok(Vec::new())
    }
    /// A game's DLC in this store, in the store's order, each marked owned and installed when the
    /// store can tell. What the store no longer sells is left out unless the account has it. Empty
    /// when the store has none or doesn't know the game.
    fn dlc(&self, _id: &str) -> Result<Vec<Dlc>, String> {
        Ok(Vec::new())
    }
    /// Installs one of its games into a library (`<library>/PC_Games/<Store>`), telling its progress as
    /// it goes: [`Progress::at`] in bytes (total 0 while it isn't known). `ask` puts a
    /// question to the user (a license to accept) and gives the answer: true for accept. Blocks
    /// until it's done. The default: this store can't install from Ludrift yet.
    fn install(
        &self,
        _id: &str,
        _library: &std::path::Path,
        _progress: &Progress,
        _ask: &dyn Fn(&Question) -> bool,
    ) -> Result<(), String> {
        Err(format!(
            "{} games can't be installed from Ludrift yet.",
            self.name()
        ))
    }
    /// Brings an installed game up to date, telling its progress as [`Store::install`] does. Blocks
    /// until it's done.
    fn update(&self, _id: &str, _progress: &Progress) -> Result<(), String> {
        Err(format!(
            "{} games can't be updated from Ludrift yet.",
            self.name()
        ))
    }
    /// Ludrift looks after this game's files: it updates, checks and moves them.
    fn cares_for(&self, _id: &str) -> bool {
        true
    }
    /// The voice languages a game can have, when they're downloads of their own. Empty: they aren't.
    /// May ask the network.
    fn voices(&self, _id: &str) -> Result<Vec<Voice>, String> {
        Ok(Vec::new())
    }
    /// Chooses a game's voice languages, by their ids. It installs with them; one that's there gets
    /// them, and loses the others, with its next [`Store::update`].
    fn choose_voices(&self, _id: &str, _voices: &[String]) -> Result<(), String> {
        Err(format!("{} games have no voices to choose.", self.name()))
    }
    /// The version of an installed game that can be downloaded before it's released, and whether
    /// that's done ([`Store::prepare`]). May ask the network.
    fn ahead(&self, _id: &str) -> Result<Option<(String, bool)>, String> {
        Ok(None)
    }
    /// Downloads that version, and leaves the game as it is: its update then only puts it in place.
    fn prepare(&self, _id: &str, _progress: &Progress) -> Result<(), String> {
        Err("There's no version ahead of its release.".into())
    }
    /// Checks every file of an installed game and downloads the damaged and missing ones, telling
    /// its progress. Blocks until it's done.
    fn repair(&self, _id: &str, _progress: &Progress) -> Result<(), String> {
        Err(format!(
            "{} games can't be repaired from Ludrift yet.",
            self.name()
        ))
    }
    /// Moves an installed game to another library. Stopped or failed, it stays where it was. Blocks
    /// until it's done.
    fn move_to(
        &self,
        _id: &str,
        _library: &std::path::Path,
        _progress: &Progress,
    ) -> Result<(), String> {
        Err(format!(
            "{} games can't be moved from Ludrift yet.",
            self.name()
        ))
    }
    /// Removes an installed game's files (never its saves outside its folder). The user was asked
    /// first. Blocks until it's done.
    fn uninstall(&self, _id: &str) -> Result<(), String> {
        Err(format!(
            "{} games can't be uninstalled from Ludrift yet.",
            self.name()
        ))
    }
    /// What it does about its games' other versions ([`crate::versions`]). `None`: its games have
    /// the one version it gives.
    fn versions(&self) -> Option<&dyn crate::versions::Versions> {
        None
    }
    /// What a stopped or failed install left of a game that isn't installed: the next install goes
    /// on from it. `None`: nothing is left, or the store can't tell.
    fn leftover(&self, _id: &str) -> Option<Leftover> {
        None
    }
    /// Deletes what [`Store::leftover`] found, and the store's record of it: the next install starts
    /// from nothing. Never an installed game's files. The user was asked first.
    fn discard(&self, _id: &str) -> Result<(), String> {
        Err(format!(
            "Ludrift can't delete what {} downloaded yet.",
            self.name()
        ))
    }
}

/// A voice language of a game ([`Store::voices`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Voice {
    /// `en-us`.
    pub id: String,
    /// How much it downloads.
    pub bytes: u64,
    /// The game has it, or is to have it.
    pub wanted: bool,
    /// Ludrift put it there.
    pub here: bool,
    /// The game downloaded it by itself, and looks after it.
    pub games_own: bool,
}

/// What a stopped install left of a game ([`Store::leftover`]).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Leftover {
    /// Where it is.
    pub folder: PathBuf,
    /// How much was downloaded, in bytes.
    pub bytes: u64,
}

/// How to get a game straight from its maker ([`Store::offers`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Direct {
    /// The store that gets it, and its id there (`twintail:hk4e_global`), for `direct.add`.
    pub game: String,
    /// Who makes it, and serves its files.
    pub maker: String,
}

/// A game in a store's shop window (`storefront.*`): what its tile shows. Prices are the user's
/// region's, as the store gives them.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StoreItem {
    /// The Steam app id. Empty: it isn't Steam's (see `direct`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app_id: String,
    /// It comes straight from its maker, not from Steam.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direct: Option<Direct>,
    pub name: String,
    /// Wide picture, about 460×215 (an https URL, like the others).
    pub header: Option<String>,
    /// Large picture, about 616×353.
    pub capsule: Option<String>,
    /// Portrait box art, 600×900 (300×450 when the store has no bigger one).
    pub portrait: Option<String>,
    /// The wide art behind the game's page, without its title, about 1920×620.
    pub hero: Option<String>,
    /// What it costs now, in the currency's units (19.99). None: free, or no price yet.
    pub price: Option<f64>,
    /// The price before the discount. None: no discount.
    pub regular: Option<f64>,
    /// The discount in percent; 0: none.
    pub discount: u8,
    /// When the discount ends (Unix seconds). None: no discount, or the store doesn't say.
    pub sale_ends: Option<i64>,
    /// ISO 4217 code of the prices: EUR, USD.
    pub currency: Option<String>,
    /// Free to play.
    pub free: bool,
    /// Not out yet.
    pub coming_soon: bool,
    /// When it came out or comes out, as the store writes it ("11 Dec, 2026", "Q2 2027",
    /// "To be announced").
    pub release: Option<String>,
    /// The same as a date (Unix seconds), to put games in order. None: no date yet.
    pub released: Option<i64>,
    /// The store sells a Linux version.
    pub linux: bool,
    /// The store sells a Windows version.
    pub windows: bool,
    /// Steam Deck rating: "Verified", "Playable" or "Unsupported".
    pub deck: Option<String>,
    /// Extra content for another game, not a game of its own.
    pub dlc: bool,
}

/// A row of games in the shop window: "Top sellers", a category.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StoreSection {
    /// "top-sellers", "specials", a category's id…
    pub id: String,
    pub title: String,
    pub items: Vec<StoreItem>,
}

/// The shop window's front page (`storefront.home`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StoreHome {
    /// The games the store features, for the big pictures at the top.
    pub featured: Vec<StoreItem>,
    /// The rows below, in their order.
    pub sections: Vec<StoreSection>,
}

/// A category to browse the shop window by (`storefront.categories`): a genre or a tag.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StoreCategory {
    /// What `storefront.category` takes: Steam's tag id.
    pub id: String,
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_from_the_stores_programs() {
        let mib = |n: f64| Some((n * 1024. * 1024.) as u64);
        let of = |line: &str| Speeds::from_line(line).map(|s| (s.network, s.disk));
        assert_eq!(
            of("[DLManager] INFO:  + Download\t- 25.40 MiB/s (raw) / 87.18 MiB/s (decompressed)"),
            Some((mib(25.40), None))
        );
        assert_eq!(
            of("[PROGRESS] INFO:  + Disk\t- 87.18 MiB/s (write) / 0.00 MiB/s (read)"),
            Some((None, mib(87.18)))
        );
        assert_eq!(of("[DLManager] INFO: = Progress: 9.57% (43/449)"), None);
        assert_eq!(of("[cli] INFO: Download size: 30.00 GiB"), None);
    }
}
