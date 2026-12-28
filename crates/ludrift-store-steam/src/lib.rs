//! The Steam store module, over **Ludrift's own Steam** ([`instance`]): a Steam client of its own,
//! apart from any Steam the user has (SPEC.md section 2). Its installed games, the signed-in user's
//! playtime, its cached artwork, details from Steam's public store API (cached), and playing: the
//! Steam starts silently only for the game, and closes afterwards.
//!
//! Reading Steam's files is `ludrift-steam`'s job; this crate turns them into a
//! [`ludrift_core::Store`] and registers it, with the actions that install, sign in to and play it.

pub mod cdp;
mod cloud;
mod codes;
mod depots;
mod details;
mod dlc;
mod end;
mod feed;
pub mod hidden;
pub mod instance;
pub mod libraries;
mod licenses;
pub mod notes;
mod overlay;
mod owned;
pub mod private_net;
mod storefront;
mod stuck;
mod versions;
pub mod ways;

use instance::Instance;

use ludrift_core::{
    ActionError, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Redeemed, Redeems,
    Registrar, Safety, Store, StoreGame, action, dirs,
};
use ludrift_steam::LinuxVersion;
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
        r.store(SteamStore {
            root: steam.root(),
            events: r.events(),
        });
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
            "Shows Ludrift's own Steam's sign-in window (its only window; its first start also updates Steam) and waits until you're signed in. Ludrift closes it afterwards.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                use std::time::{Duration, Instant};
                let steam = Instance::ludrift();
                if !steam.installed() {
                    return Err(ActionError::failed("Ludrift's Steam isn't installed. Run: ludrift steam install"));
                }
                if steam.account().is_some() {
                    return Ok(serde_json::json!({ "next": "Signed in." }));
                }
                if steam.running() {
                    steam.shutdown_and_wait();
                }
                // its sign-in shows; no main window, no tray icon
                let session = hidden::Session::new().map_err(ActionError::failed)?;
                steam
                    .hidden_command(&session)
                    .spawn()
                    .map_err(|e| ActionError::failed(format!("can't start Steam: {e}")))?;
                let started = Instant::now();
                let signed_in = loop {
                    std::thread::sleep(Duration::from_secs(2));
                    if steam.account().is_some() {
                        break true;
                    }
                    // the window closed without signing in, or nobody came
                    let gone = started.elapsed() > Duration::from_secs(20) && !steam.running();
                    if gone || started.elapsed() > Duration::from_secs(30 * 60) {
                        break false;
                    }
                };
                // Steam saves the sign-in, then Ludrift closes it
                std::thread::sleep(Duration::from_secs(5));
                steam.shutdown_and_wait();
                drop(session);
                if signed_in {
                    Ok(serde_json::json!({ "next": "Signed in." }))
                } else {
                    Err(ActionError::failed("Not signed in to Steam."))
                }
            },
        ));
        r.action(action(
            "steam.licenses",
            "Shows the licenses (EULAs) a Steam game asks to accept before installing, from Ludrift's Steam's app cache.",
            Safety::Reads,
            |_, i: PlayInput| {
                let steam = Instance::ludrift();
                let info = ludrift_steam::app_info(&steam.root(), i.app_id)
                    .ok_or_else(|| ActionError::failed(format!("Ludrift's Steam doesn't know app {}.", i.app_id)))?;
                Ok(info
                    .eulas
                    .iter()
                    .map(|e| serde_json::json!({ "id": e.id, "name": e.name, "url": e.url, "version": e.version }))
                    .collect::<Vec<_>>())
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
            "Opens Ludrift's own Steam window (to browse and install games there), or shows it when that Steam runs out of sight.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                let steam = Instance::ludrift();
                if !steam.installed() {
                    return Err(ActionError::failed(
                        "Ludrift's Steam isn't installed. Run: ludrift steam install",
                    ));
                }
                // a Steam already running (out of sight, for a game) is asked to show its window
                owned::wait_over();
                hold_all_if_closed(&steam);
                steam
                    .command()
                    .arg("steam://open/main")
                    .spawn()
                    .map_err(|e| ActionError::failed(format!("can't start Steam: {e}")))?;
                Ok(serde_json::json!({ "opened": true }))
            },
        ));
        r.action(action(
            "steam.open-page",
            "Opens a game's page in Ludrift's own Steam window, to buy or install it there.",
            Safety::NeverForAi,
            |_, i: AppInput| {
                let steam = Instance::ludrift();
                if !steam.installed() {
                    return Err(ActionError::failed(
                        "Ludrift's Steam isn't installed. Run: ludrift steam install",
                    ));
                }
                owned::wait_over();
                hold_all_if_closed(&steam);
                steam
                    .command()
                    .arg(format!("steam://store/{}", i.app_id))
                    .spawn()
                    .map_err(|e| ActionError::failed(format!("can't start Steam: {e}")))?;
                Ok(serde_json::json!({ "opened": true }))
            },
        ));
        r.action(action(
            "steam.play",
            "Plays a game of Ludrift's Steam: starts that Steam silently when it isn't running, waits for the game to end, then closes it.",
            Safety::NeverForAi,
            |cx, input: StartInput| {
                play(cx, input.app_id, input.way.as_deref()).map_err(ActionError::Failed)
            },
        ));
        // (it only carries out what the game's settings say already)
        r.action(action(
            "steam.fit-version",
            "Has Ludrift's Steam fetch the version of a game its settings pick, before an install: the Linux one, or the Windows one for Proton. Steam must be closed.",
            Safety::Reads,
            |cx, input: AppInput| {
                let steam = Instance::ludrift();
                let version = ludrift_steam::linux_version(&steam.root(), input.app_id);
                if version.is_some() {
                    owned::wait_over();
                    let tool = steam_tool(cx, &steam.root(), input.app_id);
                    ludrift_steam::set_compat_tool(&steam.root(), input.app_id, tool.as_deref())
                        .map_err(ActionError::Failed)?;
                }
                Ok(serde_json::json!({ "versions": if version.is_some() { 2 } else { 1 } }))
            },
        ));
        r.action(action(
            "steam.remove-proton",
            "Removes one of Valve's Proton builds from Ludrift's Steam (Steam fetches it again for a game that needs it).",
            Safety::Changes,
            |_, input: AppInput| remove_proton(input.app_id).map_err(ActionError::Failed),
        ));
        r.action(action(
            "steam.pictures",
            "Lists the addresses of a game's pictures on Steam's servers by kind (cover, hero, logo, icon), the best of each first, whether you own it or not (uses the network).",
            Safety::Reads,
            |_, input: AppInput| {
                let cache = dirs::cache().join("steam/appdetails");
                details::pictures(&input.app_id.to_string(), &cache).map_err(ActionError::Failed)
            },
        ));
        r.action(action(
            "steam.status",
            "Shows Ludrift's own Steam: installed, signed in, running, its library folders and how many games are installed.",
            Safety::Reads,
            move |_, _: NoInput| Ok(status(&Instance::ludrift())),
        ));
        storefront::register(r);
    }
}

