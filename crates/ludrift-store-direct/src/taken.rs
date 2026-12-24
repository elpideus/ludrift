//! The games of Ludrift's own Twintail, from when Ludrift needed one (up to 0.4.1): they're taken over
//! once, as they are, with their ids, their folders and their prefixes. Twintail's list is only read:
//! an older Ludrift still finds its games there.

use crate::kept::{self, Desk, Own};
use crate::newest::Source;
use crate::{about, nice_name};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Says that it's done, among the records.
const DONE: &str = "twintail-taken-over";

/// The list of games of Ludrift's Twintail (`LUDRIFT_TWINTAIL_DB`: another one, to test with).
pub fn list() -> PathBuf {
    if let Some(p) = std::env::var_os("LUDRIFT_TWINTAIL_DB") {
        return PathBuf::from(p);
    }
    let data = ludrift_core::prefs::Prefs::load().twintail_data();
    data.join("twintaillauncher/storage.db")
}

/// Takes its games over, when that isn't done yet. An error leaves it for the next time.
pub fn take(db: &Path, desk: &Desk) -> Result<(), String> {
    let done = desk.records.join(DONE);
    if done.exists() || !db.is_file() {
        return Ok(());
    }
    for (id, voices, own) in read(db).map_err(|e| format!("Twintail's list of games: {e}"))? {
        if !kept::is_id(&id) {
            continue;
        }
        let mut record = desk.record(&id);
        if record.own.is_some() {
            continue;
        }
        if record.voices.is_empty() {
            record.voices = voices;
        }
        record.own = Some(own);
        desk.write(&id, &record)?;
        eprintln!("ludrift: {id}: taken over from Twintail");
    }
    std::fs::create_dir_all(desk.records)
        .and_then(|()| std::fs::write(&done, ""))
        .map_err(|e| format!("{}: {e}", done.display()))
}

/// Each game's id, the voices Twintail put there, and the rest.
fn read(db: &Path) -> rusqlite::Result<Vec<(String, Vec<String>, Own)>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db, flags)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // a game stays one when the list it came from is gone; Twintail hasn't always had every column
    let mut stmt = conn.prepare(
        "SELECT i.*, m.display_name AS shown_name, m.filename AS manifest_file, \
         r.github_id AS manifest_repo FROM install i \
         LEFT JOIN manifest m ON m.id = i.manifest_id \
         LEFT JOIN repository r ON r.id = m.repository_id",
    )?;
    let games = stmt.query_map([], |r| {
        let text = |column: &str| -> Option<String> {
            use rusqlite::types::ValueRef;
            match r.get_ref(column).ok()? {
                ValueRef::Text(t) => String::from_utf8(t.to_vec()).ok(),
                ValueRef::Integer(n) => Some(n.to_string()),
                _ => None,
            }
            .filter(|t| !t.is_empty())
        };
        let number = |column: &str| text(column).and_then(|t| t.parse::<u64>().ok());
        let picture = |column: &str| text(column).filter(|u| u.starts_with("https://"));
        let source = Source {
            repo: text("manifest_repo").unwrap_or_default(),
            file: text("manifest_file").unwrap_or_default(),
        };
        let name = text("shown_name").or_else(|| text("name"));
        let voices = kept::known_voices(&text("audio_langs").unwrap_or_default());
        let own = Own {
            name: nice_name(&name.unwrap_or_default()),
            version: text("version").unwrap_or_default(),
            directory: text("directory").map(PathBuf::from).unwrap_or_default(),
            region: text("region_code").unwrap_or_else(|| kept::REGION.into()),
            prefix: text("runner_prefix_path").unwrap_or_default(),
            graphics: text("graphics_api"),
            icon: picture("game_icon"),
            hero: picture("game_background"),
            playtime_minutes: number("total_playtime").unwrap_or(0) / 60,
            last_played: number("last_played_time").filter(|t| *t > 0),
            about: on_disk(db, &source).map(|m| about(&m)).unwrap_or_default(),
            source,
        };
        Ok((r.get("id")?, voices, own))
    })?;
    games.collect()
}

/// Twintail's own copy of a game's manifest, as of its last start.
fn on_disk(db: &Path, source: &Source) -> Option<Value> {
    if !source.is_plain() {
        return None;
    }
    let all = db.parent()?.join("manifests");
    let text = std::fs::read_to_string(all.join(&source.repo).join(&source.file)).ok()?;
    serde_json::from_str(&text).ok()
}
