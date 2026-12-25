//! Your library on several computers, through a folder that a sync program keeps the same on each
//! (Syncthing, Nextcloud…: SPEC.md section 16). Only what merges goes there, never the database:
//!
//! - What you say about games and collections (status, rating, notes, favourite, hidden, the store a
//!   game starts from, the totals you edited, where its logo sits; collections and what's in them):
//!   each change with its time, the newest wins.
//! - Play sessions Ludrift recorded, as you edited them: each computer's own, so the playtime adds up.
//! - Games' settings files: the newest copy wins.
//!
//! Each computer writes only its own file, `<folder>/Ludrift/computers/<id>.json`, and reads the
//! others': two computers never write the same file, so the sync program never has two versions of
//! one to choose between. Settings files are the exception: written only when this computer's copy
//! is newer.

use crate::db::now;
use ludrift_core::prefs::Prefs;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

fn sql(e: rusqlite::Error) -> String {
    format!("the library database: {e}")
}

/// The game fields that are synced, as `changes` names them, and the column of each.
const FIELDS: [(&str, &str); 9] = [
    ("status", "status"),
    ("score", "rating"),
    ("notes", "notes"),
    ("favorite", "favorite"),
    ("hidden", "hidden"),
    ("preferred_store", "preferred_store"),
    ("played", "played"),
    ("logo_place", "logo_place"),
    ("name_with_logo", "name_with_logo"),
];

/// A change as an older Ludrift wrote it, in today's words: a `rating` was 0 to 10, a `score` is out
/// of 100.
fn in_todays_words(c: &Change) -> Change {
    let mut c = c.clone();
    if c.field == "rating" {
        c.field = "score".into();
        let tens = c.value.as_deref().and_then(|v| v.parse::<u8>().ok());
        c.value = tens.map(|n| (n.min(10) * 10).to_string());
    }
    c
}

/// The time of what a library already said when it first synced: older than any change made
/// anywhere since, which wins over it.
const SEED: i64 = 1;

/// A name as keys hold it: any capital in any alphabet, and spaces around, don't count.
fn fold(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Every key of a game, each a way other computers may know it: its store copies (`steam:268910`,
/// `gog:1207658924`), and for a game of your own its name (`custom:doom`). The first is the one its
/// sessions go by: the same on every computer that has the same copies.
pub fn keys_of(conn: &Connection, game: i64) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare(
            "SELECT e.store, e.store_id, g.name FROM entries e JOIN games g ON g.id = e.game
             WHERE e.game = ?1",
        )
        .map_err(sql)?;
    let mut copies: Vec<(String, String, String)> = stmt
        .query_map([game], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let rank = |s: &str| match s {
        "steam" => 0,
        "gog" => 1,
        "epic" => 2,
        "custom" => 9,
        _ => 5,
    };
    copies.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then(a.1.cmp(&b.1)));
    let mut keys: Vec<String> = Vec::new();
    for (store, id, name) in copies {
        let key = key_for(&store, &id, &name);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        return Err(format!("game #{game} has no store copy"));
    }
    Ok(keys)
}

/// A game's first key ([`keys_of`]).
pub fn key_of(conn: &Connection, game: i64) -> Result<String> {
    Ok(keys_of(conn, game)?.remove(0))
}

fn key_for(store: &str, id: &str, name: &str) -> String {
    if store == "custom" {
        format!("custom:{}", fold(name))
    } else {
        format!("{store}:{id}")
    }
}

/// Every key this library has, and its game.
fn index(conn: &Connection) -> Result<HashMap<String, i64>> {
    let mut stmt = conn
        .prepare("SELECT e.game, e.store, e.store_id, g.name FROM entries e JOIN games g ON g.id = e.game")
        .map_err(sql)?;
    let rows: Vec<(i64, String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows
        .into_iter()
        .map(|(game, store, id, name)| (key_for(&store, &id, &name), game))
        .collect())
}

/// The game a key names here, when this library has it.
#[cfg(test)]
fn game_of(conn: &Connection, key: &str) -> Result<Option<i64>> {
    Ok(index(conn)?.get(key).copied())
}

/// This library's collections, by their name as keys hold it.
fn collections_index(conn: &Connection) -> Result<HashMap<String, i64>> {
    let mut stmt = conn
        .prepare("SELECT id, name FROM collections")
        .map_err(sql)?;
    let rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows.into_iter().map(|(id, n)| (fold(&n), id)).collect())
}

/// Puts a change in as it is.
fn put(conn: &Connection, key: &str, field: &str, value: Option<&str>, at: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO changes (key, field, value, at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (key, field) DO UPDATE SET value = excluded.value, at = excluded.at",
        params![key, field, value, at],
    )
    .map_err(sql)?;
    Ok(())
}

