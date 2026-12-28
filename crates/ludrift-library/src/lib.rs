//! The library module: the games of every store in one list, with what's yours about them
//! (status, rating, notes, favourites, hidden games, collections) and playtime.
//!
//! It reads stores only through the [`ludrift_core::Store`] trait, so stores can be added or removed
//! without touching it. Everything it does is an action: see [`LibraryModule`].
//!
//! - [`db`]: the SQLite database and its schema.
//! - [`queries`]: reading and changing it.
//! - [`codes`]: redeeming codes for games.
//! - [`launch`]: starting games and tracking play sessions.
//! - [`playtimes`]: how a game was played, and your edits of it.
//! - [`model`]: what the actions take and return.

pub mod art;
pub mod care;
pub mod codes;
pub mod db;
pub mod elsewhere;
pub mod favicon;
pub mod folders;
mod front;
pub mod gaming;
pub mod griddb;
pub mod launch;
pub mod model;
pub mod mouse;
pub mod own;
pub mod playtimes;
pub mod prefix;
pub mod queries;
pub mod report;
pub mod runs;
mod screen;
pub mod shared;
mod sound;
pub mod sync;
pub mod umu;
mod versions;
pub mod ways;
mod window;

use ludrift_core::prefs::{LogoPlace, Prefs};
use ludrift_core::{
    ActionError, Context, Event, GameDetails, Known, Module, ModuleInfo, NoInput, Registrar,
    Safety, SitePage, Subject, action,
};
use model::{Filter, Status};
use queries::Field;
use schemars::JsonSchema;
use serde::Deserialize;

/// The library module.
pub struct LibraryModule;

fn open() -> Result<rusqlite::Connection, ActionError> {
    db::open(&db::path()).map_err(|e| ActionError::failed(format!("the library database: {e}")))
}

fn failed(e: String) -> ActionError {
    ActionError::Failed(e)
}

fn changed(cx: &Context, game: Option<i64>) {
    cx.emit(Event::new(
        "library.changed",
        serde_json::json!({ "game": game }),
    ));
}

/// The stores are being asked for their games: `library.checking` when it starts (`done: false`)
/// and when it ends (`done: true`), however it ends. A window shows it while any is running.
struct Checking<'a, 'b>(&'a Context<'b>);

impl<'a, 'b> Checking<'a, 'b> {
    fn start(cx: &'a Context<'b>) -> Self {
        cx.emit(Event::new(
            "library.checking",
            serde_json::json!({ "done": false }),
        ));
        Checking(cx)
    }
}

