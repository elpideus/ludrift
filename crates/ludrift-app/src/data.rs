//! The window's data: what the library's actions return, loaded in the background so the window
//! never waits on the disk or the network.
//!
//! The window only talks to actions, like every front end: these structs mirror the fields of the
//! actions' JSON that the views need, so the window doesn't depend on the library crate itself.

use crate::finding::{self, Filter, Filters, Index, Listed, Search};
use crate::i18n::{t, tf};
use crate::reloading::Reloading;
use crate::sift::Way;
use gpui_kit::Context;
use ludrift_core::prefs::LogoPlace;
use ludrift_core::{
    Caller, Engine, GameDetails, News, Prices, Review, ReviewPage, ReviewQuery, StoreItem, Trailer,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Art {
    pub cover: Option<String>,
    pub hero: Option<String>,
    pub logo: Option<String>,
    pub icon: Option<String>,
}

/// A game in the library list (`library.list`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Game {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub stores: Vec<String>,
    #[serde(default)]
    pub installed: bool,
    /// The newer version there is of it.
    #[serde(default)]
    pub update: Option<String>,
    /// One of its stores has a version for Linux.
    #[serde(default)]
    pub linux: bool,
    #[serde(default)]
    pub playtime_minutes: u64,
    pub last_played: Option<i64>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub hidden: bool,
    pub rating: Option<u8>,
    /// When it came into the library (Unix seconds).
    #[serde(default)]
    pub added: i64,
    /// What it takes on disk, when it's installed and its store tells.
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// The collections it's in, manual and smart (only `library.list` tells).
    #[serde(default)]
    pub in_collections: Vec<String>,
    #[serde(default)]
    pub art: Art,
    /// The kinds of pictures (cover, hero, logo, icon) said to show none of.
    #[serde(default)]
    pub cleared: Vec<String>,
    /// Where its logo sits on its page, when that was said for this game.
    #[serde(default)]
    pub logo_place: Option<LogoPlace>,
    /// Its name stands at the bottom left beside a logo in the middle, when that was said for this
    /// game.
    #[serde(default)]
    pub name_with_logo: Option<bool>,
}

/// What a game keeps of a switch turned `on` or off: nothing when Settings says the same, so it goes
/// on following it.
pub fn own_unless_said(on: bool, said: bool) -> Option<bool> {
    (on != said).then_some(on)
}

impl Game {
    fn picture_mut(&mut self, kind: &str) -> Option<&mut Option<String>> {
        match kind {
            "cover" => Some(&mut self.art.cover),
            "hero" => Some(&mut self.art.hero),
            "logo" => Some(&mut self.art.logo),
            "icon" => Some(&mut self.art.icon),
            _ => None,
        }
    }

    /// Whether it has no picture of a kind, and none was said to show.
    pub fn lacks(&self, kind: &str) -> bool {
        let picture = match kind {
            "cover" => &self.art.cover,
            "hero" => &self.art.hero,
            "logo" => &self.art.logo,
            _ => &self.art.icon,
        };
        picture.is_none() && !self.cleared.iter().any(|k| k == kind)
    }
}

/// A picture found elsewhere for a game none of whose stores has it (`art.found`).
#[derive(Debug, Deserialize)]
struct FoundArt {
    game: i64,
    kind: String,
    picture: String,
}

impl Game {
    /// Its status's key: one that isn't known counts as not played.
    pub fn status(&self) -> &str {
        match crate::shell::STATUSES
            .iter()
            .any(|(k, _)| *k == self.status)
        {
            true => &self.status,
            false => "not-played",
        }
    }
}

/// One store copy (`game.info`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Copy {
    pub store: String,
    /// The store's own id for it (a Steam app id…).
    #[serde(default)]
    pub store_id: String,
    #[serde(default)]
    pub installed: bool,
    pub install_dir: Option<String>,
    pub size_bytes: Option<u64>,
    /// Ludrift looks after its files.
    #[serde(default)]
    pub cared_for: bool,
}

/// What is in the desktop's application menu (`shortcuts.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Menu {
    /// Every installed game.
    pub every: bool,
    /// The games added one by one (`steam:268910`).
    pub games: Vec<String>,
}

impl Menu {
    pub fn has(&self, info: &GameInfo) -> bool {
        info.copies
            .iter()
            .any(|c| self.games.contains(&format!("{}:{}", c.store, c.store_id)))
    }
}

/// Everything about a game (`game.info`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct GameInfo {
    #[serde(flatten)]
    pub game: Game,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub copies: Vec<Copy>,
    #[serde(default)]
    pub collections: Vec<String>,
    /// It's one of your own.
    #[serde(default)]
    pub own: Option<Own>,
    /// What it was said to be, to look its information up by (`game.known-as`).
    #[serde(default)]
    pub known_as: Option<String>,
    /// The store asked first, when the game is in several.
    #[serde(default)]
    pub preferred_store: Option<String>,
}

/// Whether a game's information is looked up by its name: none of its stores has a page of it
/// (`Store::has_pages`).
pub fn looked_up(stores: &[String]) -> bool {
    let without = ["custom", "twintail", "epic"];
    !stores.is_empty() && stores.iter().all(|s| without.contains(&s.as_str()))
}

/// What starts one of your own games, and what it came in.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Own {
    pub program: Option<std::path::PathBuf>,
    pub installer: Option<std::path::PathBuf>,
    /// The folder its installer filled: Uninstall deletes it.
    pub folder: Option<std::path::PathBuf>,
}

impl GameInfo {
    /// Uninstall would take your own copy: one an installer put here, and no other installed copy
    /// is preferred (`care::pick`).
    pub fn uninstalls_own(&self) -> bool {
        let installed = |s: &str| self.copies.iter().any(|c| c.store == s && c.installed);
        self.own.as_ref().is_some_and(|o| o.folder.is_some())
            && installed("custom")
            && !self
                .preferred_store
                .as_deref()
                .is_some_and(|p| p != "custom" && installed(p))
    }

    /// Ludrift looks after its files: it checks, moves and updates them.
    pub fn cared_for(&self) -> bool {
        self.copies.iter().any(|c| c.installed && c.cared_for)
    }

    /// Ludrift can put another version in its place: these stores give the older ones.
    pub fn has_versions(&self) -> bool {
        self.copies
            .iter()
            .any(|c| c.installed && matches!(c.store.as_str(), "steam" | "epic" | "gog"))
    }

    /// Ludrift can delete its files: it only does what it put there itself.
    pub fn can_uninstall(&self) -> bool {
        self.game.installed
            && match &self.own {
                Some(o) => self.cared_for() || o.folder.is_some(),
                None => true,
            }
    }

    /// It can leave the library. One Ludrift installed is uninstalled first: its files would be left
    /// with no one's name.
    pub fn can_remove(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.folder.is_none())
    }

    /// The folder it's installed in. (An uninstalled copy keeps the path it had.)
    pub fn folder(&self) -> Option<&str> {
        let here = self.copies.iter().filter(|c| c.installed);
        here.filter_map(|c| c.install_dir.as_deref()).next()
    }

    /// The copy a start takes (the library's `pick_copy`), whose settings are the game's: the
    /// preferred store's, else an installed one. Nothing installed: the preferred store's, else
    /// Steam's, else any.
    pub fn played_copy(&self) -> Option<&Copy> {
        let of = |store: &str| self.copies.iter().find(|c| c.store == store);
        let preferred = self.preferred_store.as_deref().and_then(of);
        preferred
            .filter(|c| c.installed)
            .or_else(|| self.copies.iter().find(|c| c.installed))
            .or(preferred)
            .or_else(|| of("steam"))
            .or_else(|| self.copies.first())
    }

    /// Its id on a store.
    pub fn id_on(&self, store: &str) -> Option<&str> {
        let copy = self.copies.iter().find(|c| c.store == store)?;
        Some(&copy.store_id)
    }

    /// In no store: without your own copy it isn't in the library.
    pub fn only_own(&self) -> bool {
        self.copies.iter().all(|c| c.store == "custom")
    }

    /// One of your own games that can't start: no program was chosen, or it's gone, and there's no
    /// installer to bring it back.
    pub fn needs_program(&self) -> bool {
        self.own.as_ref().is_some_and(|o| {
            let here = self.game.installed;
            (here && o.program.is_none()) || (!here && o.installer.is_none())
        }) && self.only_own()
    }
}

/// How the library column sorts games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    /// When it came into the library.
    Added,
    /// Your rating.
    Rating,
    /// What it takes on disk.
    Size,
}

impl Sort {
    pub const ALL: [Sort; 6] = [
        Sort::Name,
        Sort::LastPlayed,
        Sort::Playtime,
        Sort::Added,
        Sort::Rating,
        Sort::Size,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Name => t("data-sort-name"),
            Sort::LastPlayed => t("data-sort-last-played"),
            Sort::Playtime => t("data-sort-playtime"),
            Sort::Added => t("data-sort-added"),
            Sort::Rating => t("data-sort-rating"),
            Sort::Size => t("data-sort-size"),
        }
    }

    /// The way it starts: names from A, the rest from the newest or the most.
    pub fn natural(self) -> Way {
        match self {
            Sort::Name => Way::Up,
            _ => Way::Down,
        }
    }

    /// What a game has of it, for the line under its name.
    pub fn told(self, g: &Game) -> String {
        match self {
            Sort::Name | Sort::Playtime => playtime(g.playtime_minutes),
            Sort::LastPlayed => match g.last_played.filter(|at| *at > 0) {
                Some(at) => tf("data-last-played", &[("date", day(at).into())]),
                None => t("data-never-played").into(),
            },
            Sort::Added => tf("data-added", &[("date", day(g.added).into())]),
            Sort::Rating => match g.rating {
                Some(r) => tf("data-rated", &[("rating", r.into())]),
                None => t("data-not-rated").into(),
            },
            Sort::Size => match g.size_bytes {
                Some(bytes) => size(bytes),
                None if g.installed => t("data-size-unknown").into(),
                None => t("data-heading-not-installed").into(),
            },
        }
    }
}

/// How the library column shows games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    /// Box art, three to a row.
    #[default]
    Covers,
    /// One line per game: icon, name, playtime.
    List,
    /// Covers only, the whole width; clicking one shows its details (back to Covers).
    Grid,
}

/// How the library column groups games: under headings, hiding none (filters hide).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// One list, no headings.
    None,
    /// Installed games first, then the others.
    #[default]
    Installed,
    /// Favourites first, then the others.
    Favourites,
    /// A heading per store; a game in two stores is under both.
    Store,
    /// A heading per status: playing, plan to play…
    Status,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::None,
        Group::Installed,
        Group::Favourites,
        Group::Store,
        Group::Status,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::None => t("data-group-none"),
            Group::Installed => t("data-group-installed"),
            Group::Favourites => t("data-group-favourites"),
            Group::Store => t("data-group-store"),
            Group::Status => t("data-group-status"),
        }
    }
}

/// A line of the library column: a group's heading, or a row of games (one in the list).
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Heading {
        /// The group's key, for folding it.
        key: String,
        label: String,
        count: usize,
        folded: bool,
    },
    Games(Vec<i64>),
}

