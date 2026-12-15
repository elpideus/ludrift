//! Your library on several computers, through a folder that a sync program keeps the same on each
//! (Syncthing, Nextcloud…: SPEC.md section 16). Only what merges goes there, never the database:
//!
//! - What you say about games and collections (status, rating, notes, favourite, hidden, the store a
//!   game starts from; collections and what's in them): each change with its time, the newest wins.
//! - Play sessions Ludrift recorded: each computer's own, so the playtime adds up.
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
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

fn sql(e: rusqlite::Error) -> String {
    format!("the library database: {e}")
}

/// The game fields that are synced, as `changes` names them, and the column of each.
const FIELDS: [(&str, &str); 6] = [
    ("status", "status"),
    ("rating", "rating"),
    ("notes", "notes"),
    ("favorite", "favorite"),
    ("hidden", "hidden"),
    ("preferred_store", "preferred_store"),
];

/// A game as all computers know it: one of its store copies (`steam:268910`), or for a game of
/// your own, its name (`custom:doom`).
pub fn key_of(conn: &Connection, game: i64) -> Result<String> {
    let mut stmt = conn
        .prepare("SELECT store, store_id FROM entries WHERE game = ?1")
        .map_err(sql)?;
    let mut copies: Vec<(String, String)> = stmt
        .query_map([game], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    // the same one on every computer: the store that most likely has it, then its id
    let rank = |s: &str| match s {
        "steam" => 0,
        "gog" => 1,
        "epic" => 2,
        "custom" => 9,
        _ => 5,
    };
    copies.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then(a.1.cmp(&b.1)));
    match copies.first() {
        Some((store, _)) if store == "custom" => {
            let name: String = conn
                .query_row("SELECT name FROM games WHERE id = ?1", [game], |r| r.get(0))
                .map_err(sql)?;
            Ok(format!("custom:{}", name.trim().to_lowercase()))
        }
        Some((store, id)) => Ok(format!("{store}:{id}")),
        None => Err(format!("game #{game} has no store copy")),
    }
}

/// The game a key names here, when this library has it.
fn game_of(conn: &Connection, key: &str) -> Result<Option<i64>> {
    let (store, id) = key.split_once(':').ok_or("not a game key")?;
    let found = if store == "custom" {
        conn.query_row(
            "SELECT g.id FROM games g JOIN entries e ON e.game = g.id
             WHERE e.store = 'custom' AND lower(trim(g.name)) = ?1",
            [id],
            |r| r.get(0),
        )
    } else {
        conn.query_row(
            "SELECT game FROM entries WHERE store = ?1 AND store_id = ?2",
            [store, id],
            |r| r.get(0),
        )
    };
    found.optional().map_err(sql)
}

/// Notes a change of yours, for the other computers (and so a change of theirs made before it
/// doesn't undo it).
pub fn note(conn: &Connection, key: &str, field: &str, value: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO changes (key, field, value, at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (key, field) DO UPDATE SET value = excluded.value, at = excluded.at",
        params![key, field, value, now()],
    )
    .map_err(sql)?;
    Ok(())
}

/// Notes a change of a game's field (one of [`FIELDS`]), as it is now in the database.
pub fn note_game(conn: &Connection, game: i64, field: &str) -> Result<()> {
    let Some((_, column)) = FIELDS.iter().find(|(f, _)| *f == field) else {
        return Ok(());
    };
    let value: Option<String> = conn
        .query_row(
            &format!("SELECT CAST({column} AS TEXT) FROM games WHERE id = ?1"),
            [game],
            |r| r.get(0),
        )
        .map_err(sql)?;
    note(conn, &key_of(conn, game)?, field, value.as_deref())
}

/// A collection's key.
pub fn collection_key(name: &str) -> String {
    format!("collection:{}", name.trim().to_lowercase())
}

/// A game's place in a collection: its key.
pub fn member_key(conn: &Connection, collection: &str, game: i64) -> Result<String> {
    Ok(format!(
        "member:{}|{}",
        collection.trim().to_lowercase(),
        key_of(conn, game)?
    ))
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
    pub game: String,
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

/// This computer's id for Ludrift: made once, kept in Ludrift's data folder.
pub fn computer_id() -> String {
    let file = ludrift_core::dirs::data().join("computer-id");
    if let Ok(id) = std::fs::read_to_string(&file)
        && !id.trim().is_empty()
    {
        return id.trim().to_string();
    }
    let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .map(|u| u.trim().replace('-', ""))
        .unwrap_or_else(|_| format!("{:x}", now()));
    let _ = file.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(&file, &id);
    id
}

fn computer_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_string())
        .unwrap_or_default()
}