/// The time a change of yours goes by: now, or just after the newest one already there for these
/// keys, so a computer whose clock is behind still has its own new change win.
fn stamp(conn: &Connection, keys: &[String], field: &str) -> Result<i64> {
    let mut at = now();
    for key in keys {
        let known: Option<i64> = conn
            .query_row(
                "SELECT at FROM changes WHERE key = ?1 AND field = ?2",
                [key, field],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        if let Some(t) = known {
            at = at.max(t + 1);
        }
    }
    Ok(at)
}

/// Notes a change of yours, for the other computers (and so a change of theirs made before it
/// doesn't undo it).
pub fn note(conn: &Connection, key: &str, field: &str, value: Option<&str>) -> Result<()> {
    note_all(conn, &[key.to_string()], field, value)
}

/// [`note`], under each of these keys (a game's, or its place in a collection under each of its).
pub fn note_all(
    conn: &Connection,
    keys: &[String],
    field: &str,
    value: Option<&str>,
) -> Result<()> {
    let at = stamp(conn, keys, field)?;
    for key in keys {
        put(conn, key, field, value, at)?;
    }
    Ok(())
}

/// A game's field (one of [`FIELDS`]) as it is now in the database.
fn field_value(conn: &Connection, game: i64, field: &str) -> Result<Option<Option<String>>> {
    let Some((_, column)) = FIELDS.iter().find(|(f, _)| *f == field) else {
        return Ok(None);
    };
    conn.query_row(
        &format!("SELECT CAST({column} AS TEXT) FROM games WHERE id = ?1"),
        [game],
        |r| r.get(0),
    )
    .map(Some)
    .map_err(sql)
}

/// Notes a change of a game's field (one of [`FIELDS`]), as it is now in the database.
pub fn note_game(conn: &Connection, game: i64, field: &str) -> Result<()> {
    let Some(value) = field_value(conn, game, field)? else {
        return Ok(());
    };
    note_all(conn, &keys_of(conn, game)?, field, value.as_deref())
}

/// A collection's key.
pub fn collection_key(name: &str) -> String {
    format!("collection:{}", fold(name))
}

/// A game's place in a collection: its keys, one per key of the game.
pub fn member_keys(conn: &Connection, collection: &str, game: i64) -> Result<Vec<String>> {
    Ok(keys_of(conn, game)?
        .into_iter()
        .map(|k| format!("member:{}|{k}", fold(collection)))
        .collect())
}

/// Notes every game of a collection as out of it (it was deleted): one made again with its name
/// starts empty, here and on the other computers.
pub fn note_emptied(conn: &Connection, collection: &str) -> Result<()> {
    let prefix = format!("member:{}|", fold(collection));
    let mut stmt = conn
        .prepare("SELECT key FROM changes WHERE field = 'in' AND value = '1'")
        .map_err(sql)?;
    let keys: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .filter(|k: &String| k.starts_with(&prefix))
        .collect();
    for key in keys {
        note(conn, &key, "in", Some("0"))?;
    }
    Ok(())
}

/// One change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub field: String,
    pub value: Option<String>,
    pub at: i64,
}

/// A play session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// The game's first key; `also`, its others (a computer with other store copies finds it by one).
    pub game: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    pub started: i64,
    pub ended: i64,
}

/// What one computer writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// Counted up when the format changes in a way older Ludrifts can't read.
    pub format: u32,
    pub id: String,
    /// Its name, for people.
    pub name: String,
    pub written: i64,
    pub changes: Vec<Change>,
    pub sessions: Vec<Session>,
}

const FORMAT: u32 = 1;

/// This computer's id for Ludrift: made once, kept in Ludrift's data folder with the system's own
/// id. A data folder copied to another computer (the system's id differs) gets a new one there: two
/// computers with one id would write one file and never read each other.
pub fn computer_id() -> String {
    let file = ludrift_core::dirs::data().join("computer-id");
    let system = std::fs::read_to_string("/etc/machine-id")
        .map(|m| m.trim().to_string())
        .unwrap_or_default();
    if let Some(id) = kept_id(&std::fs::read_to_string(&file).unwrap_or_default(), &system) {
        if !system.is_empty() {
            let _ = std::fs::write(&file, format!("{id}\n{system}\n"));
        }
        return id;
    }
    let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .map(|u| u.trim().replace('-', ""))
        .unwrap_or_else(|_| format!("{:x}", now()));
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&file, format!("{id}\n{system}\n"));
    id
}

/// The id a `computer-id` file keeps, when it was made on this system (or says nothing of where).
fn kept_id(text: &str, system: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim);
    let id = lines.next().filter(|l| !l.is_empty())?;
    match lines.next().filter(|l| !l.is_empty()) {
        Some(made_on) if !system.is_empty() && made_on != system => None,
        _ => Some(id.to_string()),
    }
}

fn computer_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_string())
        .unwrap_or_default()
}

/// Notes what this library says, as the first time it syncs, under every key it has: dated
/// [`SEED`], so what any computer changed since wins over it, and what only it says comes in
/// elsewhere. A change already noted (made here before syncing) keeps its own time.
fn first_time(conn: &Connection) -> Result<()> {
    let seeded: Option<i64> = conn
        .query_row(
            "SELECT at FROM changes WHERE key = 'sync' AND field = 'started'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    if seeded.is_some() {
        return Ok(());
    }
    let seed = |key: &str, field: &str, value: Option<&str>| -> Result<()> {
        conn.execute(
            "INSERT OR IGNORE INTO changes (key, field, value, at) VALUES (?1, ?2, ?3, ?4)",
            params![key, field, value, SEED],
        )
        .map(|_| ())
        .map_err(sql)
    };
    let mut games = conn
        .prepare(
            "SELECT id, status != 'not-played', rating IS NOT NULL, notes != '', favorite, hidden,
                    preferred_store IS NOT NULL, played IS NOT NULL, logo_place IS NOT NULL,
                    name_with_logo IS NOT NULL
             FROM games WHERE status != 'not-played' OR rating IS NOT NULL
             OR notes != '' OR favorite OR hidden OR preferred_store IS NOT NULL
             OR played IS NOT NULL OR logo_place IS NOT NULL OR name_with_logo IS NOT NULL",
        )
        .map_err(sql)?;
    let said: Vec<(i64, [bool; 9])> = games
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                [
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ],
            ))
        })
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    for (id, set) in said {
        let Ok(keys) = keys_of(conn, id) else {
            continue;
        };
        for ((field, _), on) in FIELDS.iter().zip(set) {
            if !on {
                continue;
            }
            let value = field_value(conn, id, field)?.flatten();
            for key in &keys {
                seed(key, field, value.as_deref())?;
            }
        }
    }
    let mut stmt = conn
        .prepare("SELECT id, name, rules FROM collections")
        .map_err(sql)?;
    let collections: Vec<(i64, String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    for (id, name, rules) in collections {
        let key = collection_key(&name);
        seed(&key, "name", Some(&name))?;
        seed(&key, "rules", rules.as_deref())?;
        seed(&key, "deleted", Some("0"))?;
        let mut members = conn
            .prepare("SELECT game FROM collection_games WHERE collection = ?1")
            .map_err(sql)?;
        let games: Vec<i64> = members
            .query_map([id], |r| r.get(0))
            .map_err(sql)?
            .filter_map(|r| r.ok())
            .collect();
        for g in games {
            for k in member_keys(conn, &name, g).unwrap_or_default() {
                seed(&k, "in", Some("1"))?;
            }
        }
    }
    put(conn, "sync", "started", None, now())
}