/// How long a media item shows before the next comes by itself.
pub const MEDIA_EVERY: std::time::Duration = std::time::Duration::from_secs(6);

/// How many screenshots the Media card shows.
pub const MAX_SHOTS: usize = 20;

/// The stores in the order the Store grouping lists them.
pub(crate) const STORE_ORDER: [&str; 5] = ["steam", "epic", "gog", "twintail", "custom"];

/// The library as the window sees it.
pub struct Library {
    engine: Arc<Engine>,
    /// Every game `library.list` returned, sorted by name; not the hidden ones.
    pub games: Vec<Game>,
    /// The hidden ones: a search finds them, nothing else shows them.
    pub hidden: Vec<Game>,
    /// What finding one of them needs, worked out as they're listed.
    pub index: Index,
    /// How many times they were listed: more since, and something of a game may have changed.
    pub listed: u64,
    /// Still loading the first time.
    pub loading: bool,
    /// How many times the stores are being asked for their games now (`library.checking`): the
    /// column shows it while it's above zero. The games already known stay meanwhile.
    pub checking: usize,
    /// Asking every store again, as the reload button does.
    pub reloading: Reloading,
    /// Why the library couldn't be read (no library module, a broken database…).
    pub error: Option<String>,
    pub selected: Option<i64>,
    pub info: Option<GameInfo>,
    /// Store details per game; `None` inside: asked, and the store has none.
    pub details: HashMap<i64, Option<GameDetails>>,
    /// Players' reviews per game, as `review_query` asks (empty: none, or the store didn't answer).
    pub reviews: HashMap<i64, Vec<Review>>,
    /// Which reviews to show (the same for every game).
    pub review_query: ReviewQuery,
    /// The next page of each game's reviews; absent: no more.
    pub review_cursor: HashMap<i64, String>,
    /// Games whose store has reviews (the card stays, with its filters, when a filter finds none).
    pub has_reviews: HashSet<i64>,
    /// Why a game's reviews couldn't be read, for the filters in use.
    pub review_error: HashMap<i64, String>,
    /// The reviews read whole (their place in the list); the rest show their start.
    pub review_open: std::collections::HashSet<usize>,
    /// What each game costs in every store; `None` inside: still asking.
    pub prices: HashMap<i64, Option<Result<Prices, String>>>,
    /// A game waiting for "Uninstall?" to be answered.
    pub confirm_uninstall: Option<i64>,
    /// A link asks to start this game: waiting for "Play?" to be answered.
    pub confirm_start: Option<i64>,
    /// "Remove this game?" is asked for one of your own.
    pub confirm_remove: Option<i64>,
    /// What the game asked about would leave (`prefix.rest`), once it's known.
    pub rest: Option<(i64, Rest)>,
    /// Its prefix goes too.
    pub rest_goes: bool,
    /// "Also remove it from the library" is ticked, when uninstalling your own copy.
    pub entry_goes: bool,
    /// The game a question is about, when it isn't the one on the page (asked in its menu).
    pub asked: Option<GameInfo>,
    /// The games in the desktop's application menu; none when this Ludrift can't put any there.
    pub menu: Option<Menu>,
    /// Ludrift's libraries: the main folder and those on other drives.
    pub places: Vec<crate::libraries::Place>,
    /// "Which library?" waiting to be answered.
    pub choice: Option<crate::libraries::Choice>,
    /// The ways each game looked at can be started.
    pub ways: HashMap<i64, Vec<crate::ways::Way>>,
    /// What each game is doing: starting, running, installing…
    pub play: crate::play::Play,
    /// A running game waiting for "Stop?" to be answered.
    pub confirm_stop: Option<i64>,
    /// What stopped installs left of games that aren't installed (`None` inside: nothing).
    pub leftovers: HashMap<i64, Option<Leftover>>,
    /// The versions that can be downloaded before they're released.
    pub nexts: HashMap<i64, Next>,
    /// A game waiting for "Delete what was downloaded?" to be answered.
    pub confirm_discard: Option<i64>,
    /// A game being installed, waiting for "Stop installing?" (keep or delete) to be answered.
    pub confirm_cancel: Option<i64>,
    /// News posts per game (empty: none, or the store didn't answer).
    pub news: HashMap<i64, Vec<News>>,
    /// "Will it run here?" per game; `None` inside: still asking.
    pub verdicts: HashMap<i64, Option<Verdict>>,
    /// The item shown big in the selected game's Media card (trailers first, then screenshots).
    pub screenshot: usize,
    /// The media item shown over the whole window.
    pub lightbox: Option<usize>,
    /// The selected game's news shown: which posts ("steam", "all" or a site's name; none: the
    /// first choice), and whether all of them.
    pub news_filter: HashMap<i64, String>,
    pub news_all: std::collections::HashSet<i64>,
    /// The news post read over the window (its index in the game's news).
    pub reading: Option<usize>,
    /// Games whose store description shows whole ("Read more" was clicked).
    pub about_open: std::collections::HashSet<i64>,
    /// The pointer is on the media: it doesn't move on by itself.
    pub media_hover: bool,
    /// A video plays in the media: it doesn't move on by itself.
    pub media_playing: bool,
    /// When the media last moved, by itself or by hand: it moves on [`MEDIA_EVERY`] after.
    pub media_moved: std::time::Instant,
    /// Pictures' sizes (width, height), for the media's shape; none: unreadable.
    pub sizes: HashMap<String, Option<(u32, u32)>>,
    /// The search box's text.
    pub search: String,
    /// The last thing that happened, for the status line ("Started Syberia").
    pub notice: Option<String>,
    pub sort: Sort,
    /// Which way they're sorted.
    pub way: Way,
    /// The headings games are grouped under.
    pub group: Group,
    /// The groups folded away (their keys).
    pub folded_groups: HashSet<String>,
    /// What the column shows only, until Ludrift closes.
    pub filters: Filters,
    /// Other games were asked for (a search, a filter, an order): the column goes back to its top.
    pub to_top: std::cell::Cell<bool>,
    /// The row the keyboard, or a click, last chose a game in: one in two stores has two.
    pub row: std::cell::Cell<usize>,
    /// Names under the covers (on by default; off: only on hover and on the selected game).
    pub show_names: bool,
    pub layout: Layout,
    /// The library column's share of the page's width (dragged by its edge).
    pub column_share: f32,
    /// Saves that share, a moment after the edge last moved.
    saving_share: Option<gpui_kit::Task<()>>,
    /// The library column is folded away.
    pub folded: bool,
    /// Your rating of a game (its id) that isn't saved yet: it is, a moment after you last changed it.
    rating: Option<(i64, Option<u8>, gpui_kit::Task<()>)>,
    /// Web pictures being fetched (or that failed: not asked again this session).
    fetching: HashSet<String>,
    /// Where logos sit, for the games with no place of their own (Settings).
    pub logo_place: LogoPlace,
    /// Names stand at the bottom left beside the logos set to the middle, for the games that don't
    /// say (Settings).
    pub name_with_logo: bool,
    /// Games that lack a picture someone looks at, to have it looked for (the ones looked at last
    /// come last), and those it was asked for already.
    lacking: Vec<i64>,
    looked_for: HashSet<i64>,
    /// Each background picture's colour, for the page's tint (none: it doesn't read).
    pub tints: HashMap<String, Option<u32>>,
    /// Logos as they read on a page of dark colours (true) or light ones: their files (`None`: being
    /// looked at).
    pub inks: HashMap<(String, bool), Option<String>>,
    /// What's being asked for about each game, of what has no place of its own to say so.
    pub coming: HashSet<(i64, Part)>,
    /// The Store's game whose page is shown (its stand-in id, see [`store_id`], and its name): the
    /// game page's parts draw it as they draw a game of the library.
    pub store_game: Option<(i64, String)>,
    /// What helps decide on buying a game, by game.
    pub buying: Buying,
}

/// A part of a game's page that loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Details,
    News,
    Reviews,
}

/// Something asked for: `None` while it comes.
pub type Asked<T> = Option<Result<T, String>>;

/// What helps decide on buying a game (a Store game's page), by game.
#[derive(Default)]
pub struct Buying {
    pub players: HashMap<i64, Asked<ludrift_core::Players>>,
    pub videos: HashMap<i64, Asked<Vec<ludrift_core::Video>>>,
    pub critics: HashMap<i64, Asked<ludrift_core::Critics>>,
    pub history: HashMap<i64, Asked<ludrift_core::PriceHistory>>,
    /// The players chart shows the last 30 days (else every month).
    pub recent_players: bool,
    /// The kind of video shown ("before_you_buy", "trailer"…; none: the page's first choice).
    /// Back to none with another game.
    pub video_kind: Option<String>,
    /// How far back the price history goes.
    pub history_span: Span,
    /// A game's DLC (`game.dlc`), owned or not.
    pub dlc: HashMap<i64, Asked<Vec<ludrift_core::Dlc>>>,
    /// Which DLC the card shows; back to all with another game.
    pub dlc_shown: DlcShown,
    /// The DLC card shows them all (else the first few); back to a few with another game.
    pub dlc_all: bool,
    /// The order they're in, and which way round.
    pub dlc_sort: (DlcSort, crate::sift::Way),
}

/// The order of a game's DLC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DlcSort {
    /// As its store lists them: what's owned first.
    #[default]
    Store,
    Name,
    Price,
    Released,
}

/// Which of a game's DLC its card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DlcShown {
    #[default]
    All,
    Owned,
    /// Not owned yet.
    ToGet,
}

/// How far back a chart goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Span {
    Month,
    HalfYear,
    Year,
    /// From the first price known (about when it came out).
    #[default]
    All,
}

impl Span {
    pub const ALL: [Span; 4] = [Span::Month, Span::HalfYear, Span::Year, Span::All];

    /// How many seconds back from now it goes (`None`: all of it).
    pub fn seconds(self) -> Option<i64> {
        const DAY: i64 = 86_400;
        match self {
            Span::Month => Some(30 * DAY),
            Span::HalfYear => Some(182 * DAY),
            Span::Year => Some(365 * DAY),
            Span::All => None,
        }
    }
}

/// The Store's games that aren't Steam's, as the engine names them (`twintail:hk4e_global`): their
/// stand-in ids are their places here, below every Steam app's.
static ELSEWHERE: Mutex<Vec<String>> = Mutex::new(Vec::new());
const BELOW_STEAM: i64 = -(1 << 40);

/// The game as the engine names it: `#12` in the library, `steam:46500` for a Store game (its
/// stand-in id is below zero).
pub fn reference(id: i64) -> String {
    if id <= BELOW_STEAM {
        let games = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
        let game = games.get((BELOW_STEAM - id) as usize);
        game.cloned().unwrap_or_default()
    } else if id < 0 {
        format!("steam:{}", -id)
    } else {
        format!("#{id}")
    }
}

/// A Store game's stand-in id: its Steam app id, below zero (library games are above it).
pub fn store_id(item: &StoreItem) -> Option<i64> {
    if let Some(direct) = &item.direct {
        let mut games = ELSEWHERE.lock().unwrap_or_else(|e| e.into_inner());
        let place = games.iter().position(|g| *g == direct.game);
        let place = place.unwrap_or_else(|| {
            games.push(direct.game.clone());
            games.len() - 1
        });
        return Some(BELOW_STEAM - place as i64);
    }
    item.app_id
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .map(|n| -n)
}

