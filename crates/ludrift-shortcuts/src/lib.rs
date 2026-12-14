//! Games in the desktop's application menu: an entry each, for the games the user picks or for every
//! installed one. An entry starts its game through Ludrift (`ludrift-gui --play`), so its settings,
//! its playtime and Ludrift's notifications work as from the window.
//!
//! The entries are kept in step ([`sync`]): an uninstalled game's goes and comes back when it's
//! installed again, and they follow Ludrift when its program moves. Only files carrying Ludrift's
//! mark ([`entry::MARK`]) are ever changed or removed.

pub mod entry;
mod icon;

use entry::Game;
use ludrift_core::{
    ActionError, Context, Event, Module, ModuleInfo, NoInput, Registrar, Safety, action, dirs,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What the user picked (`~/.config/ludrift/shortcuts.toml`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picks {
    /// Every installed game is in the menu.
    pub every: bool,
    /// The games picked one by one (`steam:268910`), installed now or not.
    pub games: BTreeSet<String>,
}

impl Picks {
    fn file() -> PathBuf {
        dirs::config().join("shortcuts.toml")
    }

    pub fn load() -> Picks {
        std::fs::read_to_string(Picks::file())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        let file = Picks::file();
        let told = |e: std::io::Error| format!("{}: {e}", file.display());
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(told)?;
        }
        std::fs::write(&file, text).map_err(told)
    }
}

/// Where the desktop finds the user's own entries: `~/.local/share/applications`.
/// `LUDRIFT_APPLICATIONS_DIR` moves it (tests, trying things out).
fn applications() -> PathBuf {
    if let Some(dir) = std::env::var_os("LUDRIFT_APPLICATIONS_DIR").filter(|v| !v.is_empty()) {
        return dir.into();
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
        })
        .join("applications")
}

/// A game as the library tells it, with every reference it has.
#[derive(Clone, Debug)]
struct Known {
    game: Game,
    references: Vec<String>,
    installed: bool,
}

fn known(info: &Value) -> Option<Known> {
    let copies: Vec<(&Value, String)> = info["copies"]
        .as_array()?
        .iter()
        .filter_map(|c| {
            let r = format!("{}:{}", c["store"].as_str()?, c["store_id"].as_str()?);
            entry::is_reference(&r).then_some((c, r))
        })
        .collect();
    let installed = |(c, _): &&(&Value, String)| c["installed"] == true;
    let preferred = info["preferred_store"].as_str();
    // the copy Play starts: the preferred store's, else an installed one
    let first = copies
        .iter()
        .find(|c| installed(c) && c.0["store"].as_str() == preferred)
        .or_else(|| copies.iter().find(installed))
        .or_else(|| copies.first())?;
    Some(Known {
        game: Game {
            reference: first.1.clone(),
            name: info["name"].as_str()?.to_string(),
            cover: info["art"]["cover"].as_str().map(str::to_string),
        },
        installed: copies.iter().any(|c| installed(&c)),
        references: copies.into_iter().map(|(_, r)| r).collect(),
    })
}

/// The games that get an entry, by what was picked.
fn wanted(cx: &Context, picks: &Picks) -> Result<Vec<Known>, String> {
    let told = |e: ActionError| e.to_string();
    let info = |r: String| cx.call("game.info", json!({ "game": r })).map_err(told);
    let mut games: Vec<Known> = Vec::new();
    if picks.every {
        let list = cx
            .call("library.list", json!({ "installed": true }))
            .map_err(told)?;
        for g in list.as_array().into_iter().flatten() {
            if let Some(id) = g["id"].as_i64() {
                games.extend(known(&info(format!("#{id}"))?));
            }
        }
    }
    for r in &picks.games {
        if !games.iter().any(|k| k.references.contains(r))
            // a game that left the library (a store signed out) keeps its pick
            && let Ok(i) = info(r.clone())
        {
            games.extend(known(&i).filter(|k| k.references.contains(r)));
        }
    }
    games.retain(|k| k.installed);
    Ok(games)
}