/// The first time a library syncs, what's already yours in it is noted as changed now: what the
/// others have in its place is older and gives way, what only they have comes in.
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
    let mut games = conn
        .prepare(
            "SELECT id FROM games WHERE status != 'not-played' OR rating IS NOT NULL
             OR notes != '' OR favorite OR hidden OR preferred_store IS NOT NULL",
        )
        .map_err(sql)?;
    let ids: Vec<i64> = games
        .query_map([], |r| r.get(0))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    for id in ids {
        if key_of(conn, id).is_err() {
            continue;
        }
        let row: (String, Option<i64>, String, bool, bool, Option<String>) = conn
            .query_row(
                "SELECT status, rating, notes, favorite, hidden, preferred_store FROM games
                 WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .map_err(sql)?;
        let set = [
            ("status", row.0 != "not-played"),
            ("rating", row.1.is_some()),
            ("notes", !row.2.is_empty()),
            ("favorite", row.3),
            ("hidden", row.4),
            ("preferred_store", row.5.is_some()),
        ];
        for (field, _) in set.iter().filter(|(_, on)| *on) {
            note_game(conn, id, field)?;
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
        note(conn, &key, "name", Some(&name))?;
        note(conn, &key, "rules", rules.as_deref())?;
        note(conn, &key, "deleted", Some("0"))?;
        let mut members = conn
            .prepare("SELECT game FROM collection_games WHERE collection = ?1")
            .map_err(sql)?;
        let games: Vec<i64> = members
            .query_map([id], |r| r.get(0))
            .map_err(sql)?
            .filter_map(|r| r.ok())
            .collect();
        for g in games {
            if let Ok(k) = member_key(conn, &name, g) {
                note(conn, &k, "in", Some("1"))?;
            }
        }
    }
    note(conn, "sync", "started", None)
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
        .prepare("SELECT game, started, ended FROM sessions WHERE ended IS NOT NULL")
        .map_err(sql)?;
    let rows: Vec<(i64, i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let mut keys: HashMap<i64, Option<String>> = HashMap::new();
    let mut sessions = Vec::new();
    for (game, started, ended) in rows {
        let key = keys
            .entry(game)
            .or_insert_with(|| key_of(conn, game).ok())
            .clone();
        if let Some(game) = key {
            sessions.push(Session {
                game,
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

/// Takes in another computer's changes that are newer than ours, and its sessions.
fn take(conn: &Connection, other: &Computer) -> Result<usize> {
    let mut taken = 0;
    for c in &other.changes {
        if c.key == "sync" {
            continue;
        }
        let ours: Option<i64> = conn
            .query_row(
                "SELECT at FROM changes WHERE key = ?1 AND field = ?2",
                [&c.key, &c.field],
                |r| r.get(0),
            )
            .optional()
            .map_err(sql)?;
        if ours.is_some_and(|at| at >= c.at) {
            continue;
        }
        conn.execute(
            "INSERT INTO changes (key, field, value, at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (key, field) DO UPDATE SET value = excluded.value, at = excluded.at",
            params![c.key, c.field, c.value, c.at],
        )
        .map_err(sql)?;
        taken += 1;
    }
    conn.execute(
        "DELETE FROM remote_sessions WHERE computer = ?1",
        [&other.id],
    )
    .map_err(sql)?;
    for s in &other.sessions {
        conn.execute(
            "INSERT OR IGNORE INTO remote_sessions (computer, game, started, ended)
             VALUES (?1, ?2, ?3, ?4)",
            params![other.id, s.game, s.started, s.ended],
        )
        .map_err(sql)?;
    }
    Ok(taken)
}

/// Makes the library say what the changes say: the newest of each, for the games and collections
/// it has. Changes for a game it doesn't have wait until it comes.
fn apply(conn: &Connection) -> Result<()> {
    let mut stmt = conn
        .prepare("SELECT key, field, value FROM changes WHERE key != 'sync' ORDER BY at")
        .map_err(sql)?;
    let all: Vec<(String, String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let collection_of = |name: &str| -> Result<Option<i64>> {
        conn.query_row(
            "SELECT id FROM collections WHERE lower(name) = ?1",
            [name],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)
    };
    // collections first, then what's in them
    for (key, field, value) in &all {
        let Some(name) = key.strip_prefix("collection:") else {
            continue;
        };
        let id = collection_of(name)?;
        match (field.as_str(), value.as_deref(), id) {
            ("deleted", Some("1"), Some(id)) => {
                conn.execute("DELETE FROM collections WHERE id = ?1", [id])
                    .map_err(sql)?;
            }
            ("deleted", Some("0"), None) => {
                let shown = all
                    .iter()
                    .find(|(k, f, _)| k == key && f == "name")
                    .and_then(|(_, _, v)| v.clone())
                    .unwrap_or_else(|| name.to_string());
                let rules = all
                    .iter()
                    .find(|(k, f, _)| k == key && f == "rules")
                    .and_then(|(_, _, v)| v.clone());
                conn.execute(
                    "INSERT INTO collections (name, rules) VALUES (?1, ?2)",
                    params![shown, rules],
                )
                .map_err(sql)?;
            }
            ("rules", rules, Some(id)) => {
                conn.execute(
                    "UPDATE collections SET rules = ?1 WHERE id = ?2",
                    params![rules, id],
                )
                .map_err(sql)?;
            }
            _ => {}
        }
    }
    for (key, field, value) in &all {
        if let Some(rest) = key.strip_prefix("member:") {
            let Some((collection, game)) = rest.split_once('|') else {
                continue;
            };
            let (Some(c), Some(g)) = (collection_of(collection)?, game_of(conn, game)?) else {
                continue;
            };
            let sql_text = if value.as_deref() == Some("1") {
                "INSERT OR IGNORE INTO collection_games (collection, game) VALUES (?1, ?2)"
            } else {
                "DELETE FROM collection_games WHERE collection = ?1 AND game = ?2"
            };
            conn.execute(sql_text, params![c, g]).map_err(sql)?;
        } else if !key.starts_with("collection:") {
            let Some((_, column)) = FIELDS.iter().find(|(f, _)| f == field) else {
                continue;
            };
            let Ok(Some(game)) = game_of(conn, key) else {
                continue;
            };
            conn.execute(
                &format!("UPDATE games SET {column} = ?1 WHERE id = ?2"),
                params![value, game],
            )
            .map_err(sql)?;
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
        out.changes += take(&tx, &other)?;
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

/// Games' settings files and the presets: the newer copy, here or there, goes to the other side.
fn settings_files(here: &Path, there: &Path) -> Result<(usize, usize)> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut names: Vec<PathBuf> = vec![PathBuf::from("settings.toml")];
    for dir in [here, there] {
        for e in std::fs::read_dir(dir.join("games"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let n = e.file_name().to_string_lossy().to_string();
            if n.ends_with(".toml") && !n.starts_with('.') {
                let p = Path::new("games").join(&n);
                if !names.contains(&p) {
                    names.push(p);
                }
            }
        }
    }
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let (mut inn, mut out) = (0, 0);
    for n in names {
        let (a, b) = (here.join(&n), there.join(&n));
        let (from, to) = match (modified(&a), modified(&b)) {
            (Some(x), Some(y)) if x > y => (&a, &b),
            (Some(x), Some(y)) if y > x => (&b, &a),
            (Some(_), None) => (&a, &b),
            (None, Some(_)) => (&b, &a),
            _ => continue,
        };
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
        }
        let part = to.with_extension("toml.part");
        std::fs::copy(from, &part)
            .and_then(|_| {
                let f = std::fs::File::options().write(true).open(&part)?;
                f.set_modified(modified(from).unwrap_or(std::time::SystemTime::now()))?;
                std::fs::rename(&part, to)
            })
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
    fn playtime_adds_up_and_settings_files_follow_the_newest() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (pc("pc-a", vec!["1"]), pc("pc-b", vec!["1"]));
        // an hour played on each
        for p in [&a, &b] {
            p.conn
                .execute(
                    "INSERT INTO sessions (game, store, started, ended) VALUES (?1, 'steam', 1000, 4600)",
                    [p.game("steam:1")],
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
}