impl Library {
    /// Starts loading: lists the games the library knows at once, then asks the stores in the
    /// background.
    pub fn new(engine: Arc<Engine>, cx: &mut Context<Self>) -> Library {
        let view = crate::looks::Looks::load().library;
        let mut library = Library {
            engine,
            games: Vec::new(),
            hidden: Vec::new(),
            index: Index::default(),
            listed: 0,
            loading: true,
            checking: 0,
            reloading: Reloading::default(),
            error: None,
            selected: None,
            info: None,
            details: HashMap::new(),
            reviews: HashMap::new(),
            review_query: ReviewQuery::default(),
            review_cursor: HashMap::new(),
            has_reviews: HashSet::new(),
            review_error: HashMap::new(),
            review_open: Default::default(),
            prices: HashMap::new(),
            verdicts: HashMap::new(),
            news: HashMap::new(),
            confirm_uninstall: None,
            places: Vec::new(),
            choice: None,
            confirm_start: None,
            confirm_remove: None,
            rest: None,
            rest_goes: false,
            entry_goes: false,
            asked: None,
            menu: None,
            ways: HashMap::new(),
            play: Default::default(),
            confirm_stop: None,
            leftovers: HashMap::new(),
            nexts: HashMap::new(),
            confirm_discard: None,
            confirm_cancel: None,
            screenshot: 0,
            lightbox: None,
            news_filter: HashMap::new(),
            news_all: Default::default(),
            reading: None,
            about_open: Default::default(),
            media_hover: false,
            media_playing: false,
            media_moved: std::time::Instant::now(),
            sizes: HashMap::new(),
            search: String::new(),
            notice: None,
            sort: view.sort,
            way: view.way(),
            group: view.group,
            folded_groups: HashSet::new(),
            filters: Filters::default(),
            to_top: Default::default(),
            row: Default::default(),
            show_names: view.names,
            layout: view.layout,
            column_share: view.share(),
            saving_share: None,
            folded: false,
            rating: None,
            fetching: HashSet::new(),
            logo_place: LogoPlace::default(),
            name_with_logo: false,
            lacking: Vec::new(),
            looked_for: HashSet::new(),
            tints: HashMap::new(),
            inks: HashMap::new(),
            coming: HashSet::new(),
            store_game: None,
            buying: Buying::default(),
        };
        // listening first: the check below says when it starts
        library.follow_changes(cx);
        library.reload(true, cx);
        library.ask_playing(cx);
        library
    }