impl Drop for Checking<'_, '_> {
    fn drop(&mut self) {
        self.0.emit(Event::new(
            "library.checking",
            serde_json::json!({ "done": true }),
        ));
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrefixRun {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The Windows program to run inside the game's prefix (a full path).
    program: String,
    /// Its arguments.
    #[serde(default)]
    args: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Winetricks {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// What winetricks installs or sets: vcrun2022, d3dcompiler_47, corefonts…
    verbs: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PictureKind {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// cover, hero (the page's background), logo or icon.
    kind: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChooseInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// cover, hero (the page's background), logo or icon.
    kind: String,
    /// The picture: an https address (as `art options` lists them), or a picture file's full path.
    picture: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LookInput {
    /// The games to look at now: `#12`, a name, or a store id each. Left out: every game that lacks a
    /// picture, which takes a while.
    #[serde(default)]
    games: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ElsewhereInput {
    /// true: what a game's stores don't have is looked for elsewhere; false: only theirs show.
    on: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LogoPlaceInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`). Left
    /// out: every game that has no place of its own.
    game: Option<String>,
    /// maker (where its maker put it), bottom-left or center. For a game, left out: as for the others.
    place: Option<LogoPlace>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NameWithLogoInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`). Left
    /// out: every game that doesn't say it for itself.
    game: Option<String>,
    /// true: the name shows at the bottom left; false: it doesn't. For a game, left out: as for the
    /// others.
    on: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GriddbKey {
    /// Your SteamGridDB API key (steamgriddb.com → Preferences → API). Empty: forget it.
    key: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ArtSources {
    /// The kinds of pictures that come from SteamGridDB first (cover, hero, logo, icon); the stores'
    /// after it. Empty: the stores' only.
    #[serde(default)]
    steamgriddb_first: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ArtUpdate {
    /// Only games that have none from SteamGridDB yet (default: yes).
    only_missing: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RestoreInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The backup's file, as `prefix backups` lists it.
    backup: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ArtInput {
    /// The picture's https address, as a game's art lists it.
    url: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrefixInput {
    /// The game: `#12` (its id), its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// Its size too: a large one takes a while.
    #[serde(default = "yes")]
    measure: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveArtInput {
    /// The picture's https address, as a game's art or details list it.
    url: String,
    /// The file to put it in (a full path). One that's there is replaced.
    file: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FaviconInput {
    /// Any address on the site (http or https): a link, a seller's home page.
    url: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GameRef {
    /// The game: `#12` (its id), its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CancelInput {
    /// The game: `#12` (its id), its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// Delete what an install downloaded (else it stays, to go on from).
    #[serde(default)]
    discard: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlaceInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
    /// The library's folder (see `libraries list`); to install, left out: the last one used.
    to: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VoicesInput {
    /// The game: `#12` (its id), its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The languages it's to have, by their ids (`en-us`): all of them, not only new ones.
    voices: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FolderInput {
    /// The folder's full path.
    folder: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SyncFolderInput {
    /// A folder a sync program (Syncthing, Nextcloud…) keeps the same on your computers. Empty: no
    /// syncing.
    folder: String,
}

/// Syncs with the folder, when one is set: `None` when none is.
fn sync_now(cx: &Context) -> Result<Option<sync::Synced>, ActionError> {
    let Some(folder) = sync::folder() else {
        return Ok(None);
    };
    let conn = open()?;
    let done = sync::sync(&conn, &folder, &ludrift_core::dirs::config()).map_err(failed)?;
    if done.changes > 0 || done.settings_in > 0 {
        changed(cx, None);
    }
    Ok(Some(done))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GamingInput {
    /// Installs, updates and repairs wait until the game is closed.
    pause_downloads: Option<bool>,
    /// The performance power profile (not on battery).
    performance: Option<bool>,
    /// The desktop's other notifications are kept quiet (Ludrift's own still show).
    quiet: Option<bool>,
    /// Feral's GameMode, when it's installed.
    gamemode: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnswerInput {
    /// The question's id, from the install.question event.
    id: u64,
    /// true: accept (the license); false: decline (the install stops).
    accept: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewsInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// Only this store's reviews (`steam`…).
    store: Option<String>,
    /// Only positive (true) or only negative (false) reviews.
    positive: Option<bool>,
    /// Only reviews in this language, as Steam names it: english, italian, german…
    language: Option<String>,
    /// Newest first, instead of most helpful.
    #[serde(default)]
    newest: bool,
    /// Keep reviews written during review bombs.
    #[serde(default)]
    with_bombs: bool,
    /// Only reviewers who had played at least this many hours.
    min_hours: Option<u32>,
    /// The next page: the cursor the last page gave.
    cursor: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RefreshInput {
    /// Only this store (`steam`, `epic`, `gog`, `twintail` for games straight from their makers).
    store: Option<String>,
    /// Asks the accounts anew too, for a game bought a moment ago: Ludrift's Steam starts out of
    /// sight for it, which takes about half a minute.
    #[serde(default)]
    anew: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BuildsInput {
    /// Also the builds the user's own ways to start games point to, and an error when something can't
    /// be read: to know that nothing needs a build.
    #[serde(default)]
    whole: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LaunchInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy to start, for a game owned on several stores (`steam`, `custom`…).
    store: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KnownAsInput {
    /// The game: `#12`, its name, or words matching only its name.
    game: String,
    /// Its name elsewhere ("Silver Palace"), or a link to its page on Steam or the App Store. Empty:
    /// it isn't looked up. Left out: by its own name again.
    name: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewsInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// Only this store's news (`steam`…).
    store: Option<String>,
    /// Each post's whole text too, for reading it here (long).
    #[serde(default)]
    body: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DlcInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// Only this store's DLC (`steam`…).
    store: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlayInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store copy to start, for a game owned on several stores (`steam`, `custom`…).
    store: Option<String>,
    /// Which of its ways to start, by name (see `ways list`). Left out: the one Play takes.
    way: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WayInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The way, by name or id, as `ways list` shows it.
    way: String,
    /// The store copy, for a game owned on several stores.
    store: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeWayInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// One of your own ways, by name or id, as `ways list` shows it.
    way: String,
    /// What it is to be called.
    name: String,
    /// The program, as `ways add` takes it.
    program: Option<String>,
    /// Arguments for it.
    #[serde(default)]
    args: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewWayInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// What to call it: "With mods".
    name: String,
    /// The program to start instead of the game's own: its full path, or as seen from the game's
    /// folder. It runs in the game's prefix. Left out: the game itself, with the arguments.
    program: Option<String>,
    /// Arguments for it.
    #[serde(default)]
    args: Vec<String>,
}

/// Runs `f` on a game and its copy, then gives its ways as they are now.
fn with_ways(
    cx: &Context,
    reference: &str,
    store: Option<&str>,
    f: impl FnOnce(&rusqlite::Connection, i64, &model::Copy) -> Result<bool, String>,
) -> Result<Vec<ways::Way>, ActionError> {
    let conn = open()?;
    let id = queries::find(&conn, reference).map_err(failed)?;
    let copy = ways::copy_of(&conn, id, store).map_err(failed)?;
    if f(&conn, id, &copy).map_err(failed)? {
        changed(cx, Some(id));
    }
    ways::list(cx, &conn, id, &copy).map_err(failed)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StatusInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    status: Status,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RateInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// 0 to 100. Leave it out to clear the rating.
    rating: Option<u8>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoteInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The game's notes (replaces what was there).
    notes: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FlagInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// true to set, false to clear (default true).
    #[serde(default = "yes")]
    on: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PreferInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The store a game owned on several stores starts from. Leave it out to let Ludrift choose.
    store: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddInput {
    /// The game's name, as it should show in the library.
    name: String,
    /// The program that starts it (a path, or a command on the PATH).
    program: String,
    /// Arguments for the program.
    #[serde(default)]
    args: Vec<String>,
    /// The folder it starts in.
    working_dir: Option<String>,
    /// The Proton build a Windows program runs with (`runtimes list`; default: Ludrift's).
    runtime: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FileInput {
    /// The file: a program or an installer (a full path).
    file: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InstallerInput {
    /// The installer (a full path): an .exe or an .msi.
    file: String,
    /// The game's name (default: the installer's own).
    name: Option<String>,
    /// Its language: one of the ids `installer look` gives.
    language: Option<String>,
    /// The parts that are on, by the ids `installer look` gives (default: as the installer has them).
    parts: Option<Vec<String>>,
    /// Use the installer's own window, even where it can install by itself.
    #[serde(default)]
    own_window: bool,
    /// The library it goes to, by its folder (`libraries list`; default: the one offered first).
    to: Option<String>,
    /// The Proton build it's installed and played with (`runtimes list`; default: Ludrift's).
    runtime: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MuteInput {
    /// Muted, or heard.
    muted: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProgramInput {
    /// The game, one of your own: `#12`, its name, or words matching only its name.
    game: String,
    /// The program that starts it from now on (a full path; `game programs` lists likely ones).
    program: String,
    /// Its arguments (default: those of its shortcut).
    args: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CollectionInput {
    /// The collection's name.
    name: String,
    /// For a smart collection: the rules that fill it (like `library list`'s filters). Leave out
    /// for a manual collection.
    rules: Option<Filter>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CollectionRef {
    /// The collection's name.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectInput {
    /// Its `direct.game` in `direct.games` (`twintail:hk4e_global`).
    game: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemberInput {
    /// The collection's name.
    collection: String,
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
}

/// Runs `f` on the game `reference` points at.
fn with_game<T>(
    reference: &str,
    f: impl FnOnce(&rusqlite::Connection, i64) -> Result<T, String>,
) -> Result<T, ActionError> {
    let conn = open()?;
    let id = queries::find(&conn, reference).map_err(failed)?;
    f(&conn, id).map_err(failed)
}

/// The account's DLC first, then what it may not have; each store's order kept.
fn owned_first(mut list: Vec<ludrift_core::Dlc>) -> Vec<ludrift_core::Dlc> {
    list.sort_by_key(|d| d.owned != Some(true));
    list
}

/// The game a reference names: in the library, else a store's id for a game outside it.
fn subject(cx: &Context, reference: &str) -> Result<Subject, ActionError> {
    match with_game(reference, queries::info) {
        Ok(info) => {
            // a site that doesn't answer: the game goes by its own name
            let by = info.known_as.as_deref().unwrap_or(&info.summary.name);
            let copies = copies_of(&info);
            let known = look_up(cx, by, &copies).ok().flatten();
            Ok(Subject {
                id: Some(info.summary.id),
                name: info.summary.name,
                preferred_store: info.preferred_store,
                copies,
                known_as: known
                    .as_ref()
                    .map(|k| k.title.clone())
                    .filter(|t| !t.is_empty()),
                on_steam: known.and_then(|k| k.on_steam),
            })
        }
        Err(e) => {
            let Some((store, id)) = reference.trim().split_once(':') else {
                return Err(e);
            };
            let Some(s) = cx.engine().store(store) else {
                return Err(e);
            };
            let id = id.trim().to_string();
            // its name, from the store's page (kept by the store)
            let name = s
                .details(&id)
                .ok()
                .flatten()
                .and_then(|d| d.title)
                .unwrap_or_else(|| reference.to_string());
            let copies = vec![(store.to_string(), id)];
            let known = look_up(cx, &name, &copies).ok().flatten();
            Ok(Subject {
                name,
                copies,
                on_steam: known.and_then(|k| k.on_steam),
                ..Default::default()
            })
        }
    }
}

/// A game's copies, as (store, the store's id).
fn copies_of(info: &model::GameInfo) -> Vec<(String, String)> {
    let copy = |c: &model::Copy| (c.store.clone(), c.store_id.clone());
    info.copies.iter().map(copy).collect()
}

/// Whether a store has pages about its games. `custom`, your own games', isn't a store.
fn has_pages(cx: &Context, store: &str) -> bool {
    cx.engine().store(store).is_some_and(|s| s.has_pages())
}

/// What's known about a game none of whose stores has a page of it (your own, one straight from its
/// maker, Epic's), `by` its name or what you said it is. `None`: a store has its page, or nothing was
/// found.
fn look_up(
    cx: &Context,
    by: &str,
    copies: &[(String, String)],
) -> Result<Option<Known>, ActionError> {
    if by.is_empty()
        || copies.iter().any(|(store, _)| has_pages(cx, store))
        || cx.engine().action("lookup.find").is_none()
    {
        return Ok(None);
    }
    find_known(cx, by)
}

/// Asks what's known about the game with this name (or this page).
fn find_known(cx: &Context, by: &str) -> Result<Option<Known>, ActionError> {
    let found = cx.call("lookup.find", serde_json::json!({ "name": by }))?;
    let mut known: Option<Known> =
        serde_json::from_value(found).map_err(|e| failed(format!("lookup.find: {e}")))?;
    // a link to a Steam page has no name in it
    if let Some(k) = known.as_mut().filter(|k| k.title.is_empty())
        && let Some(id) = &k.on_steam
        && let Some(steam) = cx.engine().store("steam")
    {
        k.title = steam
            .details(id)
            .map_err(failed)?
            .and_then(|d| d.title)
            .ok_or_else(|| failed(format!("Steam has no page of app {id}.")))?;
    }
    Ok(known)
}

/// The details of a game that was looked up: Steam's page of it, else what the other sites tell.
fn details_of(cx: &Context, known: Known) -> Result<Option<GameDetails>, ActionError> {
    let Some(id) = known.on_steam else {
        return Ok(Some(known.details));
    };
    let Some(steam) = cx.engine().store("steam") else {
        return Ok(None);
    };
    let page = |name: &str, url: String| SitePage {
        name: name.into(),
        url,
    };
    Ok(steam.details(&id).map_err(failed)?.map(|d| GameDetails {
        pages: vec![
            page("Steam", format!("https://store.steampowered.com/app/{id}/")),
            page(
                "PCGamingWiki",
                format!("https://www.pcgamingwiki.com/api/appid.php?appid={id}"),
            ),
            page("ProtonDB", format!("https://www.protondb.com/app/{id}")),
        ],
        ..d
    }))
}

/// The details of a game none of whose stores has a page of it: looked up, with what its stores do
/// tell where nothing was found.
fn details_elsewhere(
    cx: &Context,
    by: &str,
    copies: &[(String, String)],
) -> Result<Option<GameDetails>, ActionError> {
    let found = look_up(cx, by, copies).and_then(|known| match known {
        Some(known) => details_of(cx, known),
        None => Ok(None),
    });
    let told = copies
        .iter()
        .find_map(|(store, id)| cx.engine().store(store)?.details(id).ok()?);
    match (found, told) {
        (Ok(Some(mut d)), Some(told)) => {
            if d.description.is_none() && d.about.is_empty() {
                d.description = told.description;
                d.about = told.about;
            }
            if d.developers.is_empty() {
                d.developers = told.developers;
            }
            Ok(Some(d))
        }
        // nothing found, or no site answers
        (Ok(None) | Err(_), Some(told)) => Ok(Some(told)),
        (found, None) => found,
    }
}

/// Who is asked for the pictures a game's stores don't have.
struct Elsewhere<'a, 'b>(&'a Context<'b>);

impl elsewhere::Sources for Elsewhere<'_, '_> {
    fn rules(&self) -> griddb::Rules {
        griddb::Rules::now()
    }

    fn on_steam(&self, name: &str) -> Result<Option<String>, String> {
        if self.0.engine().action("lookup.find").is_none() {
            return Ok(None);
        }
        let known = find_known(self.0, name).map_err(|e| e.to_string())?;
        Ok(known.and_then(|k| k.on_steam))
    }

    fn steam(&self, id: &str) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
        let Ok(app) = id.parse::<u64>() else {
            return Ok(Default::default());
        };
        if self.0.engine().action("steam.pictures").is_none() {
            return Ok(Default::default());
        }
        let found = self
            .0
            .call("steam.pictures", serde_json::json!({ "app_id": app }))
            .map_err(|e| e.to_string())?;
        serde_json::from_value(found).map_err(|e| format!("steam.pictures: {e}"))
    }

    fn has_key(&self) -> bool {
        griddb::key().is_some()
    }

    fn griddb(&self, name: &str, steam: Option<&str>, kind: &str) -> Result<Vec<String>, String> {
        griddb::best_for(name, steam, kind)
    }

    fn fetch(&self, url: &str) -> Result<Option<String>, String> {
        let file = art::get(url)?;
        // (a page that says "not found" is no picture either)
        Ok(file
            .filter(|f| art::check_weight(f).is_ok() && art::is_picture(f))
            .map(|f| f.display().to_string()))
    }
}

/// Where players' reviews and news of a game are: its copies, and the Steam game it was found to be.
fn told_by(info: &Subject, store: Option<&str>) -> Vec<(String, String)> {
    info.copies
        .iter()
        .cloned()
        .chain(info.on_steam.clone().map(|id| ("steam".to_string(), id)))
        .filter(|(c, _)| store.is_none_or(|s| s == c))
        .collect()
}

fn set_field(
    cx: &Context,
    reference: &str,
    field: impl FnOnce() -> Field,
) -> Result<model::GameSummary, ActionError> {
    let info = with_game(reference, |conn, id| {
        queries::set(conn, id, field())?;
        queries::info(conn, id)
    })?;
    changed(cx, Some(info.summary.id));
    Ok(info.summary)
}

impl Module for LibraryModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "library",
            name: "Library",
            summary: "Every store's games in one list, with your statuses, ratings, notes, collections and playtime.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "library.refresh",
            "Reads every store, or one, and brings the library up to date (changes nothing in the stores).",
            Safety::Reads,
            |cx, i: RefreshInput| {
                let stores = match &i.store {
                    None => cx.engine().stores().to_vec(),
                    Some(id) => vec![
                        cx.engine()
                            .store(id)
                            .ok_or_else(|| ActionError::BadInput(format!("No store is called “{id}”.")))?
                            .clone(),
                    ],
                };
                let _checking = Checking::start(cx);
                let conn = open()?;
                if i.anew {
                    // each store's games show as they come
                    return queries::reload(&conn, &stores, &|_| changed(cx, None)).map_err(failed);
                }
                let report = queries::refresh(&conn, &stores).map_err(failed)?;
                changed(cx, None);
                Ok(report)
            },
        ));
        codes::register(r);
        r.action(action(
            "direct.games",
            "The games Ludrift can get straight from their makers, without an account or a launcher, for `direct.add` (may use the network for their pictures).",
            Safety::Reads,
            |cx, _: NoInput| {
                let stores = cx.engine().stores().iter();
                Ok(stores.flat_map(|s| s.offers()).collect::<Vec<_>>())
            },
        ));
        r.action(action(
            "direct.add",
            "Puts one of `direct.games` in the library, to be installed like any other game. Nothing is downloaded yet. Gives its library id.",
            Safety::Changes,
            |cx, g: DirectInput| {
                let (store, game) = g.game.split_once(':').unwrap_or_default();
                let s = cx.engine().store(store).ok_or_else(|| {
                    ActionError::BadInput(format!("“{}” isn't one of direct.games.", g.game))
                })?;
                let id = s.take(game).map_err(failed)?;
                cx.call("library.refresh", serde_json::json!({ "store": store }))?;
                let id = with_game(&format!("{store}:{id}"), |conn, id| {
                    // it's this copy they want, not the one another store has
                    if queries::info(conn, id)?.copies.len() > 1 {
                        queries::set(conn, id, Field::PreferredStore(Some(store.into())))?;
                    }
                    Ok(id)
                })?;
                Ok(serde_json::json!({ "id": id }))
            },
        ));
        r.action(action(
            "library.list",
            "Lists games, filtered and sorted (installed, favourites, with a Linux version, status, store, collection, search).",
            Safety::Reads,
            |_, filter: Filter| queries::list(&open()?, &filter).map_err(failed),
        ));
        r.action(action(
            "prefix.info",
            "Shows a game's Wine prefix: where it is, whose it is (Ludrift's or Steam's) and its size.",
            Safety::Reads,
            |_, i: PrefixInput| {
                with_game(&i.game, |conn, id| {
                    let info = queries::info(conn, id)?;
                    Ok(match i.measure {
                        true => prefix::measured(&info),
                        false => prefix::locate(&info),
                    })
                })
            },
        ));
        r.action(action(
            "prefix.run",
            "Runs a Windows program inside a game's prefix (an installer, a mod tool, a setup program).",
            Safety::Changes,
            |cx, input: PrefixRun| {
                let info = with_game(&input.game, queries::info)?;
                let cmd = prefix::command(cx, &info, &input.program, &input.args).map_err(failed)?;
                launch::spawn_detached(launch::build(&cmd))
                    .map_err(|e| failed(format!("can't start {}: {e}", input.program)))?;
                Ok(serde_json::json!({ "started": input.program }))
            },
        ));
        r.action(action(
            "prefix.winetricks",
            "Installs Windows components into a game's prefix with winetricks (through umu).",
            Safety::Changes,
            |cx, input: Winetricks| {
                if input.verbs.is_empty()
                    || input
                        .verbs
                        .iter()
                        .any(|v| v.starts_with('-') || v.contains(char::is_whitespace))
                {
                    return Err(failed(
                        "say which components: verbs=vcrun2022,corefonts".into(),
                    ));
                }
                let info = with_game(&input.game, queries::info)?;
                let cmd = prefix::command(cx, &info, "winetricks", &input.verbs).map_err(failed)?;
                launch::spawn_detached(launch::build(&cmd))
                    .map_err(|e| failed(format!("can't start winetricks: {e}")))?;
                Ok(serde_json::json!({ "installing": input.verbs }))
            },
        ));
        r.action(action(
            "prefix.backup",
            "Backs up a game's Wine prefix (its saves, its settings, what was installed in it) into Ludrift's Backups folder.",
            Safety::Changes,
            |_, g: GameRef| {
                let info = with_game(&g.game, queries::info)?;
                prefix::backup(&info).map_err(failed)
            },
        ));
        r.action(action(
            "prefix.backups",
            "Lists a game's prefix backups, newest first.",
            Safety::Reads,
            |_, g: GameRef| {
                let info = with_game(&g.game, queries::info)?;
                Ok(prefix::backups(&info))
            },
        ));
        r.action(action(
            "prefix.restore",
            "Puts one of a game's prefix backups back in its place. What's there now is backed up first.",
            Safety::Changes,
            |_, i: RestoreInput| {
                let info = with_game(&i.game, queries::info)?;
                let before = prefix::restore(&info, std::path::Path::new(&i.backup)).map_err(failed)?;
                Ok(serde_json::json!({ "restored": i.backup, "backup_of_before": before }))
            },
        ));
        r.action(action(
            "prefix.delete-backup",
            "Deletes one of a game's prefix backups. It can't be brought back.",
            Safety::NeverForAi,
            |_, i: RestoreInput| {
                let info = with_game(&i.game, queries::info)?;
                prefix::delete_backup(&info, std::path::Path::new(&i.backup)).map_err(failed)?;
                Ok(serde_json::json!({ "deleted": i.backup }))
            },
        ));
        r.action(action(
            "prefix.reset",
            "Makes a game's Wine prefix new, as a fresh install would have it, keeping its saves (the user folder in it). What's there now is backed up first. Ludrift's prefixes only.",
            Safety::Changes,
            |cx, g: GameRef| {
                let info = with_game(&g.game, queries::info)?;
                let before = prefix::reset(cx, &info).map_err(failed)?;
                Ok(serde_json::json!({ "reset": info.summary.name, "backup": before }))
            },
        ));
        r.action(action(
            "prefix.delete",
            "Deletes a game's Wine prefix, and the saves kept in it (Ludrift's prefixes only; one another game uses too stays).",
            Safety::NeverForAi,
            |_, g: GameRef| {
                let path = with_game(&g.game, |conn, id| {
                    prefix::delete(conn, &queries::info(conn, id)?)
                })?;
                Ok(serde_json::json!({ "deleted": path }))
            },
        ));
        r.action(action(
            "prefix.rest",
            "What uninstalling or removing a game would leave: its prefix, its size without the game, and the other games that use it (null: nothing).",
            Safety::Reads,
            |_, g: GameRef| with_game(&g.game, shared::rest),
        ));
        r.action(action(
            "art.fetch",
            "Fetches a game picture from the web into Ludrift's cache (once) and gives its local path (null: the address gives no picture any more).",
            Safety::Reads,
            |_, input: ArtInput| {
                art::get(&input.url)
                    .map(|p| serde_json::json!({ "path": p.map(|p| p.display().to_string()) }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "art.save",
            "Saves a game picture from the web in a file of yours.",
            // it can replace any file of the user's: only where they picked it themselves
            Safety::NeverForAi,
            |_, input: SaveArtInput| {
                let kept = art::fetch(&input.url).map_err(failed)?;
                std::fs::copy(kept, &input.file)
                    .map_err(|e| failed(format!("{}: {e}", input.file)))?;
                Ok(serde_json::json!({ "file": input.file }))
            },
        ));
        r.action(action(
            "art.favicon",
            "Fetches a website's icon from the site itself into Ludrift's cache (kept 30 days) and gives its local path: a PNG, or an SVG when the site has no other.",
            Safety::Reads,
            |_, input: FaviconInput| {
                favicon::fetch(&input.url)
                    .map(|p| serde_json::json!({ "path": p.display().to_string() }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "art.options",
            "Lists the pictures of a kind (cover, hero, logo, icon) to choose from for a game: SteamGridDB's, with your key (uses the network). With `page`, a page of them, how many match and whether there are more.",
            Safety::Reads,
            |_, i: griddb::Ask| {
                let info = with_game(&i.game, queries::info)?;
                let steam = info
                    .copies
                    .iter()
                    .find(|c| c.store == "steam")
                    .map(|c| c.store_id.clone());
                griddb::options(&info.summary.name, steam.as_deref(), &i)
                    .map(|page| griddb::Answer::of(page, &i))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "art.shown",
            "Shows where each of a game's pictures (cover, hero, logo, icon) comes from now: picked by hand, none by hand, a store, or SteamGridDB or Steam in its place.",
            Safety::Reads,
            |_, g: GameRef| with_game(&g.game, queries::shown),
        ));
        r.action(action(
            "art.choose",
            "Picks a game's picture of a kind by hand: it stays, whatever the stores or an update bring.",
            Safety::Changes,
            |cx, i: ChooseInput| {
                let id = with_game(&i.game, |conn, id| {
                    griddb::choose(conn, id, &i.kind, &i.picture)?;
                    Ok(id)
                })?;
                changed(cx, Some(id));
                Ok(serde_json::json!({ "game": id, "kind": i.kind, "picture": i.picture }))
            },
        ));
        r.action(action(
            "art.clear",
            "Shows no picture of a kind for a game, whatever the stores or an update bring, until `art.unchoose` or another pick.",
            Safety::Changes,
            |cx, i: PictureKind| {
                let id = with_game(&i.game, |conn, id| {
                    griddb::clear(conn, id, &i.kind)?;
                    Ok(id)
                })?;
                changed(cx, Some(id));
                Ok(serde_json::json!({ "game": id, "kind": i.kind }))
            },
        ));
        r.action(action(
            "art.look",
            "Looks for the pictures games' stores don't have on Steam (the same game there) and SteamGridDB (with your key), and keeps what it finds for as long as the stores have none. One search goes on at a time, and none while a game runs.",
            Safety::Reads,
            |cx, i: LookInput| {
                if std::env::var_os("LUDRIFT_OFFLINE").is_some() {
                    return Ok(elsewhere::Searched::default());
                }
                // (one that has left the library meanwhile lacks nothing)
                let named = |g: &String| with_game(g, |_, id| Ok(id)).ok();
                let games: Vec<i64> = i.games.iter().filter_map(named).collect();
                let games = (!i.games.is_empty()).then_some(&games[..]);
                let told = |f: &elsewhere::Found| {
                    cx.emit(Event::new("art.found", serde_json::json!(f)));
                };
                let done = elsewhere::look(games, &db::path(), &Elsewhere(cx), &told)
                    .map_err(failed)?;
                if done.found > 0 {
                    // for who doesn't follow each one: the menu entries' icons
                    changed(cx, None);
                }
                Ok(done)
            },
        ));
        r.action(action(
            "art.elsewhere",
            "Turns on or off looking elsewhere (Steam, SteamGridDB) for the pictures games' stores don't have. Off, the ones found are hidden, not forgotten.",
            Safety::Changes,
            |cx, i: ElsewhereInput| {
                let mut prefs = Prefs::load();
                prefs.art_only_from_stores = !i.on;
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                changed(cx, None);
                Ok(serde_json::json!({ "elsewhere": i.on }))
            },
        ));
        r.action(action(
            "art.logo-place",
            "Sets where a game's logo sits on its page: where its maker put it, at the bottom left or in the middle; for one game, or for all that have no place of their own.",
            Safety::Changes,
            |cx, i: LogoPlaceInput| {
                if let Some(game) = &i.game {
                    let set = set_field(cx, game, || Field::LogoPlace(i.place))?;
                    return Ok(serde_json::json!({ "game": set.id, "place": i.place }));
                }
                let mut prefs = Prefs::load();
                prefs.logo_place = i.place.unwrap_or_default();
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                changed(cx, None);
                Ok(serde_json::json!({ "place": prefs.logo_place }))
            },
        ));
        r.action(action(
            "art.name-with-logo",
            "Shows or hides a game's name at the bottom left of its page's picture while its logo is set to the middle; for one game, or for all that don't say it for themselves.",
            Safety::Changes,
            |cx, i: NameWithLogoInput| {
                if let Some(game) = &i.game {
                    let set = set_field(cx, game, || Field::NameWithLogo(i.on))?;
                    return Ok(serde_json::json!({ "game": set.id, "on": i.on }));
                }
                let mut prefs = Prefs::load();
                prefs.name_with_logo = i.on.unwrap_or_default();
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                changed(cx, None);
                Ok(serde_json::json!({ "on": prefs.name_with_logo }))
            },
        ));
        r.action(action(
            "art.unchoose",
            "Lets a game's picture of a kind come from the stores (or SteamGridDB) again.",
            Safety::Changes,
            |cx, i: PictureKind| {
                let id = with_game(&i.game, |conn, id| {
                    griddb::unchoose(conn, id, &i.kind)?;
                    Ok(id)
                })?;
                changed(cx, Some(id));
                Ok(serde_json::json!({ "game": id, "kind": i.kind }))
            },
        ));
        r.action(action(
            "art.settings",
            "Shows where game pictures come from (whether a SteamGridDB key is set, the kinds it comes first for, whether missing ones are looked for elsewhere and how many games are still to look at), where logos sit, and whether names show beside the ones in the middle.",
            Safety::Reads,
            |_, _: NoInput| {
                let prefs = Prefs::load();
                let (left, trouble) = elsewhere::state();
                Ok(serde_json::json!({
                    "steamgriddb_key": griddb::key().is_some(),
                    "steamgriddb_first": prefs.art_from_steamgriddb,
                    "elsewhere": !prefs.art_only_from_stores,
                    "logo_place": prefs.logo_place,
                    "name_with_logo": prefs.name_with_logo,
                    "left": left,
                    "trouble": trouble,
                }))
            },
        ));
        r.action(action(
            "art.key",
            "Keeps your SteamGridDB API key (only you can read the file), or forgets it.",
            Safety::NeverForAi,
            |cx, i: GriddbKey| {
                griddb::set_key(Some(&i.key)).map_err(failed)?;
                changed(cx, None);
                Ok(serde_json::json!({ "steamgriddb_key": griddb::key().is_some() }))
            },
        ));
        r.action(action(
            "art.sources",
            "Sets the kinds of pictures that come from SteamGridDB first (cover, hero, logo, icon), with your key.",
            Safety::Changes,
            |cx, i: ArtSources| {
                for k in &i.steamgriddb_first {
                    if !griddb::KINDS.contains(&k.as_str()) {
                        return Err(ActionError::BadInput(format!(
                            "“{k}” isn't a kind of picture: {}",
                            griddb::KINDS.join(", ")
                        )));
                    }
                }
                let mut prefs = Prefs::load();
                prefs.art_from_steamgriddb = i.steamgriddb_first;
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                changed(cx, None);
                Ok(serde_json::json!({ "steamgriddb_first": prefs.art_from_steamgriddb }))
            },
        ));
        r.action(action(
            "art.update",
            "Fetches SteamGridDB's pictures, for the kinds that come first from it, for every game (it may take a while; progress shows in Downloads).",
            Safety::Changes,
            |cx, i: ArtUpdate| {
                let conn = open()?;
                let at = |done: usize, total: usize| {
                    cx.emit(Event::new(
                        "downloads.progress",
                        serde_json::json!({ "name": "SteamGridDB", "what": "art",
                            "done": done, "total": total.max(1) }),
                    ));
                };
                let done = griddb::update(&conn, i.only_missing.unwrap_or(true), &at).map_err(failed)?;
                changed(cx, None);
                Ok(done)
            },
        ));
        r.action(action(
            "game.info",
            "Shows everything about one game: its copies on each store, playtime, status, rating, notes and collections.",
            Safety::Reads,
            |cx, g: GameRef| {
                let mut info = with_game(&g.game, queries::info)?;
                care::cared_for(cx, &mut info.copies);
                Ok(info)
            },
        ));
        r.action(action(
            "game.copies",
            "Names a game and its copies on each store: one in the library, or one it doesn't have given by a store's id (steam:46500).",
            Safety::Reads,
            |cx, g: GameRef| subject(cx, &g.game),
        ));
        r.action(action(
            "game.details",
            "Shows a game's store page details: description, developers, release date, genres, requirements, trailers (may use the network). Also for games outside the library, by a store's id (steam:46500).",
            Safety::Reads,
            |cx, g: LaunchInput| {
                let info = subject(cx, &g.game)?;
                let copy = match &g.store {
                    Some(s) => info.copies.iter().find(|(c, _)| c == s),
                    // your pick, else Steam (its store data is the richest), else any store
                    None => info
                        .preferred_store
                        .as_deref()
                        .and_then(|p| info.copies.iter().find(|(c, _)| c == p))
                        .filter(|(c, _)| has_pages(cx, c))
                        .or_else(|| info.copies.iter().find(|(c, _)| c == "steam"))
                        .or_else(|| info.copies.iter().find(|(c, _)| has_pages(cx, c))),
                };
                match copy.and_then(|(s, id)| Some((cx.engine().store(s)?, id))) {
                    Some((store, id)) => store.details(id).map_err(failed),
                    // none of its stores has a page of it
                    None if g.store.is_none() => {
                        let said = with_game(&g.game, queries::info).ok();
                        let said = said.and_then(|i| i.known_as);
                        details_elsewhere(cx, said.as_ref().unwrap_or(&info.name), &info.copies)
                    }
                    None => Ok(None),
                }
            },
        ));
        r.action(action(
            "game.known-as",
            "Says which game one without a store's page is (your own, one straight from its maker, Epic's), for its page's information: a name to look it up by, or a link to its page on Steam or the App Store. An empty name: it isn't looked up. None: by its own name again. Shows what was found (may use the network).",
            Safety::Changes,
            |cx, i: KnownAsInput| {
                let info = with_game(&i.game, queries::info)?;
                let name = i.name.as_deref().map(str::trim);
                if let Some(store) = info.copies.iter().find(|c| has_pages(cx, &c.store)) {
                    return Err(failed(format!(
                        "{}'s information is from its store: {}.",
                        info.summary.name, store.store
                    )));
                }
                let found = match name.unwrap_or(&info.summary.name) {
                    "" => None,
                    by => find_known(cx, by)?,
                };
                // what you name must be there; its own name may be no one's
                if let (Some(by), None) = (name.filter(|n| !n.is_empty()), &found) {
                    return Err(failed(format!("Nothing found for \u{201c}{by}\u{201d}.")));
                }
                let id = info.summary.id;
                queries::set_known_as(&open()?, id, name).map_err(failed)?;
                changed(cx, Some(id));
                let pages = match found.clone() {
                    Some(known) => details_of(cx, known)?.map(|d| d.pages).unwrap_or_default(),
                    None => Vec::new(),
                };
                Ok(serde_json::json!({
                    "known_as": name,
                    "found": found.map(|k| k.title),
                    "pages": pages,
                }))
            },
        ));
        r.action(action(
            "game.reviews",
            "Shows a page of players' reviews of a game from its stores: most helpful or newest, positive or negative, a language, review bombs left out (may use the network).",
            Safety::Reads,
            |cx, g: ReviewsInput| {
                let info = subject(cx, &g.game)?;
                let query = ludrift_core::ReviewQuery {
                    positive: g.positive,
                    language: g.language,
                    newest: g.newest,
                    with_bombs: g.with_bombs,
                    min_hours: g.min_hours,
                    cursor: g.cursor,
                };
                // the first store copy that has reviews
                let mut last_error = None;
                for (store, store_id) in told_by(&info, g.store.as_deref()) {
                    if let Some(store) = cx.engine().store(&store) {
                        match store.reviews(&store_id, &query) {
                            Ok(page) if !page.reviews.is_empty() => return Ok(page),
                            Ok(_) => {}
                            Err(e) => last_error = Some(e),
                        }
                    }
                }
                match last_error {
                    Some(e) => Err(failed(e)),
                    None => Ok(ludrift_core::ReviewPage::default()),
                }
            },
        ));
        r.action(action(
            "game.news",
            "Shows news posts about a game from its stores, newest first: the developers' own and the press's (may use the network).",
            Safety::Reads,
            |cx, g: NewsInput| {
                let info = subject(cx, &g.game)?;
                let mut last_error = None;
                for (store, store_id) in told_by(&info, g.store.as_deref()) {
                    if let Some(store) = cx.engine().store(&store) {
                        match store.news(&store_id) {
                            Ok(mut list) if !list.is_empty() => {
                                if !g.body {
                                    list.iter_mut().for_each(|n| n.body.clear());
                                }
                                return Ok(list);
                            }
                            Ok(_) => {}
                            Err(e) => last_error = Some(e),
                        }
                    }
                }
                match last_error {
                    Some(e) => Err(failed(e)),
                    None => Ok(Vec::new()),
                }
            },
        ));
        r.action(action(
            "game.dlc",
            "Lists a game's DLC in its stores, each marked owned or not and installed or not when the store can tell; owned first (may use the network). Also for games outside the library, by a store's id (steam:46500).",
            Safety::Reads,
            |cx, g: DlcInput| {
                let info = subject(cx, &g.game)?;
                let mut copies: Vec<&(String, String)> = info
                    .copies
                    .iter()
                    .filter(|(c, _)| g.store.as_deref().is_none_or(|s| s == c))
                    .collect();
                // your pick first
                copies.sort_by_key(|(c, _)| info.preferred_store.as_deref() != Some(c.as_str()));
                let mut list = Vec::new();
                let mut last_error = None;
                let mut answered = false;
                for (store, store_id) in copies {
                    if let Some(store) = cx.engine().store(store) {
                        match store.dlc(store_id) {
                            Ok(dlc) => {
                                answered = true;
                                list.extend(dlc);
                            }
                            Err(e) => last_error = Some(e),
                        }
                    }
                }
                if let (false, Some(e)) = (answered, last_error) {
                    return Err(failed(e));
                }
                Ok(owned_first(list))
            },
        ));
        r.action(action(
            "game.launch",
            "Starts a game, or one of the other ways it has to start (its editor, another graphics mode).",
            Safety::Changes,
            |cx, g: PlayInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                launch::launch(cx, id, g.store.as_deref(), g.way.as_deref()).map_err(failed)
            },
        ));
        r.action(action(
            "game.prepare",
            "Makes an installed Windows game from outside Steam ready for its first start (its Windows folder, its own setup). Ludrift does it by itself after an install, and Play when it's still needed.",
            Safety::Changes,
            |cx, g: LaunchInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let windows = launch::prepare(cx, id, g.store.as_deref()).map_err(failed)?;
                Ok(serde_json::json!({ "ready": true, "windows": windows }))
            },
        ));
        r.action(action(
            "ways.list",
            "Lists the ways a game can be started: its store's, and your own. One is what Play starts.",
            Safety::Reads,
            |cx, g: LaunchInput| with_ways(cx, &g.game, g.store.as_deref(), |_, _, _| Ok(false)),
        ));
        r.action(action(
            "ways.add",
            "Adds a way of your own to start a game: another program (a mod's starter, a tool), other arguments, or both. It runs in the game's prefix, with its settings.",
            Safety::Changes,
            |cx, i: NewWayInput| {
                with_ways(cx, &i.game, None, |conn, id, copy| {
                    ways::add(conn, id, copy, &i.name, i.program.as_deref(), &i.args)?;
                    Ok(true)
                })
            },
        ));
        r.action(action(
            "ways.change",
            "Changes one of your own ways to start a game: its name, program and arguments.",
            Safety::Changes,
            |cx, i: ChangeWayInput| {
                with_ways(cx, &i.game, None, |conn, id, copy| {
                    let way = ways::pick(cx, conn, id, copy, Some(&i.way))?;
                    let program = i.program.as_deref();
                    ways::change(conn, id, copy, &way, &i.name, program, &i.args)?;
                    Ok(true)
                })
            },
        ));
        r.action(action(
            "ways.default",
            "Makes one of a game's ways the one Play starts.",
            Safety::Changes,
            |cx, i: WayInput| {
                with_ways(cx, &i.game, i.store.as_deref(), |conn, id, copy| {
                    let way = ways::pick(cx, conn, id, copy, Some(&i.way))?;
                    ways::set_default(conn, id, &way)?;
                    Ok(true)
                })
            },
        ));
        r.action(action(
            "ways.remove",
            "Takes one of your own ways to start a game away.",
            Safety::Changes,
            |cx, i: WayInput| {
                with_ways(cx, &i.game, i.store.as_deref(), |conn, id, copy| {
                    let way = ways::pick(cx, conn, id, copy, Some(&i.way))?;
                    ways::remove(conn, id, &way)?;
                    Ok(true)
                })
            },
        ));
        r.action(action(
            "game.install",
            "Installs a game from one of its stores into Ludrift's folders (it may take long; progress shows in Downloads).",
            Safety::Changes,
            |cx, g: PlaceInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Install, g.to.as_deref()).map_err(failed)
            },
        ));
        r.action(action(
            "install.answer",
            "Answers a question an install or a start waits on: accepts or declines a game's license.",
            Safety::NeverForAi,
            |_, a: AnswerInput| launch::answer(a.id, a.accept).map_err(failed),
        ));
        r.action(action(
            "game.update",
            "Brings an installed game up to date (it may take long; progress shows in Downloads).",
            Safety::Changes,
            |cx, g: LaunchInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Update, None).map_err(failed)
            },
        ));
        r.action(action(
            "game.repair",
            "Checks every file of an installed game and downloads the damaged and missing ones.",
            Safety::Changes,
            |cx, g: LaunchInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Repair, None).map_err(failed)
            },
        ));
        r.action(action(
            "game.voices",
            "The voice languages of a game that has them as downloads of their own: how much each is, whether it's wanted (the game has it, or gets it), whether Ludrift put it there, or the game itself did.",
            Safety::Reads,
            |cx, g: GameRef| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::voices(cx, id).map_err(failed)
            },
        ));
        r.action(action(
            "game.choose-voices",
            "Chooses a game's voice languages (see game.voices). An installed game is brought up to date with them, and the others are deleted; one that isn't installs with them.",
            Safety::Changes,
            |cx, g: VoicesInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::choose_voices(cx, id, &g.voices).map_err(failed)
            },
        ));
        r.action(action(
            "game.next-version",
            "The version of an installed game that can be downloaded before it's released, and whether that's done (null: there's none).",
            Safety::Reads,
            |cx, g: GameRef| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let next = care::next(cx, id).map_err(failed)?;
                Ok(serde_json::json!({ "next": next }))
            },
        ));
        r.action(action(
            "game.ahead",
            "Downloads the next version of an installed game before it's released (see game.next-version). The game stays as it is; its update then only has to be put in place.",
            Safety::Changes,
            |cx, g: LaunchInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Ahead, None).map_err(failed)
            },
        ));
        versions::register(r);
        r.action(action(
            "game.move",
            "Moves an installed game to another of Ludrift's libraries (copied, checked, then removed from the old place).",
            Safety::Changes,
            |cx, g: PlaceInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let to = g
                    .to
                    .ok_or_else(|| ActionError::BadInput("Say which library: to=/folder (libraries list).".into()))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Move, Some(&to)).map_err(failed)
            },
        ));
        r.action(action(
            "libraries.list",
            "Lists Ludrift's libraries (the main folder, and Ludrift folders on other drives): free space and games in each.",
            Safety::Reads,
            |_, _: NoInput| folders::list().map_err(failed),
        ));
        r.action(action(
            "libraries.add",
            "Adds a library on another drive, for games: in the given folder when it's empty or a Ludrift folder, else in a Ludrift folder in it.",
            Safety::Changes,
            |cx, i: FolderInput| {
                let folder = folders::add(&i.folder).map_err(failed)?;
                let _ = cx.call("library.refresh", serde_json::Value::Null);
                Ok(serde_json::json!({ "library": folder }))
            },
        ));
        r.action(action(
            "libraries.remove",
            "Forgets a library with no games in it. Its files stay as they are.",
            Safety::Changes,
            |cx, i: FolderInput| {
                folders::remove(&i.folder).map_err(failed)?;
                let _ = cx.call("library.refresh", serde_json::Value::Null);
                Ok(serde_json::json!({ "removed": i.folder }))
            },
        ));
        r.action(action(
            "sync.status",
            "Shows the folder your library syncs through, this computer's id, and the other computers that wrote there.",
            Safety::Reads,
            |_, _: NoInput| {
                let folder = sync::folder();
                let others: Vec<String> = folder
                    .as_ref()
                    .map(|f| f.join("Ludrift/computers"))
                    .and_then(|d| std::fs::read_dir(d).ok())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| {
                        let text = std::fs::read(e.path()).ok()?;
                        let c: sync::Computer = serde_json::from_slice(&text).ok()?;
                        (c.id != sync::computer_id()).then_some(c.name)
                    })
                    .collect();
                Ok(serde_json::json!({
                    "folder": folder,
                    "computer": sync::computer_id(),
                    "others": others,
                }))
            },
        ));
        r.action(action(
            "sync.set",
            "Sets the folder your library syncs through: statuses, ratings, notes, collections, playtime and games' settings (empty: no syncing). It syncs at once.",
            Safety::Changes,
            |cx, i: SyncFolderInput| {
                let folder = i.folder.trim();
                let mut prefs = ludrift_core::prefs::Prefs::load();
                if folder.is_empty() {
                    prefs.sync_folder = None;
                } else {
                    let path = std::path::Path::new(folder);
                    if !path.is_absolute() || !path.is_dir() {
                        return Err(ActionError::BadInput(format!("{folder} isn't a folder here.")));
                    }
                    prefs.sync_folder = Some(folder.to_string());
                }
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                let done = sync_now(cx)?;
                Ok(serde_json::json!({ "folder": prefs.sync_folder, "synced": done }))
            },
        ));
        r.action(action(
            "sync.now",
            "Syncs the library with the other computers now, through the sync folder. Ludrift's window does it every few minutes.",
            Safety::Changes,
            |cx, _: NoInput| Ok(serde_json::json!({ "synced": sync_now(cx)? })),
        ));
        r.action(action(
            "gaming.show",
            "Shows what Ludrift does while a game runs (downloads wait, performance power profile, quiet desktop notifications, GameMode) and what this PC has for it.",
            Safety::Reads,
            |_, _: NoInput| Ok(gaming::show()),
        ));
        r.action(action(
            "gaming.set",
            "Changes what Ludrift does while a game runs; what's left out stays as it is. A game that runs already isn't affected.",
            Safety::Changes,
            |_, i: GamingInput| {
                let mut prefs = ludrift_core::prefs::Prefs::load();
                let w = &mut prefs.while_playing;
                w.pause_downloads = i.pause_downloads.unwrap_or(w.pause_downloads);
                w.performance = i.performance.unwrap_or(w.performance);
                w.quiet = i.quiet.unwrap_or(w.quiet);
                w.gamemode = i.gamemode.unwrap_or(w.gamemode);
                prefs.save().map_err(|e| failed(format!("not saved: {e}")))?;
                Ok(gaming::show())
            },
        ));
        r.action(action(
            "mouse.restore",
            "Puts the mouse's DPI back as it was before a game that ended without doing it (a crash). A game that runs now keeps it. Ludrift does this when it starts.",
            Safety::Changes,
            |_, _: NoInput| Ok(serde_json::json!({ "restored": mouse::restore() })),
        ));
        r.action(action(
            "game.cancel",
            "Stops installing, updating or repairing a game, or changing its version. What was downloaded stays: doing it again goes on from there (game.discard deletes it). With discard, what an install or a change of version downloaded is deleted.",
            Safety::Changes,
            |_, g: CancelInput| {
                let (id, name) = with_game(&g.game, |conn, id| {
                    Ok((id, queries::info(conn, id)?.summary.name))
                })?;
                care::stop(id, &name, g.discard).map_err(failed)?;
                Ok(serde_json::json!({ "game": name, "stopping": true }))
            },
        ));
        r.action(action(
            "game.work",
            "What is being done to a game's files now: install, update, repair, switch (another version), move, uninstall (null: nothing), and whether an installer of your own does it.",
            Safety::Reads,
            |_, g: GameRef| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let (work, own) = care::doing(id).unzip();
                Ok(serde_json::json!({ "work": work, "own": own == Some(true) }))
            },
        ));
        r.action(action(
            "game.leftover",
            "What a stopped install left of a game that isn't installed: its folder and how much was downloaded (null: nothing). Installing it goes on from there.",
            Safety::Reads,
            |cx, g: GameRef| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let left = care::leftover(cx, id).map_err(failed)?;
                Ok(serde_json::json!({ "leftover": left }))
            },
        ));
        r.action(action(
            "game.discard",
            "Deletes what a stopped install left of a game that isn't installed (see game.leftover): installing it then starts from nothing.",
            Safety::NeverForAi,
            |cx, g: GameRef| {
                let (id, name) = with_game(&g.game, |conn, id| {
                    Ok((id, queries::info(conn, id)?.summary.name))
                })?;
                let left = care::discard(cx, id, &name).map_err(failed)?;
                Ok(serde_json::json!({ "game": name, "deleted": left }))
            },
        ));
        r.action(action(
            "game.uninstall",
            "Uninstalls a game at once: its folder is deleted. Saves kept outside it (the cloud, its prefix) stay.",
            Safety::NeverForAi,
            |cx, g: LaunchInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                care::work(cx, id, g.store.as_deref(), care::Work::Uninstall, None).map_err(failed)
            },
        ));
        r.action(action(
            "game.track",
            "Starts a game and stays until it quits, recording the play session (for games Ludrift starts directly).",
            Safety::NeverForAi,
            |cx, g: PlayInput| {
                let id = with_game(&g.game, |_, id| Ok(id))?;
                let played =
                    launch::track(cx, id, g.store.as_deref(), g.way.as_deref()).map_err(failed);
                if played.is_ok() {
                    changed(cx, Some(id));
                }
                // after the playtime shows: a big game takes a moment to measure
                match own::measure_again(id) {
                    Ok(true) => changed(cx, Some(id)),
                    Ok(false) => {}
                    Err(e) => eprintln!("ludrift: #{id}'s size: {e}"),
                }
                played
            },
        ));
        r.action(action(
            "game.builds",
            "Lists the Proton builds installed games start with because their store asks for them (their settings pick none), each with its games.",
            Safety::Reads,
            |cx, i: BuildsInput| {
                let conn = open()?;
                match i.whole {
                    true => launch::builds_needed(cx, &conn).map_err(failed),
                    false => launch::stores_builds(cx, &conn).map_err(failed),
                }
            },
        ));
        r.action(action(
            "game.default-build",
            "Shows the Proton build a game starts with when its settings pick none, where its store asks for one (`build`; none: Ludrift's default), and its listed name.",
            Safety::Reads,
            |cx, g: LaunchInput| {
                let info = with_game(&g.game, queries::info)?;
                let copy = launch::pick_copy(&info, g.store.as_deref()).ok();
                let build = copy.and_then(|c| launch::stores_runtime(cx, &c));
                let named = build.as_ref().and_then(|b| {
                    let v = cx.call("runtimes.named", serde_json::json!({ "name": b })).ok()?;
                    v["name"].as_str().map(str::to_string)
                });
                Ok(serde_json::json!({ "name": named.or(build.clone()), "build": build }))
            },
        ));
        r.action(action(
            "game.playing",
            "Lists the games being played through Ludrift now: starting or running, and since when.",
            Safety::Reads,
            |_, _: NoInput| Ok(serde_json::json!({ "games": ludrift_core::playing::sessions() })),
        ));
        r.action(action(
            "game.stop",
            "Stops a game that runs through Ludrift, like closing it: unsaved progress is lost.",
            Safety::Changes,
            |_, g: GameRef| {
                let (id, name) = with_game(&g.game, |conn, id| {
                    Ok((id, queries::info(conn, id)?.summary.name))
                })?;
                launch::stop(id, &name).map_err(failed)?;
                Ok(serde_json::json!({ "game": name, "stopping": true }))
            },
        ));
        r.action(action(
            "game.report",
            "Makes a text to share when a game doesn't work: this PC, how the game starts, its changed settings, and the end of its last run's log. Your user name, sign-in codes and Steam id are left out.",
            Safety::Reads,
            |cx, g: GameRef| {
                let info = with_game(&g.game, queries::info)?;
                Ok(serde_json::json!({ "game": info.summary.name, "report": report::of(cx, &info) }))
            },
        ));
        r.action(action(
            "game.status",
            "Sets how far along you are with a game: not-played, plan-to-play, playing, on-hold, beaten, completed, abandoned.",
            Safety::Changes,
            |cx, i: StatusInput| set_field(cx, &i.game, || Field::Status(i.status)),
        ));
        r.action(action(
            "game.rate",
            "Sets your rating of a game, out of 100.",
            Safety::Changes,
            |cx, i: RateInput| {
                if i.rating.is_some_and(|r| r > 100) {
                    return Err(ActionError::BadInput(
                        "the rating goes from 0 to 100".into(),
                    ));
                }
                set_field(cx, &i.game, || Field::Rating(i.rating))
            },
        ));
        r.action(action(
            "game.note",
            "Replaces a game's notes.",
            Safety::Changes,
            |cx, i: NoteInput| set_field(cx, &i.game, || Field::Notes(i.notes)),
        ));
        playtimes::register(r);
        r.action(action(
            "game.favorite",
            "Marks a game as a favourite (on=false to unmark).",
            Safety::Changes,
            |cx, i: FlagInput| set_field(cx, &i.game, || Field::Favorite(i.on)),
        ));
        r.action(action(
            "game.hide",
            "Hides a game from the library (on=false to show it again).",
            Safety::Changes,
            |cx, i: FlagInput| set_field(cx, &i.game, || Field::Hidden(i.on)),
        ));
        r.action(action(
            "game.prefer",
            "Picks the store a game owned on several stores starts from.",
            Safety::Changes,
            |cx, i: PreferInput| set_field(cx, &i.game, || Field::PreferredStore(i.store)),
        ));
        r.action(action(
            "game.add",
            "Adds one of your own games: a program or script no store knows.",
            Safety::Changes,
            |cx, i: AddInput| {
                let conn = open()?;
                own::allow_to_run(std::path::Path::new(&i.program)).map_err(failed)?;
                let id = queries::add_custom(
                    &conn,
                    &i.name,
                    &i.program,
                    &i.args,
                    i.working_dir.as_deref(),
                )
                .map_err(failed)?;
                let summary = queries::info(&conn, id).map_err(failed)?.summary;
                if let Some(build) = &i.runtime {
                    let copy = own::own_copy(&conn, id).map_err(failed)?;
                    own::pick_runtime(cx, &copy, &summary.name, Some(build)).map_err(failed)?;
                }
                changed(cx, Some(id));
                Ok(summary)
            },
        ));
        r.action(action(
            "installer.look",
            "Tells what a file is: a program to add with game.add, or an installer for installer.run (its game's name, size, languages, parts and license).",
            Safety::Reads,
            |_, i: FileInput| ludrift_installers::look(std::path::Path::new(&i.file)).map_err(failed),
        ));
        r.action(action(
            "installer.run",
            "Adds a game by its Windows installer: makes its prefix, installs it (by itself where it can, else with the installer's own window) and finds the program that starts it. It takes as long as the installer.",
            Safety::Changes,
            |cx, i: InstallerInput| {
                let ask = own::Ask {
                    installer: own::Installer {
                        file: i.file.into(),
                        choices: ludrift_installers::Choices {
                            language: i.language,
                            parts: i.parts,
                        },
                        own_window: i.own_window,
                    },
                    name: i.name,
                    to: i.to,
                    runtime: i.runtime,
                };
                own::install(cx, ask).map_err(failed)
            },
        ));
        r.action(action(
            "installer.done",
            "Goes on with a game's install once its installer's own window has done its work: what's still open of it is closed.",
            Safety::Changes,
            |_, g: GameRef| {
                let (id, name) = with_game(&g.game, |conn, id| {
                    Ok((id, queries::info(conn, id)?.summary.name))
                })?;
                own::done(id, &name).map_err(failed)?;
                Ok(true)
            },
        ));
        r.action(action(
            "installer.mute",
            "Mutes the music installers play, or lets it be heard: those at work now and the next ones.",
            Safety::Changes,
            |_, i: MuteInput| {
                sound::mute(i.muted).map_err(failed)?;
                Ok(true)
            },
        ));
        r.action(action(
            "game.programs",
            "Lists the programs that may start one of your own games, the likeliest first.",
            Safety::Reads,
            |_, g: GameRef| with_game(&g.game, own::programs_of),
        ));
        r.action(action(
            "game.program",
            "Sets the program that starts one of your own games.",
            Safety::Changes,
            |cx, i: ProgramInput| {
                let id = with_game(&i.game, |conn, id| {
                    own::set_program(conn, id, std::path::Path::new(&i.program), i.args)?;
                    Ok(id)
                })?;
                changed(cx, Some(id));
                Ok(with_game(&format!("#{id}"), queries::info)?.own)
            },
        ));
        r.action(action(
            "game.remove",
            "Removes one of your own games from the library (the program itself stays).",
            Safety::Changes,
            |cx, g: GameRef| {
                with_game(&g.game, |conn, id| {
                    care::busy(id, &queries::info(conn, id)?.summary.name)?;
                    queries::remove_custom(conn, id)
                })?;
                changed(cx, None);
                Ok(true)
            },
        ));
        r.action(action(
            "game.random",
            "Picks a random game, from all of them or from those matching the filters.",
            Safety::Reads,
            |_, filter: Filter| {
                let list = queries::list(
                    &open()?,
                    &Filter {
                        limit: None,
                        ..filter
                    },
                )
                .map_err(failed)?;
                if list.is_empty() {
                    return Ok(None);
                }
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_nanos() as usize ^ d.as_secs() as usize);
                Ok(Some(list[seed % list.len()].clone()))
            },
        ));
        r.action(action(
            "collections.list",
            "Lists your collections, manual and smart, with how many games each has.",
            Safety::Reads,
            |_, _: NoInput| queries::collections(&open()?).map_err(failed),
        ));
        r.action(action(
            "collections.create",
            "Creates a collection: manual, or smart (filled by rules, like library list's filters).",
            Safety::Changes,
            |cx, i: CollectionInput| {
                queries::create_collection(&open()?, &i.name, i.rules.as_ref()).map_err(failed)?;
                changed(cx, None);
                Ok(true)
            },
        ));
        r.action(action(
            "collections.delete",
            "Deletes a collection (its games stay in the library).",
            Safety::Changes,
            |cx, i: CollectionRef| {
                queries::delete_collection(&open()?, &i.name).map_err(failed)?;
                changed(cx, None);
                Ok(true)
            },
        ));
        r.action(action(
            "collections.add",
            "Puts a game in a manual collection.",
            Safety::Changes,
            |cx, i: MemberInput| {
                with_game(&i.game, |conn, id| {
                    queries::collect(conn, &i.collection, id, true)
                })?;
                changed(cx, None);
                Ok(true)
            },
        ));
        r.action(action(
            "collections.remove",
            "Takes a game out of a manual collection.",
            Safety::Changes,
            |cx, i: MemberInput| {
                with_game(&i.game, |conn, id| {
                    queries::collect(conn, &i.collection, id, false)
                })?;
                changed(cx, None);
                Ok(true)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_dlc_comes_first_in_each_stores_order() {
        let dlc = |store: &str, id: &str, owned: Option<bool>| ludrift_core::Dlc {
            store: store.into(),
            id: id.into(),
            owned,
            ..Default::default()
        };
        let list = owned_first(vec![
            dlc("steam", "1", Some(false)),
            dlc("steam", "2", Some(true)),
            dlc("steam", "3", None),
            dlc("gog", "4", Some(true)),
            dlc("gog", "5", Some(false)),
            dlc("steam", "6", Some(true)),
        ]);
        let ids: Vec<_> = list.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["2", "4", "6", "1", "3", "5"]);
    }
}
