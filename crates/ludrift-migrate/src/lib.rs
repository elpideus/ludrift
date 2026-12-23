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
//! A game only ever moves on its own drive, which is a rename: instant, nothing copied. It goes into
//! the library Ludrift has on that drive; without one, a new library is made there
//! (`<drive>/Ludrift`, SPEC.md section 6). Games Ludrift has already stay where they are.

use ludrift_core::{
    ActionError, Event, Module, ModuleInfo, NoInput, Progress, Registrar, Safety, action, files,
};
use ludrift_store_steam::libraries;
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

/// Where Ludrift keeps its games.
pub struct Ludrift {
    /// Its libraries, the main folder first.
    pub libraries: Vec<PathBuf>,
    /// The library games go into first.
    pub preferred: PathBuf,
    /// Its legendary's files.
    pub legendary: PathBuf,
}

impl Ludrift {
    fn load() -> Ludrift {
        let prefs = ludrift_core::prefs::Prefs::load();
        Ludrift {
            libraries: prefs.library_folders(),
            preferred: ludrift_library::folders::preferred(&prefs),
            legendary: ludrift_core::dirs::config().join("legendary"),
        }
    }

    fn main(&self) -> &Path {
        &self.libraries[0]
    }

    /// The library on `game`'s drive, else a new one there.
    fn library_for(&self, game: &Path) -> PathBuf {
        let drive = device(game);
        std::iter::once(&self.preferred)
            .chain(&self.libraries)
            // the main folder is made when it's needed; another one that's gone is an unplugged drive
            .filter(|l| *l == self.main() || l.is_dir())
            .find(|l| device(l) == drive)
            .cloned()
            .unwrap_or_else(|| mount_root(game).join("Ludrift"))
    }

    fn has_steam(&self, app: u64) -> bool {
        let manifest = format!("PC_Games/Steam/steamapps/appmanifest_{app}.acf");
        self.libraries.iter().any(|l| l.join(&manifest).is_file())
    }

    fn has_epic(&self, app: &str) -> bool {
        read_json(&self.legendary.join("installed.json")).is_some_and(|v| v[app].is_object())
    }

