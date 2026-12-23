//! Pictures of your own choosing (SPEC.md section 17): for each game and each kind of picture (cover,
//! background, logo, icon), one picked by hand stays, whatever the stores or an update bring. And
//! SteamGridDB, with your own key: its pictures to choose from, and, for the kinds you say, as the
//! first source, the stores' after it.
//!
//! What's picked or found is in the library's `art` table (`chosen`: picked by hand, locked); the
//! pictures themselves in the art cache, as the stores' web art.

mod options;

pub use options::{Answer, Ask, Page, Picture};

use crate::db::now;
use ludrift_core::prefs::Prefs;
use ludrift_core::store::Art;
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;
use std::path::PathBuf;
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;

fn sql(e: rusqlite::Error) -> String {
    format!("the library database: {e}")
}

/// The kinds of pictures, as the library names them.
pub const KINDS: [&str; 4] = ["cover", "hero", "logo", "icon"];

fn kind_ok(kind: &str) -> Result<()> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(format!(
            "“{kind}” isn't a kind of picture: {}",
            KINDS.join(", ")
        ))
    }
}

/// SteamGridDB said no to the key.
const BAD_KEY: &str = "SteamGridDB doesn't accept your SteamGridDB key. Give another in Settings.";
/// There's no key.
const NO_KEY: &str = "Give a SteamGridDB key in Settings first.";
/// It was asked too much, too fast.
const TOO_MANY: &str = "SteamGridDB takes no more requests for now. Try again in a few minutes.";

/// An error that would be the same for every game: no use going on.
fn stops_all(e: &str) -> bool {
    [BAD_KEY, NO_KEY, TOO_MANY].contains(&e)
}

/// Why SteamGridDB gave no answer.
fn why(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => BAD_KEY.into(),
        ureq::Error::StatusCode(404) => "SteamGridDB doesn't know this game.".into(),
        ureq::Error::StatusCode(429) => TOO_MANY.into(),
        ureq::Error::StatusCode(n @ 500..) => {
            format!("SteamGridDB isn't working right now (error {n}).")
        }
        ureq::Error::StatusCode(n) => format!("SteamGridDB refused the request (error {n})."),
        e => format!("Can't reach SteamGridDB: {e}"),
    }
}

/// Where your SteamGridDB key is kept (only you can read it).
fn key_file() -> PathBuf {
    ludrift_core::dirs::config().join("steamgriddb.key")
}

/// Your SteamGridDB key, when you gave one.
pub fn key() -> Option<String> {
    std::fs::read_to_string(key_file())
        .ok()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

/// Keeps your key (`None`: forgets it).
pub fn set_key(key: Option<&str>) -> Result<()> {
    let file = key_file();
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        None => {
            let _ = std::fs::remove_file(&file);
            Ok(())
        }
        Some(k) => {
            if !k.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err("That isn't a SteamGridDB key (letters and digits only).".into());
            }
            let _ = file.parent().map(std::fs::create_dir_all);
            std::fs::write(&file, k).map_err(|e| format!("{}: {e}", file.display()))?;
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())
        }
    }
}

/// The kinds for which SteamGridDB comes first (with a key), from the preferences.
pub fn first_from_griddb() -> Vec<String> {
    Prefs::load().art_from_steamgriddb
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("Ludrift/0.1 (Linux game launcher)")
        .build()
        .new_agent()
}

/// A SteamGridDB answer: kept a day in the cache, so choosing again costs nothing.
fn ask(key: &str, path: &str) -> Result<serde_json::Value> {
    let cache = ludrift_core::dirs::cache()
        .join("steamgriddb")
        .join(crate::art::file_for(std::path::Path::new(""), path).with_extension("json"));
    let fresh = std::fs::metadata(&cache)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(24 * 3600));
    if fresh
        && let Some(v) = std::fs::read(&cache)
            .ok()
            .and_then(|t| serde_json::from_slice(&t).ok())
    {
        return Ok(v);
    }
    let url = format!("https://www.steamgriddb.com/api/v2/{path}");
    let mut answer = agent()
        .get(&url)
        .header("Authorization", &format!("Bearer {key}"))
        .call()
        .map_err(why)?;
    let mut text = String::new();
    answer
        .body_mut()
        .as_reader()
        .take(4 << 20)
        .read_to_string(&mut text)
        .map_err(|e| format!("SteamGridDB's answer broke off: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("SteamGridDB sent bad JSON: {e}"))?;
    let _ = cache.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&cache, &text);
    Ok(v)
}