    /// Lists the games again whenever the library changes from elsewhere: an AI assistant or the
    /// terminal through this window's engine, or a play session ending in another process (those
    /// pass their events on, see `ludrift_ipc::forward_events`).
    fn follow_changes(&self, cx: &mut Context<Self>) {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        // a check of the stores started (true) or ended (false)
        let (checks_tx, checks) = std::sync::mpsc::channel::<bool>();
        for topic in ["library.", "game.", "shortcuts."] {
            let tx = tx.clone();
            let checks_tx = checks_tx.clone();
            self.engine.subscribe(topic, move |event| {
                if event.topic == "library.checking" {
                    let done = event.data["done"].as_bool().unwrap_or(true);
                    checks_tx.send(!done).ok();
                } else {
                    tx.send(()).ok();
                }
            });
        }
        // shown as they're found: listing every game again for each would be a lot
        let (found_tx, found) = std::sync::mpsc::channel::<FoundArt>();
        self.engine.subscribe("art.found", move |event| {
            if let Ok(f) = serde_json::from_value(event.data.clone()) {
                found_tx.send(f).ok();
            }
        });
        cx.spawn(async move |this, cx| {
            let mut looked = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                // many events in a row make one reload
                let news = rx.try_iter().count() > 0;
                let checked: Vec<bool> = checks.try_iter().collect();
                // a game's time moves on, and a session that was killed tells nothing
                let due = looked.elapsed() > std::time::Duration::from_secs(10);
                let Ok(()) = this.update(cx, |l, cx| {
                    l.tick_media(cx);
                    if !checked.is_empty() {
                        l.checking = count_checks(l.checking, &checked);
                        // what the stores don't have, of every game: the new ones too
                        l.look_for_art(l.checking == 0, cx);
                        cx.notify();
                    }
                    l.look_for_art(false, cx);
                    for f in found.try_iter() {
                        l.show_found(f);
                        cx.notify();
                    }
                    if !news {
                        if due && l.play.anything() {
                            l.ask_playing(cx);
                            cx.notify();
                        }
                        return;
                    }
                    l.ask_playing(cx);
                    l.reload(false, cx);
                }) else {
                    break;
                };
                if due {
                    looked = std::time::Instant::now();
                }
            }
        })
        .detach();
    }

    /// Asks the engine which games are being played.
    fn ask_playing(&self, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Now {
            games: Vec<ludrift_core::playing::Session>,
        }
        self.call(
            "game.playing",
            Value::Null,
            cx,
            |this, result: Result<Now, String>, _| {
                if let Ok(now) = result {
                    this.play.told(now.games);
                }
            },
        );
    }

    /// A library that loads nothing (for tests and pictures of an empty library).
    pub fn empty(engine: Arc<Engine>) -> Library {
        let view = crate::looks::LibraryView::default();
        Library {
            engine,
            games: Vec::new(),
            hidden: Vec::new(),
            index: Index::default(),
            listed: 0,
            loading: false,
            checking: 0,
            reloading: Reloading::default(),
            error: None,
            selected: None,
            info: None,
            details: HashMap::new(),
            reviews: HashMap::new(),
            review_query: ReviewQuery::default(),
            review_cursor: HashMap::new(),
            has_reviews: HashSet::new(),
            review_error: HashMap::new(),
            review_open: Default::default(),
            prices: HashMap::new(),
            verdicts: HashMap::new(),
            news: HashMap::new(),
            confirm_uninstall: None,
            places: Vec::new(),
            choice: None,
            confirm_start: None,
            confirm_remove: None,
            rest: None,
            rest_goes: false,
            entry_goes: false,
            asked: None,
            menu: None,
            ways: HashMap::new(),
            play: Default::default(),
            confirm_stop: None,
            leftovers: HashMap::new(),
            nexts: HashMap::new(),
            confirm_discard: None,
            confirm_cancel: None,
            screenshot: 0,
            lightbox: None,
            news_filter: HashMap::new(),
            news_all: Default::default(),
            reading: None,
            about_open: Default::default(),
            media_hover: false,
            media_playing: false,
            media_moved: std::time::Instant::now(),
            sizes: HashMap::new(),
            search: String::new(),
            notice: None,
            sort: view.sort,
            way: view.way(),
            group: view.group,
            folded_groups: HashSet::new(),
            filters: Filters::default(),
            to_top: Default::default(),
            row: Default::default(),
            show_names: view.names,
            layout: view.layout,
            column_share: view.share(),
            saving_share: None,
            folded: false,
            rating: None,
            fetching: HashSet::new(),
            logo_place: LogoPlace::default(),
            name_with_logo: false,
            lacking: Vec::new(),
            looked_for: HashSet::new(),
            tints: HashMap::new(),
            inks: HashMap::new(),
            coming: HashSet::new(),
            store_game: None,
            buying: Buying::default(),
        }
    }

    /// Runs an action off the UI thread, then hands its typed result to `done` on it.
    pub(crate) fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        action: &'static str,
        input: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Library, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        call(&self.engine, action, input, cx, done);
    }

    /// Loads a game's reviews as `review_query` asks: the first page, or with `more` the next one.
    pub fn load_reviews(&mut self, id: i64, more: bool, cx: &mut Context<Self>) {
        let mut q = self.review_query.clone();
        if more {
            match self.review_cursor.get(&id) {
                Some(c) => q.cursor = Some(c.clone()),
                None => return,
            }
        } else {
            self.reviews.insert(id, Vec::new());
            self.review_cursor.remove(&id);
            self.review_open.clear();
            self.coming.insert((id, Part::Reviews));
        }
        let mut input = serde_json::to_value(&q).unwrap_or_default();
        input["game"] = Value::String(reference(id));
        let asked = self.review_query.clone();
        self.call(
            "game.reviews",
            input,
            cx,
            move |this, result: Result<ReviewPage, String>, cx| {
                // the filters changed meanwhile: this page is for the old ones
                if this.review_query != asked {
                    return;
                }
                this.coming.remove(&(id, Part::Reviews));
                let page = match result {
                    Ok(page) => {
                        this.review_error.remove(&id);
                        page
                    }
                    Err(e) => {
                        this.review_error.insert(id, e);
                        ReviewPage::default()
                    }
                };
                if !page.reviews.is_empty() {
                    this.has_reviews.insert(id);
                }
                this.reviews.entry(id).or_default().extend(page.reviews);
                match page.cursor {
                    Some(c) => this.review_cursor.insert(id, c),
                    None => this.review_cursor.remove(&id),
                };
                cx.notify();
            },
        );
    }

    /// Shows other reviews: every game's are read again as the new filters ask.
    pub fn set_review_query(&mut self, q: ReviewQuery, cx: &mut Context<Self>) {
        if q == self.review_query {
            return;
        }
        self.review_query = q;
        self.reviews.clear();
        self.review_cursor.clear();
        // the page on screen: a Store game's, else the library's
        if let Some(id) = self.current() {
            self.load_reviews(id, false, cx);
        }
        cx.notify();
    }

    /// The engine the window talks to.
    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// Lists the games again; with `refresh`, also asks the stores in the background for what they
    /// know (the games already known show meanwhile, and are listed again when the stores have
    /// answered). A game bought a moment ago takes [`Library::ask_again`].
    pub fn reload(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if refresh {
            self.reloading.reading = true;
            self.call::<Value>("library.refresh", Value::Null, cx, |this, _, cx| {
                this.reload(false, cx);
                this.read(cx);
            });
        }
        self.call(
            "libraries.list",
            Value::Null,
            cx,
            |this, result: Result<Vec<crate::libraries::Place>, String>, _| {
                this.places = result.unwrap_or_default();
            },
        );
        self.call(
            "shortcuts.list",
            Value::Null,
            cx,
            |this, result: Result<Menu, String>, _| this.menu = result.ok(),
        );
        #[derive(Deserialize)]
        struct Pictures {
            logo_place: LogoPlace,
            name_with_logo: bool,
        }
        self.call(
            "art.settings",
            Value::Null,
            cx,
            |this, result: Result<Pictures, String>, _| {
                (this.logo_place, this.name_with_logo) = result
                    .map(|p| (p.logo_place, p.name_with_logo))
                    .unwrap_or_default();
            },
        );
        self.call(
            "library.list",
            serde_json::json!({ "include_hidden": true }),
            cx,
            |this, result: Result<Listed, String>, cx| {
                this.loading = false;
                match result {
                    Ok(Listed { games, mut index }) => {
                        this.listed += 1;
                        let came = |g: &&Game| this.reloading.added.contains(&g.id);
                        index.mark_new(games.iter().filter(came));
                        this.index = index;
                        (this.hidden, this.games) = games.into_iter().partition(|g| g.hidden);
                        this.error = None;
                        // keep the selection when the game is still there, else pick the most recently played
                        let keep = this.selected.filter(|id| this.game(*id).is_some());
                        let pick = keep.or_else(|| {
                            this.games
                                .iter()
                                .max_by_key(|g| g.last_played.unwrap_or(0))
                                .map(|g| g.id)
                        });
                        if let Some(id) = pick {
                            this.select(id, cx);
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
            },
        );
    }

    /// The games the search box and the filters let through, in order. A search finds hidden ones
    /// too.
    pub fn visible(&self) -> Vec<&Game> {
        let search = Search::new(&self.search);
        let hidden = search.is_some() || self.filters.has(&Filter::Hidden);
        let games = self
            .games
            .iter()
            .chain(self.hidden.iter().filter(|_| hidden));
        let order = (self.sort, self.way);
        finding::find(games, &self.index, search.as_ref(), &self.filters, order)
    }

    /// Whether something is looked for: the column is one list then, the best answers first.
    pub fn searching(&self) -> bool {
        Search::new(&self.search).is_some()
    }

    /// Whether a game is marked as new: it came in the last days, or with the last reload.
    pub fn is_new(&self, g: &Game) -> bool {
        self.index.is_new(g)
    }

    /// The visible games under their headings, `per_row` to a row (1: the list). A folded group
    /// keeps its heading and hides its games.
    pub fn rows(&self, visible: &[&Game], per_row: usize) -> Vec<Row> {
        let per_row = per_row.max(1);
        let by = match self.searching() {
            true => Group::None,
            false => self.group,
        };
        let mut rows = Vec::new();
        for (key, label, games) in group(visible, by, &self.filters.stores()) {
            let folded = by != Group::None && self.folded_groups.contains(&key);
            if by != Group::None {
                rows.push(Row::Heading {
                    key: key.clone(),
                    label,
                    count: games.len(),
                    folded,
                });
            }
            if folded {
                continue;
            }
            for chunk in games.chunks(per_row) {
                rows.push(Row::Games(chunk.iter().map(|g| g.id).collect()));
            }
        }
        rows
    }

    /// Looks for games by their names.
    pub fn look_for(&mut self, typed: String) {
        if typed != self.search {
            self.search = typed;
            self.to_top.set(true);
        }
    }

    /// Puts a filter in use, or takes it away.
    pub fn filter(&mut self, f: Filter) {
        self.filters.toggle(f);
        self.to_top.set(true);
    }

    pub fn clear_filters(&mut self) {
        self.filters = Filters::default();
        self.to_top.set(true);
    }

    /// Sorts the games by this, this way round, from now on.
    pub fn sort_by(&mut self, sort: Sort, way: Way) {
        (self.sort, self.way) = (sort, way);
        self.to_top.set(true);
        self.save_view();
    }

    /// Folds every group away, or brings them all back.
    pub fn fold_all(&mut self, folded: bool) {
        self.folded_groups.clear();
        if folded {
            let visible = self.visible();
            let keys: Vec<String> = group(&visible, self.group, &self.filters.stores())
                .into_iter()
                .map(|(key, ..)| key)
                .collect();
            self.folded_groups.extend(keys);
        }
    }

    /// Saves how the column shows games, for the next start.
    pub fn save_view(&self) {
        let mut looks = crate::looks::Looks::load();
        looks.library = crate::looks::LibraryView {
            group: self.group,
            sort: self.sort,
            way: Some(self.way),
            layout: self.layout,
            names: self.show_names,
            share: crate::looks::LibraryView::rounded(self.column_share),
        };
        if let Err(e) = looks.save() {
            log::warn!("the library's view wasn't saved: {e}");
        }
    }

    /// The column's edge was dragged: its new share, saved once the edge rests.
    pub fn set_column_share(&mut self, share: f32, cx: &mut Context<Self>) {
        if share == self.column_share {
            return;
        }
        self.column_share = share;
        self.saving_share = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            this.update(cx, |l, _| l.save_view()).ok();
        }));
        cx.notify();
    }

    pub fn game(&self, id: i64) -> Option<&Game> {
        self.games.iter().chain(&self.hidden).find(|g| g.id == id)
    }

    pub fn selected_game(&self) -> Option<&Game> {
        self.selected.and_then(|id| self.game(id))
    }

    /// What's known about a game: the one on the page, or the one a question is about.
    pub fn about(&self, id: i64) -> Option<&GameInfo> {
        let known = [&self.info, &self.asked].into_iter().flatten();
        known.into_iter().find(|i| i.game.id == id)
    }

    /// Says what came of something, on the page that's open: with the game's name, when it was done
    /// to another.
    fn tell(&mut self, id: i64, words: String) {
        self.notice = Some(match self.game(id) {
            Some(g) if self.selected != Some(id) => format!("{}: {words}", g.name),
            _ => words,
        });
    }

    /// Selects a game and loads its info, then its store details (once per game).
    pub fn select(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.buying.video_kind = None;
            self.buying.dlc_shown = DlcShown::All;
            self.buying.dlc_all = false;
            self.review_open.clear();
            self.screenshot = 0;
            self.lightbox = None;
            self.reading = None;
            self.media_playing = false;
            self.media_moved = std::time::Instant::now();
            // it was about the game that was open
            self.notice = None;
        }
        self.selected = Some(id);
        if self.info.as_ref().is_none_or(|i| i.game.id != id) {
            self.info = None;
        }
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.info",
            game.clone(),
            cx,
            move |this, result: Result<GameInfo, String>, _| {
                if this.selected == Some(id) {
                    this.info = result.ok();
                    if let Some(i) = &this.info
                        && ["cover", "hero", "logo", "icon"]
                            .iter()
                            .any(|k| i.game.lacks(k))
                    {
                        this.want_missing([id]);
                    }
                }
            },
        );
        // asked each time: installing, and the dialog, change them
        self.call(
            "ways.list",
            game.clone(),
            cx,
            move |this, result: Result<Vec<crate::ways::Way>, String>, _| {
                this.ways.insert(id, result.unwrap_or_default());
            },
        );
        self.ask_leftover(id, cx);
        self.ask_next(id, cx);
        self.load_page(id, cx);
    }

    /// Shows a game whose info is known already: what's asked about it next (uninstall it? move it
    /// where?) needn't wait.
    pub fn select_known(&mut self, info: GameInfo, cx: &mut Context<Self>) {
        if self.selected != Some(info.game.id) || self.info.is_none() {
            self.select(info.game.id, cx);
            self.info = Some(info);
        }
    }

    /// Asks what a stopped install left of a game that isn't installed.
    pub fn ask_leftover(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.games.iter().any(|g| g.id == id && g.installed) {
            self.leftovers.remove(&id);
            return;
        }
        #[derive(Deserialize)]
        struct Answer {
            leftover: Option<Leftover>,
        }
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.leftover",
            game,
            cx,
            move |this, result: Result<Answer, String>, cx| {
                this.leftovers
                    .insert(id, result.ok().and_then(|a| a.leftover));
                cx.notify();
            },
        );
    }

    /// Asks whether an installed game has a version to download before its release.
    pub fn ask_next(&mut self, id: i64, cx: &mut Context<Self>) {
        #[derive(Default, Deserialize)]
        struct Answer {
            next: Option<Next>,
        }
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.next-version",
            game,
            cx,
            move |this, result: Result<Answer, String>, cx| {
                match result.unwrap_or_default().next {
                    Some(next) => this.nexts.insert(id, next),
                    None => this.nexts.remove(&id),
                };
                cx.notify();
            },
        );
    }

    /// Deletes what a stopped install left of a game (the window asked first).
    pub fn discard(&mut self, id: i64, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.discard",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| {
                if this.selected == Some(id) {
                    this.notice = Some(match result {
                        Ok(_) => t("data-discarded").into(),
                        Err(e) => e,
                    });
                }
                this.ask_leftover(id, cx);
            },
        );
    }

    /// Asks everything a game's page shows again: it was said to be another game.
    pub fn load_page_again(&mut self, id: i64, cx: &mut Context<Self>) {
        self.details.remove(&id);
        self.reviews.remove(&id);
        self.has_reviews.remove(&id);
        self.review_error.remove(&id);
        self.news.remove(&id);
        self.news_filter.remove(&id);
        self.verdicts.remove(&id);
        self.prices.remove(&id);
        self.buying.players.remove(&id);
        self.buying.videos.remove(&id);
        self.buying.critics.remove(&id);
        self.buying.dlc.remove(&id);
        self.about_open.remove(&id);
        if self.selected == Some(id) {
            self.screenshot = 0;
            self.lightbox = None;
            self.reading = None;
            self.media_playing = false;
            self.select(id, cx);
        } else {
            cx.notify();
        }
    }

    /// What a game's page shows, asked once: reviews, news, the verdict, prices, the store's
    /// details.
    fn load_page(&mut self, id: i64, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": reference(id) });
        if !self.reviews.contains_key(&id) {
            self.load_reviews(id, false, cx);
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.news.entry(id) {
            e.insert(Vec::new());
            self.coming.insert((id, Part::News));
            // whole posts: read in the window
            let mut input = game.clone();
            input["body"] = serde_json::json!(true);
            self.call(
                "game.news",
                input,
                cx,
                move |this, result: Result<Vec<News>, String>, _| {
                    this.coming.remove(&(id, Part::News));
                    this.news.insert(id, result.unwrap_or_default());
                },
            );
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.verdicts.entry(id) {
            e.insert(None);
            self.call(
                "game.verdict",
                game.clone(),
                cx,
                move |this, result: Result<Verdict, String>, _| {
                    // an error (no network, no details) shows no verdict
                    match result {
                        Ok(v) => this.verdicts.insert(id, Some(v)),
                        Err(_) => this.verdicts.remove(&id),
                    };
                },
            );
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.prices.entry(id) {
            e.insert(None);
            self.call(
                "prices.compare",
                game.clone(),
                cx,
                move |this, result: Result<Prices, String>, _| {
                    this.prices.insert(id, Some(result));
                },
            );
        }
        if !self.details.contains_key(&id) {
            self.coming.insert((id, Part::Details));
            self.call(
                "game.details",
                game.clone(),
                cx,
                move |this, result: Result<Option<GameDetails>, String>, cx| {
                    this.coming.remove(&(id, Part::Details));
                    this.details.insert(id, result.ok().flatten());
                    this.want_trailers(id, cx);
                },
            );
        }
        // how many play it, what players and critics think, videos about it
        if let std::collections::hash_map::Entry::Vacant(e) = self.buying.players.entry(id) {
            e.insert(None);
            self.call("game.players", game.clone(), cx, move |this, r, _| {
                this.buying.players.insert(id, Some(r));
            });
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.buying.videos.entry(id) {
            e.insert(None);
            self.call("game.videos", game.clone(), cx, move |this, r, _| {
                this.buying.videos.insert(id, Some(r));
            });
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.buying.critics.entry(id) {
            e.insert(None);
            self.call("game.critics", game.clone(), cx, move |this, r, _| {
                this.buying.critics.insert(id, Some(r));
            });
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.buying.dlc.entry(id) {
            e.insert(None);
            self.call("game.dlc", game, cx, move |this, r, _| {
                this.buying.dlc.insert(id, Some(r));
            });
        }
    }

    /// The official trailers of a game that no store of yours has a page of (its details name the
    /// sites they're from), when those have none: they join its media once they're found.
    fn want_trailers(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(Some(d)) = self.details.get(&id) else {
            return;
        };
        if d.pages.is_empty() || !d.trailers.is_empty() {
            return;
        }
        let of = d.title.clone();
        self.call(
            "game.trailers",
            serde_json::json!({ "game": reference(id) }),
            cx,
            move |this, result: Result<Vec<Trailer>, String>, _| {
                // it may have been looked up as another game meanwhile
                if let Some(Some(d)) = this.details.get(&id)
                    && d.title == of
                {
                    this.add_trailers(id, result.unwrap_or_default());
                }
            },
        );
    }

    /// Puts trailers before a game's pictures. The picture someone is looking at stays.
    pub fn add_trailers(&mut self, id: i64, trailers: Vec<Trailer>) {
        let Some(Some(d)) = self.details.get_mut(&id) else {
            return;
        };
        let n = trailers.len();
        if n == 0 || !d.trailers.is_empty() {
            return;
        }
        let pictures = !d.screenshots.is_empty();
        d.trailers = trailers;
        if self.current() == Some(id) && pictures {
            let looking = self.media_hover || self.lightbox.is_some();
            self.screenshot = shown_after(self.screenshot, n, looking);
            if let Some(l) = &mut self.lightbox {
                *l = self.screenshot;
            }
        }
    }

    /// The game whose page is on screen: the Store's, else the selected one of the library.
    pub fn current(&self) -> Option<i64> {
        self.store_game
            .as_ref()
            .map(|(id, _)| *id)
            .or(self.selected)
    }

    /// The name of the game whose page is on screen.
    pub fn current_name(&self) -> Option<String> {
        match &self.store_game {
            Some((_, name)) => Some(name.clone()),
            None => self.selected_game().map(|g| g.name.clone()),
        }
    }

    /// Shows a Store game's page (`None`: none is shown), asking for what it shows: what a
    /// library game's page shows, and what helps decide on buying it.
    pub fn show_store_game(&mut self, game: Option<(i64, String)>, cx: &mut Context<Self>) {
        if self.store_game == game {
            return;
        }
        // another game's page: its media from the start
        self.buying.video_kind = None;
        self.buying.dlc_shown = DlcShown::All;
        self.buying.dlc_all = false;
        self.review_open.clear();
        self.screenshot = 0;
        self.lightbox = None;
        self.reading = None;
        self.media_playing = false;
        self.media_moved = std::time::Instant::now();
        self.store_game = game.clone();
        let Some((id, _)) = game else { return };
        self.load_page(id, cx);
        let game = serde_json::json!({ "game": reference(id) });
        if let std::collections::hash_map::Entry::Vacant(e) = self.buying.history.entry(id) {
            e.insert(None);
            self.call("prices.history", game, cx, move |this, r, _| {
                this.buying.history.insert(id, Some(r));
            });
        }
    }

    /// Starts a game as Play does.
    pub fn launch(&mut self, id: i64, cx: &mut Context<Self>) {
        self.launch_way(id, None, cx);
    }

    /// Starts a game in one of its ways. Its button follows from here; a start that fails says why on
    /// its page.
    pub fn launch_way(&mut self, id: i64, way: Option<String>, cx: &mut Context<Self>) {
        if self.play.of(id, None) != crate::play::State::Idle {
            return;
        }
        self.notice = None;
        self.play.started(id);
        let game = serde_json::json!({ "game": format!("#{id}"), "way": way });
        self.call(
            "game.launch",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| {
                if let Err(e) = result {
                    this.play.not_started(id);
                    // its own page says why; another's names it
                    if this.selected != Some(id) {
                        this.tell(id, e.clone());
                    }
                    crate::play::fail(id, e);
                    return;
                }
                // its session shows within moments; if it never does, the button comes back
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(10))
                        .await;
                    this.update(cx, |l, cx| {
                        l.play.not_started(id);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            },
        );
    }

    /// Stops a running game (the window asked first).
    pub fn stop(&mut self, id: i64, cx: &mut Context<Self>) {
        self.play.stopped(id);
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.stop",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| {
                if let Err(e) = result {
                    this.tell(id, e);
                    this.ask_playing(cx);
                }
            },
        );
    }

    /// Stops what is being done to a game's files; a game Steam updates before it starts isn't
    /// started. An install asks first whether what it downloaded stays.
    pub fn cancel(&mut self, id: i64, cx: &mut Context<Self>) {
        // it came up since the button or the menu was drawn: that asks first, as Stop does
        if let crate::play::State::Running(..) = self.play.of(id, None) {
            self.confirm_stop = Some(id);
            return cx.notify();
        }
        if self.play.has_session(id) {
            return self.stop(id, cx);
        }
        #[derive(Deserialize)]
        struct Doing {
            work: Option<String>,
            /// By an installer of the user's own: it leaves nothing to go on from.
            own: bool,
        }
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.work",
            game,
            cx,
            move |this, result: Result<Doing, String>, cx| match result {
                Ok(Doing { work, own }) if !own && work.as_deref() == Some("install") => {
                    this.confirm_cancel = Some(id);
                    cx.notify();
                }
                _ => this.stop_work(id, false, cx),
            },
        );
    }

    /// Pauses a game's install, update or repair (`downloads.pause`), or goes on with it
    /// (`downloads.resume`).
    pub fn in_line(&mut self, id: i64, action: &'static str, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "item": format!("game:{id}") });
        self.call(
            action,
            game,
            cx,
            move |this, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    this.tell(id, e);
                }
            },
        );
    }

    /// Stops what is being done to a game's files; with `discard`, what an install downloaded is
    /// deleted.
    pub fn stop_work(&mut self, id: i64, discard: bool, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": format!("#{id}"), "discard": discard });
        self.call(
            "game.cancel",
            game,
            cx,
            move |this, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    this.tell(id, e);
                }
            },
        );
    }

    /// Tells that the user is done with the own window of a game's installer.
    pub fn installer_done(&mut self, id: i64, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "installer.done",
            game,
            cx,
            move |this, result: Result<Value, String>, _| {
                if let Err(e) = result {
                    this.tell(id, e);
                }
            },
        );
    }

    /// Takes one of your own games out of the library.
    pub fn remove(&mut self, id: i64, cx: &mut Context<Self>) {
        // the prefix first: once the game is gone, nothing tells whose it was
        if std::mem::take(&mut self.rest_goes) {
            let game = serde_json::json!({ "game": format!("#{id}") });
            self.call(
                "prefix.delete",
                game,
                cx,
                move |this, result: Result<Value, String>, cx| match result {
                    Ok(_) => this.remove(id, cx),
                    Err(e) => this.tell(id, e),
                },
            );
            return;
        }
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.remove",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| match result {
                Ok(_) => this.reload(false, cx),
                Err(e) => this.tell(id, e),
            },
        );
    }

    /// Puts a game's debug report on the clipboard.
    pub fn copy_report(&mut self, id: i64, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.report",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| {
                let said = match result {
                    Ok(v) => {
                        let text = v["report"].as_str().unwrap_or_default().to_string();
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                        t("data-report-copied").into()
                    }
                    Err(e) => e,
                };
                this.tell(id, said);
            },
        );
    }

    /// How many media items the selected game has (trailers, then screenshots).
    pub fn media_count(&self) -> usize {
        self.current()
            .and_then(|id| self.details.get(&id))
            .and_then(|d| d.as_ref())
            .map_or(0, |d| d.trailers.len() + d.screenshots.len().min(MAX_SHOTS))
    }

    /// Shows another media item (by hand): the media waits its time again before moving on.
    pub fn show_media(&mut self, index: usize, cx: &mut Context<Self>) {
        let n = self.media_count();
        if n == 0 {
            return;
        }
        self.screenshot = index % n;
        self.media_moved = std::time::Instant::now();
        if let Some(l) = &mut self.lightbox {
            *l = self.screenshot;
        }
        cx.notify();
    }

    /// The media moves on by itself, unless it's pointed at, a video plays, it's shown big, or the
    /// desktop asks for less motion.
    fn tick_media(&mut self, cx: &mut Context<Self>) {
        if self.media_hover
            || self.media_playing
            || self.lightbox.is_some()
            || cx.reduce_motion()
            || self.media_moved.elapsed() < MEDIA_EVERY
        {
            return;
        }
        let n = self.media_count();
        if n > 1 {
            self.screenshot = (self.screenshot + 1) % n;
            cx.notify();
        }
        self.media_moved = std::time::Instant::now();
    }

    /// Reads a picture's size, off the window's thread.
    pub fn want_size(&mut self, path: String, cx: &mut Context<Self>) {
        if path.starts_with("https://") || self.sizes.contains_key(&path) {
            return;
        }
        self.sizes.insert(path.clone(), None);
        cx.spawn(async move |this, cx| {
            let file = path.clone();
            let size = cx
                .background_executor()
                .spawn(async move {
                    image::ImageReader::open(&file)
                        .ok()?
                        .with_guessed_format()
                        .ok()?
                        .into_dimensions()
                        .ok()
                })
                .await;
            this.update(cx, |l, cx| {
                l.sizes.insert(path, size);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Takes a background picture's colour, off the window's thread (decoding takes a moment).
    pub fn want_tint(&mut self, path: String, cx: &mut Context<Self>) {
        if path.starts_with("https://") || self.tints.contains_key(&path) {
            return;
        }
        self.tints.insert(path.clone(), None);
        cx.spawn(async move |this, cx| {
            let file = path.clone();
            let colour = cx
                .background_executor()
                .spawn(async move { crate::tint::of(std::path::Path::new(&file)) })
                .await;
            this.update(cx, |l, cx| {
                l.tints.insert(path, colour);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Looks at how a logo's file reads on the page's colours, off the window's thread.
    pub fn want_ink(&mut self, file: String, dark: bool, cx: &mut Context<Self>) {
        let key = (file, dark);
        if self.inks.contains_key(&key) {
            return;
        }
        self.inks.insert(key.clone(), None);
        cx.spawn(async move |this, cx| {
            let file = key.0.clone();
            let cache = ludrift_core::dirs::cache().join("logos");
            let read = async move { crate::tint::logo_on(dark, file.as_ref(), &cache) };
            let ink = cx.background_executor().spawn(read).await;
            this.update(cx, |l, cx| {
                l.inks.insert(key, Some(ink.display().to_string()));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Fetches the web pictures of games on screen (Epic's and GOG's art) into Ludrift's cache, then
    /// shows the local copies. Each address is asked once; one that gives nothing any more is no
    /// picture, and another is looked for.
    pub fn want_art(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Fetched {
            path: Option<String>,
        }
        for url in urls {
            if !url.starts_with("https://") || !self.fetching.insert(url.clone()) {
                continue;
            }
            let input = serde_json::json!({ "url": url });
            self.call(
                "art.fetch",
                input,
                cx,
                move |this, result: Result<Fetched, String>, _| {
                    let Ok(f) = result else { return };
                    let mut without = Vec::new();
                    for g in this.shown_games() {
                        for kind in ["cover", "hero", "logo", "icon"] {
                            if let Some(p) = g.picture_mut(kind)
                                && p.as_deref() == Some(url.as_str())
                            {
                                *p = f.path.clone();
                                if f.path.is_none() {
                                    without.push(g.id);
                                }
                            }
                        }
                    }
                    for id in &without {
                        this.looked_for.remove(id);
                    }
                    this.want_missing(without);
                },
            );
        }
    }

    /// Every copy of a game that something draws.
    fn shown_games(&mut self) -> impl Iterator<Item = &mut Game> {
        self.games
            .iter_mut()
            .chain(self.hidden.iter_mut())
            .chain(self.info.iter_mut().map(|i| &mut i.game))
    }

    /// Has the pictures these games lack looked for, before the other games' (each asked once).
    pub fn want_missing(&mut self, games: impl IntoIterator<Item = i64>) {
        for id in games {
            if self.looked_for.insert(id) {
                self.lacking.push(id);
            }
        }
    }

    /// Looks for what the stores don't have (`art.look`), of the games that were seen to lack some,
    /// or of `every` one: Ludrift looks at one at a time, slowly, and tells of each it finds.
    fn look_for_art(&mut self, every: bool, cx: &mut Context<Self>) {
        let seen = std::mem::take(&mut self.lacking);
        let ask = |games: Vec<String>, cx: &mut Context<Self>| {
            let input = serde_json::json!({ "games": games });
            // (a search that couldn't be made: the next refresh asks again)
            self.call("art.look", input, cx, |_, _: Result<Value, String>, _| {});
        };
        if !seen.is_empty() {
            ask(seen.iter().rev().map(|id| format!("#{id}")).collect(), cx);
        }
        if every {
            ask(Vec::new(), cx);
        }
    }

    /// Shows a picture that was found, where there's still none.
    fn show_found(&mut self, f: FoundArt) {
        for g in self.shown_games().filter(|g| g.id == f.game) {
            if g.lacks(&f.kind)
                && let Some(p) = g.picture_mut(&f.kind)
            {
                *p = Some(f.picture.clone());
            }
        }
    }

    /// Where a game's logo sits: its own place, else the one in Settings.
    pub fn logo_place_of(&self, game: &Game) -> LogoPlace {
        game.logo_place.unwrap_or(self.logo_place)
    }

    /// Puts a game's logo somewhere (`None`: as Settings says).
    pub fn place_logo(&mut self, id: i64, place: Option<LogoPlace>, cx: &mut Context<Self>) {
        for g in self.shown_games().filter(|g| g.id == id) {
            g.logo_place = place;
        }
        let input = serde_json::json!({ "game": format!("#{id}"), "place": place });
        self.change_picture("art.logo-place", input, cx);
    }

    /// Whether a game's name stands at the bottom left beside its logo: only while the logo is set
    /// to the middle.
    pub fn name_with_logo_of(&self, game: &Game) -> bool {
        self.logo_place_of(game) == LogoPlace::Center
            && game.name_with_logo.unwrap_or(self.name_with_logo)
    }

    /// Shows or hides a game's name beside its logo.
    pub fn name_logo(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let own = own_unless_said(on, self.name_with_logo);
        for g in self.shown_games().filter(|g| g.id == id) {
            g.name_with_logo = own;
        }
        let input = serde_json::json!({ "game": format!("#{id}"), "on": own });
        self.change_picture("art.name-with-logo", input, cx);
    }

    /// Shows none of a kind of picture for a game.
    pub fn clear_picture(&mut self, id: i64, kind: &'static str, cx: &mut Context<Self>) {
        for g in self.shown_games().filter(|g| g.id == id) {
            if let Some(p) = g.picture_mut(kind) {
                *p = None;
            }
            g.cleared.push(kind.into());
        }
        let input = serde_json::json!({ "game": format!("#{id}"), "kind": kind });
        self.change_picture("art.clear", input, cx);
    }

    /// Lets a kind of picture of a game come from its stores again.
    pub fn restore_picture(&mut self, id: i64, kind: &'static str, cx: &mut Context<Self>) {
        let input = serde_json::json!({ "game": format!("#{id}"), "kind": kind });
        self.change_picture("art.unchoose", input, cx);
    }

    /// Changes a game's pictures; the library's own news of it bring the result. One that failed is
    /// said, and what's shown is as it was.
    fn change_picture(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.call(action, input, cx, |this, r: Result<Value, String>, cx| {
            if let Err(e) = r {
                this.notice = Some(e);
                this.reload(false, cx);
            }
        });
        cx.notify();
    }

    /// Installs a game into a library (none: the one there is).
    pub fn install_to(&mut self, id: i64, to: Option<String>, cx: &mut Context<Self>) {
        self.work_at(id, "game.install", to, "install", "data-installed", cx);
    }

    /// Moves an installed game into another library.
    pub fn move_to(&mut self, id: i64, to: String, cx: &mut Context<Self>) {
        self.work_at(id, "game.move", Some(to), "move", "data-moved", cx);
    }

    /// Brings a game up to date.
    pub fn update(&mut self, id: i64, cx: &mut Context<Self>) {
        self.work(id, "game.update", "update", "data-up-to-date", cx);
    }

    /// Checks a game's files and replaces the damaged ones.
    pub fn repair(&mut self, id: i64, cx: &mut Context<Self>) {
        self.work(id, "game.repair", "repair", "data-files-fine", cx);
    }

    /// Downloads a game's next version before it's released.
    pub fn get_ahead(&mut self, id: i64, cx: &mut Context<Self>) {
        self.work(id, "game.ahead", "ahead", "data-ahead", cx);
    }

    /// Gives an installed game these voices.
    pub fn choose_voices(&mut self, id: i64, voices: Vec<String>, cx: &mut Context<Self>) {
        let input = serde_json::json!({ "voices": voices });
        self.work_with(id, "game.choose-voices", input, "update", "data-voices", cx);
    }

    /// Does one of the things Ludrift does to a game's files (`doing`: a key of [`crate::jobs::label`]);
    /// its button follows, the message `done` is said at the end (or why it didn't work).
    fn work(
        &mut self,
        id: i64,
        action: &'static str,
        doing: &'static str,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.work_at(id, action, None, doing, done, cx);
    }

    /// The same, with the library the game goes to.
    fn work_at(
        &mut self,
        id: i64,
        action: &'static str,
        to: Option<String>,
        doing: &'static str,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut input = serde_json::json!({});
        if let Some(to) = to {
            input["to"] = to.into();
        }
        self.work_with(id, action, input, doing, done, cx);
    }

    /// The same, with what else the action takes.
    fn work_with(
        &mut self,
        id: i64,
        action: &'static str,
        mut input: Value,
        doing: &'static str,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.selected == Some(id) {
            self.notice = None;
        }
        // the game can be played meanwhile
        if doing != "ahead" {
            self.play.working(id, Some(doing));
        }
        input["game"] = format!("#{id}").into();
        self.call(
            action,
            input,
            cx,
            move |this, result: Result<Value, String>, cx| {
                this.play.working(id, None);
                match result {
                    // (asked for from another game's page: why it can't be done is told there)
                    Err(e) => this.tell(id, e),
                    Ok(_) if this.selected == Some(id) => this.notice = Some(t(done).into()),
                    Ok(_) => {}
                }
                // a stopped install leaves what it downloaded; a finished one, nothing
                this.leftovers.remove(&id);
                if doing == "install" {
                    this.ask_leftover(id, cx);
                }
                this.ask_next(id, cx);
                this.reload(false, cx);
            },
        );
    }

    /// Asks before a game is uninstalled, or (`uninstall` false) leaves the library. `info`: what's
    /// known about it, when it isn't the one on the page.
    pub fn ask_to_go(
        &mut self,
        id: i64,
        uninstall: bool,
        info: Option<GameInfo>,
        cx: &mut Context<Self>,
    ) {
        self.asked = info;
        match uninstall {
            true => self.confirm_uninstall = Some(id),
            false => self.confirm_remove = Some(id),
        }
        self.ask_rest(id, cx);
        cx.notify();
    }

    /// Looks up what uninstalling or removing a game would leave, for the question about it.
    pub fn ask_rest(&mut self, id: i64, cx: &mut Context<Self>) {
        self.rest = None;
        self.rest_goes = false;
        self.entry_goes = false;
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "prefix.rest",
            game,
            cx,
            move |this, result: Result<Option<Rest>, String>, _| {
                if this.confirm_uninstall == Some(id) || this.confirm_remove == Some(id) {
                    this.rest = result.ok().flatten().map(|r| (id, r));
                }
            },
        );
    }

    /// Asks the game's store to uninstall it (the store asks to confirm). Its prefix goes after it
    /// when that was picked.
    pub fn uninstall(&mut self, id: i64, cx: &mut Context<Self>) {
        let prefix_goes = std::mem::take(&mut self.rest_goes);
        let entry_goes = std::mem::take(&mut self.entry_goes);
        // only when it was your own copy that went, whatever the question took it for
        let drops = move |done: &Value| entry_goes && done["store"] == "custom";
        if !prefix_goes && !entry_goes {
            self.work(id, "game.uninstall", "uninstall", "data-uninstalled", cx);
            return;
        }
        self.notice = None;
        self.play.working(id, Some("uninstall"));
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.uninstall",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| match result {
                Err(e) => this.uninstalled(id, Err(e), cx),
                // the prefix first: once the entry is gone, nothing tells whose it was
                Ok(done) if prefix_goes => {
                    let entry_goes = drops(&done);
                    let game = serde_json::json!({ "game": format!("#{id}") });
                    this.call(
                        "prefix.delete",
                        game,
                        cx,
                        move |this, result: Result<Value, String>, cx| match result {
                            Ok(_) if entry_goes => this.drop_entry(id, cx),
                            result => this.uninstalled(id, result, cx),
                        },
                    );
                }
                Ok(done) if drops(&done) => this.drop_entry(id, cx),
                done => this.uninstalled(id, done, cx),
            },
        );
    }

    /// Takes the uninstalled copy of your own out of the library too.
    fn drop_entry(&mut self, id: i64, cx: &mut Context<Self>) {
        let game = serde_json::json!({ "game": format!("#{id}") });
        self.call(
            "game.remove",
            game,
            cx,
            move |this, result: Result<Value, String>, cx| this.uninstalled(id, result, cx),
        );
    }

    fn uninstalled(&mut self, id: i64, result: Result<Value, String>, cx: &mut Context<Self>) {
        self.play.working(id, None);
        self.tell(
            id,
            result.map_or_else(|e| e, |_| t("data-uninstalled").into()),
        );
        self.leftovers.remove(&id);
        self.reload(false, cx);
    }

    /// Sets a game's status, then shows the change.
    pub fn set_status(&mut self, id: i64, status: &str, cx: &mut Context<Self>) {
        let input = serde_json::json!({ "game": format!("#{id}"), "status": status });
        self.call(
            "game.status",
            input,
            cx,
            move |this, _: Result<Value, String>, cx| {
                this.reload(false, cx);
            },
        );
    }

    /// Sets your rating of a game, out of 100 (none: clears it). It shows at once, and is saved when
    /// it has rested: the slider's keys go one step at a time.
    pub fn set_rating(&mut self, id: i64, rating: Option<u8>, cx: &mut Context<Self>) {
        // another game's still waits
        if let Some((other, theirs, _)) = self.rating.take()
            && other != id
        {
            self.save_rating(other, theirs, cx);
        }
        let games = self.games.iter_mut().chain(&mut self.hidden);
        for g in games.filter(|g| g.id == id) {
            g.rating = rating;
        }
        let rests = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            this.update(cx, |l, cx| {
                l.rating = None;
                l.save_rating(id, rating, cx);
            })
            .ok();
        });
        self.rating = Some((id, rating, rests));
        cx.notify();
    }

    fn save_rating(&mut self, id: i64, rating: Option<u8>, cx: &mut Context<Self>) {
        let input = serde_json::json!({ "game": format!("#{id}"), "rating": rating });
        self.call(
            "game.rate",
            input,
            cx,
            move |this, result: Result<Value, String>, cx| {
                if let Err(e) = result {
                    this.notice = Some(e);
                }
                // changed again meanwhile: that one is saved, and listed, next
                if this.rating.is_none() {
                    this.reload(false, cx);
                }
            },
        );
    }

    /// Marks or unmarks a favourite.
    pub fn set_favorite(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let input = serde_json::json!({ "game": format!("#{id}"), "on": on });
        self.call(
            "game.favorite",
            input,
            cx,
            move |this, _: Result<Value, String>, cx| {
                this.reload(false, cx);
            },
        );
    }

    /// Hides a game from the library (it says how to find it again), or shows it again.
    pub fn set_hidden(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let done = on.then(|| t("game-menu-hidden").to_string());
        self.change(id, "game.hide", serde_json::json!({ "on": on }), done, cx);
    }

    /// Puts a game in a collection, or takes it out.
    pub fn collect(&mut self, id: i64, collection: String, on: bool, cx: &mut Context<Self>) {
        let action = match on {
            true => "collections.add",
            false => "collections.remove",
        };
        let input = serde_json::json!({ "collection": collection });
        self.change(id, action, input, None, cx);
    }

    /// Puts a game in the desktop's application menu, or takes it out.
    pub fn set_in_app_menu(&mut self, id: i64, on: bool, cx: &mut Context<Self>) {
        let action = match on {
            true => "shortcuts.add",
            false => "shortcuts.remove",
        };
        self.change(id, action, serde_json::json!({}), None, cx);
    }

    /// Changes something about a game, then lists the games again; says `done`, or why it didn't
    /// work.
    fn change(
        &mut self,
        id: i64,
        action: &'static str,
        mut input: Value,
        done: Option<String>,
        cx: &mut Context<Self>,
    ) {
        input["game"] = reference(id).into();
        self.call(
            action,
            input,
            cx,
            move |this, result: Result<Value, String>, cx| {
                if let Some(said) = result.map_or_else(Some, |_| done) {
                    this.tell(id, said);
                }
                this.reload(false, cx);
            },
        );
    }

    /// Opens a game's Windows folder; says so when it has none.
    pub fn open_windows_folder(&mut self, id: i64, cx: &mut Context<Self>) {
        #[derive(Deserialize)]
        struct Prefix {
            path: String,
            exists: bool,
        }
        self.call(
            "prefix.info",
            serde_json::json!({ "game": reference(id), "measure": false }),
            cx,
            move |this, result: Result<Prefix, String>, _| match result {
                Ok(p) if p.exists => crate::pages::open(&p.path),
                Ok(_) => this.tell(id, t("game-menu-no-windows-folder").into()),
                Err(e) => this.tell(id, e),
            },
        );
    }
}

/// Games (in their order) under the headings of a grouping: (key, heading, games). Empty groups
/// are left out; `Group::None` gives one group with no heading. `only`: the stores to group by
/// (none: all of them).
fn group<'a>(games: &[&'a Game], by: Group, only: &[&str]) -> Vec<(String, String, Vec<&'a Game>)> {
    let split =
        |first: (&str, &'static str), rest: (&str, &'static str), test: &dyn Fn(&Game) -> bool| {
            let (yes, no): (Vec<&Game>, Vec<&Game>) = games.iter().partition(|g| test(g));
            [(first, yes), (rest, no)]
                .into_iter()
                .filter(|(_, g)| !g.is_empty())
                .map(|((key, label), g)| (key.to_string(), t(label).to_string(), g))
                .collect()
        };
    match by {
        Group::None => vec![(String::new(), String::new(), games.to_vec())],
        Group::Installed => split(
            ("installed", "data-heading-installed"),
            ("not-installed", "data-heading-not-installed"),
            &|g| g.installed,
        ),
        Group::Favourites => split(
            ("favourites", "data-heading-favourites"),
            ("others", "data-heading-others"),
            &|g| g.favorite,
        ),
        Group::Store => {
            // (one that has none is one of your own)
            let within = |g: &Game, store: &str| {
                g.stores.iter().any(|s| s == store) || (g.stores.is_empty() && store == "custom")
            };
            let mut keys: Vec<&str> = Vec::new();
            let stores = games.iter().flat_map(|g| match g.stores.is_empty() {
                true => vec!["custom"],
                false => g.stores.iter().map(String::as_str).collect(),
            });
            for store in stores {
                if !keys.contains(&store) && (only.is_empty() || only.contains(&store)) {
                    keys.push(store);
                }
            }
            keys.sort_by_key(|k| STORE_ORDER.iter().position(|s| s == k).unwrap_or(99));
            keys.into_iter()
                .map(|k| {
                    let list = games.iter().filter(|g| within(g, k)).copied().collect();
                    (k.to_string(), store_label(k), list)
                })
                .collect()
        }
        Group::Status => crate::shell::STATUSES
            .iter()
            .map(|(key, label)| {
                let list: Vec<&Game> = games
                    .iter()
                    .filter(|g| g.status() == *key)
                    .copied()
                    .collect();
                (key.to_string(), t(label).to_string(), list)
            })
            .filter(|(_, _, g)| !g.is_empty())
            .collect(),
    }
}

/// A store's id as people say it.
pub fn store_label(id: &str) -> String {
    match id {
        "steam" => "Steam".into(),
        "epic" => "Epic Games".into(),
        "gog" => "GOG".into(),
        "twintail" => t("data-store-direct").into(),
        "custom" => t("data-store-custom").into(),
        other => other.to_string(),
    }
}

/// Whether an action can take as long as the user likes: it stands in the line of downloads, or waits
/// for its turn with the game's store (or for every store's answer). Those get a thread of their own: the window has as many as the
/// processor has cores, and a few paused games would leave it none to load anything with.
fn waits(action: &str) -> bool {
    matches!(
        action,
        "game.install"
            | "game.update"
            | "game.repair"
            | "game.ahead"
            | "game.choose-voices"
            | "versions.switch"
            | "library.refresh"
            | "codes.redeem"
            | "game.move"
            | "game.uninstall"
            // a search for pictures goes on for as long as games lack some
            | "art.look"
    )
}

/// Runs an action off the UI thread for any view or model, then hands its typed result to `done`
/// on the UI thread (and redraws the view).
pub fn call<V: 'static, T: DeserializeOwned + Send + 'static>(
    engine: &Arc<Engine>,
    action: &'static str,
    input: Value,
    cx: &mut Context<V>,
    done: impl FnOnce(&mut V, Result<T, String>, &mut Context<V>) + 'static,
) {
    let engine = engine.clone();
    let ask = move || {
        engine
            .call(Caller::Window, action, input)
            .map_err(|e| e.to_string())
            .and_then(|v| serde_json::from_value::<T>(v).map_err(|e| e.to_string()))
    };
    cx.spawn(async move |this, cx| {
        let result = if waits(action) {
            let (tell, told) = futures::channel::oneshot::channel();
            std::thread::spawn(move || tell.send(ask()));
            told.await
                .unwrap_or_else(|_| Err(format!("{action} ended without an answer")))
        } else {
            cx.background_executor().spawn(async move { ask() }).await
        };
        this.update(cx, |this, cx| {
            done(this, result, cx);
            cx.notify();
        })
        .ok();
    })
    .detach();
}

/// How many checks of the stores run after these starts (true) and ends (false). An end whose
/// start came before the window listened counts for nothing.
fn count_checks(running: usize, checked: &[bool]) -> usize {
    checked.iter().fold(
        running,
        |n, started| {
            if *started { n + 1 } else { n.saturating_sub(1) }
        },
    )
}

/// Minutes as people say them: "41 min", "12 h", "345 h".
pub fn playtime(minutes: u64) -> String {
    match minutes {
        0 => t("data-never-played").into(),
        m if m < 60 => tf("data-minutes-played", &[("minutes", m.into())]),
        m if m < 600 => tf(
            "data-hours-played",
            &[("hours", format!("{:.1}", m as f64 / 60.0).into())],
        ),
        m => tf(
            "data-hours-played",
            &[("hours", (m / 60).to_string().into())],
        ),
    }
}

/// A time span, short: "41 min", "1.6 h", "12 h".
pub fn duration(minutes: u64) -> String {
    match minutes {
        m if m < 60 => tf("data-minutes", &[("minutes", m.into())]),
        m if m < 600 => tf(
            "data-hours",
            &[("hours", format!("{:.1}", m as f64 / 60.0).into())],
        ),
        m => tf("data-hours", &[("hours", (m / 60).to_string().into())]),
    }
}

/// A count with thousands separated: "686,177".
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "Will it run here?" (`game verdict`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Verdict {
    /// great, should, struggle, wont; None: not enough to go on.
    pub level: Option<String>,
    pub label: String,
    pub reasons: Vec<String>,
    pub hardware: VerdictHardware,
    pub minimum: Option<Needs>,
    pub recommended: Option<Needs>,
    pub protondb: Option<String>,
    pub native: bool,
    pub anticheat: Option<VerdictAntiCheat>,
    pub deck: Option<String>,
    /// This PC against the requirements, part by part.
    pub checks: Vec<VerdictCheck>,
}

/// One part of this PC against the game's requirements.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VerdictCheck {
    /// memory, graphics, video_memory, storage
    pub part: String,
    pub have: String,
    /// recommended, minimum, short, unknown
    pub meets: String,
    pub need: String,
    /// The one level it's held against: the recommended one, or the minimum when the recommended
    /// one is out of reach.
    pub target: String,
    /// recommended, minimum, or only (the requirements give one level).
    pub target_level: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VerdictHardware {
    pub memory_gib: Option<f64>,
    pub gpu: Option<String>,
    pub vram_gib: Option<f64>,
    /// Each library's free space.
    pub libraries: Vec<Room>,
}

/// One library, and how much fits in it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Room {
    pub folder: String,
    pub free_gib: f64,
}

/// One level of a game's requirements, as read from the store's text.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Needs {
    pub memory_gib: Option<f64>,
    pub gpu: Option<String>,
    pub vram_gib: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct VerdictAntiCheat {
    pub status: String,
    pub names: Vec<String>,
}

/// The desktop's language as Steam names it ("italian" for it_IT), and its name in the window's
/// language, for "Only Italian". None for English (most reviews are) and languages Steam doesn't
/// list.
pub fn steam_language() -> Option<(&'static str, &'static str)> {
    let lang = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty() && v != "C"))?;
    let code = lang.split(['.', '@']).next().unwrap_or("");
    let (main, region) = code.split_once('_').unwrap_or((code, ""));
    Some(match (main, region) {
        ("it", _) => ("italian", t("data-language-italian")),
        ("de", _) => ("german", t("data-language-german")),
        ("fr", _) => ("french", t("data-language-french")),
        ("es", "ES") | ("es", "") => ("spanish", t("data-language-spanish")),
        ("es", _) => ("latam", t("data-language-spanish")),
        ("pt", "BR") => ("brazilian", t("data-language-portuguese")),
        ("pt", _) => ("portuguese", t("data-language-portuguese")),
        ("ru", _) => ("russian", t("data-language-russian")),
        ("pl", _) => ("polish", t("data-language-polish")),
        ("nl", _) => ("dutch", t("data-language-dutch")),
        ("sv", _) => ("swedish", t("data-language-swedish")),
        ("fi", _) => ("finnish", t("data-language-finnish")),
        ("da", _) => ("danish", t("data-language-danish")),
        ("nb" | "no" | "nn", _) => ("norwegian", t("data-language-norwegian")),
        ("tr", _) => ("turkish", t("data-language-turkish")),
        ("uk", _) => ("ukrainian", t("data-language-ukrainian")),
        ("cs", _) => ("czech", t("data-language-czech")),
        ("hu", _) => ("hungarian", t("data-language-hungarian")),
        ("ro", _) => ("romanian", t("data-language-romanian")),
        ("el", _) => ("greek", t("data-language-greek")),
        ("ja", _) => ("japanese", t("data-language-japanese")),
        ("ko", _) => ("koreana", t("data-language-korean")),
        ("zh", "TW" | "HK") => ("tchinese", t("data-language-chinese")),
        ("zh", _) => ("schinese", t("data-language-chinese")),
        ("th", _) => ("thai", t("data-language-thai")),
        ("vi", _) => ("vietnamese", t("data-language-vietnamese")),
        _ => return None,
    })
}

/// A price with its currency: "€1.55", "$2.59", "1.55 CHF". Free: "Free".
pub fn money(price: f64, currency: &str) -> String {
    if price <= 0.0 {
        return t("data-free").into();
    }
    match currency {
        "EUR" => format!("€{price:.2}"),
        "USD" => format!("${price:.2}"),
        "GBP" => format!("£{price:.2}"),
        other => format!("{price:.2} {other}"),
    }
}

/// A version that can be downloaded before it's released (`game.next-version`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Next {
    pub version: String,
    /// It's downloaded.
    pub ready: bool,
}

/// What a stopped install left of a game (`game.leftover`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Leftover {
    pub store: String,
    pub folder: String,
    pub bytes: u64,
}

/// What uninstalling or removing a game would leave (`prefix.rest`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Rest {
    pub size_bytes: u64,
    pub shared_with: Vec<String>,
}

/// Bytes as people say them: "1.4 GB".
pub fn size(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    const MB: f64 = 1024.0 * 1024.0;
    if b >= 1000.0 * GB {
        format!("{:.1} TB", b / GB / 1024.0)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    }
}

/// A Unix time as the clock here shows it: "13 Nov 2026, 21:10". Midnight is a day alone: a day was
/// typed, with no time.
pub fn when(secs: i64) -> String {
    let at = ludrift_core::local::of(secs);
    let day = day_words(at.day.into(), at.month.into(), at.year.into());
    if (at.hour, at.minute) == (0, 0) {
        return day;
    }
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    tf("data-when", &[("day", day.into()), ("time", time.into())])
}

/// The day of a Unix time, by the clock here: when something was done on this computer.
pub fn day(secs: i64) -> String {
    let at = ludrift_core::local::of(secs);
    day_words(at.day.into(), at.month.into(), at.year.into())
}

/// A Unix time as a date, by the clock in Greenwich, as stores tell their dates: "13 Nov 2026".
pub fn date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    day_words(day, month, year)
}