    fn has_gog(&self, id: &str) -> bool {
        let info = format!("goggame-{id}.info");
        self.libraries
            .iter()
            .filter_map(|l| std::fs::read_dir(l.join("PC_Games/GOG")).ok())
            .flat_map(|games| games.flatten())
            .any(|g| g.path().join(&info).is_file())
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

/// The games other launchers installed and Ludrift doesn't have: the user's own Steam's, and
/// Heroic's (or legendary's) Epic and GOG games. `home` is the user's home.
pub fn scan(home: &Path, ludrift: &Ludrift) -> Vec<Candidate> {
    let mut out = Vec::new();
    // the user's own Steam (never Ludrift's)
    let steam = ludrift_steam::steam_root(home);
    let ludrift_steam = ludrift_steam::steam_root(&ludrift.main().join("Launchers/Steam/home"));
    if steam != ludrift_steam {
        for app in ludrift_steam::installed_apps(&steam)
            .into_iter()
            .filter(|a| a.is_game() && a.fully_installed && !ludrift.has_steam(a.id))
        {
            let root = ludrift.library_for(&app.install_dir);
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
                || ludrift.has_epic(&app)
            {
                continue;
            }
            let Some(from) = g["install_path"].as_str().map(PathBuf::from) else {
                continue;
            };
            let root = ludrift.library_for(&from);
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
            if ludrift.has_gog(id.as_str()) {
                continue;
            }
            let root = ludrift.library_for(&from);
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

/// Puts a folder at `to`: renamed on the same drive, else copied, checked, and the old one removed.
fn move_folder(from: &Path, to: &Path) -> Result<(), String> {
    files::move_folder(from, to, &quiet())?.finish()
}

/// A rename has nothing to tell.
fn quiet() -> Progress<'static> {
    Progress::new(&|_, _| (), &|| false)
}

/// Moves a Windows game's prefix into Ludrift's `Prefixes`.
fn move_prefix(prefix: &Path, name: &str) -> String {
    match move_folder(prefix, &ludrift_library::umu::prefix_dir(name)) {
        Ok(()) => "prefix moved".into(),
        Err(e) => format!("its prefix stays at {}: {e}", prefix.display()),
    }
}

/// Moves one game in. `home` is the user's home (for their Steam).
pub fn move_in(c: &Candidate, home: &Path, ludrift: &Ludrift) -> Moved {
    let result = match c.launcher.as_str() {
        "steam" => move_steam(c, home, ludrift),
        "epic" => move_epic(c, ludrift),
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
        let _ = libraries::sync(&ludrift_steam);
    }
}

/// Its folder, workshop files, prefix and manifest go into Ludrift's Steam; failed, all is as it was.
fn move_steam(c: &Candidate, home: &Path, ludrift: &Ludrift) -> Result<String, String> {
    if ludrift_steam::steam_running(&ludrift_steam::steam_root(home)) {
        return Err("your Steam is running: close it first".into());
    }
    let app = c.id.trim_start_matches("steam:");
    let app = app.parse().map_err(|_| "odd Steam app id")?;
    let from = c.from.ancestors().nth(2).ok_or("odd Steam folder")?;
    let library = ludrift_folder_of(&c.to).ok_or("odd destination")?;
    let steam = library.join("PC_Games/Steam");
    if library != ludrift.main() {
        // prefixes are kept in the main library, wherever the game is
        libraries::prepare(&steam, &ludrift.main().join("PC_Games/Steam"))?;
    }
    libraries::move_game(from, &steam.join("steamapps"), app, &quiet())?;
    Ok(match c.prefix {
        Some(_) => "moved into Ludrift's Steam, with its prefix".into(),
        None => "moved into Ludrift's Steam".into(),
    })
}

fn move_epic(c: &Candidate, ludrift: &Ludrift) -> Result<String, String> {
    let app = c.id.trim_start_matches("epic:");
    if !ludrift.legendary.join("user.json").is_file() {
        return Err("sign in to Epic Games first".into());
    }
    let legendary = ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::LEGENDARY,
    )?;
    move_folder(&c.from, &c.to)?;
    let ok = std::process::Command::new(legendary)
        .args(["import", app])
        .arg(&c.to)
        .env("LEGENDARY_CONFIG_PATH", &ludrift.legendary)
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
    move_folder(&c.from, &c.to)?;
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
            "Lists the games other launchers installed (your own Steam, Heroic's Epic and GOG games) that Ludrift doesn't have, and where each would go.",
            Safety::Reads,
            |_, _: NoInput| {
                Ok(scan(&home(), &Ludrift::load()))
            },
        ));
        r.action(action(
            "migrate.move",
            "Moves games in from other launchers (on their own drive: instant, nothing downloaded). Their old launchers can be uninstalled afterwards.",
            Safety::NeverForAi,
            |cx, i: MoveInput| {
                let (home, ludrift) = (home(), Ludrift::load());
                let results: Vec<Moved> = scan(&home, &ludrift)
                    .iter()
                    .filter(|c| i.games.is_empty() || i.games.contains(&c.id))
                    .map(|c| {
                        let moved = move_in(c, &home, &ludrift);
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
    use std::fs;

    /// Ludrift with these libraries in `d`, the last one games go into first.
    fn ludrift(d: &Path, libraries: &[&str]) -> Ludrift {
        let libraries: Vec<PathBuf> = libraries.iter().map(|l| d.join(l)).collect();
        for l in &libraries {
            fs::create_dir_all(l).unwrap();
        }
        Ludrift {
            preferred: libraries.last().unwrap().clone(),
            libraries,
            legendary: d.join("legendary"),
        }
    }

    /// A game in the user's own Steam, with its prefix and shaders.
    fn on_steam(home: &Path, app: u64, name: &str) {
        let apps = home.join(".local/share/Steam/steamapps");
        fs::create_dir_all(apps.join("common").join(name)).unwrap();
        fs::write(apps.join("common").join(name).join("game.exe"), "MZ").unwrap();
        let prefix = apps.join(format!("compatdata/{app}/pfx"));
        fs::create_dir_all(&prefix).unwrap();
        fs::write(prefix.join("save"), name).unwrap();
        fs::create_dir_all(apps.join(format!("shadercache/{app}"))).unwrap();
        fs::write(
            apps.join(format!("appmanifest_{app}.acf")),
            format!(
                "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"{name}\"\n}}\n"
            ),
        )
        .unwrap();
    }

    /// Heroic's list with one GOG game, in `d`.
    fn on_gog(d: &Path, home: &Path) -> PathBuf {
        let game = d.join("Games/GOG/Unreal");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("goggame-1207658924.info"), "{}").unwrap();
        let gog = home.join(".config/heroic/gog_store");
        fs::create_dir_all(&gog).unwrap();
        fs::write(
            gog.join("installed.json"),
            format!(
                r#"{{"installed": [{{"appName": "1207658924", "install_path": "{}"}}]}}"#,
                game.display()
            ),
        )
        .unwrap();
        game
    }

    #[test]
    fn a_steam_game_goes_into_the_library_there_with_its_prefix() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let ludrift = ludrift(d.path(), &["Main", "Games/Ludrift"]);
        on_steam(&home, 46500, "Syberia");
        let found = scan(&home, &ludrift);
        assert_eq!(found.len(), 1);
        let apps = d.path().join("Games/Ludrift/PC_Games/Steam/steamapps");
        assert_eq!(found[0].to, apps.join("common/Syberia"));
        let r = move_in(&found[0], &home, &ludrift);
        assert!(r.moved, "{}", r.note);
        assert!(apps.join("common/Syberia/game.exe").is_file());
        assert!(apps.join("appmanifest_46500.acf").is_file());
        // its prefix is with the main library's, and seen from the game's
        let save = "PC_Games/Steam/steamapps/compatdata/46500/pfx/save";
        assert!(
            !d.path()
                .join("Main/PC_Games/Steam/steamapps/compatdata")
                .is_symlink()
        );
        assert!(d.path().join("Main").join(save).is_file());
        assert!(d.path().join("Games/Ludrift").join(save).is_file());
        let old = home.join(".local/share/Steam/steamapps");
        for gone in [
            "common/Syberia",
            "compatdata/46500",
            "appmanifest_46500.acf",
        ] {
            assert!(!old.join(gone).exists(), "{gone}");
        }
        assert!(scan(&home, &ludrift).is_empty(), "nothing left to move");
    }

    #[test]
    fn a_steam_game_goes_into_the_main_folder() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let ludrift = ludrift(d.path(), &["Main"]);
        on_steam(&home, 46500, "Syberia");
        let r = move_in(&scan(&home, &ludrift)[0], &home, &ludrift);
        assert!(r.moved, "{}", r.note);
        let apps = d.path().join("Main/PC_Games/Steam/steamapps");
        assert!(apps.join("common/Syberia/game.exe").is_file());
        assert!(apps.join("compatdata/46500/pfx/save").is_file());
    }

    #[test]
    fn games_ludrift_has_stay_where_they_are() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let ludrift = ludrift(d.path(), &["Main", "Games/Ludrift"]);
        on_steam(&home, 46500, "Syberia");
        on_gog(d.path(), &home);
        let epic = home.join(".config/legendary");
        fs::create_dir_all(&epic).unwrap();
        let installed = format!(
            r#"{{"Sugar": {{"title": "Rocket League", "install_path": "{}"}}}}"#,
            home.display()
        );
        fs::write(epic.join("installed.json"), &installed).unwrap();
        assert_eq!(scan(&home, &ludrift).len(), 3);
        // each in another library than the one it would go into
        let games = d.path().join("Main/PC_Games");
        fs::create_dir_all(games.join("Steam/steamapps")).unwrap();
        fs::write(games.join("Steam/steamapps/appmanifest_46500.acf"), "").unwrap();
        fs::create_dir_all(games.join("GOG/Unreal Gold")).unwrap();
        fs::write(games.join("GOG/Unreal Gold/goggame-1207658924.info"), "").unwrap();
        fs::create_dir_all(&ludrift.legendary).unwrap();
        fs::write(ludrift.legendary.join("installed.json"), &installed).unwrap();
        assert_eq!(scan(&home, &ludrift), []);
    }

    #[test]
    fn a_drive_without_a_library_gets_one() {
        let (Ok(d), Ok(other)) = (tempfile::tempdir_in("/dev/shm"), tempfile::tempdir_in("."))
        else {
            return;
        };
        let mut ludrift = ludrift(d.path(), &["Main"]);
        assert_eq!(ludrift.library_for(d.path()), d.path().join("Main"));
        let new = ludrift.library_for(other.path());
        assert_eq!(new, mount_root(other.path()).join("Ludrift"));
        // an unplugged library isn't on the drive its folder would be on
        ludrift.libraries.push(other.path().join("unplugged"));
        assert_eq!(ludrift.library_for(other.path()), new);
        ludrift.libraries.push(other.path().to_path_buf());
        assert_eq!(ludrift.library_for(other.path()), other.path());
    }

    #[test]
    fn finds_and_moves_a_gog_game_on_its_drive() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let game = on_gog(d.path(), &home);
        let ludrift = ludrift(d.path(), &["Ludrift"]);
        let main = ludrift.main();
        let found = scan(&home, &ludrift);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "gog:1207658924");
        assert_eq!(
            found[0].to,
            main.join("PC_Games/GOG/Unreal"),
            "same drive: the main folder"
        );
        // never over something that's there
        fs::create_dir_all(&found[0].to).unwrap();
        assert!(!move_in(&found[0], &home, &ludrift).moved);
        assert!(game.join("goggame-1207658924.info").is_file());
        fs::remove_dir(&found[0].to).unwrap();
        let r = move_in(&found[0], &home, &ludrift);
        assert!(r.moved, "{}", r.note);
        assert!(
            main.join("PC_Games/GOG/Unreal/goggame-1207658924.info")
                .is_file()
        );
        assert!(!game.exists());
        assert!(scan(&home, &ludrift).is_empty(), "nothing left to move");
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
}