/// What this computer (id and name) has to say: its changes, and its own play sessions.
fn ours(conn: &Connection, (id, name): (&str, &str)) -> Result<Computer> {
    let mut stmt = conn
        .prepare("SELECT key, field, value, at FROM changes WHERE key != 'sync'")
        .map_err(sql)?;
    let changes = stmt
        .query_map([], |r| {
            Ok(Change {
                key: r.get(0)?,
                field: r.get(1)?,
                value: r.get(2)?,
                at: r.get(3)?,
            })
        })
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let mut stmt = conn
        .prepare(
            "SELECT game, started, ended FROM sessions WHERE ended IS NOT NULL AND NOT removed",
        )
        .map_err(sql)?;
    let rows: Vec<(i64, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let mut keys: HashMap<i64, Option<Vec<String>>> = HashMap::new();
    let mut sessions = Vec::new();
    for (game, started, ended) in rows {
        let found = keys
            .entry(game)
            .or_insert_with(|| keys_of(conn, game).ok())
            .clone();
        if let Some(mut found) = found {
            let first = found.remove(0);
            sessions.push(Session {
                game: first,
                also: found,
                started,
                ended,
            });
        }
    }
    Ok(Computer {
        format: FORMAT,
        id: id.into(),
        name: name.into(),
        written: now(),
        changes,
        sessions,
    })
}

/// Notes written here before the first sync, and another computer's for the same game: both kept,
/// theirs first (one already holding the other is taken as it is).
fn both_notes(theirs: &str, mine: &str) -> String {
    if theirs.contains(mine) {
        theirs.to_string()
    } else if mine.contains(theirs) {
        mine.to_string()
    } else {
        format!("{theirs}\n\n{mine}")
    }
}

/// Takes in another computer's changes that are newer than ours, and its sessions. Of two changes
/// with the same time, the greater value wins, the same on every computer.
fn take(conn: &Connection, other: &Computer, index: &HashMap<String, i64>) -> Result<usize> {
    let mut taken = 0;
    for c in &other.changes {
        if c.key == "sync" {
            continue;
        }
        let c = &in_todays_words(c);
        let ours: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT at, value FROM changes WHERE key = ?1 AND field = ?2",
                [&c.key, &c.field],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql)?;
        // notes you wrote here before the first sync are never lost to another computer's
        if c.field == "notes"
            && let Some((SEED, Some(mine))) = &ours
            && let Some(theirs) = &c.value
            && !mine.is_empty()
            && !theirs.is_empty()
            && mine != theirs
        {
            let both = both_notes(theirs, mine);
            put(conn, &c.key, "notes", Some(&both), now().max(c.at + 1))?;
            taken += 1;
            continue;
        }
        if ours.is_some_and(|(at, value)| (at, value) >= (c.at, c.value.clone())) {
            continue;
        }
        // another computer's first notes, once here, aren't this computer's own any more
        let at = if c.field == "notes" && c.at == SEED {
            SEED + 1
        } else {
            c.at
        };
        put(conn, &c.key, &c.field, c.value.as_deref(), at)?;
        taken += 1;
    }
    conn.execute(
        "DELETE FROM remote_sessions WHERE computer = ?1",
        [&other.id],
    )
    .map_err(sql)?;
    for s in &other.sessions {
        let local = std::iter::once(&s.game)
            .chain(&s.also)
            .find_map(|k| index.get(k))
            .copied();
        conn.execute(
            "INSERT OR IGNORE INTO remote_sessions (computer, game, started, ended, local)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![other.id, s.game, s.started, s.ended, local],
        )
        .map_err(sql)?;
    }
    Ok(taken)
}

/// The collection and the game a `member:` key names here: the name of a collection or a game of
/// your own can hold a `|` too, so each place it could split at is tried.
fn member_of<'a>(
    rest: &'a str,
    collections: &HashMap<String, i64>,
    index: &HashMap<String, i64>,
) -> Option<(&'a str, i64, i64)> {
    rest.match_indices('|').find_map(|(i, _)| {
        let (name, game) = (&rest[..i], &rest[i + 1..]);
        Some((name, *collections.get(name)?, *index.get(game)?))
    })
}