fn day_words(day: i64, month: i64, year: i64) -> String {
    tf(
        "data-date",
        &[
            ("day", day.to_string().into()),
            ("month", month.into()),
            ("year", year.to_string().into()),
        ],
    )
}

/// Which media item shows once `new` trailers came before the pictures: the same picture as before,
/// or the first trailer when the page had only just opened and nobody was `looking` at it.
fn shown_after(shown: usize, new: usize, looking: bool) -> usize {
    if shown > 0 || looking { shown + new } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_in_two_stores_is_under_both() {
        let game = |id: i64, stores: &[&str]| -> Game {
            serde_json::from_value(serde_json::json!({ "id": id, "name": "A game",
                "stores": stores, "last_played": null, "rating": null }))
            .unwrap()
        };
        let games = [
            game(1, &["gog", "steam"]),
            game(2, &["steam"]),
            game(3, &["gog"]),
            // no store tells: one of your own
            game(4, &[]),
        ];
        let games: Vec<&Game> = games.iter().collect();
        let groups = |only: &[&str]| -> Vec<(String, Vec<i64>)> {
            group(&games, Group::Store, only)
                .into_iter()
                .map(|(key, _, games)| (key, games.iter().map(|g| g.id).collect()))
                .collect()
        };
        assert_eq!(
            groups(&[]),
            [
                ("steam".into(), vec![1, 2]),
                ("gog".into(), vec![1, 3]),
                ("custom".into(), vec![4])
            ]
        );
        // only GOG's games are shown: they aren't under Steam as well
        assert_eq!(groups(&["gog"]), [("gog".into(), vec![1, 3])]);
    }

    #[test]
    fn only_an_uninstall_of_your_own_copy_can_drop_it() {
        let info = |stores: &[(&str, bool)], preferred: Option<&str>| -> GameInfo {
            let copies: Vec<_> = stores
                .iter()
                .map(|(s, on)| serde_json::json!({ "store": s, "installed": on }))
                .collect();
            serde_json::from_value(serde_json::json!({
                "id": 1, "name": "Cuphead", "added": 0, "last_played": null, "rating": null,
                "copies": copies, "own": { "folder": "/games/Cuphead" },
                "preferred_store": preferred,
            }))
            .unwrap()
        };
        assert!(info(&[("custom", true)], None).uninstalls_own());
        assert!(info(&[("custom", true)], None).only_own());
        assert!(!info(&[("custom", true), ("steam", true)], None).only_own());
        assert!(info(&[("custom", true), ("steam", true)], None).uninstalls_own());
        // the store's copy is the one uninstalled
        assert!(!info(&[("custom", true), ("steam", true)], Some("steam")).uninstalls_own());
        assert!(!info(&[("custom", false), ("steam", true)], None).uninstalls_own());
    }

    #[test]
    fn a_games_settings_are_those_of_the_copy_it_starts_from() {
        let played = |stores: &[(&str, bool)], preferred: Option<&str>| {
            let copies: Vec<_> = stores
                .iter()
                .map(|(s, on)| serde_json::json!({ "store": s, "installed": on }))
                .collect();
            let info: GameInfo = serde_json::from_value(serde_json::json!({
                "id": 1, "name": "Genshin Impact", "added": 0, "last_played": null,
                "rating": null, "copies": copies, "preferred_store": preferred,
            }))
            .unwrap();
            info.played_copy().map(|c| c.store.clone())
        };
        let is = |s: &str| Some(s.to_string());
        // owned on Epic, installed from its maker
        assert_eq!(
            played(&[("epic", false), ("twintail", true)], None),
            is("twintail")
        );
        // a preferred store counts once its copy is here
        let both = [("epic", true), ("gog", true)];
        assert_eq!(played(&both, None), is("epic"));
        assert_eq!(played(&both, Some("gog")), is("gog"));
        assert_eq!(
            played(&[("epic", false), ("gog", true)], Some("epic")),
            is("gog")
        );
        // Steam's copy isn't here, another is
        assert_eq!(
            played(&[("epic", true), ("steam", false)], None),
            is("epic")
        );
        // nothing is installed
        let none = [("epic", false), ("steam", false)];
        assert_eq!(played(&none, None), is("steam"));
        assert_eq!(played(&none, Some("epic")), is("epic"));
        assert_eq!(played(&[], None), None);
    }

    #[test]
    fn a_games_name_for_the_engine() {
        let steam = StoreItem {
            app_id: "46500".into(),
            ..Default::default()
        };
        let direct = |game: &str| StoreItem {
            direct: Some(ludrift_core::Direct {
                game: game.into(),
                maker: "M".into(),
            }),
            ..Default::default()
        };
        assert_eq!(store_id(&steam), Some(-46500));
        assert_eq!(reference(-46500), "steam:46500");
        assert_eq!(reference(12), "#12");
        let ids = ["twintail:a", "twintail:b", "twintail:a"].map(|g| store_id(&direct(g)).unwrap());
        assert_eq!(ids[0], ids[2]);
        assert_ne!(ids[0], ids[1]);
        assert_eq!(
            ids.map(reference),
            ["twintail:a", "twintail:b", "twintail:a"]
        );
        assert_eq!(store_id(&StoreItem::default()), None);
    }

    #[test]
    fn trailers_dont_take_a_picture_away() {
        assert_eq!(shown_after(0, 4, false), 0);
        assert_eq!(shown_after(0, 4, true), 4);
        assert_eq!(shown_after(2, 4, false), 6);
    }

    #[test]
    fn readable_numbers() {
        assert_eq!(playtime(0), "Never played");
        assert_eq!(playtime(41), "41 min played");
        assert_eq!(playtime(95), "1.6 h played");
        assert_eq!(playtime(20_700), "345 h played");
        assert_eq!(size(110_559_769), "105 MB");
        assert_eq!(size(8_816), "9 KB");
        assert_eq!(size(1_537_730_912_256), "1.4 TB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert_eq!(date(0), "1 Jan 1970");
        assert_eq!(count(686_177), "686,177");
        assert_eq!(count(12), "12");
        assert_eq!(date(1_796_938_342), "10 Dec 2026");
        // by the clock here: its midnight and the last minute before it are two days
        let midnight = ludrift_core::local::parse("2026-12-10").unwrap();
        assert_eq!(day(midnight), "10 Dec 2026");
        assert_eq!(day(midnight - 60), "9 Dec 2026");
    }

    #[test]
    fn checks_are_counted() {
        // two checks overlap, then both end
        assert_eq!(count_checks(0, &[true, true, false]), 1);
        assert_eq!(count_checks(1, &[false]), 0);
        // an end whose start the window never heard
        assert_eq!(count_checks(0, &[false, true]), 1);
        assert_eq!(count_checks(0, &[]), 0);
    }

    #[test]
    fn library_json_parses() {
        let g: Game = serde_json::from_value(serde_json::json!({
            "id": 7, "name": "Syberia", "stores": ["steam"], "installed": true,
            "playtime_minutes": 41, "last_played": 1796938342, "status": "not-played",
            "favorite": false, "hidden": false, "rating": null, "added": 1, "art": {"cover": "/c.jpg"}
        }))
        .unwrap();
        assert_eq!(g.art.cover.as_deref(), Some("/c.jpg"));
    }
}