/// A path's part, escaped for a URL.
fn escaped(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// SteamGridDB's pictures for a game, as asked: by its Steam id when it has one, else by its name.
pub fn options(name: &str, steam_id: Option<&str>, wanted: &Ask) -> Result<Page> {
    let key = key().ok_or(NO_KEY)?;
    let get = |path: &str| ask(&key, path);
    let game = match steam_id {
        Some(id) => format!("steam/{id}"),
        None => {
            let found = get(&format!("search/autocomplete/{}", escaped(name)))?;
            let id = found["data"][0]["id"]
                .as_u64()
                .ok_or_else(|| format!("SteamGridDB knows no game called “{name}”."))?;
            format!("game/{id}")
        }
    };
    options::browse(&get, &game, wanted)
}

/// Picks a picture by hand: it stays, whatever comes later. An https address is fetched into the
/// art cache now; a local file is used where it is.
pub fn choose(conn: &Connection, game: i64, kind: &str, picture: &str) -> Result<()> {
    kind_ok(kind)?;
    if picture.starts_with("https://") {
        let file = crate::art::fetch(picture)?;
        crate::art::check_weight(&file)?;
    } else if !(std::path::Path::new(picture).is_absolute()
        && std::path::Path::new(picture).is_file())
    {
        return Err(format!(
            "{picture} is neither an https address nor a picture file here."
        ));
    }
    keep(conn, game, kind, picture, true)
}

/// Lets a kind of picture come from the sources again.
pub fn unchoose(conn: &Connection, game: i64, kind: &str) -> Result<()> {
    kind_ok(kind)?;
    conn.execute(
        "DELETE FROM art WHERE game = ?1 AND kind = ?2",
        params![game, kind],
    )
    .map_err(sql)?;
    Ok(())
}

fn keep(conn: &Connection, game: i64, kind: &str, picture: &str, chosen: bool) -> Result<()> {
    conn.execute(
        "INSERT INTO art (game, kind, value, chosen, at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (game, kind) DO UPDATE SET value = excluded.value, chosen = excluded.chosen,
         at = excluded.at",
        params![game, kind, picture, chosen, now()],
    )
    .map_err(sql)?;
    Ok(())
}

/// A game's pictures: kind → (picture, picked by hand).
pub type Pictures = HashMap<String, (String, bool)>;

/// Each game's pictures picked by hand or found.
pub fn all(conn: &Connection) -> rusqlite::Result<HashMap<i64, Pictures>> {
    let mut stmt = conn.prepare("SELECT game, kind, value, chosen FROM art")?;
    let mut out: HashMap<i64, Pictures> = HashMap::new();
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })? {
        let (game, kind, value, chosen) = row?;
        out.entry(game).or_default().insert(kind, (value, chosen));
    }
    Ok(out)
}

/// The picture to show of one kind: one picked by hand, else SteamGridDB's when it comes first for
/// that kind (`griddb_first`), else the store's.
pub fn pick(
    store: Option<String>,
    mine: Option<&(String, bool)>,
    griddb_first: bool,
) -> Option<String> {
    match mine {
        Some((p, true)) => Some(p.clone()),
        Some((p, false)) if griddb_first => Some(p.clone()),
        _ => store,
    }
}

/// A game's picture of a kind, as it's shown now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    /// Where it's from: "hand" (picked by hand), "steamgriddb" (its first one) or "store".
    pub from: &'static str,
    /// Its address or its file (`null`: there's none).
    pub picture: Option<String>,
}

/// Where a game's pictures come from now, kind by kind. `art`: as the library shows them.
pub fn shown(conn: &Connection, game: i64, art: &Art) -> Result<BTreeMap<&'static str, Shown>> {
    let mut mine = all(conn).map_err(sql)?.remove(&game).unwrap_or_default();
    let first = first_from_griddb();
    Ok(KINDS
        .into_iter()
        .map(|kind| {
            let of = |from, picture| Shown { from, picture };
            let shown = match mine.remove(kind) {
                Some((p, true)) => of("hand", Some(p)),
                Some((p, false)) if first.iter().any(|k| k == kind) => of("steamgriddb", Some(p)),
                _ => of(
                    "store",
                    match kind {
                        "cover" => art.cover.clone(),
                        "hero" => art.hero.clone(),
                        "logo" => art.logo.clone(),
                        _ => art.icon.clone(),
                    },
                ),
            };
            (kind, shown)
        })
        .collect())
}

/// What an update of the pictures did.
#[derive(Debug, Default, Serialize)]
pub struct Updated {
    pub found: usize,
    pub missing: usize,
    pub failed: usize,
}

