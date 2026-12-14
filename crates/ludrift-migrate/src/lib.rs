//! Moving games in (SPEC.md section 8): the one-time step that brings games other launchers
//! installed into Ludrift's folders, without downloading them again. This is the only place
//! Ludrift reads other launchers, and only to bring their games in.
//!
//! - A Steam game moves into Ludrift's Steam: its folder, its manifest and its Proton prefix (where
//!   the saves of Windows games are) go into a library folder of Ludrift's Steam.
//! - A GOG game moves into `PC_Games/GOG`; an Epic game into `PC_Games/Epic`, and Ludrift's own
//!   legendary takes it on (`legendary import`, after the Epic sign-in). Their prefix goes into
//!   Ludrift's `Prefixes`.
//!
//! A game only ever moves on its own drive, which is a rename: instant, nothing copied. A game on
//! another drive than the main Ludrift folder goes into that drive's own Ludrift folder
//! (`<drive>/Ludrift`, SPEC.md section 6).

use ludrift_core::{ActionError, Event, Module, ModuleInfo, NoInput, Registrar, Safety, action};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// A game another launcher installed, and where it would go.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Candidate {
    /// `steam:<app id>`, `epic:<app name>`, `gog:<id>`.
    pub id: String,
    /// steam, epic or gog: the store it moves into.
    pub launcher: String,
    pub name: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub size_bytes: Option<u64>,
    /// Its prefix (the saves of a Windows game), when it has one.
    pub prefix: Option<PathBuf>,
}

/// What moving one game did.
#[derive(Clone, Debug, Serialize)]
pub struct Moved {
    pub id: String,
    pub name: String,
    pub moved: bool,
    /// What happened, in a few words.
    pub note: String,
}

fn device(p: &Path) -> Option<u64> {
    p.ancestors()
        .find_map(|a| std::fs::metadata(a).ok())
        .map(|m| m.dev())
}

/// The top folder of the drive `p` is on.
fn mount_root(p: &Path) -> PathBuf {
    let dev = device(p);
    let mut root = p.to_path_buf();
    for a in p.ancestors() {
        match std::fs::metadata(a) {
            Ok(m) if Some(m.dev()) == dev => root = a.to_path_buf(),
            Ok(_) => break,
            Err(_) => continue,
        }
    }
    root
}

/// The Ludrift folder on `p`'s drive: the main one when it's on that drive, else `<drive>/Ludrift`.
pub fn ludrift_folder_for(p: &Path, main: &Path) -> PathBuf {
    if device(p) == device(main) {
        main.to_path_buf()
    } else {
        mount_root(p).join("Ludrift")
    }
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

fn folder_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "game".into())
}

/// The games other launchers installed: the user's own Steam, and Heroic's (or legendary's) Epic and
/// GOG games. `home` is the user's home; `main` the main Ludrift folder.
pub fn scan(home: &Path, main: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    // the user's own Steam (never Ludrift's)
    let steam = ludrift_steam::steam_root(home);
    let ludrift_steam = ludrift_steam::steam_root(&main.join("Launchers/Steam/home"));
    if steam != ludrift_steam {
        for app in ludrift_steam::installed_apps(&steam)
            .into_iter()
            .filter(|a| a.is_game() && a.fully_installed)
        {
            let root = ludrift_folder_for(&app.install_dir, main);
            let prefix = app
                .library
                .join("steamapps/compatdata")
                .join(app.id.to_string());
            out.push(Candidate {
                id: format!("steam:{}", app.id),
                launcher: "steam".into(),
                name: app.name.clone(),
                to: root
                    .join("PC_Games/Steam/steamapps/common")
                    .join(folder_name(&app.install_dir)),
                from: app.install_dir,
                size_bytes: Some(app.size_on_disk).filter(|s| *s > 0),
                prefix: prefix.is_dir().then_some(prefix),
            });
        }
    }
    // Heroic's (or a plain legendary's) Epic games
    let heroic = home.join(".config/heroic");
    for installed in [
        heroic.join("legendaryConfig/legendary/installed.json"),
        home.join(".config/legendary/installed.json"),
    ] {
        let Some(Value::Object(games)) = read_json(&installed) else {
            continue;
        };
        for (app, g) in games {
            if g["is_dlc"].as_bool() == Some(true)
                || out.iter().any(|c| c.id == format!("epic:{app}"))
            {
                continue;
            }
            let Some(from) = g["install_path"].as_str().map(PathBuf::from) else {
                continue;
            };
            let root = ludrift_folder_for(&from, main);
            out.push(Candidate {
                id: format!("epic:{app}"),
                launcher: "epic".into(),
                name: g["title"].as_str().unwrap_or(&app).to_string(),
                to: root.join("PC_Games/Epic").join(folder_name(&from)),
                size_bytes: g["install_size"].as_u64(),
                prefix: heroic_prefix(&heroic, &app),
                from,
            });
        }
    }
    // Heroic's GOG games
    if let Some(list) = read_json(&heroic.join("gog_store/installed.json"))
        .and_then(|v| v["installed"].as_array().cloned())
    {
        for g in list {
            let (Some(id), Some(from)) = (
                g["appName"].as_str().map(str::to_string),
                g["install_path"].as_str().map(PathBuf::from),
            ) else {
                continue;
            };
            let root = ludrift_folder_for(&from, main);
            out.push(Candidate {
                id: format!("gog:{id}"),
                launcher: "gog".into(),
                name: folder_name(&from),
                to: root.join("PC_Games/GOG").join(folder_name(&from)),
                size_bytes: None,
                prefix: heroic_prefix(&heroic, &id),
                from,
            });
        }
    }
    out.retain(|c| c.from.is_dir() && c.from != c.to);
    out
}

