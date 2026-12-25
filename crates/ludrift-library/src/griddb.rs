//! Pictures of your own choosing (SPEC.md section 17): for each game and each kind of picture (cover,
//! background, logo, icon), one picked by hand stays, or none does, whatever the stores or an update
//! bring. And SteamGridDB, with your own key: its pictures to choose from, and, for the kinds you say,
//! as the first source, the stores' after it.
//!
//! What's picked or found is in the library's `art` table ([`Kept`]); the pictures themselves in the
//! art cache, as the stores' web art. Which one shows is [`pick`]'s to say, for everyone. What no
//! store has is looked for by [`crate::elsewhere`].

mod options;

pub use options::{Answer, Ask, Page, Picture, best};

use crate::db::now;
use ludrift_core::prefs::Prefs;
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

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

/// It has no such game.
const UNKNOWN: &str = "SteamGridDB doesn't know this game.";

/// An error that would be the same for every game: no use going on.
pub fn stops_all(e: &str) -> bool {
    [BAD_KEY, NO_KEY, TOO_MANY].contains(&e)
}

/// Why SteamGridDB gave no answer.
fn why(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => BAD_KEY.into(),
        ureq::Error::StatusCode(404) => UNKNOWN.into(),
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

/// What Settings says about where pictures come from.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    /// The kinds SteamGridDB comes first for: only with a key.
    pub first: Vec<String>,
    /// What no store has comes from elsewhere.
    pub elsewhere: bool,
}

impl Rules {
    pub fn now() -> Rules {
        let prefs = Prefs::load();
        Rules {
            first: match key() {
                Some(_) => prefs.art_from_steamgriddb,
                None => Vec::new(),
            },
            elsewhere: !prefs.art_only_from_stores,
        }
    }
}

/// Between the starts of two requests to SteamGridDB, which asks to be gentle.
const PAUSE: Duration = Duration::from_millis(250);

/// Waits for this program's turn to ask SteamGridDB.
fn turn() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(rest) = last.and_then(|at| PAUSE.checked_sub(at.elapsed())) {
        std::thread::sleep(rest);
    }
    *last = Some(Instant::now());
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
    turn();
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

/// SteamGridDB's pictures of a kind for a game, the best to show unasked first: of the game with
/// this Steam id, else of the one with exactly this name (its search gives others too).
pub fn best_for(name: &str, steam_id: Option<&str>, kind: &str) -> Result<Vec<String>> {
    let key = key().ok_or(NO_KEY)?;
    best_with(&|path| ask(&key, path), name, steam_id, kind)
}

fn best_with(
    get: &options::Get<'_>,
    name: &str,
    steam_id: Option<&str>,
    kind: &str,
) -> Result<Vec<String>> {
    let wanted = Ask {
        kind: kind.into(),
        ..Ask::default()
    };
    // (one it doesn't have is no trouble)
    let of = |game: &str| match options::browse(get, game, &wanted) {
        Ok(page) => Ok(Some(best(kind, page.pictures))),
        Err(e) if e == UNKNOWN => Ok(None),
        Err(e) => Err(e),
    };
    if let Some(id) = steam_id
        && let Some(found) = of(&format!("steam/{id}"))?
    {
        return Ok(found);
    }
    let found = match get(&format!("search/autocomplete/{}", escaped(name))) {
        Err(e) if e == UNKNOWN => return Ok(Vec::new()),
        found => found?,
    };
    let same = crate::db::match_key(name);
    let id = found["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|g| {
            let called = g["name"].as_str()?;
            (!same.is_empty() && crate::db::match_key(called) == same).then(|| g["id"].as_u64())?
        });
    match id {
        Some(id) => Ok(of(&format!("game/{id}"))?.unwrap_or_default()),
        None => Ok(Vec::new()),
    }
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
    keep(conn, game, kind, Role::Hand, Some(picture), None)
}

/// Shows none of a kind: that stays too, whatever comes later.
pub fn clear(conn: &Connection, game: i64, kind: &str) -> Result<()> {
    kind_ok(kind)?;
    keep(conn, game, kind, Role::Hand, None, None)
}

/// Lets a kind of picture come from the sources again.
pub fn unchoose(conn: &Connection, game: i64, kind: &str) -> Result<()> {
    kind_ok(kind)?;
    conn.execute(
        "DELETE FROM art_by_role WHERE game = ?1 AND kind = ?2 AND role = 'hand'",
        params![game, kind],
    )
    .map_err(sql)?;
    Ok(())
}

/// What a picture in the `art` table is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Picked by hand.
    Hand,
    /// SteamGridDB's, for a kind it comes first for.
    First,
    /// In place of one no store has.
    Spare,
}

impl Role {
    fn key(self) -> &'static str {
        match self {
            Role::Hand => "hand",
            Role::First => "first",
            Role::Spare => "spare",
        }
    }
}