/// Puts the menu in step with what was picked and what's installed. Gives what changed: entries
/// written, entries removed.
pub fn sync(cx: &Context) -> Result<(usize, usize), String> {
    let games = wanted(cx, &Picks::load())?;
    let gui = match ludrift_core::runner::ludrift_gui() {
        Some(g) => g,
        // nothing to start games with: what's there stays
        None if games.is_empty() => PathBuf::new(),
        None => return Err("Ludrift's window program (ludrift-gui) isn't there.".into()),
    };
    let icons = dirs::data().join("menu-icons");
    let entries: Vec<(String, String)> = games
        .iter()
        .map(|k| {
            let stem = entry::file_stem(&k.game.reference);
            let icon = k
                .game
                .cover
                .as_deref()
                .and_then(|c| local(cx, c))
                .and_then(|c| icon::make(&c, &icons, &stem).ok());
            (stem, entry::text(&k.game, &gui, icon.as_deref()))
        })
        .collect();
    let changed = write(&applications(), &entries)?;
    drop_icons(&icons, &entries);
    if changed != (0, 0) {
        cx.emit(Event::new(
            "shortcuts.changed",
            json!({ "written": changed.0, "removed": changed.1 }),
        ));
    }
    Ok(changed)
}

/// A cover on disk, fetched once when it's on the web.
fn local(cx: &Context, cover: &str) -> Option<PathBuf> {
    if !cover.starts_with("https://") {
        return Some(cover.into());
    }
    let v = cx.call("art.fetch", json!({ "url": cover })).ok()?;
    v["path"].as_str().map(PathBuf::from)
}

/// Writes the entries that aren't there as they should be, and removes Ludrift's others.
fn write(dir: &Path, entries: &[(String, String)]) -> Result<(usize, usize), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let (mut written, mut removed) = (0, 0);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let Some(stem) = name.strip_suffix(".desktop") else {
            continue;
        };
        if !stem.starts_with("ludrift-") || entries.iter().any(|(s, _)| s == stem) {
            continue;
        }
        if std::fs::read_to_string(&file).is_ok_and(|t| entry::game_of(&t).is_some()) {
            std::fs::remove_file(&file).map_err(|e| told(&file, e))?;
            removed += 1;
        }
    }
    for (stem, text) in entries {
        let file = dir.join(format!("{stem}.desktop"));
        let there = std::fs::read_to_string(&file);
        if there.as_ref().is_ok_and(|t| t == text) {
            continue;
        }
        if there.is_ok_and(|t| entry::game_of(&t).is_none()) {
            return Err(format!(
                "{} isn't Ludrift's: left as it is.",
                file.display()
            ));
        }
        std::fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
        let part = dir.join(format!(".{stem}.part"));
        std::fs::write(&part, text).map_err(|e| told(&part, e))?;
        std::fs::rename(&part, &file).map_err(|e| told(&file, e))?;
        written += 1;
    }
    Ok((written, removed))
}