/// The prefix Heroic made for a game.
fn heroic_prefix(heroic: &Path, id: &str) -> Option<PathBuf> {
    read_json(&heroic.join("GamesConfig").join(format!("{id}.json")))?[id]["winePrefix"]
        .as_str()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

/// Renames `from` to `to` (making `to`'s parent first). Never copies: a different drive is an error.
fn rename(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} is already there", to.display()));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::rename(from, to).map_err(|e| format!("{} can't move: {e}", from.display()))
}

/// Moves a Windows game's prefix into Ludrift's `Prefixes` (renamed on the same drive, else copied:
/// the old one then stays where it was).
fn move_prefix(prefix: &Path, name: &str) -> String {
    let to = ludrift_library::umu::prefix_dir(name);
    if to.exists() {
        return format!("its prefix is already at {}", to.display());
    }
    if rename(prefix, &to).is_ok() {
        return "prefix moved".into();
    }
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let copied = std::process::Command::new("cp")
        .arg("-a")
        .arg(prefix)
        .arg(&to)
        .status()
        .is_ok_and(|s| s.success());
    if copied {
        format!("prefix copied (the old one stays at {})", prefix.display())
    } else {
        format!("its prefix stays at {}", prefix.display())
    }
}

/// Moves one game in. `home` is the user's home (for their Steam).
pub fn move_in(c: &Candidate, home: &Path) -> Moved {
    let result = match c.launcher.as_str() {
        "steam" => move_steam(c, home),
        "epic" => move_epic(c),
        "gog" => move_gog(c),
        other => Err(format!("{other}: can't move these yet")),
    };
    match result {
        Ok(note) => Moved {
            id: c.id.clone(),
            name: c.name.clone(),
            moved: true,
            note,
        },
        Err(note) => Moved {
            id: c.id.clone(),
            name: c.name.clone(),
            moved: false,
            note,
        },
    }
}

/// The Ludrift folder a path like `<folder>/PC_Games/GOG/<Game>` is in.
fn ludrift_folder_of(game: &Path) -> Option<&Path> {
    game.ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == "PC_Games"))?
        .parent()
}

/// A game moved in on another drive makes the Ludrift folder there a library. Ludrift's Steam gets
/// it when it starts next.
fn add_library_of(game: &Path, steam: bool) {
    let Some(folder) = ludrift_folder_of(game) else {
        return;
    };
    let mut prefs = ludrift_core::prefs::Prefs::load();
    if !prefs.library_folders().iter().any(|l| l == folder) {
        prefs.add_library(folder);
        if let Err(e) = prefs.save() {
            eprintln!("ludrift: the library {} isn't saved: {e}", folder.display());
        }
    }
    let ludrift_steam = ludrift_store_steam::instance::Instance::ludrift();
    if steam && !ludrift_steam.running() {
        let _ = ludrift_store_steam::libraries::sync(&ludrift_steam);
    }
}

fn move_steam(c: &Candidate, home: &Path) -> Result<String, String> {
    let steam = ludrift_steam::steam_root(home);
    if ludrift_steam::steam_running(&steam) {
        return Err("your Steam is running: close it first".into());
    }
    let app = c.id.trim_start_matches("steam:");
    let old_apps = c
        .from
        .parent()
        .and_then(Path::parent)
        .ok_or("odd Steam folder")?
        .to_path_buf();
    let library =
        c.to.parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .ok_or("odd destination")?
            .to_path_buf();
    let new_apps = library.join("steamapps");
    rename(&c.from, &c.to)?;
    let manifest = format!("appmanifest_{app}.acf");
    rename(&old_apps.join(&manifest), &new_apps.join(&manifest))?;
    let mut note = String::from("moved into Ludrift's Steam");
    if let Some(prefix) = &c.prefix {
        let to = new_apps.join("compatdata").join(app);
        note = match rename(prefix, &to) {
            Ok(()) => format!("{note}, with its prefix"),
            Err(e) => format!("{note}; prefix not moved: {e}"),
        };
    }
    Ok(note)
}