/// Keeps a game's picture of a kind (`None`: there's none), in place of the last one there for the
/// same; `source`: where it was found.
pub fn keep(
    conn: &Connection,
    game: i64,
    kind: &str,
    role: Role,
    picture: Option<&str>,
    source: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO art_by_role (game, kind, role, value, source, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (game, kind, role) DO UPDATE SET value = excluded.value,
         source = excluded.source, at = excluded.at",
        params![game, kind, role.key(), picture, source, now()],
    )
    .map_err(sql)?;
    Ok(())
}

/// What the library keeps of a game's picture of a kind, beside the stores' own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// Picked by hand (`Some(None)`: none is to show).
    pub hand: Option<Option<String>>,
    /// SteamGridDB's, for a kind it comes first for.
    pub first: Option<String>,
    pub spare: Option<Spare>,
}

/// A picture looked for elsewhere, the stores having none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spare {
    /// `None`: nobody had it.
    pub picture: Option<String>,
    /// Where it's from: "steam" or "steamgriddb"; of none, the last one asked.
    pub source: String,
    /// When it was looked for.
    pub at: i64,
}

/// A game's pictures by kind.
pub type Pictures = HashMap<String, Kept>;

/// Each game's pictures picked by hand or found.
pub fn all(conn: &Connection) -> rusqlite::Result<HashMap<i64, Pictures>> {
    let mut stmt = conn.prepare("SELECT game, kind, role, value, source, at FROM art_by_role")?;
    let mut out: HashMap<i64, Pictures> = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        // (an empty one is none, whoever wrote it)
        let picture = r.get::<_, Option<String>>(3)?.filter(|p| !p.is_empty());
        let kept = out.entry(r.get(0)?).or_default();
        let kept = kept.entry(r.get(1)?).or_default();
        match r.get::<_, String>(2)?.as_str() {
            "hand" => kept.hand = Some(picture),
            "first" => kept.first = picture,
            _ => {
                kept.spare = Some(Spare {
                    picture,
                    source: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    at: r.get(5)?,
                })
            }
        }
    }
    Ok(out)
}

/// A game's picture of a kind, as it's shown now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    /// Where it's from: "hand" (picked by hand), "none" (none is to show, said by hand),
    /// "steamgriddb", "steam" or "store".
    pub from: String,
    /// Its address or its file (`null`: there's none).
    pub picture: Option<String>,
    /// The store it's from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
    /// It was found elsewhere: the game's stores have none.
    pub spare: bool,
}

/// The picture to show of one kind: one picked by hand (or none), else SteamGridDB's when it comes
/// first for that kind, else a store's (`stores`: each one's, the preferred first), else one found
/// elsewhere. An address that was found to give nothing is no picture.
pub fn pick(
    kind: &str,
    stores: impl IntoIterator<Item = (String, String)>,
    kept: Option<&Kept>,
    rules: &Rules,
) -> Shown {
    let shown = |from: &str, picture: Option<&String>| Shown {
        from: from.into(),
        picture: picture.cloned(),
        store: None,
        spare: false,
    };
    let there = |p: &&String| !crate::art::gone(p);
    if let Some(hand) = kept.and_then(|k| k.hand.as_ref()) {
        return shown(if hand.is_some() { "hand" } else { "none" }, hand.as_ref());
    }
    if let Some(first) = kept.and_then(|k| k.first.as_ref()).filter(there)
        && rules.first.iter().any(|k| k == kind)
    {
        return shown("steamgriddb", Some(first));
    }
    if let Some((store, p)) = stores.into_iter().find(|(_, p)| there(&p)) {
        return Shown {
            store: Some(store),
            ..shown("store", Some(&p))
        };
    }
    let spare = kept.and_then(|k| k.spare.as_ref());
    match spare.map(|s| (s, s.picture.as_ref().filter(there))) {
        Some((s, Some(p))) if rules.elsewhere => Shown {
            spare: true,
            ..shown(&s.source, Some(p))
        },
        _ => shown("store", None),
    }
}

/// What an update of the pictures did.
#[derive(Debug, Default, Serialize)]
pub struct Updated {
    pub found: usize,
    pub missing: usize,
    pub failed: usize,
}

