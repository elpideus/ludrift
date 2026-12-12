//! The Steam store module, over **Ludrift's own Steam** ([`instance`]): a Steam client of its own,
//! apart from any Steam the user has (SPEC.md section 2). Its installed games, the signed-in user's
//! playtime, its cached artwork, details from Steam's public store API (cached), and playing: the
//! Steam starts silently only for the game, and closes afterwards.
//!
//! Reading Steam's files is `ludrift-steam`'s job; this crate turns them into a
//! [`ludrift_core::Store`] and registers it, with the actions that install, sign in to and play it.

pub mod cdp;
mod details;
pub mod instance;
pub mod private_net;

use instance::Instance;

use ludrift_core::{
    ActionError, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety, Store,
    StoreGame, action, dirs,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The Steam module.
pub struct SteamModule;

impl Module for SteamModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "steam",
            name: "Steam",
            summary: "Ludrift's own Steam: installing it, signing in, its games, playtime and artwork, and playing them.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        let steam = Instance::ludrift();
        r.store(SteamStore { root: steam.root() });
        r.action(action(
            "steam.install",
            "Installs Ludrift's own Steam (Valve's bootstrap) in Ludrift's folder. Then sign in once: steam sign-in.",
            Safety::Changes,
            |_, _: NoInput| {
                let steam = Instance::ludrift();
                let root = steam
                    .install(&dirs::cache().join("steam"))
                    .map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "installed": root }))
            },
        ));
        r.action(action(
            "steam.sign-in",
            "Opens Ludrift's own Steam so you can sign in (its first start also updates Steam). Close it when done.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                let steam = Instance::ludrift();
                if !steam.installed() {
                    return Err(ActionError::failed("Ludrift's Steam isn't installed. Run: ludrift steam install"));
                }
                steam
                    .command()
                    .spawn()
                    .map_err(|e| ActionError::failed(format!("can't start Steam: {e}")))?;
                Ok(serde_json::json!({ "next": "Sign in in Steam's window, then close it." }))
            },
        ));
        let options_root = steam.root();
        r.action(action(
            "steam.launch-options",
            "Shows a game's launch options in Ludrift's Steam, and whether Ludrift's settings reach it (ludrift-run is in them).",
            Safety::Reads,
            move |_, i: AppInput| {
                let options = ludrift_steam::launch_options(&options_root, i.app_id).unwrap_or_default();
                Ok(LaunchOptions { app_id: i.app_id, wrapped: options.contains("ludrift-run"), launch_options: options })
            },
        ));
        r.action(action(
            "steam.open",
            "Opens Ludrift's own Steam window (to browse and install games there).",
            Safety::NeverForAi,
            |_, _: NoInput| {
                let steam = Instance::ludrift();
                if !steam.installed() {
                    return Err(ActionError::failed(
                        "Ludrift's Steam isn't installed. Run: ludrift steam install",
                    ));
                }
                steam
                    .command()
                    .spawn()
                    .map_err(|e| ActionError::failed(format!("can't start Steam: {e}")))?;
                Ok(serde_json::json!({ "opened": true }))
            },
        ));
        r.action(action(
            "steam.play",
            "Plays a game of Ludrift's Steam: starts that Steam silently when it isn't running, waits for the game to end, then closes it.",
            Safety::NeverForAi,
            |_, input: PlayInput| play(input.app_id).map_err(ActionError::Failed),
        ));
        r.action(action(
            "steam.status",
            "Shows Ludrift's own Steam: installed, signed in, running, its library folders and how many games are installed.",
            Safety::Reads,
            move |_, _: NoInput| Ok(status(&Instance::ludrift())),
        ));
    }
}

/// Launch options with this ludrift-run in them (a ludrift-run from another place goes), so
/// Ludrift's settings reach the game. Ludrift owns its Steam: nothing else is in its way.
fn wrapped(old: &str, wrapper: &str) -> String {
    let mut old = old.to_string();
    while let Some(w) =
        wrapper_before_command(&old, |n| n == "ludrift-run" || n.ends_with("/ludrift-run"))
    {
        old = old.replacen(&format!("{w} %command%"), "%command%", 1);
    }
    let old = if old.trim() == "%command%" {
        String::new()
    } else {
        old
    };
    ludrift_steam::with_wrapper(&old, wrapper)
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

/// Ludrift's bridge to its Steam's interface (`ludrift-steam-bridge`), beside this program.
fn bridge_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("ludrift-steam-bridge")))
        .filter(|p| p.is_file())
        .or_else(|| find_in_path("ludrift-steam-bridge"))
}