fn move_epic(c: &Candidate) -> Result<String, String> {
    let app = c.id.trim_start_matches("epic:");
    let legendary_cfg = ludrift_core::dirs::config().join("legendary");
    if !legendary_cfg.join("user.json").is_file() {
        return Err("sign in to Epic Games first".into());
    }
    rename(&c.from, &c.to)?;
    let legendary = ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::LEGENDARY,
    )?;
    let ok = std::process::Command::new(legendary)
        .args(["import", app])
        .arg(&c.to)
        .env("LEGENDARY_CONFIG_PATH", &legendary_cfg)
        .stdin(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let mut note = if ok {
        "moved; Ludrift's legendary took it on".to_string()
    } else {
        format!(
            "moved to {}, but legendary didn't take it on",
            c.to.display()
        )
    };
    if let Some(prefix) = &c.prefix {
        note = format!("{note}; {}", move_prefix(prefix, &c.name));
    }
    Ok(note)
}

fn move_gog(c: &Candidate) -> Result<String, String> {
    rename(&c.from, &c.to)?;
    let mut note = "moved into PC_Games/GOG".to_string();
    if let Some(prefix) = &c.prefix {
        note = format!("{note}; {}", move_prefix(prefix, &c.name));
    }
    Ok(note)
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    /// The games to move in, as `migrate scan` names them (steam:<id>, epic:<name>, gog:<id>);
    /// empty: all of them.
    #[serde(default)]
    games: Vec<String>,
}

pub struct MigrateModule;

impl Module for MigrateModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "migrate",
            name: "Moving games in",
            summary: "Brings games other launchers installed into Ludrift's folders, without downloading again.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "migrate.scan",
            "Lists the games other launchers installed (your own Steam, Heroic's Epic and GOG games) and where each would go.",
            Safety::Reads,
            |_, _: NoInput| {
                let main = ludrift_core::prefs::Prefs::load().folder();
                Ok(scan(&home(), &main))
            },
        ));
        r.action(action(
            "migrate.move",
            "Moves games in from other launchers (on their own drive: instant, nothing downloaded). Their old launchers can be uninstalled afterwards.",
            Safety::NeverForAi,
            |cx, i: MoveInput| {
                let main = ludrift_core::prefs::Prefs::load().folder();
                let home = home();
                let results: Vec<Moved> = scan(&home, &main)
                    .iter()
                    .filter(|c| i.games.is_empty() || i.games.contains(&c.id))
                    .map(|c| {
                        let moved = move_in(c, &home);
                        // here, not in move_in: its tests mustn't touch the user's preferences
                        if moved.moved {
                            add_library_of(&c.to, c.launcher == "steam");
                        }
                        moved
                    })
                    .collect();
                if results.iter().any(|m| m.moved) {
                    cx.emit(Event::new(
                        "library.changed",
                        serde_json::json!({ "moved_in": results.iter().filter(|m| m.moved).count() }),
                    ));
                }
                if results.is_empty() {
                    return Err(ActionError::failed("no games to move in"));
                }
                Ok(results)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_moves_a_gog_game_on_its_drive() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let game = d.path().join("Games/GOG/Unreal");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("goggame-1207658924.info"), "{}").unwrap();
        let gog = home.join(".config/heroic/gog_store");
        std::fs::create_dir_all(&gog).unwrap();
        std::fs::write(
            gog.join("installed.json"),
            format!(
                r#"{{"installed": [{{"appName": "1207658924", "install_path": "{}"}}]}}"#,
                game.display()
            ),
        )
        .unwrap();
        let main = d.path().join("Ludrift");
        let found = scan(&home, &main);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "gog:1207658924");
        assert_eq!(
            found[0].to,
            main.join("PC_Games/GOG/Unreal"),
            "same drive: the main folder"
        );
        let r = move_in(&found[0], &home);
        assert!(r.moved, "{}", r.note);
        assert!(
            main.join("PC_Games/GOG/Unreal/goggame-1207658924.info")
                .is_file()
        );
        assert!(!game.exists());
        assert!(scan(&home, &main).is_empty(), "nothing left to move");
    }

    #[test]
    fn the_library_a_game_moved_to() {
        let of = |p| ludrift_folder_of(Path::new(p)).map(|f| f.display().to_string());
        assert_eq!(
            of("/mnt/D/Ludrift/PC_Games/Steam/steamapps/common/Game").as_deref(),
            Some("/mnt/D/Ludrift")
        );
        assert_eq!(of("/mnt/D/Other/Game"), None);
    }

    #[test]
    fn never_moves_over_something_there() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a")).unwrap();
        std::fs::create_dir_all(d.path().join("b")).unwrap();
        assert!(rename(&d.path().join("a"), &d.path().join("b")).is_err());
        assert!(d.path().join("a").is_dir());
    }
}