/// Fetches SteamGridDB's first picture, for the kinds that come first from it, for every game that
/// has none picked by hand (and, with `only_missing`, none found before). `at` hears how far it is.
pub fn update(conn: &Connection, only_missing: bool, at: &dyn Fn(usize, usize)) -> Result<Updated> {
    let kinds = first_from_griddb();
    if kinds.is_empty() || key().is_none() {
        return Ok(Updated::default());
    }
    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.name,
                (SELECT store_id FROM entries e WHERE e.game = g.id AND e.store = 'steam')
             FROM games g WHERE NOT g.hidden ORDER BY g.name",
        )
        .map_err(sql)?;
    let games: Vec<(i64, String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let have = all(conn).map_err(sql)?;
    let mut out = Updated::default();
    for (i, (id, name, steam)) in games.iter().enumerate() {
        at(i, games.len());
        for kind in &kinds {
            match have.get(id).and_then(|k| k.get(kind)) {
                Some((_, true)) => continue,
                Some(_) if only_missing => continue,
                _ => {}
            }
            let wanted = Ask {
                kind: kind.clone(),
                ..Ask::default()
            };
            match options(name, steam.as_deref(), &wanted) {
                Ok(found) => match found.pictures.first() {
                    Some(p) if crate::art::fetch(&p.url).is_ok() => {
                        keep(conn, *id, kind, &p.url, false)?;
                        out.found += 1;
                    }
                    Some(_) => out.failed += 1,
                    None => out.missing += 1,
                },
                Err(e) if stops_all(&e) => return Err(e),
                Err(_) => out.failed += 1,
            }
            // SteamGridDB asks to be gentle
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    at(games.len(), games.len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_stops_an_update() {
        assert!(stops_all(BAD_KEY) && stops_all(NO_KEY) && stops_all(TOO_MANY));
        assert!(!stops_all(
            "SteamGridDB knows no game called “The Secret of Monkey Island”."
        ));
        assert!(!stops_all(&why(ureq::Error::ConnectionFailed)));
    }

    #[test]
    fn what_went_wrong_is_said_plainly() {
        let said = |n| why(ureq::Error::StatusCode(n));
        assert_eq!(said(401), BAD_KEY);
        assert_eq!(said(404), "SteamGridDB doesn't know this game.");
        assert_eq!(said(429), TOO_MANY);
        assert_eq!(
            said(503),
            "SteamGridDB isn't working right now (error 503)."
        );
        assert_eq!(said(400), "SteamGridDB refused the request (error 400).");
        assert!(why(ureq::Error::ConnectionFailed).starts_with("Can't reach SteamGridDB: "));
        // the window's button to the key's setting looks for these words
        for e in [BAD_KEY, NO_KEY] {
            assert!(e.contains("SteamGridDB key"), "{e}");
        }
    }

    #[test]
    fn a_name_is_escaped_for_an_address() {
        assert_eq!(
            escaped("Alone in the Dark: 3"),
            "Alone%20in%20the%20Dark%3A%203"
        );
        assert!(kind_ok("banner").is_err());
    }

    #[test]
    fn a_picture_picked_by_hand_stays() {
        let store = Some("store.jpg".to_string());
        let found = ("griddb.png".to_string(), false);
        let mine = ("mine.png".to_string(), true);
        assert_eq!(
            pick(store.clone(), Some(&mine), false).as_deref(),
            Some("mine.png")
        );
        assert_eq!(
            pick(store.clone(), Some(&mine), true).as_deref(),
            Some("mine.png")
        );
        assert_eq!(
            pick(store.clone(), Some(&found), true).as_deref(),
            Some("griddb.png")
        );
        assert_eq!(
            pick(store.clone(), Some(&found), false).as_deref(),
            Some("store.jpg")
        );
        assert_eq!(pick(store, None, true).as_deref(), Some("store.jpg"));
    }

    #[test]
    fn choices_are_kept_and_given_back() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&d.path().join("lib.db")).unwrap();
        conn.execute(
            "INSERT INTO games (id, name, added) VALUES (7, 'Doom', 0)",
            [],
        )
        .unwrap();
        let picture = d.path().join("doom.png");
        std::fs::write(&picture, b"png").unwrap();
        let p = picture.display().to_string();
        assert!(choose(&conn, 7, "banner", &p).is_err());
        assert!(
            choose(&conn, 7, "cover", "doom.png").is_err(),
            "not a full path"
        );
        choose(&conn, 7, "cover", &p).unwrap();
        keep(&conn, 7, "hero", "https://x/h.png", false).unwrap();
        let mine = all(&conn).unwrap();
        assert_eq!(mine[&7]["cover"], (p.clone(), true));
        assert_eq!(mine[&7]["hero"], ("https://x/h.png".to_string(), false));
        let art = Art {
            icon: Some("/store/icon.png".into()),
            ..Art::default()
        };
        let now = shown(&conn, 7, &art).unwrap();
        assert_eq!(
            (now["cover"].from, &now["cover"].picture),
            ("hand", &Some(p.clone()))
        );
        assert_eq!(now["icon"].from, "store");
        assert_eq!(now["icon"].picture.as_deref(), Some("/store/icon.png"));
        assert_eq!((now["logo"].from, &now["logo"].picture), ("store", &None));
        unchoose(&conn, 7, "cover").unwrap();
        assert!(!all(&conn).unwrap()[&7].contains_key("cover"));
        // the game goes, so do its pictures
        conn.execute("DELETE FROM games WHERE id = 7", []).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }
}
