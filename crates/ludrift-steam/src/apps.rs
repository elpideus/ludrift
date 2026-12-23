//! Games installed from Steam, the signed-in user, their playtime, and Steam's cached artwork.

use crate::{Vdf, libraries};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A game (or tool) installed from Steam: what its `appmanifest_<id>.acf` says.
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledApp {
    pub id: u64,
    pub name: String,
    /// the library folder it's in (the one holding `steamapps/`)
    pub library: PathBuf,
    /// `<library>/steamapps/common/<installdir>`
    pub install_dir: PathBuf,
    pub size_on_disk: u64,
    /// when Steam last started it (Unix seconds)
    pub last_played: Option<u64>,
    /// false while it's downloading, updating or broken (StateFlags without "fully installed")
    pub fully_installed: bool,
    /// Steam found a newer version and hasn't fetched it yet (StateFlags "update required")
    pub update_waits: bool,
    /// a soundtrack: Steam installs those in `steamapps/music/`
    pub is_music: bool,
}

impl InstalledApp {
    /// Proton, the Steam Linux Runtimes and the redistributables: installed like games, but tools.
    pub fn is_tool(&self) -> bool {
        is_tool(self.id, &self.name)
    }

    /// Neither one of Steam's tools nor a soundtrack.
    pub fn is_game(&self) -> bool {
        !self.is_tool() && !self.is_music
    }
}

/// Steam's own tools, which appear in libraries like games.
const TOOL_IDS: &[u64] = &[
    228980,  // Steamworks Common Redistributables
    1070560, // Steam Linux Runtime 1.0 (scout)
    1391110, // Steam Linux Runtime 2.0 (soldier)
    1628350, // Steam Linux Runtime 3.0 (sniper)
    4183110, // Steam Linux Runtime 4.0
    1493710, // Proton Experimental
    2180100, // Proton Hotfix
    1420170, // Proton 5.13
    1580130, // Proton 6.3
    1887720, // Proton 7.0
    2348590, // Proton 8.0
    2805730, // Proton 9.0
];

/// Whether an app is one of Steam's tools rather than a game.
pub fn is_tool(id: u64, name: &str) -> bool {
    TOOL_IDS.contains(&id)
        || name.starts_with("Proton ")
        || name.starts_with("Steam Linux Runtime")
        || name == "Steamworks Common Redistributables"
}

/// Every app installed in every Steam library, games and tools (see [`InstalledApp::is_tool`]).
/// An app listed in two libraries appears once, from the first.
pub fn installed_apps(steam_root: &Path) -> Vec<InstalledApp> {
    let mut out: Vec<InstalledApp> = Vec::new();
    for library in libraries(steam_root) {
        let Ok(entries) = std::fs::read_dir(library.join("steamapps")) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"))
            })
            .collect();
        files.sort();
        for file in files {
            if let Some(app) = read_manifest(&file, &library)
                && !out.iter().any(|a| a.id == app.id)
            {
                out.push(app);
            }
        }
    }
    out
}

fn read_manifest(file: &Path, library: &Path) -> Option<InstalledApp> {
    let vdf = Vdf::parse(&std::fs::read_to_string(file).ok()?);
    let state = vdf.get("AppState")?;
    let text = |k: &str| state.get(k).and_then(Vdf::str);
    let number = |k: &str| text(k).and_then(|v| v.parse::<u64>().ok());
    let id = number("appid")?;
    let name = text("name").unwrap_or("").trim().to_string();
    let dir = text("installdir").unwrap_or("");
    let common = library.join("steamapps/common").join(dir);
    let music = library.join("steamapps/music").join(dir);
    let is_music = !dir.is_empty() && !common.exists() && music.exists();
    let install_dir = if is_music { music } else { common };
    Some(InstalledApp {
        id,
        name,
        library: library.to_path_buf(),
        install_dir,
        size_on_disk: number("SizeOnDisk").unwrap_or(0),
        last_played: number("LastPlayed").filter(|t| *t > 0),
        fully_installed: number("StateFlags").is_some_and(|f| f & 4 != 0),
        update_waits: number("StateFlags").is_some_and(|f| f & 6 == 6),
        is_music,
    })
}

/// What an installed game's manifest says about its DLC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManifestDlc {
    /// Its installed depots: (depot, the DLC it belongs to, when the manifest says).
    pub depots: Vec<(u64, Option<u64>)>,
    /// The DLC the user turned off for it (`DisabledDLC`).
    pub disabled: Vec<u64>,
}