/// Removes the icons no entry uses.
fn drop_icons(icons: &Path, entries: &[(String, String)]) {
    for e in std::fs::read_dir(icons).into_iter().flatten().flatten() {
        let path = e.path().display().to_string();
        if !entries.iter().any(|(_, text)| text.contains(&path)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GameRef {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Every {
    /// true: every installed game; false: only the ones you added.
    on: bool,
}

fn failed(e: String) -> ActionError {
    ActionError::Failed(e)
}

fn find(cx: &Context, game: &str) -> Result<Known, ActionError> {
    let info = cx.call("game.info", json!({ "game": game }))?;
    known(&info).ok_or_else(|| failed(format!("{game} has no store id to make an entry with.")))
}

/// Changes the picks, then the menu.
fn change(cx: &Context, f: impl FnOnce(&mut Picks)) -> Result<(), ActionError> {
    let mut picks = Picks::load();
    let before = picks.clone();
    f(&mut picks);
    if picks != before {
        picks.save().map_err(failed)?;
    }
    if let Err(e) = sync(cx) {
        // not half done: the pick is as it was
        let _ = before.save();
        return Err(failed(e));
    }
    // also when no file changed (a game that isn't installed yet)
    cx.emit(Event::new("shortcuts.changed", Value::Null));
    Ok(())
}

/// The shortcuts module.
pub struct ShortcutsModule;

impl Module for ShortcutsModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "shortcuts",
            name: "Shortcuts",
            summary: "Your games in the desktop's application menu, each starting through Ludrift.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "shortcuts.list",
            "Shows which games are in the desktop's application menu: every installed one, or those you added.",
            Safety::Reads,
            |_, _: NoInput| Ok(Picks::load()),
        ));
        r.action(action(
            "shortcuts.add",
            "Puts a game in the desktop's application menu (while it's installed).",
            Safety::Changes,
            |cx, g: GameRef| {
                let k = find(cx, &g.game)?;
                change(cx, |p| {
                    p.games.insert(k.game.reference.clone());
                })?;
                Ok(json!({ "game": k.game.name, "in_menu": k.installed }))
            },
        ));
        r.action(action(
            "shortcuts.remove",
            "Takes a game out of the desktop's application menu.",
            Safety::Changes,
            |cx, g: GameRef| {
                let k = find(cx, &g.game)?;
                change(cx, |p| p.games.retain(|r| !k.references.contains(r)))?;
                let every = Picks::load().every;
                Ok(json!({ "game": k.game.name, "in_menu": every && k.installed }))
            },
        ));
        r.action(action(
            "shortcuts.every",
            "Puts every installed game in the desktop's application menu (on=false: only the ones you added).",
            Safety::Changes,
            |cx, i: Every| {
                change(cx, |p| p.every = i.on)?;
                Ok(Picks::load())
            },
        ));
        r.action(action(
            "shortcuts.sync",
            "Brings the application menu in step with the library (Ludrift does this by itself).",
            Safety::Changes,
            |cx, _: NoInput| {
                let (written, removed) = sync(cx).map_err(failed)?;
                Ok(json!({ "written": written, "removed": removed }))
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuphead(gui: &str) -> (String, String) {
        let game = Game {
            reference: "steam:268910".into(),
            name: "Cuphead".into(),
            cover: None,
        };
        (
            entry::file_stem(&game.reference),
            entry::text(&game, Path::new(gui), None),
        )
    }

    #[test]
    fn only_ludrifts_entries_are_touched() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("applications");
        std::fs::create_dir_all(&dir).unwrap();
        let theirs = dir.join("ludrift-notes.desktop");
        std::fs::write(&theirs, "[Desktop Entry]\nName=My notes\n").unwrap();
        std::fs::write(dir.join("firefox.desktop"), "[Desktop Entry]\n").unwrap();
        assert_eq!(write(&dir, &[cuphead("/a/ludrift-gui")]), Ok((1, 0)));
        assert_eq!(write(&dir, &[cuphead("/a/ludrift-gui")]), Ok((0, 0)));
        // Ludrift moved
        assert_eq!(write(&dir, &[cuphead("/b/ludrift-gui")]), Ok((1, 0)));
        // uninstalled
        assert_eq!(write(&dir, &[]), Ok((0, 1)));
        assert!(theirs.exists() && dir.join("firefox.desktop").exists());
        // a file of the user's where one of Ludrift's would go
        let there = dir.join("ludrift-steam-268910.desktop");
        std::fs::write(&there, "[Desktop Entry]\nName=Mine\n").unwrap();
        assert!(write(&dir, &[cuphead("/b/ludrift-gui")]).is_err());
        assert!(
            std::fs::read_to_string(&there)
                .unwrap()
                .contains("Name=Mine")
        );
    }

    #[test]
    fn the_copy_play_would_start() {
        let info = |preferred: Value, steam: bool| {
            json!({ "name": "Syberia", "art": { "cover": "/c.jpg" }, "preferred_store": preferred,
            "copies": [
                { "store": "steam", "store_id": "46500", "installed": steam },
                { "store": "gog", "store_id": "1207658847", "installed": true },
                { "store": "odd", "store_id": "no spaces allowed", "installed": true },
            ]})
        };
        let k = known(&info(Value::Null, true)).unwrap();
        assert_eq!(k.game.reference, "steam:46500");
        assert_eq!(k.references, ["steam:46500", "gog:1207658847"]);
        assert_eq!(
            known(&info("gog".into(), true)).unwrap().game.reference,
            "gog:1207658847"
        );
        // the preferred copy isn't installed
        assert_eq!(
            known(&info("steam".into(), false)).unwrap().game.reference,
            "gog:1207658847"
        );
    }
}