/// Fetches SteamGridDB's best picture, for the kinds that come first from it, for every game that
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
            let kept = have.get(id).and_then(|k| k.get(kind));
            if kept.is_some_and(|k| k.hand.is_some() || (only_missing && k.first.is_some())) {
                continue;
            }
            match best_for(name, steam.as_deref(), kind) {
                Ok(found) => match found.first() {
                    Some(url) if crate::art::fetch(url).is_ok() => {
                        keep(conn, *id, kind, Role::First, Some(url), Some("steamgriddb"))?;
                        out.found += 1;
                    }
                    Some(_) => out.failed += 1,
                    None => out.missing += 1,
                },
                Err(e) if stops_all(&e) => return Err(e),
                Err(_) => out.failed += 1,
            }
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

    fn found(picture: Option<&str>, source: &str) -> Option<Spare> {
        Some(Spare {
            picture: picture.map(Into::into),
            source: source.into(),
            at: 1,
        })
    }

    #[test]
    fn each_source_has_its_turn() {
        let two = || {
            [("epic", "epic.jpg"), ("steam", "steam.jpg")]
                .map(|(s, p)| (s.to_string(), p.to_string()))
        };
        let none = || Vec::<(String, String)>::new();
        let rules = Rules {
            first: vec!["cover".into()],
            elsewhere: true,
        };
        let mut kept = Kept {
            hand: Some(Some("mine.png".into())),
            first: Some("griddb.png".into()),
            spare: found(Some("found.png"), "steam"),
        };
        let of = |kind: &str, stores: Vec<(String, String)>, kept: &Kept, rules: &Rules| {
            let s = pick(kind, stores, Some(kept), rules);
            let from = s.store.clone().unwrap_or(s.from.clone());
            (from, s.picture.unwrap_or_default(), s.spare)
        };
        let is = |from: &str, p: &str, spare| (from.to_string(), p.to_string(), spare);
        assert_eq!(
            of("cover", two().into(), &kept, &rules),
            is("hand", "mine.png", false)
        );
        // none by hand is none, whatever there is
        kept.hand = Some(None);
        assert_eq!(
            of("cover", two().into(), &kept, &rules),
            is("none", "", false)
        );
        kept.hand = None;
        assert_eq!(
            of("cover", two().into(), &kept, &rules),
            is("steamgriddb", "griddb.png", false)
        );
        // it doesn't come first for this kind: the preferred store's, then what was found
        assert_eq!(
            of("logo", two().into(), &kept, &rules),
            is("epic", "epic.jpg", false)
        );
        assert_eq!(
            of("logo", none(), &kept, &rules),
            is("steam", "found.png", true)
        );
        // the setting turned off hides it, and forgets nothing
        let only_stores = Rules::default();
        assert_eq!(
            of("logo", none(), &kept, &only_stores),
            is("store", "", false)
        );
        kept.spare = found(None, "steamgriddb");
        assert_eq!(of("logo", none(), &kept, &rules), is("store", "", false));
        assert_eq!(pick("logo", none(), None, &rules).picture, None);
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
        assert!(clear(&conn, 7, "banner").is_err());
        assert!(
            choose(&conn, 7, "cover", "doom.png").is_err(),
            "not a full path"
        );
        let spare = Some("https://x/c.png");
        keep(&conn, 7, "cover", Role::Spare, spare, Some("steam")).unwrap();
        choose(&conn, 7, "cover", &p).unwrap();
        keep(&conn, 7, "hero", Role::First, Some("https://x/h.png"), None).unwrap();
        let cover = || all(&conn).unwrap()[&7]["cover"].clone();
        assert_eq!(cover().hand, Some(Some(p)));
        assert_eq!(
            all(&conn).unwrap()[&7]["hero"].first.as_deref(),
            Some("https://x/h.png")
        );
        clear(&conn, 7, "cover").unwrap();
        assert_eq!(cover().hand, Some(None));
        // taken back, what was found is still there
        unchoose(&conn, 7, "cover").unwrap();
        assert_eq!(cover().hand, None);
        assert_eq!(cover().spare.unwrap().picture.as_deref(), spare);
        // the game goes, so do its pictures
        conn.execute("DELETE FROM games WHERE id = 7", []).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }

    #[test]
    fn the_best_picture_is_of_the_same_game() {
        let icon = |id: u64| {
            serde_json::json!({ "success": true, "total": 1, "data": [{ "id": id, "style": "official",
                "url": format!("https://cdn2.steamgriddb.com/icon/{id}.png"), "width": 256, "height": 256 }] })
        };
        let get = |path: &str| -> Result<serde_json::Value> {
            match path.split('?').next().unwrap() {
                "icons/steam/220" => Ok(icon(1)),
                "icons/game/8" => Ok(icon(8)),
                "search/autocomplete/Syberia" => Ok(serde_json::json!({ "data": [
                    { "id": 7, "name": "Syberia II" }, { "id": 8, "name": "Syberia™" }] })),
                "search/autocomplete/Alone" => Ok(serde_json::json!({ "data": [
                    { "id": 9, "name": "Alone in the Dark" }] })),
                _ => Err(UNKNOWN.into()),
            }
        };
        let of = |name: &str, steam: Option<&str>| best_with(&get, name, steam, "icon").unwrap();
        assert_eq!(
            of("Half-Life 2", Some("220")),
            ["https://cdn2.steamgriddb.com/icon/1.png"]
        );
        assert_eq!(
            of("Syberia", None),
            ["https://cdn2.steamgriddb.com/icon/8.png"]
        );
        // it doesn't know the Steam id: by its name
        assert_eq!(
            of("Syberia", Some("46500")),
            ["https://cdn2.steamgriddb.com/icon/8.png"]
        );
        assert!(of("Alone", None).is_empty(), "another game");
        assert!(of("Nobody knows it", None).is_empty());
        let no = |_: &str| -> Result<serde_json::Value> { Err(BAD_KEY.into()) };
        assert_eq!(
            best_with(&no, "Syberia", None, "icon").unwrap_err(),
            BAD_KEY
        );
    }
}
