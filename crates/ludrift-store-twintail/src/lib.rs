//! Games installed with TwintailLauncher (SPEC.md section 9): Genshin Impact, Honkai, Zenless Zone
//! Zero and the others it installs. Read from Twintail's database (read only, so Twintail can keep
//! running); games start through Twintail, which applies its own per-install settings and records
//! playtime.

use ludrift_core::{Art, LaunchCommand, Module, ModuleInfo, Registrar, Store, StoreGame};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

/// Twintail's program.
pub const PROGRAM: &str = "/usr/bin/twintaillauncher";

/// Twintail's database: `$LUDRIFT_TWINTAIL_DB`, else `~/.local/share/twintaillauncher/storage.db`.
pub fn database() -> PathBuf {
    if let Some(p) = std::env::var_os("LUDRIFT_TWINTAIL_DB") {
        return PathBuf::from(p);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
                .join(".local/share")
        });
    data.join("twintaillauncher/storage.db")
}

/// "GenshinImpact (Global)" → "Genshin Impact"; other regions stay ("Genshin Impact (China)").
pub fn nice_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in raw.trim().chars() {
        if c.is_uppercase() && prev.is_some_and(|p| p.is_lowercase()) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out.trim_end_matches(" (Global)").trim().to_string()
}

/// The installed games in Twintail's database.
pub fn games(db: &Path) -> Result<Vec<StoreGame>, String> {
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Twintail's database: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT i.id, COALESCE(m.display_name, i.name), i.directory, i.game_icon, \
             i.game_background, CAST(i.last_played_time AS INTEGER), i.total_playtime \
             FROM install i LEFT JOIN manifest m ON m.id = i.manifest_id \
             ORDER BY i.sort_order",
        )
        .map_err(|e| format!("Twintail's database: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            let text = |i: usize| -> rusqlite::Result<Option<String>> {
                Ok(r.get::<_, Option<String>>(i)?.filter(|s| !s.is_empty()))
            };
            let last: Option<i64> = r.get(5)?;
            let seconds: Option<i64> = r.get(6)?;
            Ok(StoreGame {
                id: r.get(0)?,
                name: nice_name(&r.get::<_, String>(1)?),
                installed: true,
                install_dir: text(2)?.map(PathBuf::from),
                size_bytes: None,
                playtime_minutes: seconds.unwrap_or(0).max(0) as u64 / 60,
                last_played: last.filter(|t| *t > 0).map(|t| t as u64),
                art: Art {
                    cover: None,
                    hero: text(4)?,
                    logo: None,
                    icon: text(3)?,
                },
            })
        })
        .map_err(|e| format!("Twintail's database: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Twintail's database: {e}"))
}

pub struct TwintailStore;

impl Store for TwintailStore {
    fn id(&self) -> &'static str {
        "twintail"
    }

    fn name(&self) -> &'static str {
        "Twintail"
    }

    fn games(&self) -> Result<Vec<StoreGame>, String> {
        games(&database())
    }

    /// `twintaillauncher --install=<id>`: Twintail starts the game with its own settings and
    /// records the playtime.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err(format!("“{id}” isn't a Twintail install id"));
        }
        if !Path::new(PROGRAM).is_file() {
            return Err("TwintailLauncher not installed.".into());
        }
        Ok(LaunchCommand::new(PROGRAM).arg(format!("--install={id}")))
    }
}

/// The Twintail store.
pub struct TwintailModule;

impl Module for TwintailModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "twintail",
            name: "Twintail games",
            summary: "Reads the games installed with TwintailLauncher, and starts them through it.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(TwintailStore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_like_names() {
        assert_eq!(nice_name("GenshinImpact (Global)"), "Genshin Impact");
        assert_eq!(nice_name("HonkaiImpact 3rd (Global)"), "Honkai Impact 3rd");
        assert_eq!(
            nice_name("ZenlessZoneZero (China)"),
            "Zenless Zone Zero (China)"
        );
    }

    #[test]
    fn reads_installs_from_twintails_database() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("storage.db");
        let c = Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE manifest (id TEXT, display_name TEXT);
             CREATE TABLE install (id TEXT, manifest_id TEXT, name TEXT, directory TEXT, game_icon TEXT,
               game_background TEXT, last_played_time TEXT, total_playtime INTEGER, sort_order INTEGER);
             INSERT INTO manifest VALUES ('m1', 'GenshinImpact (Global)');
             INSERT INTO install VALUES ('01a12bb6-45c9', 'm1', 'GenshinImpact 7.2.0 (Global)', '/games/gi',
               'https://x/icon.png', 'https://x/bg.webp', '1796144362', 94418, 0);",
        )
        .unwrap();
        drop(c);
        let g = games(&db).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Genshin Impact");
        assert_eq!(g[0].playtime_minutes, 1573);
        assert_eq!(g[0].last_played, Some(1_796_144_362));
        assert_eq!(g[0].art.icon.as_deref(), Some("https://x/icon.png"));
        assert!(games(&d.path().join("none.db")).unwrap().is_empty());
        assert!(TwintailStore.launch("a;b").is_err());
    }
}
