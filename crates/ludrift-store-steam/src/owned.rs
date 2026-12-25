//! The account's games, asked of Steam itself: what makes a game bought a minute ago show.
//!
//! Steam's files on this PC tell of a game only after Steam ran since it was bought, and has met its
//! pictures ([`ludrift_steam::owned_games`]). So Ludrift's Steam starts out of sight, hears from its
//! servers what the account has, and its interface's own list of games is read (the one its library
//! shows). Then it closes. The list is kept in `~/.cache/ludrift/steam/owned.json`, and
//! `SteamStore::games` adds from it what the files don't tell. A game without pictures in Steam's
//! cache gets the store's.
//!
//! The same run can do something first that brings a game ([`after`]: a code is redeemed).
//!
//! One asks at a time ([`going_on`]), and gives way to a Steam game that starts; what else needs that
//! Steam waits for it ([`free`]).

use crate::instance::Instance;
use crate::storefront::{self, picture, service_url};
use crate::{bridge, details::get_json, forward_notifications, private_net, with_hidden};
use ludrift_core::{Art, Event, dirs, files, playing};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How long Steam may take to connect and tell.
const ANSWERS: Duration = Duration::from_secs(90);
/// Steam's list is whole once nothing has changed in it for this long: it fetches what it doesn't
/// know of a new game a moment after it connects.
const QUIET: Duration = Duration::from_secs(6);
/// After something brought a game, the list isn't taken for whole any sooner: its licence comes to
/// Steam first, then what it is.
const SETTLES: Duration = Duration::from_secs(12);
/// Apps asked for in one request.
const BATCH: usize = 100;

const GAME_FIRST: &str = "A Steam game started meanwhile: reload again after it.";

/// What the account had when it was last asked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Owned {
    /// The account it's about: another one's list says nothing.
    account: u32,
    pub(crate) games: Vec<Game>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Game {
    pub(crate) id: u64,
    pub(crate) name: String,
    /// The store's pictures, for a game Steam has none of.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hero: Option<String>,
}

impl Game {
    /// Its pictures: Steam's own (`here`) first.
    pub(crate) fn art(&self, here: Art) -> Art {
        Art {
            cover: here.cover.or_else(|| self.cover.clone()),
            hero: here.hero.or_else(|| self.hero.clone()),
            ..here
        }
    }
}

fn file() -> PathBuf {
    dirs::cache().join("steam/owned.json")
}