/// Installs a game with no dialog: Ludrift's Steam starts hidden in its private network with its
/// interface's debugging port open (only there, only for this start), and Ludrift's bridge
/// drives its install wizard into `games`. Err: Steam's own dialog has to do it.
fn install_silently(steam: &Instance, app: u64, games: &std::path::Path) -> Result<(), String> {
    let bridge = bridge_path().ok_or("ludrift-steam-bridge is missing")?;
    if !private_net::available() {
        return Err("no private network for Steam (unshare, nsenter or pasta missing)".into());
    }
    cdp::enable(&steam.root())?;
    let started = private_net::start(steam, &["-silent", "-nofriendsui", "-nochatui"]);
    let result = started.and_then(|private| {
        let games = games.to_string_lossy();
        let out =
            private_net::run_inside(&private, &bridge, &["install", &app.to_string(), &games])
                .map_err(|e| format!("the bridge didn't run: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    });
    // later starts (playing) never open the port
    cdp::disable(&steam.root());
    result
}

#[derive(Serialize)]
struct Status {
    installed: bool,
    /// the signed-in account (its userdata folder), once you signed in
    account: Option<u32>,
    running: bool,
    root: PathBuf,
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

fn status(steam: &Instance) -> Status {
    let root = steam.root();
    let apps = ludrift_steam::installed_apps(&root);
    let tools = apps.iter().filter(|a| !a.is_game()).count();
    Status {
        installed: steam.installed(),
        account: steam.account(),
        running: steam.running(),
        libraries: ludrift_steam::libraries(&root)
            .into_iter()
            .map(|path| Library {
                available: path.join("steamapps").is_dir(),
                path,
            })
            .collect(),
        root,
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
    /// Every game the account owns: installed ones from their manifests, the others from
    /// Steam's app cache (library pictures and played apps, named in appinfo.vdf).
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let played = ludrift_steam::user_apps(&self.root);
        let art_of = |id: u64| {
            let art = ludrift_steam::art(&self.root, id);
            ludrift_core::Art {
                cover: path_text(art.cover),
                hero: path_text(art.hero),
                logo: path_text(art.logo),
                icon: path_text(art.icon),
            }
        };
        let mut games: Vec<StoreGame> = ludrift_steam::installed_apps(&self.root)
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
            .collect();
        let installed: std::collections::HashSet<String> =
            games.iter().map(|g| g.id.clone()).collect();
        for (id, name) in ludrift_steam::owned_games(&self.root) {
            if installed.contains(&id.to_string()) {
                continue;
            }
            let user = played.get(&id).copied().unwrap_or_default();
            games.push(StoreGame {
                id: id.to_string(),
                name,
                installed: false,
                playtime_minutes: user.playtime_minutes,
                last_played: user.last_played,
                art: art_of(id),
                ..Default::default()
            });
        }
        Ok(games)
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

    fn reviews(
        &self,
        id: &str,
        query: &ludrift_core::ReviewQuery,
    ) -> Result<ludrift_core::ReviewPage, String> {
        details::review_page(id, query, &dirs::cache().join("steam/appdetails"))
    }

    fn news(&self, id: &str) -> Result<Vec<ludrift_core::News>, String> {
        details::news(id, &dirs::cache().join("steam/appdetails"))
    }

    /// Through `ludrift steam play`, which starts Ludrift's Steam silently only for the game and
    /// closes it afterwards. Steam records the playtime.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a Steam app id"));
        }
        let steam = Instance::ludrift();
        if !steam.installed() {
            return Err("Ludrift's Steam isn't installed. Run: ludrift steam install".into());
        }
        let cli = ludrift_core::runner::ludrift_cli()
            .ok_or("the ludrift program isn't next to Ludrift (it plays Steam games)")?;
        Ok(LaunchCommand::new(cli)
            .arg("--local")
            .arg("steam")
            .arg("play")
            .arg(format!("app_id={id}")))
    }

    /// Ludrift's Steam installs it (Steam shows its install dialog to confirm), its progress read
    /// from the game's manifest. A Steam Ludrift started for it closes afterwards.
    fn install(&self, id: &str, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
        use std::time::{Duration, Instant};
        let app: u64 = id
            .parse()
            .map_err(|_| format!("“{id}” isn't a Steam app id"))?;
        let steam = Instance::ludrift();
        if !steam.installed() || steam.account().is_none() {
            return Err("Ludrift's Steam isn't set up: install it and sign in (setup)".into());
        }
        let was_running = steam.running();
        let games = ludrift_core::prefs::Prefs::load()
            .folder()
            .join("PC_Games/Steam");
        // no dialog when Steam is closed and can get its private network; Steam's own dialog
        // otherwise (and when the silent way fails)
        let mut silent = false;
        if !was_running {
            let _ = steam.ensure_library(&games);
            match install_silently(&steam, app, &games) {
                Ok(()) => silent = true,
                Err(e) => eprintln!("ludrift: installing {app} without Steam's dialog: {e}"),
            }
        }
        if !silent {
            let mut c = steam.command();
            if !was_running && !steam.running() {
                c.args(["-nofriendsui", "-nochatui"]);
            }
            c.arg(format!("steam://install/{app}"));
            c.spawn().map_err(|e| format!("can't start Steam: {e}"))?;
        }
        // then the download: follow its manifest
        let started = Instant::now();
        let result = loop {
            std::thread::sleep(Duration::from_secs(2));
            match download_state(&steam.root(), app) {
                Some(d) if d.done => break Ok(()),
                Some(d) => progress(d.downloaded, d.to_download),
                None if started.elapsed() > Duration::from_secs(15 * 60) => {
                    break Err("Steam didn't start installing it (was the dialog closed?)".into());
                }
                None => {}
            }
        };
        if !was_running {
            std::thread::sleep(Duration::from_secs(5));
            let _ = steam.command().arg("-shutdown").status();
        }
        result
    }

    /// Ludrift's Steam asks to confirm, then removes the game.
    fn uninstall(&self, id: &str) -> Result<Option<LaunchCommand>, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a Steam app id"));
        }
        let steam = Instance::ludrift();
        let mut cmd = LaunchCommand::new(steam.steam_sh()).arg(format!("steam://uninstall/{id}"));
        cmd.env = steam.env();
        Ok(Some(cmd))
    }
}

/// Where a game's download stands, from its manifest.
#[derive(Debug, PartialEq)]
struct Download {
    downloaded: u64,
    to_download: u64,
    /// Fully installed.
    done: bool,
}

/// A game's download state in a Steam: `None` until its manifest exists.
fn download_state(root: &std::path::Path, app: u64) -> Option<Download> {
    ludrift_steam::libraries(root).into_iter().find_map(|lib| {
        let text =
            std::fs::read_to_string(lib.join("steamapps").join(format!("appmanifest_{app}.acf")))
                .ok()?;
        Some(parse_download(&text))
    })
}

fn parse_download(text: &str) -> Download {
    let v = ludrift_steam::Vdf::parse(text);
    let num = |k: &str| {
        v.path(&["AppState", k])
            .and_then(ludrift_steam::Vdf::str)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let flags = num("StateFlags");
    Download {
        downloaded: num("BytesDownloaded"),
        to_download: num("BytesToDownload"),
        // 4: fully installed, with no update or download pending (1024: updating)
        done: flags & 4 != 0
            && flags & 1024 == 0
            && num("BytesToDownload") == num("BytesDownloaded"),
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

/// Starts a game of Ludrift's Steam and stays until it ends. When that Steam wasn't running, it's
/// started silently for the game and closed a few seconds after it.
fn play(app_id: u64) -> Result<Played, String> {
    use std::time::{Duration, Instant};
    let steam = Instance::ludrift();
    if !steam.installed() {
        return Err("Ludrift's Steam isn't installed. Run: ludrift steam install".into());
    }
    let was_running = steam.running();
    if !was_running {
        // a debugging port is never opened outside an install's private network
        cdp::disable(&steam.root());
        // closed: the moment its files can be written. The game starts through ludrift-run (so its
        // Ludrift settings reach it), and Ludrift's PC_Games/Steam is one of its libraries.
        if let Some(wrapper) = ludrift_run_path() {
            let wrapper = wrapper.display().to_string();
            let _ = ludrift_steam::set_launch_options(&steam.root(), app_id, |old| {
                wrapped(old, &wrapper)
            });
        }
        let games = ludrift_core::prefs::Prefs::load()
            .folder()
            .join("PC_Games/Steam");
        let _ = steam.ensure_library(&games);
    }
    let mut c = steam.command();
    if !was_running {
        // no window, no friends list or chat: only what the game needs
        c.args(["-silent", "-nofriendsui", "-nochatui"]);
    }
    c.arg(format!("steam://rungameid/{app_id}"));
    c.spawn().map_err(|e| format!("can't start Steam: {e}"))?;
    let shutdown = || {
        if !was_running {
            std::thread::sleep(Duration::from_secs(5));
            let _ = steam.command().arg("-shutdown").status();
        }
    };
    // Steam may update itself or build shaders first: up to ten minutes for the game to start
    let started = Instant::now();
    while steam.running_app() != Some(app_id) {
        if started.elapsed() > Duration::from_secs(600) {
            shutdown();
            return Err(format!(
                "Steam didn't start game {app_id} within ten minutes"
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    while steam.running_app() == Some(app_id) {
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
    fn ludrift_run_goes_into_its_own_steams_options() {
        assert_eq!(wrapped("", "/x/ludrift-run"), "/x/ludrift-run %command%");
        assert_eq!(
            wrapped("/old/ludrift-run %command% -novid", "/x/ludrift-run"),
            "/x/ludrift-run %command% -novid",
            "a ludrift-run from elsewhere is replaced, not doubled"
        );
        assert_eq!(wrapper_before_command("A=1 %command%", |n| n == "x"), None);
    }

    #[test]
    fn reads_a_downloads_progress() {
        let downloading = "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"1026\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"250\"\n}\n";
        assert_eq!(
            parse_download(downloading),
            Download {
                downloaded: 250,
                to_download: 1000,
                done: false
            }
        );
        let done = "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"4\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"1000\"\n}\n";
        assert!(parse_download(done).done);
    }

    #[test]
    fn a_missing_steam_has_no_games() {
        let s = SteamStore::at("/nonexistent/steam");
        assert_eq!(s.games().unwrap(), vec![]);
        let st = status(&Instance {
            home: PathBuf::from("/nonexistent/home"),
        });
        assert!(!st.installed && st.account.is_none());
    }
}