/// The DLC side of an installed game's `appmanifest_<id>.acf`, from the first library that has it.
/// None: not installed.
pub fn manifest_dlc(steam_root: &Path, id: u64) -> Option<ManifestDlc> {
    libraries(steam_root).into_iter().find_map(|library| {
        let file = library
            .join("steamapps")
            .join(format!("appmanifest_{id}.acf"));
        let text = std::fs::read_to_string(file).ok()?;
        let state = Vdf::parse(&text).get("AppState")?.clone();
        let number = |v: Option<&Vdf>| v.and_then(Vdf::str)?.trim().parse::<u64>().ok();
        let depots = state
            .get("InstalledDepots")
            .map(Vdf::entries)
            .unwrap_or_default()
            .iter()
            .filter_map(|(depot, d)| Some((depot.parse().ok()?, number(d.get("dlcappid")))))
            .collect();
        let mut disabled: Vec<u64> = ["UserConfig", "MountedConfig"]
            .iter()
            .filter_map(|c| state.path(&[c, "DisabledDLC"]).and_then(Vdf::str))
            .flat_map(|list| list.split(',').filter_map(|n| n.trim().parse().ok()))
            .collect();
        disabled.sort_unstable();
        disabled.dedup();
        Some(ManifestDlc { depots, disabled })
    })
}

/// The signed-in Steam user's account id: the name of their `userdata/` folder.
///
/// From Steam's registry (`~/.steam/registry.vdf`): the user of the running Steam, else the one it
/// signs in automatically (matched in `config/loginusers.vdf`). Else the user whose
/// `localconfig.vdf` was written last.
pub fn active_user(steam_root: &Path) -> Option<u32> {
    let home = crate::home_of(steam_root);
    if let Some(registry) = home
        .map(|h| h.join(".steam/registry.vdf"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| Vdf::parse(&t))
    {
        let steam = registry.path(&["Registry", "HKCU", "Software", "Valve", "Steam"]);
        if let Some(id) = steam
            .and_then(|s| s.path(&["ActiveProcess", "ActiveUser"]))
            .and_then(Vdf::str)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|id| *id != 0)
            .filter(|id| steam_root.join("userdata").join(id.to_string()).is_dir())
        {
            return Some(id);
        }
        if let Some(name) = steam
            .and_then(|s| s.get("AutoLoginUser"))
            .and_then(Vdf::str)
            && let Some(id) = account_for_login(steam_root, name)
        {
            return Some(id);
        }
    }
    most_recent_user(steam_root)
}

/// The account id of a login name, from `config/loginusers.vdf`.
fn account_for_login(steam_root: &Path, login: &str) -> Option<u32> {
    let text = std::fs::read_to_string(steam_root.join("config/loginusers.vdf")).ok()?;
    let users = Vdf::parse(&text);
    users
        .get("users")?
        .entries()
        .iter()
        .find_map(|(steam_id, user)| {
            let name = user.get("AccountName").and_then(Vdf::str)?;
            if !name.eq_ignore_ascii_case(login) {
                return None;
            }
            let id64: u64 = steam_id.parse().ok()?;
            // a SteamID64 is the account id plus this base
            u32::try_from(id64.checked_sub(76_561_197_960_265_728)?).ok()
        })
}

fn most_recent_user(steam_root: &Path) -> Option<u32> {
    std::fs::read_dir(steam_root.join("userdata"))
        .ok()?
        .flatten()
        .filter_map(|e| {
            let id: u32 = e.file_name().to_str()?.parse().ok()?;
            let modified = std::fs::metadata(e.path().join("config/localconfig.vdf"))
                .and_then(|m| m.modified())
                .ok()?;
            Some((modified, id))
        })
        .max()
        .map(|(_, id)| id)
}

/// What the signed-in user's Steam knows about one of their games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserApp {
    pub playtime_minutes: u64,
    /// Unix seconds
    pub last_played: Option<u64>,
}

/// The signed-in user's `localconfig.vdf`.
fn local_config(steam_root: &Path) -> Option<Vdf> {
    let path = steam_root
        .join("userdata")
        .join(active_user(steam_root)?.to_string())
        .join("config/localconfig.vdf");
    Some(Vdf::parse(&std::fs::read_to_string(path).ok()?))
}