fn read(file: &Path) -> Owned {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The games of the account signed in to the Steam at `root`, as last asked.
pub(crate) fn kept(root: &Path) -> Vec<Game> {
    let Some(account) = ludrift_steam::active_user(root) else {
        return Vec::new();
    };
    let owned = read(&file());
    if owned.account == account {
        owned.games
    } else {
        Vec::new()
    }
}

/// Held by the one that asks, to the end: the list is kept.
fn turn_file() -> PathBuf {
    dirs::runtime().join("steam-owned.lock")
}

/// Held while that one has Steam, or is about to start it.
fn steam_file() -> PathBuf {
    dirs::runtime().join("steam-asked.lock")
}

fn held(file: &Path) -> bool {
    file.exists() && matches!(files::lock(file, &|| true), Ok(None))
}

/// Whether Steam is being asked now, by this Ludrift or another.
pub(crate) fn going_on() -> bool {
    held(&steam_file())
}

/// Ludrift's Steam closed, for something that needs it so: waits while it's only being asked, and says
/// what else has it.
pub(crate) fn free(steam: &Instance) -> Result<(), String> {
    wait_over();
    steam.busy().map_or(Ok(()), |busy| Err(busy.to_string()))
}

/// Waits until Steam has been asked: it takes about half a minute.
pub(crate) fn wait_over() {
    wait_free(&steam_file());
}

fn wait_free(file: &Path) {
    let started = Instant::now();
    while held(file) && started.elapsed() < Duration::from_secs(180) {
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The account signed in to Ludrift's Steam.
fn account(steam: &Instance) -> Result<u32, String> {
    let account = steam.account().filter(|_| steam.installed());
    account.ok_or_else(|| "Steam sign-in needed.".into())
}

/// Asks Ludrift's Steam which games the account has now, and keeps the answer. What Steam has to say
/// meanwhile (a gift, a friend's message) goes to `emit` as Ludrift's.
pub(crate) fn ask(steam: &Instance, emit: &dyn Fn(Event)) -> Result<(), String> {
    let account = account(steam)?;
    std::fs::create_dir_all(dirs::runtime()).map_err(|e| e.to_string())?;
    let began = SystemTime::now();
    let _alone = loop {
        if let Some(lock) = files::lock(&turn_file(), &|| true)? {
            break lock;
        }
        wait_free(&turn_file());
        // asked meanwhile: that answer is as new as one of its own
        let answered = std::fs::metadata(file()).and_then(|m| m.modified());
        if answered.is_ok_and(|at| at > began) {
            return Ok(());
        }
    };
    let ((), list) = visit(steam, emit, Duration::ZERO, |_| Ok(()))?;
    keep(steam, account, list?)
}

/// Does `first` in Ludrift's Steam, which brings the account a game, then asks which games it has
/// and keeps the answer. That one couldn't be had is no error: `first` was done, and the next reload
/// asks again.
pub(crate) fn after<T>(
    steam: &Instance,
    emit: &dyn Fn(Event),
    first: impl FnOnce(&private_net::Private) -> Result<T, String>,
) -> Result<T, String> {
    let account = account(steam)?;
    std::fs::create_dir_all(dirs::runtime()).map_err(|e| e.to_string())?;
    let _alone = files::lock(&turn_file(), &|| false)?;
    let (done, list) = visit(steam, emit, SETTLES, first)?;
    if let Err(e) = list.and_then(|list| keep(steam, account, list)) {
        eprintln!("ludrift: Steam's games weren't read after it: {e}");
    }
    Ok(done)
}

/// The account's games, by their app ids and names.
type List = Vec<(u64, String)>;

/// Runs Ludrift's Steam out of sight: `first`, then the list of the account's games once it's whole
/// (not sooner than `least`). `first` failed: that's all.
fn visit<T>(
    steam: &Instance,
    emit: &dyn Fn(Event),
    least: Duration,
    first: impl FnOnce(&private_net::Private) -> Result<T, String>,
) -> Result<(T, Result<List, String>), String> {
    // a game that starts needs that Steam: it has it a few seconds later. It says so before it looks
    // whether Steam is asked, and here it's the other way round, so one of the two always gives way
    let plays = || playing::sessions().iter().any(|s| s.store == "steam");
    let _has_steam = files::lock(&steam_file(), &|| false)?;
    if let Some(busy) = steam.busy() {
        return Err(busy.to_string());
    }
    if plays() {
        return Err(GAME_FIRST.into());
    }
    let game_first = |e: String| match plays() {
        true => GAME_FIRST.to_string(),
        false => e,
    };
    with_hidden(
        steam,
        |_| Ok(()),
        &plays,
        |_, private| {
            // what it says itself is said, whatever starts meanwhile
            let done = match first(private) {
                Ok(done) => done,
                Err(e) => return Ok(Err(e)),
            };
            let list = listed(private, least, &plays).map_err(game_first);
            forward_notifications(private, None, emit);
            Ok(Ok((done, list)))
        },
    )
    .map_err(game_first)?
}

/// Keeps the list, with the store's pictures for the games Steam has none of.
fn keep(steam: &Instance, account: u32, mut list: List) -> Result<(), String> {
    // Steam has written what it learned of new games by now
    let nameless: Vec<u64> = list
        .iter()
        .filter(|(_, name)| name.is_empty())
        .map(|(id, _)| *id)
        .collect();
    let names = ludrift_steam::apps_info(&steam.root(), &nameless);
    for (id, name) in list.iter_mut().filter(|(_, name)| name.is_empty()) {
        *name = names.get(id).map(|i| i.name.clone()).unwrap_or_default();
    }
    let mut games = with_pictures(list, &read(&file()));
    let without: Vec<u64> = games
        .iter()
        .filter(|g| g.cover.is_none() && ludrift_steam::art(&steam.root(), g.id).cover.is_none())
        .map(|g| g.id)
        .collect();
    // offline or refused: the next time they're asked for again
    let found = pictures(&without).unwrap_or_default();
    for g in &mut games {
        if let Some(p) = found.get(&g.id) {
            (g.cover, g.hero) = (p.cover.clone(), p.hero.clone());
        }
    }
    let text = serde_json::to_string(&Owned { account, games }).map_err(|e| e.to_string())?;
    let file = file();
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(told)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(told)?;
    std::fs::rename(&tmp, &file).map_err(told)
}

/// The list Steam's interface has, once it's whole.
fn listed(
    private: &private_net::Private,
    least: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<List, String> {
    let started = Instant::now();
    let mut last: Option<List> = None;
    let mut since = Instant::now();
    loop {
        if stop() {
            return Err(ludrift_core::STOPPED.into());
        }
        if !private.alive() {
            return Err("Steam closed while it was asked.".into());
        }
        let now = answer(&bridge(private, &["owned"])?)?;
        if now != last {
            last = now;
            since = Instant::now();
        }
        match last.take() {
            Some(list)
                if (since.elapsed() >= QUIET && started.elapsed() >= least)
                    || started.elapsed() > ANSWERS =>
            {
                return Ok(list);
            }
            None if started.elapsed() > ANSWERS => {
                return Err(
                    "Steam couldn't connect to its servers: check the internet connection.".into(),
                );
            }
            still => last = still,
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The bridge's answer: `null` until Steam is connected and knows the account's games.
fn answer(text: &str) -> Result<Option<List>, String> {
    serde_json::from_str(text).map_err(|_| "Steam changed: its list of games can't be read.".into())
}

/// The list as it's kept, each game with the pictures found for it before. One Steam has no name
/// for is left out: it isn't in its library either.
fn with_pictures(list: List, before: &Owned) -> Vec<Game> {
    let known: HashMap<u64, &Game> = before.games.iter().map(|g| (g.id, g)).collect();
    list.into_iter()
        .filter(|(_, name)| !name.trim().is_empty())
        .map(|(id, name)| Game {
            name: name.trim().to_string(),
            ..known.get(&id).map_or(
                Game {
                    id,
                    ..Default::default()
                },
                |g| (*g).clone(),
            )
        })
        .collect()
}

/// The store's pictures of apps, for those it has any of. Only app ids and the country go out.
fn pictures(ids: &[u64]) -> Result<HashMap<u64, Game>, String> {
    let mut found = HashMap::new();
    if ids.is_empty() {
        return Ok(found);
    }
    let region = storefront::region(&storefront::cache())?;
    for some in ids.chunks(BATCH) {
        let input = json!({
            "ids": some.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": storefront::context(&region),
            "data_request": { "include_assets": true },
        });
        let v = get_json(&service_url("IStoreBrowseService/GetItems", &input))?;
        found.extend(pictures_in(&v));
    }
    Ok(found)
}

fn pictures_in(v: &Value) -> HashMap<u64, Game> {
    v["response"]["store_items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["appid"].as_u64().or_else(|| i["id"].as_u64())?;
            let g = Game {
                id,
                cover: picture(i, "library_capsule_2x").or_else(|| picture(i, "library_capsule")),
                hero: picture(i, "library_hero"),
                ..Default::default()
            };
            (g.cover.is_some() || g.hero.is_some()).then_some((id, g))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_is_held_until_its_dropped() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("steam.lock");
        assert!(!held(&file));
        let lock = files::lock(&file, &|| false).unwrap();
        assert!(held(&file));
        drop(lock);
        assert!(!held(&file));
        wait_free(&file);
    }

    #[test]
    fn steams_answer_is_read() {
        assert_eq!(answer("null").unwrap(), None);
        assert_eq!(
            answer(r#"[[46500,"Syberia"],[7,""]]"#).unwrap(),
            Some(vec![(46500, "Syberia".into()), (7, String::new())])
        );
        assert!(answer("nope").is_err());
    }

    #[test]
    fn pictures_found_before_stay_and_nameless_apps_dont() {
        let before = Owned {
            account: 1,
            games: vec![Game {
                id: 46500,
                name: "Old name".into(),
                cover: Some("https://img/cover.jpg".into()),
                ..Default::default()
            }],
        };
        let list = vec![
            (46500, "Syberia".to_string()),
            (268910, " Cuphead ".into()),
            (7, String::new()),
        ];
        let games = with_pictures(list, &before);
        let told: Vec<_> = games
            .iter()
            .map(|g| (g.id, g.name.as_str(), g.cover.is_some()))
            .collect();
        assert_eq!(told, [(46500, "Syberia", true), (268910, "Cuphead", false)]);
    }

    #[test]
    fn steams_own_pictures_come_before_the_stores() {
        let g = Game {
            cover: Some("https://img/cover.jpg".into()),
            hero: Some("https://img/hero.jpg".into()),
            ..Default::default()
        };
        let art = g.art(Art {
            cover: Some("/steam/cover.jpg".into()),
            ..Default::default()
        });
        assert_eq!(art.cover.as_deref(), Some("/steam/cover.jpg"));
        assert_eq!(art.hero.as_deref(), Some("https://img/hero.jpg"));
    }

    #[test]
    fn the_stores_pictures_are_read() {
        let v = json!({ "response": { "store_items": [
            { "appid": 268910, "assets": {
                "asset_url_format": "steam/apps/268910/${FILENAME}?t=1",
                "library_capsule": "abc/library_600x900.jpg",
                "library_capsule_2x": "abc/library_600x900_2x.jpg",
                "library_hero": "def/library_hero.jpg" } },
            { "appid": 7 },
        ] } });
        let found = pictures_in(&v);
        assert_eq!(found.len(), 1);
        let g = &found[&268910];
        assert!(
            g.cover
                .as_deref()
                .unwrap()
                .ends_with("abc/library_600x900_2x.jpg?t=1")
        );
        assert!(g.hero.as_deref().unwrap().starts_with("https://"));
    }
}
