//! The Steam store module: the games installed from Steam, the signed-in user's playtime, Steam's
//! cached artwork, details from Steam's public store API (cached), and launching through Steam.
//!
//! Reading Steam's files is `ludrift-steam`'s job; this crate turns them into a
//! [`ludrift_core::Store`] and registers it, plus a `steam.status` action.

mod details;

use ludrift_core::{
    ActionError, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety, Store,
    StoreGame, action, dirs,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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
        let wrapper_root = root.clone();
        r.action(action(
            "steam.wrapper",
            "Sets a Steam game to start through ludrift-run, so its Ludrift settings reach it (on=false takes it out). Steam must be closed.",
            Safety::Changes,
            move |_, i: WrapperInput| {
                let wrapper = ludrift_run_path().ok_or_else(|| {
                    ActionError::failed("ludrift-run isn't installed (it should sit next to ludrift)")
                })?;
                let wrapper = wrapper.display().to_string();
                let options = ludrift_steam::set_launch_options(&wrapper_root, i.app_id, |old| {
                    wrapped(old, &wrapper, i.on)
                })
                .map_err(ActionError::Failed)?;
                Ok(LaunchOptions { app_id: i.app_id, wrapped: options.contains("ludrift-run"), launch_options: options })
            },
        ));
        let all_root = root.clone();
        r.action(action(
            "steam.wrap-all",
            "Sets every installed Steam game to start through ludrift-run, so Ludrift's settings reach them all (an old GSet wrapper is replaced). Steam must be closed.",
            Safety::Changes,
            move |_, _: NoInput| {
                let wrapper = ludrift_run_path().ok_or_else(|| {
                    ActionError::failed("ludrift-run isn't installed (it should sit next to ludrift)")
                })?;
                let wrapper = wrapper.display().to_string();
                let ids: Vec<u64> = ludrift_steam::installed_apps(&all_root)
                    .into_iter()
                    .filter(|a| a.is_game())
                    .map(|a| a.id)
                    .collect();
                let done = ludrift_steam::set_many_launch_options(&all_root, &ids, |_, old| {
                    wrapped(old, &wrapper, true)
                })
                .map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "games": done.len() }))
            },
        ));
        let options_root = root.clone();
        r.action(action(
            "steam.launch-options",
            "Shows a Steam game's launch options, and whether its Ludrift settings reach it (ludrift-run is in them).",
            Safety::Reads,
            move |_, i: AppInput| {
                let options = ludrift_steam::launch_options(&options_root, i.app_id).unwrap_or_default();
                Ok(LaunchOptions { app_id: i.app_id, wrapped: options.contains("ludrift-run"), launch_options: options })
            },
        ));
        r.action(action(
            "steam.play",
            "Plays a Steam game: starts Steam in the background when it isn't running, waits for the game to end, then closes the Steam it started.",
            Safety::NeverForAi,
            |_, input: PlayInput| play(input.app_id).map_err(ActionError::Failed),
        ));
        r.action(action(
            "steam.status",
            "Shows where Steam is, which account is signed in, its library folders and how many games are installed.",
            Safety::Reads,
            move |_, _: NoInput| Ok(status(&root)),
        ));
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WrapperInput {
    /// The Steam app id.
    app_id: u64,
    /// true puts ludrift-run in, false takes it out (default true).
    #[serde(default = "yes")]
    on: bool,
}

/// Launch options with ludrift-run in them (or out): an old GSet wrapper and a ludrift-run from
/// another place go, the rest stays.
fn wrapped(old: &str, wrapper: &str, on: bool) -> String {
    let mut old = old.to_string();
    while let Some(w) = wrapper_before_command(&old, |n| {
        n == "gset" || n.ends_with("/gset") || n == "ludrift-run" || n.ends_with("/ludrift-run")
    }) {
        old = old.replacen(&format!("{w} %command%"), "%command%", 1);
    }
    let old = if old.trim() == "%command%" {
        String::new()
    } else {
        old
    };
    if on {
        ludrift_steam::with_wrapper(&old, wrapper)
    } else {
        old.trim().to_string()
    }
}

