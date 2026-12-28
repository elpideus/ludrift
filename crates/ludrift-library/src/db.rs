//! The library database (SQLite, `~/.local/share/ludrift/library.db`).
//!
//! - `games`: one row per game, with what's yours about it (status, rating, notes, favourite…).
//! - `entries`: one row per store copy of a game (a game owned on Steam and GOG has two).
//! - `custom`: how your own games (store `custom`) start.
//! - `sessions`: play sessions Ludrift tracked, and your edits of them ([`crate::playtimes`]; those of
//!   a game's totals are in `games.played`).
//! - `ways`: the user's own ways to start a game (`games.way`: the one Play takes).
//! - `collections` and `collection_games`: manual collections, and smart ones (`rules` set).
//! - `changes` and `remote_sessions`: what's synced with other computers ([`crate::sync`]).
//! - `art_by_role`: pictures the stores didn't give: picked by hand, SteamGridDB's where it comes first
//!   ([`crate::griddb`]), found elsewhere for what the stores lack ([`crate::elsewhere`]).
//!
//! The schema version is SQLite's `user_version`; [`open`] upgrades older files.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::path::{Path, PathBuf};

/// The newest schema. Add a step to [`MIGRATIONS`] to change it.
const MIGRATIONS: &[&str] = &[
    // 1: the first schema
    "
    CREATE TABLE games (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL,
        favorite INTEGER NOT NULL DEFAULT 0,
        hidden INTEGER NOT NULL DEFAULT 0,
        status TEXT NOT NULL DEFAULT 'not-played',
        rating INTEGER,
        notes TEXT NOT NULL DEFAULT '',
        added INTEGER NOT NULL,
        preferred_store TEXT
    );
    CREATE TABLE entries (
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        store TEXT NOT NULL,
        store_id TEXT NOT NULL,
        name TEXT NOT NULL,
        installed INTEGER NOT NULL DEFAULT 0,
        install_dir TEXT,
        size_bytes INTEGER,
        playtime_minutes INTEGER NOT NULL DEFAULT 0,
        last_played INTEGER,
        cover TEXT, hero TEXT, logo TEXT, icon TEXT,
        PRIMARY KEY (store, store_id)
    );
    CREATE INDEX entries_game ON entries(game);
    CREATE TABLE custom (
        store_id TEXT PRIMARY KEY,
        program TEXT NOT NULL,
        args TEXT NOT NULL DEFAULT '[]',
        working_dir TEXT
    );
    CREATE TABLE sessions (
        id INTEGER PRIMARY KEY,
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        store TEXT NOT NULL,
        started INTEGER NOT NULL,
        ended INTEGER
    );
    CREATE INDEX sessions_game ON sessions(game);
    CREATE TABLE collections (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        rules TEXT
    );
    CREATE TABLE collection_games (
        collection INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        PRIMARY KEY (collection, game)
    );
    ",
    // 2: the newer version there is of an installed copy
    "ALTER TABLE entries ADD COLUMN update_version TEXT;",
    // 3: the user's own ways to start a game, and which way Play takes
    "
    CREATE TABLE ways (
        id INTEGER PRIMARY KEY,
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        program TEXT,
        args TEXT NOT NULL DEFAULT '[]'
    );
    CREATE INDEX ways_game ON ways(game);
    ALTER TABLE games ADD COLUMN way TEXT;
    ",
    // 4: syncing with other computers: each change of yours with its time, and their sessions
    "
    CREATE TABLE changes (
        key TEXT NOT NULL,
        field TEXT NOT NULL,
        value TEXT,
        at INTEGER NOT NULL,
        PRIMARY KEY (key, field)
    );
    CREATE TABLE remote_sessions (
        computer TEXT NOT NULL,
        game TEXT NOT NULL,
        started INTEGER NOT NULL,
        ended INTEGER NOT NULL,
        PRIMARY KEY (computer, game, started)
    );
    ",
    // 5: pictures picked by hand (chosen: locked) or found on SteamGridDB
    "
    CREATE TABLE art (
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        value TEXT NOT NULL,
        chosen INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL,
        PRIMARY KEY (game, kind)
    );
    ",
    // 6: another computer's session, with the game it is here (found again at each sync)
    "
    ALTER TABLE remote_sessions ADD COLUMN local INTEGER;
    ",
    // 7: own games from an installer: which one with what was chosen (JSON), and the folder it
    // filled, which goes when the game is uninstalled
    "
    ALTER TABLE custom ADD COLUMN installer TEXT;
    ALTER TABLE custom ADD COLUMN folder TEXT;
    ",
    // 8: which game it is, for the information about one no store has a page of: a name or a link to
    // look it up by; empty: it isn't looked up; NULL: by its own name
    "ALTER TABLE games ADD COLUMN known_as TEXT;",
    // 9: how a game was played, as the user edits it: the totals (JSON), and a session's recorded
    // times once it's changed, whether it was added by hand, and whether it still counts
    "
    ALTER TABLE games ADD COLUMN played TEXT;
    ALTER TABLE sessions ADD COLUMN was_started INTEGER;
    ALTER TABLE sessions ADD COLUMN was_ended INTEGER;
    ALTER TABLE sessions ADD COLUMN by_hand INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE sessions ADD COLUMN removed INTEGER NOT NULL DEFAULT 0;
    ",
    // 10: your rating out of 100, no longer 0 to 10. It syncs as `score`: a computer with an older
    // Ludrift goes on writing `rating`, and may have sent this one a `score` already
    "
    UPDATE games SET rating = MIN(rating * 10, 100) WHERE rating IS NOT NULL;
    INSERT INTO changes (key, field, value, at)
        SELECT key, 'score', CAST(MIN(CAST(value AS INTEGER) * 10, 100) AS TEXT), at
        FROM changes WHERE field = 'rating'
        ON CONFLICT (key, field) DO UPDATE SET value = excluded.value, at = excluded.at
        WHERE excluded.at > changes.at;
    DELETE FROM changes WHERE field = 'rating';
    ",
    // 11: where a game's logo sits on its page (NULL: as in Settings); and of each picture up to one
    // per `role`, so that one found doesn't go when another is picked: `hand` (no value: none is
    // shown), `first` (SteamGridDB's, before the stores'), `spare` (from `source`, for a picture no
    // store has; no value: `source` was the last one asked, and nobody had it). `art` stays as it was,
    // for a Ludrift from before this one that still has the library open, or is gone back to
    "
    ALTER TABLE games ADD COLUMN logo_place TEXT;
    CREATE TABLE art_by_role (
        game INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        role TEXT NOT NULL,
        value TEXT,
        source TEXT,
        at INTEGER NOT NULL,
        PRIMARY KEY (game, kind, role)
    );
    INSERT INTO art_by_role (game, kind, role, value, at)
        SELECT game, kind, CASE WHEN chosen THEN 'hand' ELSE 'first' END, value, at FROM art;
    ",
    // 12: whether a game's name stands on its page's picture beside a logo in the middle (NULL: as in
    // Settings)
    "
    ALTER TABLE games ADD COLUMN name_with_logo INTEGER;
    ",
    // 13: whether a copy has a version for Linux, as its store says (NULL: it doesn't)
    "ALTER TABLE entries ADD COLUMN linux INTEGER;",
];

