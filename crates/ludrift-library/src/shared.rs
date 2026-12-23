//! Which games use one Wine prefix: it's only deleted when no other game is left in it. A prefix is
//! named after its game, so two names that come to the same folder share one; a game can also be
//! started from another's prefix, or be told to use it in its settings.

use crate::model::Copy;
use crate::{care, prefix, queries, umu};
use ludrift_settings::config::GameConfig;
use ludrift_settings::paths::Paths;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What's left of a game once it's uninstalled or removed: its prefix.
#[derive(Debug, Serialize)]
pub struct Rest {
    pub path: PathBuf,
    /// Without the game's own folder, when that's in it and goes with Uninstall.
    pub size_bytes: u64,
    /// The other games that use it: with any, it stays.
    pub shared_with: Vec<String>,
}

/// What uninstalling a game (or removing it, when it isn't installed) would leave. `None`: nothing
/// Ludrift may delete.
pub fn rest(conn: &Connection, game: i64) -> Result<Option<Rest>, String> {
    let info = queries::info(conn, game)?;
    let leaving = care::pick(game, None, care::Work::Uninstall)
        .ok()
        .map(|(_, c)| c)
        .or_else(|| info.copies.iter().find(|c| c.store == "custom").cloned());
    let Some(leaving) = leaving.filter(|c| c.store != "steam") else {
        return Ok(None);
    };
    let path = umu::prefix_dir(&info.summary.name);
    if !path.is_dir() || path.is_symlink() {
        return Ok(None);
    }
    let mut shared_with = others(conn, game, &path)?;
    // the same game from another store starts in it too
    let stays = |c: &&Copy| c.installed && c.store != "steam" && c.store != leaving.store;
    if info.copies.iter().any(|c| stays(&c)) {
        shared_with.insert(0, info.summary.name.clone());
    }
    let folder = match &info.own {
        Some(o) if leaving.store == "custom" => o.folder.clone(),
        _ => leaving.install_dir.clone(),
    };
    let goes = folder
        .filter(|f| f.starts_with(&path) && *f != path)
        .map_or(0, |f| prefix::dir_size(&f));
    Ok(Some(Rest {
        size_bytes: prefix::dir_size(&path).saturating_sub(goes),
        path,
        shared_with,
    }))
}

/// The other games that use a prefix.
pub fn others(conn: &Connection, game: i64, path: &Path) -> Result<Vec<String>, String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let here = real(path);
    let mut spelled = vec![path.display().to_string(), here.display().to_string()];
    let paths = Paths::new();
    if let Ok(rest) = path.strip_prefix(&paths.home) {
        for home in ["~", "$HOME", "${HOME}"] {
            spelled.push(format!("{home}/{}", rest.display()));
        }
    }
    let said = |text: &str| spelled.iter().any(|p| mentions(text, p));
    let mut found = BTreeSet::new();

    let mut stmt = conn
        .prepare(
            "SELECT g.name, e.store, COALESCE(e.install_dir, '') || char(10)
                 || COALESCE(c.program, '') || char(10) || COALESCE(c.args, '') || char(10)
                 || COALESCE(c.working_dir, '') || char(10) || COALESCE(c.folder, '') || char(10)
                 || COALESCE((SELECT group_concat(COALESCE(program, '') || char(10) || args, char(10))
                              FROM ways WHERE game = g.id), '')
             FROM games g JOIN entries e ON e.game = g.id
             LEFT JOIN custom c ON e.store = 'custom' AND c.store_id = e.store_id
             WHERE g.id <> ?1",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map([game], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(sql)?;
    for row in rows {
        let (name, store, places) = row.map_err(sql)?;
        // Steam keeps its games' prefixes itself
        let same = store != "steam" && real(&umu::prefix_dir(&name)) == here;
        if same || said(&places) {
            found.insert(name);
        }
    }

    // a prefix written in another game's settings
    let own = queries::info(conn, game)?;
    let is_own = |g: &GameConfig| match (&g.info.store, &g.info.store_id) {
        (Some(s), Some(id)) => own
            .copies
            .iter()
            .any(|c| c.store == *s && c.store_id == *id),
        _ => g.info.name == own.summary.name,
    };
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let files = match std::fs::read_dir(paths.games()) {
        Ok(d) => d.flatten().map(|e| e.path()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(told(&paths.games(), e)),
    };
    for file in files {
        if file.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let text = std::fs::read_to_string(&file).map_err(|e| told(&file, e))?;
        if !said(&text) {
            continue;
        }
        match GameConfig::parse(&file, &text) {
            Ok(g) if is_own(&g) => {}
            Ok(g) => {
                found.insert(g.info.name);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(found.into_iter().collect())
}

/// Whether a text names a folder, or something in it; `…/Doom` isn't in `…/Doom_2`.
fn mentions(text: &str, folder: &str) -> bool {
    text.match_indices(folder).any(|(at, _)| {
        text[at + folder.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_named_whole() {
        assert!(mentions("WINEPREFIX=/p/Doom", "/p/Doom"));
        assert!(mentions("\"/p/Doom/drive_c/a.exe\"", "/p/Doom"));
        assert!(!mentions("/p/Doom_2/drive_c and /p/Doom.old", "/p/Doom"));
    }
}