/// Makes the library say what the changes say, for the games and collections it has (changes for a
/// game it doesn't have wait until it comes): of a game's keys, the newest change of each field,
/// which then goes under all its keys, for computers that know the game by another.
fn apply(conn: &Connection) -> Result<()> {
    let mut stmt = conn
        .prepare("SELECT key, field, value, at FROM changes WHERE key != 'sync'")
        .map_err(sql)?;
    let all: Vec<(String, String, Option<String>, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    // collections first, then what's in them
    let mut collections = collections_index(conn)?;
    let mut said: BTreeMap<&str, HashMap<&str, Option<&str>>> = BTreeMap::new();
    for (key, field, value, _) in &all {
        if let Some(name) = key.strip_prefix("collection:") {
            said.entry(name)
                .or_default()
                .insert(field.as_str(), value.as_deref());
        }
    }
    for (name, fields) in said {
        match (
            fields.get("deleted").copied().flatten(),
            collections.get(name),
        ) {
            (Some("1"), Some(&id)) => {
                conn.execute("DELETE FROM collections WHERE id = ?1", [id])
                    .map_err(sql)?;
                collections.remove(name);
            }
            (Some("0"), None) => {
                let shown = fields.get("name").copied().flatten().unwrap_or(name);
                let rules = fields.get("rules").copied().flatten();
                conn.execute(
                    "INSERT OR IGNORE INTO collections (name, rules) VALUES (?1, ?2)",
                    params![shown, rules],
                )
                .map_err(sql)?;
                collections = collections_index(conn)?;
            }
            _ => {}
        }
        if let (Some(rules), Some(&id)) = (fields.get("rules"), collections.get(name)) {
            conn.execute(
                "UPDATE collections SET rules = ?1 WHERE id = ?2",
                params![rules, id],
            )
            .map_err(sql)?;
        }
    }
    let index = index(conn)?;
    let mut keys: HashMap<i64, Vec<&str>> = HashMap::new();
    for (key, game) in &index {
        keys.entry(*game).or_default().push(key);
    }
    type Newest<'a> = (i64, Option<&'a str>);
    let newer = |slot: Option<Newest<'_>>, at: i64, value: Option<&str>| {
        slot.is_none_or(|(t, v)| (t, v) < (at, value))
    };
    // the games' fields
    let mut fields: BTreeMap<(i64, &str), Newest> = BTreeMap::new();
    // what's in collections: (collection, game) → the newest, and the collection's name in keys
    let mut members: BTreeMap<(i64, i64), (Newest, &str)> = BTreeMap::new();
    for (key, field, value, at) in &all {
        if let Some(rest) = key.strip_prefix("member:") {
            let Some((name, c, g)) = member_of(rest, &collections, &index) else {
                continue;
            };
            if newer(members.get(&(c, g)).map(|(n, _)| *n), *at, value.as_deref()) {
                members.insert((c, g), ((*at, value.as_deref()), name));
            }
        } else if !key.starts_with("collection:")
            && FIELDS.iter().any(|(f, _)| f == field)
            && let Some(&g) = index.get(key)
            && newer(
                fields.get(&(g, field.as_str())).copied(),
                *at,
                value.as_deref(),
            )
        {
            fields.insert((g, field.as_str()), (*at, value.as_deref()));
        }
    }
    for ((game, field), (at, value)) in fields {
        let Some((_, column)) = FIELDS.iter().find(|(f, _)| *f == field) else {
            continue;
        };
        conn.execute(
            &format!("UPDATE games SET {column} = ?1 WHERE id = ?2"),
            params![value, game],
        )
        .map_err(sql)?;
        for key in keys.get(&game).into_iter().flatten() {
            put(conn, key, field, value, at)?;
        }
    }
    for ((collection, game), ((at, value), name)) in members {
        let sql_text = if value == Some("1") {
            "INSERT OR IGNORE INTO collection_games (collection, game) VALUES (?1, ?2)"
        } else {
            "DELETE FROM collection_games WHERE collection = ?1 AND game = ?2"
        };
        conn.execute(sql_text, params![collection, game])
            .map_err(sql)?;
        for key in keys.get(&game).into_iter().flatten() {
            put(conn, &format!("member:{name}|{key}"), "in", value, at)?;
        }
    }
    Ok(())
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Synced {
    /// The other computers that have written there.
    pub computers: Vec<String>,
    /// Changes of theirs taken in.
    pub changes: usize,
    /// Settings files that came in, and went out.
    pub settings_in: usize,
    pub settings_out: usize,
}

fn our_folder(folder: &Path) -> PathBuf {
    folder.join("Ludrift")
}

/// Syncs the library with the folder: takes in the others' changes and sessions, then writes ours.
/// `settings`: the folder of Ludrift's settings (its `games/` and `settings.toml` are synced).
pub fn sync(conn: &Connection, folder: &Path, settings: &Path) -> Result<Synced> {
    sync_as(conn, folder, settings, (&computer_id(), &computer_name()))
}

/// [`sync`], as a computer with this id and name.
fn sync_as(
    conn: &Connection,
    folder: &Path,
    settings: &Path,
    (me, name): (&str, &str),
) -> Result<Synced> {
    if !folder.is_dir() {
        return Err(format!("{} isn't there.", folder.display()));
    }
    let computers = our_folder(folder).join("computers");
    std::fs::create_dir_all(&computers).map_err(|e| format!("{}: {e}", computers.display()))?;
    let tx = conn.unchecked_transaction().map_err(sql)?;
    first_time(&tx)?;
    let index = index(&tx)?;
    let mut out = Synced::default();
    for f in std::fs::read_dir(&computers)
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = f.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        // only whole files of other computers (a sync program's conflict copies have other names)
        if !name.ends_with(".json") || name.starts_with('.') || name == format!("{me}.json") {
            continue;
        }
        let Some(other) = std::fs::read(&path)
            .ok()
            .and_then(|t| serde_json::from_slice::<Computer>(&t).ok())
            .filter(|c| c.format <= FORMAT && c.id != me && format!("{}.json", c.id) == name)
        else {
            continue;
        };
        out.changes += take(&tx, &other, &index)?;
        out.computers.push(if other.name.is_empty() {
            other.id.clone()
        } else {
            other.name.clone()
        });
    }
    apply(&tx)?;
    let mine = ours(&tx, (me, name))?;
    tx.commit().map_err(sql)?;
    // written whole beside it, then put in place: the sync program never sends half a file
    let file = computers.join(format!("{me}.json"));
    let part = computers.join(format!(".{me}.json.part"));
    let text = serde_json::to_vec_pretty(&mine).map_err(|e| e.to_string())?;
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, &file))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let (inn, outt) = settings_files(settings, &our_folder(folder).join("settings"))?;
    out.settings_in = inn;
    out.settings_out = outt;
    Ok(out)
}