/// Where the library lives: `LUDRIFT_LIBRARY` if set (tests), else `~/.local/share/ludrift/library.db`.
pub fn path() -> PathBuf {
    std::env::var_os("LUDRIFT_LIBRARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| ludrift_core::dirs::data().join("library.db"))
}

/// Opens (and creates or upgrades) the library.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // WAL: the window, the terminal and play-session trackers use the library at the same time
    // (a new library becomes one once; SQLite doesn't wait for that by itself)
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while let Err(e) = conn.pragma_update(None, "journal_mode", "WAL") {
        if e.sqlite_error_code() != Some(rusqlite::ErrorCode::DatabaseBusy)
            || std::time::Instant::now() > until
        {
            return Err(e);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    // a change waits for its turn from its start: one that reads first and then writes would fail at
    // once when another program wrote in between
    conn.set_transaction_behavior(TransactionBehavior::Immediate);
    let version =
        |c: &Connection| c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0));
    let known = version(&conn)?;
    for (i, step) in MIGRATIONS.iter().enumerate().skip(known.max(0) as usize) {
        let tx = conn.unchecked_transaction()?;
        // another program did it while this one waited
        if version(&tx)? > i as i64 {
            continue;
        }
        tx.execute_batch(step)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(conn)
}

/// Now, in Unix seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A name reduced for matching the same game across stores: lowercase letters and digits only,
/// trademark signs and editions' punctuation dropped.
pub fn match_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The game with this name, however it's written ("Portal® 2", "PORTAL 2").
pub fn game_called(conn: &Connection, name: &str) -> rusqlite::Result<Option<i64>> {
    let key = match_key(name);
    let mut stmt = conn.prepare("SELECT id, name FROM games")?;
    Ok(stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .filter_map(Result::ok)
        .find(|(_, n)| !key.is_empty() && match_key(n) == key)
        .map(|(id, _)| id))
}

/// The game a store copy belongs to, creating the game when it's new. A new copy joins an existing
/// game with the same name (owned on two stores = one game).
pub fn game_for_entry(
    conn: &Connection,
    store: &str,
    store_id: &str,
    name: &str,
) -> rusqlite::Result<i64> {
    if let Some(id) = conn
        .query_row(
            "SELECT game FROM entries WHERE store = ?1 AND store_id = ?2",
            params![store, store_id],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    if let Some(id) = game_called(conn, name)? {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO games (name, added) VALUES (?1, ?2)",
        params![name, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("lib.db");
        open(&p).unwrap();
        let conn = open(&p).unwrap();
        let v: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
    }

    #[test]
    fn ratings_of_an_older_library_become_out_of_100() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("library.db");
        let old = Connection::open(&p).unwrap();
        for step in &MIGRATIONS[..9] {
            old.execute_batch(step).unwrap();
        }
        old.pragma_update(None, "user_version", 9).unwrap();
        old.execute_batch(
            "INSERT INTO games (id, name, added, rating) VALUES (1, 'A', 0, 7), (2, 'B', 0, NULL), (3, 'C', 0, 0);
             INSERT INTO changes VALUES ('steam:1', 'rating', '7', 50), ('steam:1', 'notes', 'n', 50),
                ('steam:2', 'rating', NULL, 60), ('steam:3', 'rating', '4', 10), ('steam:3', 'score', '73', 20),
                ('steam:4', 'rating', '9', 30), ('steam:4', 'score', '12', 20);",
        )
        .unwrap();
        drop(old);
        let conn = open(&p).unwrap();
        let ratings: Vec<Option<i64>> = conn
            .prepare("SELECT rating FROM games ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(ratings, [Some(70), None, Some(0)]);
        let changes: Vec<(String, String, Option<String>, i64)> = conn
            .prepare("SELECT key, field, value, at FROM changes ORDER BY key, field")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let is =
            |k: &str, f: &str, v: Option<&str>, at| (k.into(), f.into(), v.map(Into::into), at);
        // of two for the same game, the newest
        assert_eq!(
            changes,
            [
                is("steam:1", "notes", Some("n"), 50),
                is("steam:1", "score", Some("70"), 50),
                is("steam:2", "score", None, 60),
                is("steam:3", "score", Some("73"), 20),
                is("steam:4", "score", Some("90"), 30),
            ]
        );
    }

    #[test]
    fn pictures_of_an_older_library_keep_their_place() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("library.db");
        let old = Connection::open(&p).unwrap();
        for step in &MIGRATIONS[..10] {
            old.execute_batch(step).unwrap();
        }
        old.pragma_update(None, "user_version", 10).unwrap();
        old.execute_batch(
            "INSERT INTO games (id, name, added) VALUES (1, 'A', 0), (2, 'B', 0);
             INSERT INTO art VALUES (1, 'cover', '/mine.png', 1, 5), (1, 'logo', 'https://x/l', 0, 6),
                (2, 'icon', '/i.png', 1, 7);",
        )
        .unwrap();
        drop(old);
        let conn = open(&p).unwrap();
        let art = crate::griddb::all(&conn).unwrap();
        assert_eq!(art[&1]["cover"].hand, Some(Some("/mine.png".into())));
        assert_eq!(art[&1]["logo"].first.as_deref(), Some("https://x/l"));
        assert_eq!(art[&1]["logo"].hand, None);
        assert_eq!(art[&2]["icon"].hand, Some(Some("/i.png".into())));
        // a Ludrift from before still finds its own
        let theirs = "SELECT count(*) FROM art WHERE value IS NOT NULL AND chosen IN (0, 1)";
        assert_eq!(conn.query_row(theirs, [], |r| r.get(0)), Ok(3));
        // they still go with their game
        conn.execute("DELETE FROM games WHERE id = 1", []).unwrap();
        assert_eq!(crate::griddb::all(&conn).unwrap().len(), 1);
    }

    #[test]
    fn many_at_once_wait_for_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("lib.db");
        // each opens it (the first makes it), then adds games: a read, then a write
        let all: Vec<_> = (0..4)
            .map(|n| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let conn = open(&p).unwrap();
                    for i in 0..15 {
                        crate::queries::new_custom(&conn, &format!("Game {n} {i}")).unwrap();
                    }
                })
            })
            .collect();
        for t in all {
            t.join().unwrap();
        }
        let n: i64 = open(&p)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM custom", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 60);
    }

    #[test]
    fn the_same_game_on_two_stores_is_one_game() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("lib.db")).unwrap();
        let a = game_for_entry(&conn, "steam", "46500", "Syberia™").unwrap();
        conn.execute(
            "INSERT INTO entries (game, store, store_id, name) VALUES (?1, 'steam', '46500', 'Syberia™')",
            [a],
        )
        .unwrap();
        let b = game_for_entry(&conn, "gog", "1207658675", "Syberia").unwrap();
        assert_eq!(a, b);
        assert_eq!(
            game_for_entry(&conn, "steam", "46500", "anything").unwrap(),
            a
        );
        assert_ne!(
            game_for_entry(&conn, "steam", "1", "Syberia II").unwrap(),
            a
        );
    }
}