/// Where their games are in it.
const LOCAL_APPS: &[&str] = &["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];

/// The version of one of a game's licenses (`<app>_eula_<n>`) the signed-in user accepted in this
/// Steam.
pub fn accepted_license(steam_root: &Path, app: u64, license: &str) -> Option<u64> {
    local_config(steam_root)?
        .path(LOCAL_APPS)?
        .path(&[&app.to_string(), license])?
        .str()?
        .parse()
        .ok()
}

/// Playtime and last-played time of every game the signed-in user has played, from their
/// `localconfig.vdf`.
pub fn user_apps(steam_root: &Path) -> HashMap<u64, UserApp> {
    let mut out = HashMap::new();
    let vdf = local_config(steam_root);
    let Some(apps) = vdf.as_ref().and_then(|v| v.path(LOCAL_APPS)) else {
        return out;
    };
    for (id, app) in apps.entries() {
        let Ok(id) = id.parse::<u64>() else { continue };
        let number = |k: &str| {
            app.get(k)
                .and_then(Vdf::str)
                .and_then(|v| v.parse::<u64>().ok())
        };
        let playtime = number("Playtime");
        let entry = UserApp {
            playtime_minutes: playtime.unwrap_or(0),
            // installing a game writes it too, with no playtime
            last_played: number("LastPlayed").filter(|t| *t > 0 && playtime.is_some()),
        };
        if entry != UserApp::default() {
            out.insert(id, entry);
        }
    }
    out
}

/// Steam's cached artwork for a game, in `appcache/librarycache/<id>/`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Art {
    /// portrait box art (600×900)
    pub cover: Option<PathBuf>,
    /// the wide background behind the game's page
    pub hero: Option<PathBuf>,
    /// the title as a transparent image
    pub logo: Option<PathBuf>,
    /// the store's wide header (460×215)
    pub header: Option<PathBuf>,
    /// the small square icon
    pub icon: Option<PathBuf>,
}

