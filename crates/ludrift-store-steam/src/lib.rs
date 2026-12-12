//! The Steam store module: the games installed from Steam, the signed-in user's playtime, Steam's
//! cached artwork, details from Steam's public store API (cached), and launching through Steam.
//!
//! Reading Steam's files is `ludrift-steam`'s job; this crate turns them into a
//! [`ludrift_core::Store`] and registers it, plus a `steam.status` action.

mod details;

use ludrift_core::{
    GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety, Store, StoreGame,
    action, dirs,
};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The Steam module.
pub struct SteamModule;

impl Module for SteamModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "steam",
            name: "Steam",
            summary: "Games from Steam: what's installed, your playtime, artwork, and launching them through Steam.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        let root = steam_root();
        r.store(SteamStore { root: root.clone() });
        r.action(action(
            "steam.status",
            "Shows where Steam is, which account is signed in, its library folders and how many games are installed.",
            Safety::Reads,
            move |_, _: NoInput| Ok(status(&root)),
        ));
    }
}

fn steam_root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    ludrift_steam::steam_root(&home)
}

#[derive(Serialize)]
struct Status {
    found: bool,
    root: PathBuf,
    /// the signed-in account (its userdata folder)
    account: Option<u32>,
    libraries: Vec<Library>,
    installed_games: usize,
    /// Steam's own tools (Proton, runtimes) and soundtracks
    installed_other: usize,
}

#[derive(Serialize)]
struct Library {
    path: PathBuf,
    /// false when its drive isn't mounted
    available: bool,
}

fn status(root: &Path) -> Status {
    let apps = ludrift_steam::installed_apps(root);
    let tools = apps.iter().filter(|a| !a.is_game()).count();
    Status {
        found: root.join("steamapps").is_dir(),
        root: root.to_path_buf(),
        account: ludrift_steam::active_user(root),
        libraries: ludrift_steam::libraries(root)
            .into_iter()
            .map(|path| Library {
                available: path.join("steamapps").is_dir(),
                path,
            })
            .collect(),
        installed_games: apps.len() - tools,
        installed_other: tools,
    }
}

/// Steam as a Ludrift store.
pub struct SteamStore {
    root: PathBuf,
}

impl SteamStore {
    /// A store over the Steam installation at `root` (for tests and unusual installs).
    pub fn at(root: impl Into<PathBuf>) -> SteamStore {
        SteamStore { root: root.into() }
    }
}

fn path_text(p: Option<PathBuf>) -> Option<String> {
    p.map(|p| p.display().to_string())
}

impl Store for SteamStore {
    fn id(&self) -> &'static str {
        "steam"
    }

    fn name(&self) -> &'static str {
        "Steam"
    }

    /// The installed games (Steam's own tools and soundtracks left out), with the signed-in user's
    /// playtime.
    /// Owned games that aren't installed need the Steam Web API: not read yet.
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let played = ludrift_steam::user_apps(&self.root);
        Ok(ludrift_steam::installed_apps(&self.root)
            .into_iter()
            .filter(|a| a.is_game())
            .map(|app| {
                let user = played.get(&app.id).copied().unwrap_or_default();
                let art = ludrift_steam::art(&self.root, app.id);
                StoreGame {
                    id: app.id.to_string(),
                    name: app.name,
                    installed: app.fully_installed,
                    install_dir: Some(app.install_dir),
                    size_bytes: Some(app.size_on_disk).filter(|s| *s > 0),
                    playtime_minutes: user.playtime_minutes,
                    last_played: user.last_played.or(app.last_played),
                    art: ludrift_core::Art {
                        cover: path_text(art.cover),
                        hero: path_text(art.hero),
                        logo: path_text(art.logo),
                        icon: path_text(art.icon),
                    },
                }
            })
            .collect())
    }

    /// From Steam's public store API, cached for a week in `~/.cache/ludrift/steam/appdetails/`.
    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        details::details(id, &dirs::cache().join("steam/appdetails"))
    }

    /// `steam steam://rungameid/<id>`: Steam starts the game (and itself, if needed) and returns,
    /// so Steam records the playtime.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a Steam app id"));
        }
        let steam = find_in_path("steam")
            .ok_or("Steam isn't installed (no `steam` program found)".to_string())?;
        Ok(LaunchCommand::new(steam).arg(format!("steam://rungameid/{id}")))
    }
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_needs_a_numeric_id() {
        let s = SteamStore::at("/nonexistent");
        assert!(s.launch("../etc").is_err());
        assert!(s.launch("").is_err());
    }

    #[test]
    fn a_missing_steam_has_no_games() {
        let s = SteamStore::at("/nonexistent/steam");
        assert_eq!(s.games().unwrap(), vec![]);
        assert!(!status(Path::new("/nonexistent/steam")).found);
    }
}