/// A game's settings file as Ludrift names them (`hollow-knight.toml`): a sync program's conflict
/// copies (`hollow-knight.sync-conflict-….toml`, `hollow-knight (conflicted copy).toml`) aren't.
fn game_file(name: &str) -> bool {
    name.strip_suffix(".toml").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// `settings.toml` with this computer's own part put in from `local` (or taken out, without one):
/// the mouse buttons remapped. None when it doesn't read.
fn with_own_parts(text: &str, local: Option<&str>) -> Option<String> {
    use toml_edit::DocumentMut;
    let mut doc: DocumentMut = text.parse().ok()?;
    let local: Option<DocumentMut> = local.and_then(|t| t.parse().ok());
    match local.as_ref().and_then(|d| d.get("remap")).cloned() {
        Some(remap) => {
            doc["remap"] = remap;
        }
        None => {
            doc.remove("remap");
        }
    }
    Some(doc.to_string())
}

/// Games' settings files (with their presets) and settings.toml: the newer copy, here or there, goes
/// to the other side.
/// One that doesn't read stays where it is; one replaced here is kept in `.backup` first.
fn settings_files(here: &Path, there: &Path) -> Result<(usize, usize)> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let app = PathBuf::from("settings.toml");
    let mut names: Vec<PathBuf> = vec![app.clone()];
    for dir in [here, there] {
        for e in std::fs::read_dir(dir.join("games"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let n = e.file_name().to_string_lossy().to_string();
            if game_file(&n) {
                let p = Path::new("games").join(&n);
                if !names.contains(&p) {
                    names.push(p);
                }
            }
        }
    }
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let read = |p: &Path| std::fs::read_to_string(p).ok();
    // what of a file goes to the other computers
    let shared = |n: &Path, text: &str| {
        if *n == app {
            with_own_parts(text, None)
        } else {
            text.parse::<toml_edit::DocumentMut>()
                .ok()
                .map(|_| text.to_string())
        }
    };
    let (mut inn, mut out) = (0, 0);
    for n in names {
        let (a, b) = (here.join(&n), there.join(&n));
        let (ta, tb) = (read(&a), read(&b));
        // the same already (a folder that keeps times less exactly changes nothing)
        if let (Some(x), Some(y)) = (&ta, &tb)
            && shared(&n, x).is_some()
            && shared(&n, x) == shared(&n, y)
        {
            continue;
        }
        let (from, to, text, old) = match (modified(&a), modified(&b)) {
            (Some(x), Some(y)) if x > y => (&a, &b, ta, tb),
            (Some(x), Some(y)) if y > x => (&b, &a, tb, ta),
            (Some(_), None) => (&a, &b, ta, tb),
            (None, Some(_)) => (&b, &a, tb, ta),
            _ => continue,
        };
        let Some(text) = text.filter(|t| shared(&n, t).is_some()) else {
            continue;
        };
        let text = if n == app {
            match with_own_parts(&text, old.as_deref()) {
                Some(t) => t,
                None => continue,
            }
        } else {
            text
        };
        if to == &a {
            ludrift_settings::config::write_with_backup(to, &text)?;
        } else {
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
            }
            let part = to.with_extension("toml.part");
            std::fs::write(&part, &text)
                .and_then(|()| std::fs::rename(&part, to))
                .map_err(|e| told(to, e))?;
        }
        std::fs::File::options()
            .write(true)
            .open(to)
            .and_then(|f| f.set_modified(modified(from).unwrap_or(std::time::SystemTime::now())))
            .map_err(|e| told(to, e))?;
        if from == &a {
            out += 1;
        } else {
            inn += 1;
        }
    }
    Ok((inn, out))
}