/// The cached artwork Steam has for a game. Missing files stay `None`.
///
/// Older Steam keeps the files directly in the game's folder; newer Steam puts each in a subfolder
/// named by its hash, with newer names (`library_capsule.jpg` for the cover).
pub fn art(steam_root: &Path, id: u64) -> Art {
    let dir = steam_root
        .join("appcache/librarycache")
        .join(id.to_string());
    let mut folders = vec![dir.clone()];
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut subs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subs.sort();
        folders.extend(subs);
    }
    let file = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| folders.iter().map(|f| f.join(n)).find(|p| p.is_file()))
    };
    // the icon is the only file named by its hash (40 hex characters)
    let icon = std::fs::read_dir(&dir).ok().and_then(|entries| {
        entries.flatten().map(|e| e.path()).find(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit()))
        })
    });
    Art {
        cover: file(&[
            "library_600x900_2x.jpg",
            "library_600x900.jpg",
            "library_capsule_2x.jpg",
            "library_capsule.jpg",
        ]),
        hero: file(&["library_hero_2x.jpg", "library_hero.jpg"]),
        logo: file(&["logo_2x.png", "logo.png"]),
        header: file(&[
            "header_2x.jpg",
            "header.jpg",
            "library_header_2x.jpg",
            "library_header.jpg",
        ]),
        icon,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn manifest(id: u64, name: &str, dir: &str, flags: u32) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"{dir}\"\n\t\"SizeOnDisk\"\t\t\"1000\"\n\t\"LastPlayed\"\t\t\"1700000000\"\n}}\n"
        )
    }

    #[test]
    fn finds_games_in_every_library_and_spots_tools() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        write(
            &root.path().join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                root.path().display(),
                other.path().display()
            ),
        );
        write(
            &root.path().join("steamapps/appmanifest_46500.acf"),
            &manifest(46500, "Syberia", "Syberia", 4),
        );
        write(
            &other.path().join("steamapps/appmanifest_1493710.acf"),
            &manifest(1493710, "Proton Experimental", "Proton - Experimental", 4),
        );
        write(
            &other.path().join("steamapps/appmanifest_230410.acf"),
            &manifest(230410, "Warframe", "Warframe", 1026),
        );
        let apps = installed_apps(root.path());
        assert_eq!(apps.len(), 3);
        let syberia = apps.iter().find(|a| a.id == 46500).unwrap();
        assert_eq!(syberia.name, "Syberia");
        assert_eq!(
            syberia.install_dir,
            root.path().join("steamapps/common/Syberia")
        );
        assert_eq!(syberia.size_on_disk, 1000);
        assert_eq!(syberia.last_played, Some(1_700_000_000));
        assert!(syberia.fully_installed && !syberia.is_tool());
        assert!(apps.iter().find(|a| a.id == 1493710).unwrap().is_tool());
        assert!(
            !apps
                .iter()
                .find(|a| a.id == 230410)
                .unwrap()
                .fully_installed,
            "updating"
        );

        // a soundtrack lives in steamapps/music
        write(
            &root.path().join("steamapps/appmanifest_5.acf"),
            &manifest(5, "Game - Soundtrack", "Game Soundtrack", 4),
        );
        fs::create_dir_all(root.path().join("steamapps/music/Game Soundtrack")).unwrap();
        let ost = installed_apps(root.path())
            .into_iter()
            .find(|a| a.id == 5)
            .unwrap();
        assert!(ost.is_music && !ost.is_game());
        assert_eq!(
            ost.install_dir,
            root.path().join("steamapps/music/Game Soundtrack")
        );
    }

    #[test]
    fn a_games_manifest_tells_its_dlc() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(manifest_dlc(root.path(), 268910), None, "not installed");
        write(
            &root.path().join("steamapps/appmanifest_268910.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"268910\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"268911\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"1\"\n\t\t\t\"size\"\t\t\"2\"\n\t\t}\n\t\t\"1117850\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"3\"\n\t\t\t\"dlcappid\"\t\t\"1117850\"\n\t\t}\n\t}\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t\t\"DisabledDLC\"\t\t\"5,4\"\n\t}\n\t\"MountedConfig\"\n\t{\n\t\t\"DisabledDLC\"\t\t\"4\"\n\t}\n}\n",
        );
        let dlc = manifest_dlc(root.path(), 268910).unwrap();
        assert_eq!(dlc.depots, [(268911, None), (1117850, Some(1117850))]);
        assert_eq!(dlc.disabled, [4, 5]);
        // nothing turned off, nothing beyond the game
        write(
            &root.path().join("steamapps/appmanifest_620.acf"),
            &manifest(620, "Portal 2", "Portal 2", 4),
        );
        assert_eq!(manifest_dlc(root.path(), 620), Some(ManifestDlc::default()));
    }

    #[test]
    fn reads_playtime_of_the_most_recent_user() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("userdata/42/config/localconfig.vdf"),
            "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"46500\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"46500_eula_0\"\t\t\"3\"\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1700000000\"\n\t\t\t\t\t\t\"Playtime\"\t\t\"95\"\n\t\t\t\t\t}\n\t\t\t\t\t\"7\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1700000000\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
        );
        // with no registry.vdf for this fake root, the most recently written localconfig wins
        assert_eq!(most_recent_user(root.path()), Some(42));
        let apps = {
            // user_apps goes through active_user, which reads $HOME: point HOME at nothing
            let saved = std::env::var_os("HOME");
            // SAFETY: tests in this module don't read HOME concurrently with this one
            unsafe { std::env::set_var("HOME", root.path().join("no-home")) };
            let apps = user_apps(root.path());
            match saved {
                Some(h) => unsafe { std::env::set_var("HOME", h) },
                None => unsafe { std::env::remove_var("HOME") },
            }
            apps
        };
        assert_eq!(
            apps.get(&46500),
            Some(&UserApp {
                playtime_minutes: 95,
                last_played: Some(1_700_000_000)
            })
        );
        assert!(!apps.contains_key(&7), "apps never played are left out");
        let license = |app| accepted_license(root.path(), app, &format!("{app}_eula_0"));
        assert_eq!(
            (license(46500), license(7), license(1)),
            (Some(3), None, None)
        );
    }

    #[test]
    fn finds_cached_art() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("appcache/librarycache/46500");
        for f in [
            "library_600x900.jpg",
            "logo.png",
            "6b0312cda02f5f777efa2f3318c307ff9acafbb5.jpg",
        ] {
            write(&dir.join(f), "x");
        }
        let a = art(root.path(), 46500);
        assert_eq!(a.cover, Some(dir.join("library_600x900.jpg")));
        assert_eq!(a.logo, Some(dir.join("logo.png")));
        assert_eq!(a.hero, None);
        assert_eq!(
            a.icon,
            Some(dir.join("6b0312cda02f5f777efa2f3318c307ff9acafbb5.jpg"))
        );
    }

    #[test]
    fn finds_art_in_hash_named_subfolders() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("appcache/librarycache/230410");
        write(
            &dir.join("10186eb5fae6905c6e54f3e12affd6bcc8ffea1c/library_capsule.jpg"),
            "x",
        );
        write(
            &dir.join("7831629acc4cfabda13881f29a45ed1e430b7bfd/library_hero.jpg"),
            "x",
        );
        write(
            &dir.join("7831629acc4cfabda13881f29a45ed1e430b7bfd/library_hero_blur.jpg"),
            "x",
        );
        write(
            &dir.join("c874353c01f8bb25059a0adb2334095190a98c9f/logo.png"),
            "x",
        );
        let a = art(root.path(), 230410);
        assert!(a.cover.unwrap().ends_with("library_capsule.jpg"));
        assert!(a.hero.unwrap().ends_with("library_hero.jpg"));
        assert!(a.logo.unwrap().ends_with("logo.png"));
    }

    #[test]
    fn login_names_map_to_account_ids() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("config/loginusers.vdf"),
            "\"users\"\n{\n\t\"76561198960265729\"\n\t{\n\t\t\"AccountName\"\t\t\"someone\"\n\t}\n}\n",
        );
        assert_eq!(
            account_for_login(root.path(), "SomeOne"),
            Some(1_000_000_001)
        );
        assert_eq!(account_for_login(root.path(), "nobody"), None);
    }
}