/// The program right before `%command%`, when `is` picks it.
fn wrapper_before_command(options: &str, is: impl Fn(&str) -> bool) -> Option<String> {
    let before = options.split("%command%").next()?;
    if before.len() == options.len() {
        return None;
    }
    let last = before.split_whitespace().last()?;
    is(last.trim_matches('\'')).then(|| last.to_string())
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppInput {
    /// The Steam app id.
    app_id: u64,
}

#[derive(Serialize)]
struct LaunchOptions {
    app_id: u64,
    launch_options: String,
    /// Whether Ludrift's settings reach the game (ludrift-run is in its launch options).
    wrapped: bool,
}

/// `ludrift-run`: next to this program, else on the PATH.
fn ludrift_run_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("ludrift-run")))
        .filter(|p| p.is_file())
        .or_else(|| find_in_path("ludrift-run"))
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
        let cache = dirs::cache().join("steam/appdetails");
        let mut d = details::details(id, &cache)?;
        // the players' rating and ProtonDB's tier, when the network allows (kept a day)
        if let Some(d) = d.as_mut() {
            d.player_rating = details::reviews(id, &cache)
                .ok()
                .and_then(|(r, _)| r)
                .or_else(|| details::steamspy_rating(id, &cache));
            d.protondb_tier = details::protondb(id, &cache);
        }
        Ok(d)
    }

    fn reviews(&self, id: &str) -> Result<Vec<ludrift_core::Review>, String> {
        details::reviews(id, &dirs::cache().join("steam/appdetails")).map(|(_, list)| list)
    }

    /// Through `ludrift steam play`, which starts Steam in the background only for the game and
    /// closes it afterwards (most Steam games need Steam running: SPEC.md section 2). Steam records
    /// the playtime.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a Steam app id"));
        }
        let steam = find_in_path("steam")
            .ok_or("Steam isn't installed (no `steam` program found)".to_string())?;
        Ok(match ludrift_core::runner::ludrift_cli() {
            Some(cli) => LaunchCommand::new(cli)
                .arg("--local")
                .arg("steam")
                .arg("play")
                .arg(format!("app_id={id}")),
            // without the helper: Steam starts the game, and stays
            None => LaunchCommand::new(steam).arg(format!("steam://rungameid/{id}")),
        })
    }

    /// `steam steam://uninstall/<id>`: Steam asks to confirm, then removes the game.
    fn uninstall(&self, id: &str) -> Result<Option<LaunchCommand>, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a Steam app id"));
        }
        let steam = find_in_path("steam")
            .ok_or("Steam isn't installed (no `steam` program found)".to_string())?;
        Ok(Some(
            LaunchCommand::new(steam).arg(format!("steam://uninstall/{id}")),
        ))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlayInput {
    /// The game's Steam app id.
    app_id: u64,
}

#[derive(Serialize)]
struct Played {
    app_id: u64,
    /// Ludrift started Steam for the game (and closed it afterwards).
    started_steam: bool,
}

/// Starts a Steam game and stays until it ends; a Steam that Ludrift started for it is closed a few
/// seconds later. A Steam you started stays.
fn play(app_id: u64) -> Result<Played, String> {
    use std::time::{Duration, Instant};
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("no home folder")?;
    let root = ludrift_steam::steam_root(&home);
    let steam = find_in_path("steam").ok_or("Steam isn't installed")?;
    let was_running = ludrift_steam::steam_running(&root);
    // Steam is closed, the one moment its launch options can be written: the game starts through
    // ludrift-run, so its Ludrift settings reach it
    if !was_running && let Some(wrapper) = ludrift_run_path() {
        let wrapper = wrapper.display().to_string();
        let _ =
            ludrift_steam::set_launch_options(&root, app_id, |old| wrapped(old, &wrapper, true));
    }
    let mut c = std::process::Command::new(&steam);
    if !was_running {
        // no window, no friends list or chat: only what the game needs
        c.args(["-silent", "-nofriendsui", "-nochatui"]);
    }
    c.arg(format!("steam://rungameid/{app_id}"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    {
        use std::os::unix::process::CommandExt as _;
        c.process_group(0);
    }
    c.spawn().map_err(|e| format!("can't start Steam: {e}"))?;
    let shutdown = || {
        if !was_running {
            std::thread::sleep(Duration::from_secs(5));
            let _ = std::process::Command::new(&steam)
                .arg("-shutdown")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    };
    // Steam may update itself or build shaders first: up to ten minutes for the game to start
    let started = Instant::now();
    while ludrift_steam::running_app(&home) != Some(app_id) {
        if started.elapsed() > Duration::from_secs(600) {
            shutdown();
            return Err(format!(
                "Steam didn't start game {app_id} within ten minutes"
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    while ludrift_steam::running_app(&home) == Some(app_id) {
        std::thread::sleep(Duration::from_secs(3));
    }
    shutdown();
    Ok(Played {
        app_id,
        started_steam: !was_running,
    })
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
    fn spots_gset() {
        assert_eq!(
            wrapper_before_command("/home/me/.local/bin/gset %command%", |n| n
                .ends_with("gset"))
            .as_deref(),
            Some("/home/me/.local/bin/gset")
        );
        assert_eq!(
            wrapper_before_command("A=1 gset %command% -x", |n| n.ends_with("gset")).as_deref(),
            Some("gset")
        );
        assert_eq!(
            wrapper_before_command("A=1 %command%", |n| n.ends_with("gset")),
            None
        );
        assert_eq!(wrapper_before_command("", |n| n.ends_with("gset")), None);
        assert_eq!(
            wrapped(
                "/home/me/.local/bin/gset %command% -novid",
                "/x/ludrift-run",
                true
            ),
            "/x/ludrift-run %command% -novid"
        );
        assert_eq!(
            wrapped("", "/x/ludrift-run", true),
            "/x/ludrift-run %command%"
        );
        assert_eq!(
            wrapped(
                "/old/build/ludrift-run %command% -x",
                "/x/ludrift-run",
                true
            ),
            "/x/ludrift-run %command% -x",
            "a ludrift-run from elsewhere is replaced, not doubled"
        );
        assert_eq!(
            wrapped("/x/ludrift-run %command%", "/x/ludrift-run", false),
            ""
        );
    }

    #[test]
    fn a_missing_steam_has_no_games() {
        let s = SteamStore::at("/nonexistent/steam");
        assert_eq!(s.games().unwrap(), vec![]);
        assert!(!status(Path::new("/nonexistent/steam")).found);
    }
}