/// The sync folder, when one is set.
pub fn folder() -> Option<PathBuf> {
    Prefs::load().sync_folder.map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::queries;
    use ludrift_core::{LaunchCommand, Store, StoreGame};
    use std::sync::Arc;

    struct Shelf(Vec<&'static str>);
    impl Store for Shelf {
        fn id(&self) -> &'static str {
            "steam"
        }
        fn name(&self) -> &'static str {
            "Steam"
        }
        fn games(&self) -> std::result::Result<Vec<StoreGame>, String> {
            Ok(self
                .0
                .iter()
                .map(|id| StoreGame {
                    id: id.to_string(),
                    name: format!("Game {id}"),
                    ..Default::default()
                })
                .collect())
        }
        fn launch(&self, _: &str) -> std::result::Result<LaunchCommand, String> {
            Ok(LaunchCommand::new("/bin/true"))
        }
    }

    /// A store with these games (id, name): one game with one name in two stores is one game.
    struct Named(&'static str, Vec<(&'static str, &'static str)>);
    impl Store for Named {
        fn id(&self) -> &'static str {
            self.0
        }
        fn name(&self) -> &'static str {
            self.0
        }
        fn games(&self) -> std::result::Result<Vec<StoreGame>, String> {
            Ok(self
                .1
                .iter()
                .map(|(id, name)| StoreGame {
                    id: id.to_string(),
                    name: name.to_string(),
                    ..Default::default()
                })
                .collect())
        }
        fn launch(&self, _: &str) -> std::result::Result<LaunchCommand, String> {
            Ok(LaunchCommand::new("/bin/true"))
        }
    }

    /// A computer with these stores.
    fn pc_with(id: &'static str, stores: Vec<Arc<dyn Store>>) -> Pc {
        let d = tempfile::tempdir().unwrap();
        let conn = db::open(&d.path().join("lib.db")).unwrap();
        queries::refresh(&conn, &stores).unwrap();
        let settings = d.path().join("config");
        Pc {
            _d: d,
            conn,
            settings,
            id,
        }
    }

    /// A computer: its library (with these Steam games), its settings folder, its id.
    struct Pc {
        _d: tempfile::TempDir,
        conn: Connection,
        settings: PathBuf,
        id: &'static str,
    }

    fn pc(id: &'static str, games: Vec<&'static str>) -> Pc {
        let d = tempfile::tempdir().unwrap();
        let conn = db::open(&d.path().join("lib.db")).unwrap();
        let shelf: Vec<Arc<dyn Store>> = vec![Arc::new(Shelf(games))];
        queries::refresh(&conn, &shelf).unwrap();
        let settings = d.path().join("config");
        Pc {
            _d: d,
            conn,
            settings,
            id,
        }
    }

    impl Pc {
        fn game(&self, key: &str) -> i64 {
            game_of(&self.conn, key).unwrap().unwrap()
        }

        fn status(&self, key: &str) -> String {
            self.conn
                .query_row(
                    "SELECT status FROM games WHERE id = ?1",
                    [self.game(key)],
                    |r| r.get(0),
                )
                .unwrap()
        }

        fn text(&self, key: &str, column: &str) -> String {
            self.conn
                .query_row(
                    &format!("SELECT CAST({column} AS TEXT) FROM games WHERE id = ?1"),
                    [self.game(key)],
                    |r| r.get(0),
                )
                .unwrap()
        }

        fn members(&self, collection: &str) -> usize {
            queries::collections(&self.conn)
                .unwrap()
                .into_iter()
                .find(|c| c.name == collection)
                .map_or(0, |c| c.games)
        }

        /// A sync, as this computer.
        fn sync(&self, folder: &Path) -> Synced {
            sync_as(&self.conn, folder, &self.settings, (self.id, self.id)).unwrap()
        }
    }

    #[test]
    fn two_computers_end_up_with_the_newest_of_each() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1", "2", "3"]), pc("pc-b", vec!["1", "2"]));
        // before syncing, each said something
        let set = |p: &Pc, key: &str, f: queries::Field| {
            queries::set(&p.conn, p.game(key), f).unwrap();
        };
        set(
            &a,
            "steam:1",
            queries::Field::Status(crate::model::Status::Beaten),
        );
        set(&a, "steam:3", queries::Field::Favorite(true));
        let middle = Some(ludrift_core::prefs::LogoPlace::Center);
        set(&a, "steam:2", queries::Field::LogoPlace(middle));
        set(&a, "steam:2", queries::Field::NameWithLogo(Some(true)));
        queries::create_collection(&a.conn, "Couch", None).unwrap();
        queries::collect(&a.conn, "Couch", a.game("steam:2"), true).unwrap();
        let first = a.sync(folder.path());
        assert!(first.computers.is_empty());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        set(&b, "steam:1", queries::Field::Notes("hard".into()));
        let second = b.sync(folder.path());
        assert_eq!(second.computers, ["pc-a"]);
        // b took a's status and collection, kept its notes; a's favourite waits for steam:3
        assert_eq!(b.status("steam:1"), "beaten");
        assert_eq!(b.text("steam:2", "logo_place"), "center");
        assert_eq!(b.text("steam:2", "name_with_logo"), "1");
        let notes: String = b
            .conn
            .query_row(
                "SELECT notes FROM games WHERE id = ?1",
                [b.game("steam:1")],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(notes, "hard");
        let couch = queries::collections(&b.conn).unwrap();
        assert_eq!((couch[0].name.as_str(), couch[0].games), ("Couch", 1));
        // a later change of a's wins over b's older one; b's notes come to a
        std::thread::sleep(std::time::Duration::from_millis(1100));
        set(
            &a,
            "steam:1",
            queries::Field::Status(crate::model::Status::Completed),
        );
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!(b.status("steam:1"), "completed");
        let notes: String = a
            .conn
            .query_row(
                "SELECT notes FROM games WHERE id = ?1",
                [a.game("steam:1")],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(notes, "hard");
        // a game b gets later takes what was said about it
        let shelf: Vec<Arc<dyn Store>> = vec![Arc::new(Shelf(vec!["1", "2", "3"]))];
        queries::refresh(&b.conn, &shelf).unwrap();
        b.sync(folder.path());
        let favorite: bool = b
            .conn
            .query_row(
                "SELECT favorite FROM games WHERE id = ?1",
                [b.game("steam:3")],
                |r| r.get(0),
            )
            .unwrap();
        assert!(favorite);
        // a deleted collection goes everywhere
        std::thread::sleep(std::time::Duration::from_millis(1100));
        queries::delete_collection(&b.conn, "Couch").unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert!(queries::collections(&a.conn).unwrap().is_empty());
    }

    #[test]
    fn a_rating_from_an_older_ludrift_comes_in_out_of_100() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1", "2"]), pc("pc-b", vec!["1", "2"]));
        queries::set(&a.conn, a.game("steam:1"), queries::Field::Rating(Some(73))).unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!(b.text("steam:1", "rating"), "73");
        // a computer that still writes ratings 0 to 10: one for each game, the first older than a's
        let file = our_folder(folder.path()).join("computers/pc-old.json");
        let rated = |key: &str, value: &str, at: i64| Change {
            key: key.into(),
            field: "rating".into(),
            value: Some(value.into()),
            at,
        };
        let old = Computer {
            format: FORMAT,
            id: "pc-old".into(),
            changes: vec![rated("steam:1", "2", 5), rated("steam:2", "9", 5)],
            ..Default::default()
        };
        std::fs::write(&file, serde_json::to_string(&old).unwrap()).unwrap();
        for pc in [&a, &b] {
            pc.sync(folder.path());
            assert_eq!(pc.text("steam:1", "rating"), "73");
            assert_eq!(pc.text("steam:2", "rating"), "90");
        }
        // read again, it changes nothing
        assert_eq!(a.sync(folder.path()).changes, 0);
    }

    #[test]
    fn playtime_adds_up_and_settings_files_follow_the_newest() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        // an hour played on each, at other times
        for (p, started) in [(&a, 1000), (&b, 9000)] {
            p.conn
                .execute(
                    "INSERT INTO sessions (game, store, started, ended) VALUES (?1, 'steam', ?2, ?2 + 3600)",
                    params![p.game("steam:1"), started],
                )
                .unwrap();
        }
        let played = |p: &Pc| {
            let list = queries::list(&p.conn, &Default::default()).unwrap();
            list[0].playtime_minutes
        };
        assert_eq!(played(&a), 60);
        // a game's settings, written on a
        let games = a.settings.join("games");
        std::fs::create_dir_all(&games).unwrap();
        std::fs::write(games.join("game-1.toml"), "fps = 60\n").unwrap();
        let out = a.sync(folder.path());
        assert_eq!(out.settings_out, 1);
        let inn = b.sync(folder.path());
        assert_eq!(inn.settings_in, 1);
        assert_eq!(
            std::fs::read_to_string(b.settings.join("games/game-1.toml")).unwrap(),
            "fps = 60\n"
        );
        assert_eq!(played(&b), 120, "b's hour and a's");
        a.sync(folder.path());
        assert_eq!(played(&a), 120);
        // synced again, nothing new: nothing moves, nothing doubles
        let again = a.sync(folder.path());
        assert_eq!(
            (again.settings_in, again.settings_out, again.changes),
            (0, 0, 0)
        );
        assert_eq!(played(&a), 120);
        // a later change on b goes back to a
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(b.settings.join("games/game-1.toml"), "fps = 144\n").unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!(
            std::fs::read_to_string(a.settings.join("games/game-1.toml")).unwrap(),
            "fps = 144\n"
        );
        // a half-written file of the sync program's, and another program's conflict copy, are left
        let computers = folder.path().join("Ludrift/computers");
        std::fs::write(computers.join(".pc-c.json.part"), "{").unwrap();
        std::fs::write(computers.join("pc-b.sync-conflict-1.json"), "{}").unwrap();
        assert_eq!(a.sync(folder.path()).computers, ["pc-b"]);
    }

    fn wait_a_second() {
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }

    #[test]
    fn collections_named_in_any_alphabet_sync() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        for name in ["Échecs", "Игры"] {
            queries::create_collection(&a.conn, name, None).unwrap();
            queries::collect(&a.conn, name, a.game("steam:1"), true).unwrap();
        }
        // synced again and again: no sync stops on them
        for _ in 0..2 {
            a.sync(folder.path());
            b.sync(folder.path());
        }
        assert_eq!((b.members("Échecs"), b.members("Игры")), (1, 1));
        // taking a game out, and deleting one, reach the other computer
        wait_a_second();
        queries::collect(&b.conn, "Échecs", b.game("steam:1"), false).unwrap();
        queries::delete_collection(&b.conn, "Игры").unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!(a.members("Échecs"), 0);
        let names: Vec<String> = queries::collections(&a.conn)
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["Échecs"]);
        // a game of your own called with capitals of another alphabet is found too
        assert_eq!(fold("  ÉCHECS "), "échecs");
    }

    #[test]
    fn computers_with_other_store_copies_of_a_game_sync_it() {
        let folder = tempfile::tempdir().unwrap();
        // a has Hollow Knight on Steam and GOG, b only on GOG
        let a = pc_with(
            "pc-a",
            vec![
                Arc::new(Named("steam", vec![("100", "Hollow Knight")])),
                Arc::new(Named("gog", vec![("200", "Hollow Knight")])),
            ],
        );
        let b = pc_with(
            "pc-b",
            vec![Arc::new(Named("gog", vec![("200", "Hollow Knight")]))],
        );
        assert_eq!(a.game("steam:100"), a.game("gog:200"));
        queries::set(
            &a.conn,
            a.game("steam:100"),
            queries::Field::Status(crate::model::Status::Beaten),
        )
        .unwrap();
        queries::create_collection(&a.conn, "Metroidvanias", None).unwrap();
        queries::collect(&a.conn, "Metroidvanias", a.game("steam:100"), true).unwrap();
        a.conn
            .execute(
                "INSERT INTO sessions (game, store, started, ended) VALUES (?1, 'steam', 1000, 4600)",
                [a.game("steam:100")],
            )
            .unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!(b.status("gog:200"), "beaten");
        assert_eq!(b.members("Metroidvanias"), 1);
        let played = queries::list(&b.conn, &Default::default()).unwrap()[0].playtime_minutes;
        assert_eq!(played, 60, "a's hour, found by the GOG copy");
        // and back: b's change reaches a, under every key a has
        wait_a_second();
        queries::set(
            &b.conn,
            b.game("gog:200"),
            queries::Field::Status(crate::model::Status::Completed),
        )
        .unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!(a.status("steam:100"), "completed");
        let under_steam: String = a
            .conn
            .query_row(
                "SELECT value FROM changes WHERE key = 'steam:100' AND field = 'status'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(under_steam, "completed");
    }

    #[test]
    fn a_collection_made_again_starts_empty() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1", "2"]), pc("pc-b", vec!["1", "2"]));
        queries::create_collection(&a.conn, "Couch", None).unwrap();
        for g in ["steam:1", "steam:2"] {
            queries::collect(&a.conn, "Couch", a.game(g), true).unwrap();
        }
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!(b.members("Couch"), 2);
        wait_a_second();
        queries::delete_collection(&a.conn, "Couch").unwrap();
        queries::create_collection(&a.conn, "Couch", None).unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!((a.members("Couch"), b.members("Couch")), (0, 0));
    }

    #[test]
    fn a_second_computer_joining_doesnt_undo_the_first() {
        let folder = tempfile::tempdir().unwrap();
        // b: an old library, its words said before there was sync (nothing noted)
        let (a, b) = (pc("pc-a", vec!["1", "2"]), pc("pc-b", vec!["1", "2"]));
        b.conn
            .execute(
                "UPDATE games SET status = 'playing', notes = 'boss at the bridge'",
                [],
            )
            .unwrap();
        // a has synced a long time, then said something new about game 1
        a.sync(folder.path());
        wait_a_second();
        queries::set(
            &a.conn,
            a.game("steam:1"),
            queries::Field::Status(crate::model::Status::Completed),
        )
        .unwrap();
        queries::set(
            &a.conn,
            a.game("steam:1"),
            queries::Field::Notes("100%".into()),
        )
        .unwrap();
        a.sync(folder.path());
        // b joins: a's newer status stands, b's says the rest; both notes are kept
        b.sync(folder.path());
        a.sync(folder.path());
        for p in [&a, &b] {
            assert_eq!(p.status("steam:1"), "completed");
            assert_eq!(p.status("steam:2"), "playing");
            assert_eq!(p.text("steam:1", "notes"), "100%\n\nboss at the bridge");
            assert_eq!(p.text("steam:2", "notes"), "boss at the bridge");
        }
        // synced again: nothing changes, nothing grows
        b.sync(folder.path());
        let again = a.sync(folder.path());
        assert_eq!(again.changes, 0);
        assert_eq!(a.text("steam:1", "notes"), "100%\n\nboss at the bridge");
    }

    #[test]
    fn changes_at_the_same_time_end_up_the_same_and_a_slow_clock_still_wins_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        a.sync(folder.path());
        b.sync(folder.path());
        // the same second on both
        let at = now() + 5;
        for (p, status) in [(&a, "playing"), (&b, "beaten")] {
            put(&p.conn, "steam:1", "status", Some(status), at).unwrap();
        }
        for _ in 0..2 {
            a.sync(folder.path());
            b.sync(folder.path());
        }
        assert_eq!(a.status("steam:1"), b.status("steam:1"));
        // a's clock is an hour behind b's: a new change of a's still wins over what b said
        put(
            &b.conn,
            "steam:1",
            "status",
            Some("abandoned"),
            now() + 3600,
        )
        .unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!(a.status("steam:1"), "abandoned");
        queries::set(
            &a.conn,
            a.game("steam:1"),
            queries::Field::Status(crate::model::Status::Playing),
        )
        .unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!(b.status("steam:1"), "playing");
    }

    #[test]
    fn a_library_copied_from_another_computer_counts_its_hours_once() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        // the same session in both: b's library was copied from a's
        for p in [&a, &b] {
            p.conn
                .execute(
                    "INSERT INTO sessions (game, store, started, ended) VALUES (?1, 'steam', 1000, 4600)",
                    [p.game("steam:1")],
                )
                .unwrap();
        }
        a.sync(folder.path());
        b.sync(folder.path());
        let played = queries::list(&b.conn, &Default::default()).unwrap()[0].playtime_minutes;
        assert_eq!(played, 60);
    }

    #[test]
    fn edited_play_records_reach_the_other_computer() {
        use crate::playtimes::{self, Wanted};
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        let session = |p: &Pc, started: i64| {
            playtimes::add_session(&p.conn, p.game("steam:1"), started, started + 3600).unwrap()
        };
        let minutes = |p: &Pc| {
            queries::info(&p.conn, p.game("steam:1"))
                .unwrap()
                .summary
                .playtime_minutes
        };
        let first = session(&a, 1_000_000);
        session(&a, 2_000_000);
        // edited before the first sync: it goes with what the library said already
        let wanted = Wanted {
            minutes: Some(500),
            ..Wanted::default()
        };
        playtimes::set(&a.conn, a.game("steam:1"), wanted).unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        assert_eq!((minutes(&a), minutes(&b)), (500, 500));

        // a session less, and one more on the other side
        playtimes::remove_session(&a.conn, first).unwrap();
        session(&b, 3_000_000);
        session(&b, 4_000_000);
        a.sync(folder.path());
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!((minutes(&a), minutes(&b)), (560, 560));

        // undone there, undone here
        playtimes::as_recorded(&b.conn, b.game("steam:1"), Some(playtimes::Number::Total)).unwrap();
        b.sync(folder.path());
        a.sync(folder.path());
        assert_eq!((minutes(&a), minutes(&b)), (180, 180));
    }

    #[test]
    fn a_copied_data_folder_makes_its_own_computer_id() {
        assert_eq!(kept_id("abc\nm1\n", "m1").as_deref(), Some("abc"));
        assert_eq!(kept_id("abc\nm1\n", "m2"), None, "made on another system");
        assert_eq!(
            kept_id("abc\n", "m2").as_deref(),
            Some("abc"),
            "an older file"
        );
        assert_eq!(
            kept_id("abc\nm1\n", "").as_deref(),
            Some("abc"),
            "no system id here"
        );
        assert_eq!(kept_id("", "m1"), None);
    }

    #[test]
    fn settings_files_keep_each_computers_own_parts_and_leave_what_doesnt_belong() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        for p in [&a, &b] {
            std::fs::create_dir_all(p.settings.join("games")).unwrap();
        }
        // b is a handheld, with its own mouse
        std::fs::write(
            b.settings.join("settings.toml"),
            "[remap]\nmouse = \"deck\"\n",
        )
        .unwrap();
        wait_a_second();
        std::fs::write(
            a.settings.join("settings.toml"),
            "[defaults]\nfps = 60\n\n[remap]\nmouse = \"g502\"\n",
        )
        .unwrap();
        // a's conflict copies and a file that doesn't read
        let games = a.settings.join("games");
        std::fs::write(games.join("nte.toml"), "fps = 60\n").unwrap();
        std::fs::write(
            games.join("nte.sync-conflict-20261215-000000-ABC.toml"),
            "x = 1\n",
        )
        .unwrap();
        std::fs::write(
            games.join("nte (conflicted copy 2026-12-15).toml"),
            "x = 1\n",
        )
        .unwrap();
        std::fs::write(games.join("broken.toml"), "fps = = 60\n").unwrap();
        a.sync(folder.path());
        b.sync(folder.path());
        let mine = std::fs::read_to_string(b.settings.join("settings.toml")).unwrap();
        assert!(mine.contains("fps = 60"), "a's defaults came: {mine}");
        assert!(mine.contains("deck"), "b's own part stayed: {mine}");
        assert!(!mine.contains("g502"), "{mine}");
        let came: Vec<String> = std::fs::read_dir(b.settings.join("games"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| !n.starts_with('.'))
            .collect();
        assert_eq!(came, ["nte.toml"]);
        // b's settings.toml was kept before it was replaced
        assert!(b.settings.join(".backup").is_dir());
        // synced again, and b switching mouse: nothing moves
        let again = b.sync(folder.path());
        assert_eq!((again.settings_in, again.settings_out), (0, 0));
        wait_a_second();
        std::fs::write(
            b.settings.join("settings.toml"),
            mine.replace("deck", "pad"),
        )
        .unwrap();
        let switched = b.sync(folder.path());
        assert_eq!((switched.settings_in, switched.settings_out), (0, 0));
        a.sync(folder.path());
        let theirs = std::fs::read_to_string(a.settings.join("settings.toml")).unwrap();
        assert!(
            theirs.contains("g502") && !theirs.contains("pad"),
            "{theirs}"
        );
    }
}