/// Removes a Proton build of Ludrift's Steam: one of its tools with a `proton` program, never a
/// game. Steam isn't running then, as for an uninstall.
fn remove_proton(app: u64) -> Result<serde_json::Value, String> {
    let steam = Instance::ludrift();
    let found = ludrift_steam::installed_apps(&steam.root())
        .into_iter()
        .find(|a| a.id == app)
        .ok_or_else(|| format!("Steam app {app} isn't installed in Ludrift's Steam."))?;
    if !found.is_tool() || !found.install_dir.join("proton").is_file() {
        return Err(format!("{} isn't a Proton build.", found.name));
    }
    owned::free(&steam)?;
    libraries::remove_game(&steam.root(), app)?;
    Ok(serde_json::json!({ "removed": found.name, "path": found.install_dir }))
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

/// `ludrift-run`: next to this program, else on the PATH. Through `current` for an installed
/// release: it's written in Steam's launch options, which outlive an update.
fn ludrift_run_path() -> Option<PathBuf> {
    ludrift_core::dirs::programs()
        .map(|d| d.join("ludrift-run"))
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

/// Runs Ludrift's bridge inside Steam's private network: its output, or the problem.
fn bridge(private: &private_net::Private, args: &[&str]) -> Result<String, String> {
    bridge_with(private, args, "")
}

/// The same, with something for it to read that a command line isn't the place for.
fn bridge_with(
    private: &private_net::Private,
    args: &[&str],
    input: &str,
) -> Result<String, String> {
    let program = bridge_path().ok_or("ludrift-steam-bridge is missing")?;
    let out = private_net::run_inside(private, &program, args, input)
        .map_err(|e| format!("the bridge didn't run: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// A license's address as it is shown and fetched: https, and no doubled slashes in its path
/// (Steam's app cache has `store.steampowered.com//eula/…`).
fn license_url(url: &str) -> String {
    let url = url.trim().replacen("http://", "https://", 1);
    let Some((scheme, rest)) = url.split_once("://") else {
        return url;
    };
    let (path, query) = match rest.find(['?', '#']) {
        Some(q) => rest.split_at(q),
        None => (rest, ""),
    };
    let mut path = path.to_string();
    while path.contains("//") {
        path = path.replace("//", "/");
    }
    format!("{scheme}://{path}{query}")
}

/// A license page's text, plain: on Steam's pages only the agreement (a game's, or Steam's own),
/// without the page's menus.
fn license_plain(html: &str) -> String {
    let text = ["eula_content", "ssa_box"]
        .iter()
        .find_map(|id| ludrift_core::text::inner_html_by_id(html, id))
        .unwrap_or(html);
    ludrift_core::text::plain_from_html(text)
}

/// A license's text, plain, from its address (Steam's store pages).
fn license_text(url: &str) -> String {
    let url = license_url(url);
    if !url.starts_with("https://") {
        return String::new();
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .user_agent("Ludrift/0.1 (Linux game launcher)")
        .build()
        .into();
    agent
        .get(&url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map(|html| license_plain(&html))
        .unwrap_or_default()
}

/// Starts Ludrift's closed Steam out of sight in its private network (`games`: with games' ports
/// coming in) and waits for its interface; from then on Steam shows no notification of its own:
/// they wait for [`forward_notifications`]. Its debugging port is asked for at this start only.
///
/// Waits up to five minutes (Steam may update itself first), no longer than Steam itself lives, and
/// not once `stop` says so.
fn start_private(
    steam: &Instance,
    session: &hidden::Session,
    games: bool,
    stop: &dyn Fn() -> bool,
) -> Result<private_net::Private, String> {
    use std::time::{Duration, Instant};
    cdp::enable(&steam.root())?;
    let private = private_net::start(steam, session, &instance::HIDDEN, games);
    let ready = private.as_ref().map_err(|e| e.clone()).and_then(|p| {
        let started = Instant::now();
        loop {
            match bridge(p, &["probe", "3"]) {
                Ok(_) => return Ok(()),
                _ if stop() => return Err(ludrift_core::STOPPED.to_string()),
                _ if !p.alive() => return Err("Steam closed while it was starting.".into()),
                Err(e) if started.elapsed() > Duration::from_secs(300) => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(300)),
            }
        }
    });
    // read at start only: no later start of this Steam opens the port
    cdp::disable(&steam.root());
    let private = private?;
    if let Err(e) = ready {
        steam.shutdown_and_wait();
        private.end_rest(&steam.root());
        return Err(e);
    }
    Ok(private)
}

/// Tells Steam's notifications since the last look as Ludrift's (event `notification.new`): the
/// window shows them, and clicking one opens Ludrift. `ours` is the game being installed or updated
/// now: Ludrift tells its end itself, so Steam's message about it is left out (it comes only when
/// Steam is still there to send it).
fn forward_notifications(
    private: &private_net::Private,
    ours: Option<u64>,
    emit: &dyn Fn(ludrift_core::Event),
) {
    let Ok(out) = bridge(private, &["notes"]) else {
        return;
    };
    let list: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap_or_default();
    for steam in &list {
        let told = notes::to_notification(steam)
            .filter(|_| ours.is_none() || notes::finished_download(steam) != ours);
        log_notification(steam, told.is_some());
        if let Some(n) = told {
            emit(n.event());
        }
    }
}

/// One line per notification Steam had, in Ludrift's state folder (`steam-notifications.log`):
/// when, its kind, how it came (Steam's toast or its list), and whether Ludrift showed it. No names,
/// no message text.
fn log_notification(steam: &serde_json::Value, shown: bool) {
    use std::io::Write;
    let dir = ludrift_core::dirs::state();
    let file = dir.join("steam-notifications.log");
    let _ = std::fs::create_dir_all(&dir);
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::rename(&file, file.with_extension("log.1"));
    }
    let kind = steam["kind"]
        .as_str()
        .filter(|k| !k.is_empty())
        .or(steam["cls"].as_str())
        .unwrap_or("?");
    let via = steam["via"].as_str().unwrap_or("?");
    let what = if shown { "shown" } else { "left out" };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
    {
        let _ = writeln!(
            f,
            "{} {kind} ({via}): {what}",
            utc_text(std::time::SystemTime::now())
        );
    }
}

/// `2026-12-12 21:07:49 UTC`.
fn utc_text(t: std::time::SystemTime) -> String {
    let s = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rest) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // the civil date of a day number (H. Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Starts Ludrift's closed Steam out of sight for an install and drives Steam's own installer
/// through its interface's debugging port, which exists only in Steam's private network. A game's
/// licenses (from Steam's app cache) not accepted before are put to the user in Ludrift first; then Steam's installer
/// starts the install with no window, into `folder` (one of its library folders), and records the
/// accepted licenses once Steam is online, so it has nothing to ask.
fn start_install(
    steam: &Instance,
    session: &hidden::Session,
    app: u64,
    name: &str,
    folder: &std::path::Path,
    ask: &dyn Fn(&ludrift_core::Question) -> bool,
    stop: &dyn Fn() -> bool,
) -> Result<private_net::Private, String> {
    if !private_net::available() || bridge_path().is_none() {
        return Err("Installing Steam games needs pasta (the passt package).".into());
    }
    // what was accepted before, here or in this Steam, isn't asked again
    let (_, new) = licenses::open(steam, app);
    if !licenses::ask(name, &new, ask) {
        return Err(format!("{name} not installed: license declined."));
    }
    licenses::remember(steam, &new)?;
    let private = start_private(steam, session, false, stop)?;
    let accepted = licenses::json(&licenses::of(steam, app));
    let folder = folder.display().to_string();
    bridge(&private, &["install", &app.to_string(), &folder, &accepted])?;
    Ok(private)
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
    /// Where Steam's notifications go during an install (as Ludrift's).
    events: ludrift_core::Events,
}

impl SteamStore {
    /// A store over the Steam installation at `root` (for tests and unusual installs).
    pub fn at(root: impl Into<PathBuf>) -> SteamStore {
        SteamStore {
            root: root.into(),
            events: ludrift_core::Events::default(),
        }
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

    /// Every game the account owns, with its playtime: installed ones from their manifests (Steam's
    /// own tools and soundtracks left out), the others from Steam's app cache (library pictures and
    /// played apps, named in appinfo.vdf) and from what Steam said when it was last asked.
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let played = ludrift_steam::user_apps(&self.root);
        let info = ludrift_steam::all_apps(&self.root).unwrap_or_default();
        let for_linux = |id: u64| info.get(&u32::try_from(id).ok()?)?.for_linux();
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
                let known = ludrift_core::versions::record("steam", &app.id.to_string());
                // Steam may take one that did stay for the newest still
                let behind = !known.stay && (app.update_waits || known.on.is_some());
                StoreGame {
                    id: app.id.to_string(),
                    name: app.name,
                    installed: app.fully_installed,
                    // the real place (PC_Games/Steam), not Steam's link to it
                    install_dir: Some(
                        std::fs::canonicalize(&app.install_dir).unwrap_or(app.install_dir),
                    ),
                    size_bytes: Some(app.size_on_disk).filter(|s| *s > 0),
                    update: behind.then(|| "new version".to_string()),
                    linux: for_linux(app.id),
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
        let mut listed: std::collections::HashSet<u64> =
            games.iter().filter_map(|g| g.id.parse().ok()).collect();
        let asked = owned::kept(&self.root);
        let others = ludrift_steam::owned_games(&self.root, &info)
            .into_iter()
            .chain(asked.iter().map(|g| (g.id, g.name.clone())));
        for (id, name) in others {
            if !listed.insert(id) {
                continue;
            }
            let user = played.get(&id).copied().unwrap_or_default();
            let here = art_of(id);
            games.push(StoreGame {
                id: id.to_string(),
                name,
                installed: false,
                playtime_minutes: user.playtime_minutes,
                last_played: user.last_played,
                linux: for_linux(id),
                art: match asked.iter().find(|g| g.id == id) {
                    Some(g) => g.art(here),
                    None => here,
                },
                ..Default::default()
            });
        }
        Ok(games)
    }

    /// Steam itself, started out of sight: its files know a game only after it ran since.
    fn ask_account(&self) -> Result<(), String> {
        owned::ask(&Instance::ludrift(), &|e| self.events.emit(&e))
    }

    fn signed_out(&self) -> bool {
        ludrift_steam::active_user(&self.root).is_none()
    }

    fn redeems(&self) -> Option<Redeems> {
        Some(Redeems::Here)
    }

    /// Steam itself, started out of sight ([`codes`]).
    fn redeem(
        &self,
        code: &str,
        ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<Redeemed, String> {
        codes::redeem(&Instance::ludrift(), code, &|e| self.events.emit(&e), ask)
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
            // where the logo goes on the wide art, when Ludrift's Steam has met the game
            // (else from a copy of Steam's app info on the web)
            d.logo_spot = id
                .parse()
                .ok()
                .and_then(|n| {
                    ludrift_steam::logo_spot(&Instance::ludrift().root(), n).map(|l| {
                        ludrift_core::LogoSpot {
                            pinned: l.pinned,
                            width_pct: l.width_pct,
                            height_pct: l.height_pct,
                        }
                    })
                })
                .or_else(|| details::logo_spot(id, &cache));
            d.logo = details::logo(id, &cache);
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

    /// From the store (kept a day), owned and installed as Ludrift's Steam's files tell.
    fn dlc(&self, id: &str) -> Result<Vec<ludrift_core::Dlc>, String> {
        dlc::dlc(
            id,
            &self.root,
            &storefront::cache(),
            &dirs::cache().join("steam/appdetails"),
        )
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

    fn ways(&self, id: &str) -> Vec<ludrift_core::StoreWay> {
        app_id(id)
            .map(|app| ways_of(&self.root, app))
            .unwrap_or_default()
            .into_iter()
            .map(|w| w.way)
            .collect()
    }

    fn launch_way(&self, id: &str, way: &str) -> Result<LaunchCommand, String> {
        Ok(self.launch(id)?.arg(format!("way={way}")))
    }

    /// The licenses it was never asked about here. Steam records the answers when it starts.
    fn before_start(
        &self,
        id: &str,
        ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        let app = app_id(id)?;
        let steam = Instance::ludrift();
        let (_, new) = licenses::open(&steam, app);
        let name = ludrift_steam::app_info(&steam.root(), app)
            .map(|a| a.name)
            .unwrap_or_default();
        if !licenses::ask(&name, &new, ask) {
            return Err("Its license wasn't accepted.".into());
        }
        licenses::remember(&steam, &new)
    }

    /// Ludrift's Steam installs it out of sight: its licenses are shown in Ludrift first, then
    /// Steam downloads it into the library, its progress read from the game's manifest. A Steam
    /// Ludrift started for it closes afterwards.
    fn install(
        &self,
        id: &str,
        library: &std::path::Path,
        progress: &ludrift_core::Progress,
        ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        use std::time::{Duration, Instant};
        let app: u64 = id
            .parse()
            .map_err(|_| format!("“{id}” isn't a Steam app id"))?;
        let steam = Instance::ludrift();
        if !steam.installed() || steam.account().is_none() {
            return Err("Ludrift's Steam isn't set up: install it and sign in (setup)".into());
        }
        let name = ludrift_steam::app_info(&steam.root(), app)
            .map(|a| a.name)
            .unwrap_or_else(|| format!("Steam game {app}"));
        let stop = || progress.stopped();
        let mut session = None;
        let mut private = None;
        // a download Steam already has (started earlier, paused): Steam resumes it by itself
        let underway = download_state(&steam.root(), app).is_some();
        owned::wait_over();
        if let Some(busy) = steam.busy() {
            // Steam runs for a game or downloads in its own window: Ludrift can't drive its installer
            // now, and never shows Steam
            if !underway {
                return Err(busy.to_string());
            }
        } else {
            libraries::sync(&steam)?;
            versions::hold_all(&steam);
            let s = hidden::Session::new()?;
            let started = if !underway {
                let folder = libraries::folder_of(&steam, library);
                libraries::forget_lost_download(&folder.join("steamapps"), app);
                start_install(&steam, &s, app, &name, &folder, ask, &stop).map(Some)
            } else if private_net::available() && bridge_path().is_some() {
                start_private(&steam, &s, false, &stop).map(Some)
            } else {
                steam
                    .hidden_command(&s)
                    .spawn()
                    .map(|_| None)
                    .map_err(|e| format!("can't start Steam: {e}"))
            };
            match started {
                Ok(p) => private = p,
                Err(e) => {
                    steam.shutdown_and_wait();
                    return Err(e);
                }
            }
            session = Some(s);
        }
        let emit = |e: ludrift_core::Event| self.events.emit(&e);
        let started = Instant::now();
        let mut stuck = stuck::Stuck::default();
        let mut done_since = None;
        let result = loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(p) = &private {
                forward_notifications(p, Some(app), &emit);
            }
            // Steam closes below and keeps what it has: installing again goes on from there
            if progress.stopped() {
                break Err(ludrift_core::STOPPED.into());
            }
            let state = download_state(&steam.root(), app);
            if state.as_ref().is_some_and(|d| d.done) {
                // its record says so before Steam ran what the game brings to set itself up
                let since = *done_since.get_or_insert_with(Instant::now);
                if since.elapsed() < Duration::from_secs(8) && steam.running() {
                    continue;
                }
                break match &private {
                    Some(p) if stuck::damaged(app) && !versions::unchecked(app) => {
                        self.verified(&steam, p, app, progress)
                    }
                    _ => Ok(()),
                };
            }
            done_since = None;
            // closed before it was done (it crashed, or was closed elsewhere): nothing would go on
            let gone = match &private {
                Some(p) => !p.alive(),
                None => started.elapsed() > Duration::from_secs(60) && !steam.running(),
            };
            if gone {
                break Err(format!(
                    "Steam closed before {name} was installed. Install it again to go on: what was downloaded stays."
                ));
            }
            let live = private.as_ref().and_then(|p| live_progress(p, app));
            if let Some(d) = &state
                && let Err(why) = unstick(&mut stuck, d, live.is_some(), private.as_ref(), app)
            {
                break Err(why);
            }
            match (state, live) {
                (_, Some(live)) => live.tell(progress),
                (Some(d), None) => progress.at(d.downloaded, d.to_download),
                (None, None) if started.elapsed() > Duration::from_secs(15 * 60) => {
                    break Err(format!("Steam didn't start installing {name}."));
                }
                (None, None) => {}
            }
        };
        if session.is_some() {
            steam.shutdown_and_wait();
            if let Some(p) = &private {
                p.end_rest(&steam.root());
            }
        }
        drop(session);
        result
    }

    /// Steam fetches it by itself when the game starts; this is for fetching it ahead.
    fn update(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        let app = app_id(id)?;
        self.hidden(app, progress, |steam, private| {
            bridge(private, &["update", &app.to_string()])?;
            self.until_downloaded(steam, private, app, progress)?;
            if stuck::damaged(app) && !versions::unchecked(app) {
                self.verified(steam, private, app, progress)?;
            }
            Ok(())
        })
    }

    /// Steam's "Verify integrity", out of sight: it checks every file, then downloads the damaged
    /// and missing ones.
    fn repair(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        let app = app_id(id)?;
        self.hidden(app, progress, |steam, private| {
            self.verified(steam, private, app, progress)
        })
    }

    fn versions(&self) -> Option<&dyn ludrift_core::versions::Versions> {
        Some(self)
    }

    fn uninstall(&self, id: &str) -> Result<(), String> {
        let app = app_id(id)?;
        let steam = Instance::ludrift();
        owned::free(&steam)?;
        libraries::remove_game(&steam.root(), app)?;
        stuck::mended(app);
        Ok(())
    }

    /// A first download Steam began and didn't finish (stopped, or Steam closed): it goes on from
    /// there when the game is installed again.
    fn leftover(&self, id: &str) -> Option<ludrift_core::Leftover> {
        let app = app_id(id).ok()?;
        let apps = libraries::apps_of(&self.root, app)?;
        let text = std::fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))).ok()?;
        let bytes = unfinished(&text)?;
        let (_, dir) = libraries::named(&apps, app).ok()?;
        Some(ludrift_core::Leftover {
            folder: apps.join("common").join(dir),
            bytes,
        })
    }

    /// Only what [`Store::leftover`] finds: an installed game is uninstalled, not this.
    fn discard(&self, id: &str) -> Result<(), String> {
        let app = app_id(id)?;
        if self.leftover(id).is_none() {
            return Err("Steam has nothing of it to delete.".into());
        }
        let steam = Instance::ludrift();
        owned::free(&steam)?;
        libraries::remove_game(&self.root, app)?;
        stuck::mended(app);
        Ok(())
    }

    /// Ludrift moves its files and Steam's record of it while Steam is closed: Steam finds it in
    /// its new library when it starts next.
    fn move_to(
        &self,
        id: &str,
        library: &std::path::Path,
        progress: &ludrift_core::Progress,
    ) -> Result<(), String> {
        let app = app_id(id)?;
        let steam = Instance::ludrift();
        owned::free(&steam)?;
        libraries::sync(&steam)?;
        let from = libraries::apps_of(&steam.root(), app).ok_or("It isn't installed.")?;
        let to = libraries::folder_of(&steam, library).join("steamapps");
        libraries::move_game(&from, &to, app, progress)
    }
}

fn app_id(id: &str) -> Result<u64, String> {
    id.parse()
        .map_err(|_| format!("“{id}” isn't a Steam app id"))
}

/// Runs Ludrift's closed Steam out of sight for `work`, then closes it. `before`: something to do to
/// its files last thing before it starts. `stop`: it isn't waited for any longer.
fn with_hidden<T>(
    steam: &Instance,
    before: impl FnOnce(&Instance) -> Result<(), String>,
    stop: &dyn Fn() -> bool,
    work: impl FnOnce(&Instance, &private_net::Private) -> Result<T, String>,
) -> Result<T, String> {
    if !private_net::available() || bridge_path().is_none() {
        return Err("Ludrift's Steam needs pasta (the passt package).".into());
    }
    libraries::sync(steam)?;
    versions::hold_all(steam);
    before(steam)?;
    let session = hidden::Session::new()?;
    let private = start_private(steam, &session, false, stop)?;
    let result = work(steam, &private);
    steam.shutdown_and_wait();
    private.end_rest(&steam.root());
    result
}

impl SteamStore {
    /// Runs Ludrift's closed Steam out of sight for `work` on an installed game, then closes it.
    fn hidden(
        &self,
        app: u64,
        progress: &ludrift_core::Progress,
        work: impl FnOnce(&Instance, &private_net::Private) -> Result<(), String>,
    ) -> Result<(), String> {
        self.hidden_after(app, progress, |_| Ok(()), work)
    }

    /// The same, with something to do to Steam's files last thing before it starts.
    fn hidden_after(
        &self,
        app: u64,
        progress: &ludrift_core::Progress,
        before: impl FnOnce(&Instance) -> Result<(), String>,
        work: impl FnOnce(&Instance, &private_net::Private) -> Result<(), String>,
    ) -> Result<(), String> {
        let steam = Instance::ludrift();
        owned::free(&steam)?;
        if download_state(&steam.root(), app).is_none() {
            return Err("It isn't installed.".into());
        }
        with_hidden(&steam, before, &|| progress.stopped(), work)
    }

    /// Has Steam check every file of a game, and fetch the damaged and missing ones.
    fn verified(
        &self,
        steam: &Instance,
        private: &private_net::Private,
        app: u64,
        progress: &ludrift_core::Progress,
    ) -> Result<(), String> {
        use std::time::Duration;
        bridge(private, &["verify", &app.to_string()])?;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if progress.stopped() {
                return Err(ludrift_core::STOPPED.into());
            }
            if !private.alive() {
                return Err("Steam closed while it was checking.".into());
            }
            forward_notifications(private, Some(app), &|e| self.events.emit(&e));
            let state = bridge(private, &["verify-state"])?;
            let state: serde_json::Value = serde_json::from_str(&state).unwrap_or_default();
            let n = |k: &str| state[k].as_u64().unwrap_or(0);
            match state["task"].as_str() {
                // "Failed": it found damaged or missing files, and fetches them now
                Some("Completed" | "Failed") => break,
                // counted in files: never "done" before Steam says so
                _ if n("total") > 0 => progress.at(n("done").min(n("total") - 1), n("total")),
                _ => {}
            }
        }
        self.until_downloaded(steam, private, app, progress)?;
        stuck::mended(app);
        Ok(())
    }

    /// Waits until Steam has nothing left to download for a game: it takes a few seconds to begin.
    fn until_downloaded(
        &self,
        steam: &Instance,
        private: &private_net::Private,
        app: u64,
        progress: &ludrift_core::Progress,
    ) -> Result<(), String> {
        use std::time::{Duration, Instant};
        let mut quiet = Instant::now();
        let mut stuck = stuck::Stuck::default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if progress.stopped() {
                return Err(ludrift_core::STOPPED.into());
            }
            if !private.alive() {
                return Err("Steam closed before it was done.".into());
            }
            forward_notifications(private, Some(app), &|e| self.events.emit(&e));
            match download_state(&steam.root(), app) {
                Some(d) if d.done => {
                    if quiet.elapsed() > Duration::from_secs(8) {
                        return Ok(());
                    }
                }
                Some(d) => {
                    quiet = Instant::now();
                    let live = live_progress(private, app);
                    unstick(&mut stuck, &d, live.is_some(), Some(private), app)?;
                    match live {
                        Some(live) => live.tell(progress),
                        None => progress.at(d.downloaded, d.to_download),
                    }
                }
                None => return Err("Steam lost track of the game.".into()),
            }
        }
    }
}

/// Has Steam go on with a download it paused by itself (see [`stuck`]); an error when that doesn't
/// help. `private`: the Steam Ludrift can ask, when it can.
fn unstick(
    stuck: &mut stuck::Stuck,
    d: &Download,
    moving: bool,
    private: Option<&private_net::Private>,
    app: u64,
) -> Result<(), String> {
    if d.paused && stuck::is_damage(d.error) {
        stuck::note(app);
    }
    match stuck.see(d, moving, std::time::Instant::now()) {
        stuck::Step::Wait => {}
        stuck::Step::GoOn(n) => {
            if let Some(p) = private {
                // where its own button doesn't help, it's put in Steam's list anew
                let ask = if n == 1 { "resume" } else { "update" };
                if let Err(e) = bridge(p, &[ask, &app.to_string()]) {
                    eprintln!("ludrift: Steam's paused download: {e}");
                }
            }
        }
        stuck::Step::Failed(why) => return Err(why),
    }
    Ok(())
}

/// How far and how fast Steam's download of a game is.
#[derive(Debug, PartialEq)]
struct Live {
    done: u64,
    total: u64,
    speeds: ludrift_core::Speeds,
}

impl Live {
    fn tell(&self, progress: &ludrift_core::Progress) {
        progress.speeds(self.speeds);
        progress.at(self.done, self.total);
    }
}

/// How far Steam's download of `app` is now, from Steam's downloads store: the manifest lags minutes
/// behind while it downloads. None while Steam isn't downloading it, or has it paused.
fn live_progress(private: &private_net::Private, app: u64) -> Option<Live> {
    live_from(&bridge(private, &["progress", &app.to_string()]).ok()?)
}

/// [`live_progress`] from the bridge's answer: the bytes downloaded, or while there are none to
/// download, Steam's percentage of the whole in bytes. Only then: it's a whole number, and one of a
/// big game's hundred parts takes half a minute. Never all of it: the manifest says when the game is
/// installed.
fn live_from(answer: &str) -> Option<Live> {
    let v: serde_json::Value = serde_json::from_str(answer).ok()?;
    if v["paused"] == true {
        return None;
    }
    let total = v["total"].as_f64().filter(|t| *t >= 1.0)? as u64;
    let done = match v["done"].as_f64() {
        Some(bytes) => bytes as u64,
        None => (total as f64 * v["percent"].as_f64()?.clamp(0.0, 100.0) / 100.0) as u64,
    };
    let speed = |k: &str| v[k].as_f64().map(|n| n as u64);
    Some(Live {
        done: done.min(total - 1),
        total,
        speeds: ludrift_core::Speeds {
            network: speed("network"),
            disk: speed("disk"),
        },
    })
}

/// Where a game's download stands, from its manifest.
#[derive(Debug, PartialEq)]
struct Download {
    downloaded: u64,
    to_download: u64,
    /// Fully installed.
    done: bool,
    /// Steam paused it, and doesn't go on by itself.
    paused: bool,
    /// Why it last stopped, as Steam numbers it (0: nothing went wrong).
    error: u64,
}

impl Download {
    /// Steam downloads it now, or waits to.
    fn updating(&self) -> bool {
        !self.done && self.downloaded < self.to_download
    }
}

/// A game's download state in a Steam: `None` until its manifest exists.
fn download_state(root: &std::path::Path, app: u64) -> Option<Download> {
    let apps = libraries::apps_of(root, app)?;
    let text = std::fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))).ok()?;
    Some(parse_download(&text))
}

/// How much of a game Steam downloaded, from its manifest, when nothing of it is installed yet:
/// never fully installed ("fully installed" is a flag an update clears), and no depot of it in
/// place. `None`: the game is installed, or partly.
fn unfinished(text: &str) -> Option<u64> {
    let v = ludrift_steam::Vdf::parse(text);
    let num = |k: &str| {
        v.path(&["AppState", k])
            .and_then(ludrift_steam::Vdf::str)
            .and_then(|s| s.parse::<u64>().ok())
    };
    let depots = v
        .path(&["AppState", "InstalledDepots"])
        .is_some_and(|d| !d.entries().is_empty());
    let built = num("buildid").is_some_and(|b| b != 0);
    let flags = num("StateFlags").unwrap_or(0);
    (flags & 4 == 0 && !depots && !built).then(|| num("BytesDownloaded").unwrap_or(0))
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
        // 4: fully installed, with no update or download pending (2: one is needed, 1024: updating)
        done: flags & 4 != 0
            && flags & (2 | 1024) == 0
            && num("BytesToDownload") == num("BytesDownloaded"),
        // 512: paused, 256: running
        paused: flags & 512 != 0 && flags & 256 == 0,
        error: num("UpdateResult"),
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlayInput {
    /// The game's Steam app id.
    app_id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartInput {
    /// The game's Steam app id.
    app_id: u64,
    /// Which of its ways to start, by its name (`ways list`); left out: the first.
    way: Option<String>,
}

/// The ways an installed game can be started, Steam's first one first.
fn ways_of(root: &std::path::Path, app: u64) -> Vec<ways::Way> {
    let Some(apps) = libraries::apps_of(root, app) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(apps.join(format!("appmanifest_{app}.acf"))) else {
        return Vec::new();
    };
    let v = ludrift_steam::Vdf::parse(&text);
    let at = |keys: &[&str]| v.path(keys).and_then(ludrift_steam::Vdf::str).unwrap_or("");
    let dir = apps.join("common").join(at(&["AppState", "installdir"]));
    let branch = match at(&["AppState", "UserConfig", "BetaKey"]) {
        "" => "public",
        b => b,
    };
    ludrift_steam::app_info(root, app)
        .map(|info| ways::offered(&info.launch, &dir, branch))
        .unwrap_or_default()
}

#[derive(Serialize)]
struct Played {
    app_id: u64,
    /// Ludrift started Steam for the game (and closed it afterwards).
    started_steam: bool,
}

/// Before that Steam is opened with its window: what [`versions::hold_all`] does.
fn hold_all_if_closed(steam: &Instance) {
    if !steam.running() {
        versions::hold_all(steam);
    }
}

/// The compatibility tool a Steam game starts with, as Steam names it: the game's "Proton / Wine"
/// setting, else Ludrift's default build (matched to Steam's list by name). None: Steam chooses,
/// which for a game with a Linux version is that one, in the runtime it was made for.
fn steam_tool(cx: &ludrift_core::Context, root: &std::path::Path, app: u64) -> Option<String> {
    let setting = cx
        .call("settings.view", serde_json::json!({ "steam_id": app }))
        .ok()
        .and_then(|page| {
            page["settings"]
                .as_array()?
                .iter()
                .find(|s| s["key"] == "runtime")
                .and_then(|s| s["value"].as_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let linux = ludrift_steam::linux_version(root, app);
    if let Some(version) = linux
        && version.starts_with(&setting)
    {
        return match setting.as_str() {
            "" | ludrift_steam::NATIVE => match version {
                LinuxVersion::Default => None,
                LinuxVersion::Offered => Some(ludrift_steam::LINUX_TOOL.into()),
            },
            // one of Steam's runtimes for Linux games
            runtime => Some(runtime.to_string()),
        };
    }
    let build = proton_tool(cx, root, &setting);
    if build.is_none() && linux == Some(LinuxVersion::Default) {
        // Steam would choose the Linux version: the build games outside Steam get, else Valve's
        let default = cx.call("runtimes.default", serde_json::Value::Null);
        let default = default.unwrap_or_default();
        let tools = ludrift_steam::compat_tools(root);
        return default["runtime"]["id"]
            .as_str()
            .and_then(|id| steam_name_for(root, id))
            .or_else(|| ludrift_steam::newest_valve_proton(&tools).map(str::to_string))
            .or_else(|| Some("proton_experimental".into()));
    }
    build
}

/// The Proton build a game's setting asks for, as Steam names it. None: Steam's own default.
fn proton_tool(
    cx: &ludrift_core::Context,
    root: &std::path::Path,
    setting: &str,
) -> Option<String> {
    let chosen = ludrift_steam::build_named(setting).map(str::to_string);
    // the game's choice (a Steam tool, or one of Ludrift's builds), else Ludrift's default build. One
    // that isn't here any more is stood in for by the same build as for games outside Steam
    let default = || {
        let default = cx.call("runtimes.default", serde_json::Value::Null).ok()?;
        let build = match default["gone"].is_string() {
            true => &default["runtime"]["id"],
            false => &default["chosen"],
        };
        build.as_str().map(str::to_string)
    };
    let wanted = chosen.or_else(default)?;
    // Valve's latest: Steam fetches it itself
    if wanted == "valve" {
        let tools = ludrift_steam::compat_tools(root);
        return ludrift_steam::newest_valve_proton(&tools).map(str::to_string);
    }
    let named = cx
        .call("runtimes.named", serde_json::json!({ "name": wanted }))
        .unwrap_or_default();
    // a source's latest is the build that is now, whatever Steam's tools are called; one that's here
    // is in Steam's list by the same name as in Ludrift's
    let here = match named["name"].as_str().filter(|_| named["here"] == true) {
        _ if named["latest"] == true => None,
        Some(listed) => steam_name_for(root, listed),
        None => steam_name_for(root, &wanted),
    };
    here.or_else(|| {
        // one that isn't on this PC (a preset's): fetched, and linked into Steam's tools
        let got = cx
            .call("runtimes.ensure", serde_json::json!({ "name": wanted }))
            .inspect_err(|e| eprintln!("ludrift: {wanted} can't be fetched ({e}): Steam's default"))
            .ok()?;
        steam_name_for(root, got["name"].as_str()?)
    })
}

/// Steam's name for a build: Steam's own tool name as it is, or a Ludrift build matched to Steam's
/// list by name ("Proton - Experimental" is Steam's proton_experimental; Ludrift's GE-Proton
/// builds are linked into Steam's compatibilitytools.d).
fn steam_name_for(root: &std::path::Path, wanted: &str) -> Option<String> {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(char::is_ascii_alphanumeric)
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let tools = ludrift_steam::compat_tools(root);
    if tools.iter().any(|(name, _)| name == wanted) {
        return Some(wanted.to_string());
    }
    let w = norm(wanted);
    tools
        .into_iter()
        .find(|(name, shown)| norm(name) == w || norm(shown) == w)
        .map(|(name, _)| name)
}

/// Starts a game of Ludrift's Steam and stays until it ends. When that Steam wasn't running, it's
/// started silently for the game and closed a few seconds after it.
fn play(cx: &ludrift_core::Context, app_id: u64, way: Option<&str>) -> Result<Played, String> {
    use std::time::{Duration, Instant};
    let steam = Instance::ludrift();
    if !steam.installed() {
        return Err("Ludrift's Steam isn't installed. Run: ludrift steam install".into());
    }
    let way = way
        .map(|name| {
            ways_of(&steam.root(), app_id)
                .into_iter()
                .find(|w| w.way.name == name)
                .ok_or_else(|| format!("It can't be started as “{name}” any more."))
        })
        .transpose()?;
    if !private_net::available() || bridge_path().is_none() {
        return Err("Playing Steam games needs pasta (the passt package).".into());
    }
    // the play session: the tracker's that started this, else (from the terminal) one of its own,
    // so Ludrift's window program knows a game plays
    use ludrift_core::playing::{self, Phase};
    let _alone = playing::start_alone("steam");
    let play_session = playing::of_this_process().or_else(|| {
        playing::sessions()
            .into_iter()
            .find(|s| s.pid == std::process::id())
    });
    let told = play_session.clone();
    let phase = |p: Phase| {
        if let Some(s) = &told {
            playing::tell(s, p);
            cx.emit(ludrift_core::Event::new(
                "game.running",
                serde_json::json!({ "game": s.game }),
            ));
        }
    };
    let stop_asked = || play_session.as_ref().is_some_and(playing::stop_asked);
    // an install has it: it gives way to this game and closes Steam, which takes a moment
    let gives_way = ludrift_core::prefs::Prefs::load()
        .while_playing
        .pause_downloads
        && !playing::sessions()
            .iter()
            .any(|s| s.store == "steam" && Some(s.pid) != play_session.as_ref().map(|p| p.pid));
    let asked = Instant::now();
    loop {
        // (or it's only being asked for the account's games, which gives way too, and may not have
        // started Steam yet)
        let asking = owned::going_on();
        let busy = match steam.busy() {
            Some(busy) => busy,
            None if asking => instance::Busy::Ludrift,
            None => break,
        };
        if stop_asked() {
            phase(Phase::Ending);
            return Ok(Played {
                app_id,
                started_steam: false,
            });
        }
        let waits = busy == instance::Busy::Ludrift && (gives_way || asking);
        if !waits || asked.elapsed() > Duration::from_secs(120) {
            return Err(busy.to_string());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    // closed: the moment its files can be written. The game starts through ludrift-run (so its
    // Ludrift settings reach it, and it gets the desktop's own bus back), and Steam's libraries are
    // Ludrift's.
    if let Some(wrapper) = ludrift_run_path() {
        let wrapper = wrapper.display().to_string();
        let _ =
            ludrift_steam::set_launch_options(&steam.root(), app_id, |old| wrapped(old, &wrapper));
    }
    // its Proton build, or its Linux version: Steam fetches a Valve build it doesn't have yet, and the
    // game's other version where that one is here
    let tool = steam_tool(cx, &steam.root(), app_id);
    ludrift_steam::set_compat_tool(&steam.root(), app_id, tool.as_deref())?;
    let _ = libraries::sync(&steam);
    versions::hold_all(&steam);
    let stays = versions::held(app_id);
    let session = hidden::Session::new()?;
    let shutdown = || {
        std::thread::sleep(Duration::from_secs(5));
        steam.shutdown_and_wait();
    };
    let logs = end::Logs::from_now(&steam.root());
    // out of sight, in its private network (games' own ports come in; the debugging port never).
    // An error is how it ended
    let begin = || match start_private(&steam, &session, true, &stop_asked) {
        Ok(p) => Ok(p),
        Err(_) if stop_asked() => {
            phase(Phase::Ending);
            shutdown();
            Err(Ok(Played {
                app_id,
                started_steam: true,
            }))
        }
        Err(e) => {
            shutdown();
            Err(Err(e))
        }
    };
    let mut private = match begin() {
        Ok(p) => p,
        Err(ended) => return ended,
    };
    // it stays on its version, and Steam learned of a newer one just now: once more, with that one
    // in its record
    if stays && versions::wants_update(&private, &steam.root(), app_id) {
        steam.shutdown_and_wait();
        private.end_rest(&steam.root());
        versions::call_off(&steam, app_id)?;
        private = match begin() {
            Ok(p) => p,
            Err(ended) => return ended,
        };
        if versions::wants_update(&private, &steam.root(), app_id) {
            shutdown();
            private.end_rest(&steam.root());
            versions::call_off(&steam, app_id)?;
            return Err(versions::MUST_UPDATE.into());
        }
    }
    let id = app_id.to_string();
    let kind = way.as_ref().map(|w| w.kind.to_string()).unwrap_or_default();
    let accepted = licenses::json(&licenses::open(&steam, app_id).0);
    // the cloud's problem was told a moment ago and Play pressed again
    let verb = if cloud::take(app_id) {
        "play-anyway"
    } else {
        "play"
    };
    let mut start = vec![verb, id.as_str(), accepted.as_str()];
    if let Some(w) = &way {
        start.extend([w.said.as_str(), kind.as_str()]);
    }
    let cloud_log = end::From::now(steam.root().join("logs/cloud_log.txt"));
    if let Err(e) = bridge(&private, &start) {
        shutdown();
        return Err(e);
    }
    // Steam's registry, else its interface's list of running apps. A Steam that died says nothing
    // any more, and its registry would say the game runs for ever
    let runs = || {
        private.alive()
            && (steam.running_app() == Some(app_id)
                || bridge(&private, &["running", &app_id.to_string()]).is_ok_and(|r| r == "yes"))
    };
    // Steam's notifications meanwhile (a friend's message, an achievement) are Ludrift's
    let emit = |e: ludrift_core::Event| cx.emit(e);
    // Steam may update the game, fetch Proton or build shaders first: up to ten minutes, not counting
    // the update, which shows as one
    let mut started = Instant::now();
    let title = play_session
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let updating = |done: u64, total: u64| {
        cx.emit(ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": title, "what": "update", "done": done, "total": total }),
        ));
    };
    let mut was_updating = false;
    // why Steam gave up on the launch, if it did
    let refused = || {
        let error = bridge(&private, &["launch-error"]).unwrap_or_default();
        if error.is_empty() {
            return None;
        }
        Some(match error.strip_prefix("cloud:") {
            Some(why) => cloud::refused(app_id, why, &cloud_log.since()),
            None => format!("Steam couldn't start it: {error}"),
        })
    };
    // one that ends at once may be gone before it's seen running
    while !runs() && !logs.ended(app_id) {
        if stop_asked() {
            // not running yet: closing Steam ends whatever it was preparing
            phase(Phase::Ending);
            shutdown();
            return Ok(Played {
                app_id,
                started_steam: true,
            });
        }
        match download_state(&steam.root(), app_id) {
            Some(d) if stays && d.updating() => {
                // before anything of it reaches the game
                steam.shutdown_and_wait();
                private.end_rest(&steam.root());
                versions::call_off(&steam, app_id)?;
                return Err(versions::MUST_UPDATE.into());
            }
            Some(d) if d.updating() => {
                started = Instant::now();
                was_updating = true;
                updating(d.downloaded, d.to_download);
            }
            _ if was_updating => {
                was_updating = false;
                updating(1, 1);
            }
            _ => {}
        }
        forward_notifications(&private, None, &emit);
        if let Some(why) = refused() {
            shutdown();
            return Err(why);
        }
        if !private.alive() {
            private.end_rest(&steam.root());
            return Err("Steam closed while it was starting the game.".into());
        }
        if started.elapsed() > Duration::from_secs(600) {
            shutdown();
            return Err(format!(
                "Steam didn't start game {app_id} within ten minutes"
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    if was_updating {
        updating(1, 1);
    }
    phase(Phase::Running);
    let running = Instant::now();
    let mut stopped: Option<Instant> = None;
    while runs() {
        // Stop: as Steam's own button; asked again when the game is still there ten seconds later
        if stop_asked() && stopped.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
            let _ = bridge(&private, &["stop", &app_id.to_string()]);
            stopped = Some(Instant::now());
        }
        forward_notifications(&private, None, &emit);
        std::thread::sleep(Duration::from_secs(1));
    }
    let ran = running.elapsed();
    phase(Phase::Ending);
    // Steam calls a game running while it still asks its questions: one refused there ends here
    let gave_up = refused();
    // Steam's last steps (its cloud sync), and the notifications they bring, before it closes
    std::thread::sleep(Duration::from_secs(5));
    forward_notifications(&private, None, &emit);
    steam.shutdown_and_wait();
    private.end_rest(&steam.root());
    drop(session);
    if let Some(why) = gave_up {
        return Err(why);
    }
    if stopped.is_none()
        && !stop_asked()
        && let Some(why) = logs.failure(app_id, ran)
    {
        return Err(why);
    }
    Ok(Played {
        app_id,
        started_steam: true,
    })
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(program))
            .find(|p| p.is_file())
    })
}

/// For developing: Ludrift's Steam hidden in its private network with the port open, kept up for
/// a few minutes; the namespace's process id is written to `$LUDRIFT_DEV_PID_FILE` for nsenter.
///     LUDRIFT_DEV_PID_FILE=… cargo test -p ludrift-store-steam dev_hidden_steam -- --ignored
#[cfg(test)]
mod dev {
    use super::*;

    #[test]
    #[ignore]
    fn dev_hidden_steam() {
        let steam = Instance::ludrift();
        let session = hidden::Session::new().unwrap();
        let private = start_private(&steam, &session, false, &|| false).unwrap();
        std::fs::write(
            std::env::var("LUDRIFT_DEV_PID_FILE").unwrap(),
            private.pid.to_string(),
        )
        .unwrap();
        let minutes: u64 = std::env::var("LUDRIFT_DEV_MINUTES")
            .ok()
            .and_then(|m| m.parse().ok())
            .unwrap_or(5);
        std::thread::sleep(std::time::Duration::from_secs(minutes * 60));
        // only this one: once it was closed, a Steam started later (for an install) isn't ours
        if private.alive() {
            steam.shutdown_and_wait();
        }
    }

    /// Whether Ludrift's Steam can redeem codes as it is now, up to sending one: its parts are found,
    /// it says whether its agreement is accepted, and its service makes the request (for a
    /// stand-in that sends nothing) and reads an answer made here. Waits its turn as a reload does.
    #[test]
    #[ignore]
    fn dev_codes_without_sending() {
        const STAND_IN: &str = r#"(async()=>{
const sent=[];
const by={SendMsg(name,message,answer,options){
  sent.push({name,body:message.Body().toObject(),options});
  const b=answer.fromObject({purchase_result_details:14,purchase_receipt_info:{line_items:[{packageid:1,line_item_description:'Syberia'}]}});
  return Promise.resolve({GetEResult:()=>2,Body:()=>b}); }};
const s=window.subscriberAgreementStore, real=Object.getOwnPropertyDescriptor(s,'m_cm').value;
const transport=typeof real.GetServiceTransport()?.SendMsg;
const r=await window.__ludriftParts.codes.RegisterCDKey(by,{activation_code:'AAAAA-BBBBB-CCCCC',is_request_from_client:true});
return {sent,transport,result:r.GetEResult(),read:r.Body().toObject()};
})()"#;
        let said = std::cell::RefCell::new(Vec::new());
        owned::after(&Instance::ludrift(), &|_| (), |private| {
            let agreed = bridge(private, &["agreed"]);
            let parts = bridge(private, &["find-codes"]);
            let made = bridge(private, &["eval", STAND_IN]);
            said.borrow_mut().extend([agreed, parts, made]);
            Err::<(), _>("enough".to_string())
        })
        .unwrap_err();
        eprintln!("{:#?}", said.borrow());
        assert_eq!(said.borrow().len(), 3);
        assert!(said.borrow().iter().all(Result::is_ok));
    }

    /// Closes Ludrift's Steam (a [`dev_hidden_steam`] one before its time is up).
    #[test]
    #[ignore]
    fn dev_close_steam() {
        Instance::ludrift().shutdown_and_wait();
        assert!(!Instance::ludrift().running());
    }

    /// The notifications a [`dev_hidden_steam`] Steam has (LUDRIFT_DEV_PID: its pid), as the play
    /// loop forwards them, shown by the open window (`ludrift notification show`).
    #[test]
    #[ignore]
    fn dev_notifications_to_window() {
        let pid = std::env::var("LUDRIFT_DEV_PID").unwrap().parse().unwrap();
        let private = private_net::Private::of(pid);
        let shown = std::sync::Mutex::new(Vec::new());
        forward_notifications(&private, None, &|e| {
            let n: ludrift_core::Notification = serde_json::from_value(e.data).unwrap();
            let mut c = std::process::Command::new("ludrift");
            c.args(["notification", "show"])
                .arg(format!("title={}", n.title))
                .arg(format!("body={}", n.body));
            if let Some(g) = &n.game {
                c.arg(format!("game={g}"));
            }
            assert!(c.status().unwrap().success());
            shown.lock().unwrap().push(n.title);
        });
        eprintln!("shown: {:?}", shown.lock().unwrap());
        assert!(!shown.lock().unwrap().is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stand-ins for the builds and the default Ludrift tells of, with the tools in a Steam's folder:
    /// `tools.of` is the one a game starts with.
    struct Tools {
        root: std::path::PathBuf,
        default: serde_json::Value,
    }

    impl Tools {
        fn of(self, app: u64) -> Option<String> {
            let engine = ludrift_core::Engine::builder()
                .boxed(Box::new(self))
                .build()
                .unwrap();
            let caller = ludrift_core::Caller::Window;
            let tool = engine.call(caller, "tools.of", serde_json::json!({ "app": app }));
            tool.unwrap().as_str().map(str::to_string)
        }
    }

    /// Steam's app cache in the older one-file format: games with the systems they're for, and
    /// Valve's picks (game, tool).
    fn app_cache(root: &std::path::Path, games: &[(u32, &str)], picks: &[(u32, &str)]) {
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let mut out = [0x0756_4428u32.to_le_bytes(), 1u32.to_le_bytes()].concat();
        let mut put = |id: u32, inside: Vec<Vec<u8>>| {
            let tree = [map("appinfo", inside), vec![8]].concat();
            out.extend(id.to_le_bytes());
            out.extend((60 + tree.len() as u32).to_le_bytes());
            out.extend([0u8; 60]);
            out.extend(tree);
        };
        for (id, systems) in games {
            let common = vec![text("name", "Game"), text("oslist", systems)];
            put(*id, vec![map("common", common)]);
        }
        let picks = picks
            .iter()
            .map(|(app, tool)| map(&app.to_string(), vec![text("tool", tool)]))
            .collect();
        let name = map("common", vec![text("name", "Steam Play")]);
        let play = map("extended", vec![map("app_mappings", picks)]);
        put(891390, vec![name, play]);
        out.extend(0u32.to_le_bytes());
        std::fs::create_dir_all(root.join("appcache")).unwrap();
        std::fs::write(root.join("appcache/appinfo.vdf"), out).unwrap();
    }

    #[test]
    fn a_game_with_a_linux_version_starts_that_unless_proton_is_picked() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("compatibilitytools.d/GE");
        std::fs::create_dir_all(&folder).unwrap();
        let vdf = "\"compatibilitytools\" { \"compat_tools\" { \"GE-Proton10-29\" { } } }";
        std::fs::write(folder.join("compatibilitytool.vdf"), vdf).unwrap();
        let (both, windows) = ("windows,linux", "windows,macos");
        app_cache(
            d.path(),
            &[
                (20, both),
                (21, both),
                (22, both),
                (23, both),
                (30, both),
                (31, both),
                (40, windows),
            ],
            &[
                (20, "SteamLinuxRuntime_sniper"),
                (30, "proton-stable"),
                (31, "proton-stable"),
            ],
        );
        let tool = |app: u64| {
            Tools {
                root: d.path().to_path_buf(),
                default: serde_json::json!({ "chosen": "GE-Proton10-29", "gone": null,
                    "runtime": { "id": "GE-Proton10-29" } }),
            }
            .of(app)
        };
        // Steam starts it by itself: nothing picked, or picked by name
        assert_eq!((tool(20), tool(21)), (None, None));
        // the default Proton, and a runtime of Steam's
        assert_eq!(tool(22).as_deref(), Some("GE-Proton10-29"));
        assert_eq!(tool(23).as_deref(), Some("steamlinuxruntime_sniper"));
        // Valve picks Proton for this one: so does Ludrift, unless the Linux version is asked for
        assert_eq!(tool(30).as_deref(), Some("GE-Proton10-29"));
        assert_eq!(tool(31).as_deref(), Some("steamlinuxruntime"));
        // no Linux version
        assert_eq!(tool(40).as_deref(), Some("GE-Proton10-29"));
        // no default is set: Proton picked still names one, or Steam would start the Linux version
        let unset = |app: u64, here: serde_json::Value| {
            Tools {
                root: d.path().to_path_buf(),
                default: serde_json::json!({ "chosen": null, "gone": null, "runtime": here }),
            }
            .of(app)
        };
        let ge = serde_json::json!({ "id": "GE-Proton10-29" });
        assert_eq!(unset(22, ge).as_deref(), Some("GE-Proton10-29"));
        let none = serde_json::Value::Null;
        assert_eq!(
            unset(22, none.clone()).as_deref(),
            Some("proton_experimental")
        );
        // (Steam picks Proton for the others itself)
        assert_eq!((unset(30, none.clone()), unset(40, none)), (None, None));
    }

    impl Module for Tools {
        fn info(&self) -> ModuleInfo {
            ModuleInfo {
                id: "tools",
                name: "",
                summary: "",
            }
        }
        fn register(&self, r: &mut Registrar) {
            use serde_json::{Value, json};
            let default = self.default.clone();
            r.action(action(
                "runtimes.default",
                "",
                Safety::Reads,
                move |_, _: Value| Ok(default.clone()),
            ));
            // the game picks what its id says
            r.action(action("settings.view", "", Safety::Reads, |_, i: Value| {
                let picked = match i["steam_id"].as_u64() {
                    Some(1) => "proton-cachyos-slr",
                    Some(2) => "proton-cachyos",
                    Some(21) => "native",
                    Some(22) => "proton",
                    Some(23) => "steamlinuxruntime_sniper",
                    Some(31) => "native",
                    _ => "",
                };
                Ok(json!({ "settings": [{ "key": "runtime", "value": picked }] }))
            }));
            r.action(action(
                "runtimes.named",
                "",
                Safety::Reads,
                |_, i: Value| {
                    Ok(match i["name"].as_str().unwrap() {
                        "proton-cachyos-slr" => json!({ "id": "proton-cachyos-slr", "here": true,
                        "name": "proton-cachyos-11.0-20261223 (steam linux runtime)" }),
                        "proton-cachyos" => {
                            json!({ "name": "Proton-CachyOS", "here": false, "latest": true })
                        }
                        name => json!({ "name": name, "here": false, "latest": false }),
                    })
                },
            ));
            r.action(action(
                "runtimes.ensure",
                "",
                Safety::Reads,
                |_, i: Value| match i["name"].as_str().unwrap() {
                    "proton-cachyos" => {
                        Ok(json!({ "name": "proton-cachyos-11.0-20261225-x86_64" }))
                    }
                    name => Err(ActionError::failed(format!("no build called {name}"))),
                },
            ));
            let root = self.root.clone();
            r.action(action(
                "tools.of",
                "",
                Safety::Reads,
                move |cx, i: Value| Ok(steam_tool(cx, &root, i["app"].as_u64().unwrap())),
            ));
        }
    }

    #[test]
    fn a_game_starts_with_the_build_steam_has_under_a_name_of_its_own() {
        use serde_json::json;
        let d = tempfile::tempdir().unwrap();
        for (tool, shown) in [
            (
                "Cachy-SLR",
                "proton-cachyos-11.0-20261223 (steam linux runtime)",
            ),
            ("new-cachyos", "proton-cachyos-11.0-20261225-x86_64"),
            ("GE-Proton10-29", "GE-Proton10-29"),
        ] {
            let folder = d.path().join("compatibilitytools.d").join(tool);
            std::fs::create_dir_all(&folder).unwrap();
            let vdf = format!(
                "\"compatibilitytools\"\n{{\n\"compat_tools\"\n{{\n\"{tool}\"\n{{\n\
                 \"display_name\" \"{shown}\"\n}}\n}}\n}}\n"
            );
            std::fs::write(folder.join("compatibilitytool.vdf"), vdf).unwrap();
        }
        let tool = |default: serde_json::Value, app: u64| {
            Tools {
                root: d.path().to_path_buf(),
                default,
            }
            .of(app)
        };
        let none = json!({ "chosen": null, "gone": null, "runtime": { "id": "GE-Proton10-29" } });
        // a package's build by its folder; the source of nearly that name is its latest
        assert_eq!(tool(none.clone(), 1).as_deref(), Some("Cachy-SLR"));
        assert_eq!(tool(none.clone(), 2).as_deref(), Some("new-cachyos"));
        // no default: Steam picks
        assert_eq!(tool(none, 3), None);
        let package = json!({ "chosen": "proton-cachyos-slr", "gone": null,
            "runtime": { "id": "proton-cachyos-slr" } });
        assert_eq!(tool(package, 3).as_deref(), Some("Cachy-SLR"));
        // a default that isn't here any more: what stands in for it, as everywhere
        let gone = "proton-cachyos-11.0-20261204 (steam linux runtime)";
        let gone = json!({ "chosen": gone, "gone": gone, "runtime": { "id": "GE-Proton10-29" } });
        assert_eq!(tool(gone, 3).as_deref(), Some("GE-Proton10-29"));
    }

    #[test]
    fn live_progress_is_what_steam_downloaded() {
        let far = |answer: &str| live_from(answer).map(|l| (l.done, l.total));
        let steam = r#"{"done":35531000123,"percent":54,"total":63693194416,"seconds":1149,"paused":false,"network":24500000,"disk":61000000}"#;
        assert_eq!(far(steam), Some((35531000123, 63693194416)));
        let speeds = live_from(steam).unwrap().speeds;
        // paused by Steam: it isn't downloading
        let paused = steam.replace("\"paused\":false", "\"paused\":true");
        assert_ne!(paused, steam);
        assert_eq!(live_from(&paused), None);
        assert_eq!(
            (speeds.network, speeds.disk),
            (Some(24500000), Some(61000000))
        );
        // nothing to download: Steam's percentage
        let steam =
            r#"{"done":null,"percent":25,"total":66541325888,"seconds":819,"paused":false}"#;
        assert_eq!(far(steam), Some((16635331472, 66541325888)));
        let all = r#"{"done":1000,"percent":98,"total":1000,"seconds":0,"paused":false}"#;
        assert_eq!(
            far(all),
            Some((999, 1000)),
            "done only when the manifest says so"
        );
        assert_eq!(far("null"), None);
        assert_eq!(far(r#"{"percent":3,"total":0}"#), None);
    }

    #[test]
    fn logs_tell_utc_time() {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1797109669);
        assert_eq!(utc_text(t), "2026-12-12 21:07:49 UTC");
        assert_eq!(utc_text(std::time::UNIX_EPOCH), "1970-01-01 00:00:00 UTC");
    }

    /// The shape of Steam's license pages (`store.steampowered.com/eula/<app>_eula_<n>`).
    const LICENSE_PAGE: &str = r#"<!DOCTYPE html>
<html class=" responsive" lang="en">
<head>
	<title>Game Terms of Service</title>
	<script type="text/javascript">$J = jQuery.noConflict();</script>
	<script type="text/javascript">
	var __PrototypePreserve=[];
	__PrototypePreserve[0] = Array.from;
	</script>
	<style>.block { color: red; }</style>
</head>
<body class="v6 eula_body">
<div class="responsive_page_menu">Store Community Support</div>
<div id="main">
	<div id="eula_main" >
		<table id="eula_language_select"><tr><td><span>Language:</span></td><td>
			<select name="language" onchange="window.location = '?eulaLang='+this.value">
				<option value="english" selected>English</option>
				<option value="german">Deutsch (German)</option>
			</select>
		</td></tr></table>
		<div class="block">
			<div class="block_content block_content_inner" id="eula_content">Last Updated: September 2, 2026<br>Thank you for playing. These are our Terms (&ldquo;Terms&rdquo;).<br><br>1. <a href="https://example.com/privacy">Privacy</a> comes first.<br><div class="note">A note inside.</div>2. Play fair.</div>
		</div>
		<br clear="all" />
	</div>
</div>
<div id="footer">Valve Corporation. All rights reserved.</div>
<script>window.after = '<div>';</script>
</body>
</html>"#;

    #[test]
    fn a_license_page_shows_only_its_agreement() {
        assert_eq!(
            license_plain(LICENSE_PAGE),
            "Last Updated: September 2, 2026\nThank you for playing. These are our Terms (“Terms”).\n\n1. Privacy comes first.\n\nA note inside.\n\n2. Play fair."
        );
    }

    #[test]
    fn a_license_page_of_another_shape_still_leaves_out_code() {
        let page = LICENSE_PAGE.replace("id=\"eula_content\"", "");
        let text = license_plain(&page);
        assert!(text.starts_with("Store Community Support"), "{text}");
        assert!(text.contains("2. Play fair."), "{text}");
        for code in [
            "jQuery",
            "Prototype",
            "color: red",
            "Game Terms of Service",
            "Deutsch",
            "window.",
        ] {
            assert!(!text.contains(code), "{code} in {text}");
        }
    }

    #[test]
    fn license_addresses_are_tidy() {
        assert_eq!(
            license_url("http://store.steampowered.com//eula/4732690_eula_1"),
            "https://store.steampowered.com/eula/4732690_eula_1"
        );
        assert_eq!(
            license_url("https://example.com/a//b?next=https://x.org//y"),
            "https://example.com/a/b?next=https://x.org//y"
        );
        assert_eq!(license_url("eula.txt"), "eula.txt");
    }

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
                done: false,
                paused: false,
                error: 0,
            }
        );
        // all of it came, and Steam found damaged files as it put them in place: it isn't installed
        let paused = "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"1538\"\n\t\"UpdateResult\"\t\t\"31\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"1000\"\n}\n";
        let paused = parse_download(paused);
        assert!(paused.paused && !paused.done && paused.error == 31);
        let done = "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"4\"\n\t\"BytesToDownload\"\t\t\"1000\"\n\t\"BytesDownloaded\"\t\t\"1000\"\n}\n";
        assert!(parse_download(done).done);
    }

    #[test]
    fn only_a_first_download_is_left_over() {
        let manifest = |flags: &str, rest: &str| {
            format!(
                "\"AppState\"\n{{\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"BytesDownloaded\"\t\t\"250\"\n{rest}}}\n"
            )
        };
        // stopped before anything of it was in place
        assert_eq!(unfinished(&manifest("1026", "")), Some(250));
        assert_eq!(
            unfinished(&manifest("1026", "\t\"buildid\"\t\t\"0\"\n")),
            Some(250)
        );
        // installed, or being updated: an installed game's files are never left over
        assert_eq!(unfinished(&manifest("4", "")), None);
        assert_eq!(
            unfinished(&manifest("1026", "\t\"buildid\"\t\t\"123\"\n")),
            None
        );
        let depots = "\t\"InstalledDepots\"\n\t{\n\t\t\"1\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"9\"\n\t\t}\n\t}\n";
        assert_eq!(unfinished(&manifest("1026", depots)), None);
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
