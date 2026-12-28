//! GOG, Ludrift's own way (SPEC.md section 2): its own sign-in (GOG's login page in the browser; the
//! user gives Ludrift the code it ends with), the account's games from GOG's API, and games started
//! from their own `goggame-<id>.info` (GOG games are DRM-free: no launcher). Installed games live in
//! `<main folder>/PC_Games/GOG`. No other launcher is read.
//!
//! The sign-in uses GOG Galaxy's public client id, as every open-source GOG launcher does. The tokens
//! are kept in `~/.config/ludrift/gog/auth.json`, readable only by the user.

use ludrift_core::{
    ActionError, Art, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety,
    Store, StoreGame, action,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod dlc;
mod setup;
mod versions;

const CLIENT_ID: &str = "46899977096215655";
const CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const REDIRECT: &str = "https://embed.gog.com/on_login_success?origin=client";

/// GOG's login page; it ends on an address with `code=…`.
pub const SIGN_IN_URL: &str = "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2";

fn auth_file() -> PathBuf {
    ludrift_core::dirs::config().join("gog/auth.json")
}

/// Where a library keeps its GOG games.
fn games_dir(library: &Path) -> PathBuf {
    library.join("PC_Games/GOG")
}

/// The GOG games of every library that's there.
fn installed_everywhere() -> HashMap<u64, PathBuf> {
    let mut all = HashMap::new();
    for l in ludrift_core::prefs::Prefs::load().library_folders() {
        for (id, dir) in installed(&games_dir(&l)) {
            all.entry(id).or_insert(dir);
        }
    }
    all
}

fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("gog")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The code at the end of GOG's sign-in: the whole address it landed on, or just the code.
pub fn code_from(text: &str) -> Option<String> {
    let text = text.trim();
    let code = match text.split_once("code=") {
        Some((_, rest)) => rest.split('&').next().unwrap_or(""),
        None => text,
    };
    (!code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)))
    .then(|| code.to_string())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    /// Unix seconds
    expires_at: u64,
    user_id: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .new_agent()
}

fn token_request(query: &str) -> Result<Tokens, String> {
    let url = format!(
        "https://auth.gog.com/token?client_id={CLIENT_ID}&client_secret={CLIENT_SECRET}&{query}"
    );
    let text = agent()
        .get(&url)
        .call()
        .map_err(|e| format!("GOG's sign-in didn't answer: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("GOG's sign-in: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| "GOG's sign-in sent no data")?;
    let field = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let access = field("access_token");
    if access.is_empty() {
        return Err(format!(
            "GOG refused the sign-in: {}",
            v["error_description"].as_str().unwrap_or("no reason given")
        ));
    }
    Ok(Tokens {
        access_token: access,
        refresh_token: field("refresh_token"),
        expires_at: now() + v["expires_in"].as_u64().unwrap_or(3600),
        user_id: field("user_id"),
    })
}

fn save(t: &Tokens) -> Result<(), String> {
    let file = auth_file();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string(t).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).ok();
    Ok(())
}

/// Signs in with the code from GOG's sign-in page.
pub fn sign_in(code: &str) -> Result<(), String> {
    let t = token_request(&format!(
        "grant_type=authorization_code&code={code}&redirect_uri={}",
        "https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient"
    ))?;
    let _ = REDIRECT;
    save(&t)
}

pub fn signed_in() -> bool {
    auth_file().is_file()
}

/// gogdl's sign-in file, written from Ludrift's tokens just before a download (gogdl keeps its
/// credentials by client id).
fn gogdl_auth() -> Result<PathBuf, String> {
    token()?;
    let t: Tokens = serde_json::from_str(
        &std::fs::read_to_string(auth_file()).map_err(|_| "GOG sign-in needed")?,
    )
    .map_err(|_| "GOG sign-in needed")?;
    let file = ludrift_core::dirs::config().join("gog/gogdl-auth.json");
    let left = t.expires_at.saturating_sub(now());
    let v = serde_json::json!({ CLIENT_ID: {
        "access_token": t.access_token,
        "refresh_token": t.refresh_token,
        "user_id": t.user_id,
        "token_type": "bearer",
        "expires_in": left,
        "loginTime": now(),
    }});
    std::fs::write(&file, v.to_string()).map_err(|e| format!("{}: {e}", file.display()))?;
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).ok();
    Ok(file)
}

/// After a download: a sign-in gogdl renewed meanwhile (they last an hour) is Ludrift's again, as GOG
/// may not take the old one any more.
fn take_back(auth: &Path) {
    let read = |p: &Path| -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
    };
    let (Some(theirs), Some(mut ours)) = (
        read(auth).map(|v| v[CLIENT_ID].clone()),
        std::fs::read_to_string(auth_file())
            .ok()
            .and_then(|t| serde_json::from_str::<Tokens>(&t).ok()),
    ) else {
        return;
    };
    let (Some(access), Some(refresh)) = (
        theirs["access_token"].as_str(),
        theirs["refresh_token"].as_str(),
    ) else {
        return;
    };
    if refresh != ours.refresh_token || access != ours.access_token {
        ours.access_token = access.into();
        ours.refresh_token = refresh.into();
        ours.expires_at = (theirs["loginTime"].as_f64().unwrap_or(0.0)
            + theirs["expires_in"].as_f64().unwrap_or(0.0)) as u64;
        let _ = save(&ours);
    }
}

/// How far a gogdl download got, from one of its lines: the download size, or a percent.
#[derive(Debug, PartialEq)]
pub enum DownloadLine {
    Size(u64),
    Percent(f64),
}

pub fn download_line(line: &str) -> Option<DownloadLine> {
    if let Some(rest) = line.split("Download size:").nth(1) {
        let mut it = rest.split_whitespace();
        let n: f64 = it.next()?.parse().ok()?;
        let mult = match it.next()? {
            "B" => 1.0,
            "KiB" => 1024.0,
            "MiB" => 1024.0 * 1024.0,
            "GiB" => 1024.0 * 1024.0 * 1024.0,
            _ => return None,
        };
        return Some(DownloadLine::Size((n * mult) as u64));
    }
    let first = line.split("Progress:").nth(1)?.split_whitespace().next()?;
    first
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .map(DownloadLine::Percent)
}

/// A valid access token: refreshed when it expired.
fn token() -> Result<String, String> {
    let text = std::fs::read_to_string(auth_file()).map_err(|_| "GOG sign-in needed")?;
    let t: Tokens = serde_json::from_str(&text).map_err(|_| "GOG sign-in needed")?;
    if t.expires_at > now() + 60 {
        return Ok(t.access_token);
    }
    let fresh = token_request(&format!(
        "grant_type=refresh_token&refresh_token={}",
        t.refresh_token
    ))?;
    save(&fresh)?;
    Ok(fresh.access_token)
}

/// The ids of the account's games (GOG lists DLC and extras too; product data tells them apart).
fn owned() -> Result<Vec<u64>, String> {
    let token = token()?;
    let text = agent()
        .get("https://embed.gog.com/user/data/games")
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("GOG didn't answer: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("GOG: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| "GOG sent no data")?;
    Ok(v["owned"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default())
}

/// A product's data from GOG's public API, kept a week; the older copy when GOG can't be asked.
/// `Ok(None)`: GOG has no page of it (some of what an account owns are parts of a bundle).
fn product(id: u64) -> Result<Option<Value>, String> {
    let file = cache_dir().join(format!("product-{id}.json"));
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600));
    let kept = || {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    };
    if fresh && let Some(v) = kept() {
        return Ok(Some(v));
    }
    let answer = agent()
        .get(format!("https://api.gog.com/v2/games/{id}?locale=en-US"))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string());
    let text = match answer {
        Ok(text) => text,
        Err(ureq::Error::StatusCode(404)) => return Ok(kept()),
        Err(e) => return kept().map(Some).ok_or(format!("GOG didn't answer: {e}")),
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return kept().map(Some).ok_or("GOG sent no data".into());
    };
    std::fs::create_dir_all(cache_dir()).ok();
    std::fs::write(&file, &text).ok();
    Ok(Some(v))
}

/// What to say when some of the account's games couldn't be looked up: they aren't in the library
/// then.
fn not_looked_up(why: &[String]) -> Result<(), String> {
    match why {
        [] => Ok(()),
        [one] => Err(format!("One of your games couldn't be looked up. {one}")),
        [first, ..] => Err(format!(
            "{} of your games couldn't be looked up. {first}",
            why.len()
        )),
    }
}

/// The games Ludrift installed: `PC_Games/GOG/<Game>` folders holding a `goggame-<id>.info`.
pub fn installed(dir: &Path) -> HashMap<u64, PathBuf> {
    let mut out = HashMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let game = e.path();
        for f in std::fs::read_dir(&game).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if let Some(id) = name
                .strip_prefix("goggame-")
                .and_then(|r| r.strip_suffix(".info"))
                .and_then(|id| id.parse::<u64>().ok())
            {
                out.insert(id, game.clone());
            }
        }
    }
    out
}

fn link(v: &Value, key: &str) -> Option<String> {
    v["_links"][key]["href"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .map(str::to_string)
}

/// Whether GOG sells a Linux version: it lists the systems it sells a game for.
fn for_linux(v: &Value) -> Option<bool> {
    let systems = v["_embedded"]["supportedOperatingSystems"].as_array()?;
    let named = |s: &Value| s["operatingSystem"]["name"].as_str() == Some("linux");
    Some(systems.iter().any(named))
}

/// A store game from GOG's product data. `None` for DLC and extras.
pub fn game_of(id: u64, v: &Value, dir: Option<PathBuf>) -> Option<StoreGame> {
    let e = &v["_embedded"];
    if e["productType"].as_str().is_some_and(|t| t != "GAME") {
        return None;
    }
    let name = e["product"]["title"].as_str()?.trim().to_string();
    let size_bytes = dir.as_ref().map(|d| dir_size(d)).filter(|s| *s > 0);
    Some(StoreGame {
        id: id.to_string(),
        name,
        installed: dir.is_some(),
        install_dir: dir,
        size_bytes,
        update: None,
        linux: for_linux(v),
        playtime_minutes: 0,
        last_played: None,
        art: Art {
            cover: link(v, "boxArtImage"),
            hero: link(v, "galaxyBackgroundImage").or_else(|| link(v, "backgroundImage")),
            logo: link(v, "logo"),
            icon: link(v, "icon"),
        },
    })
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.path().symlink_metadata() {
                Ok(m) if m.is_dir() => stack.push(e.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// A game's page details from GOG's product data.
pub fn details_of(v: &Value) -> GameDetails {
    let e = &v["_embedded"];
    let names = |list: &Value| -> Vec<String> {
        list.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    GameDetails {
        title: e["product"]["title"].as_str().map(|t| t.trim().to_string()),
        native_linux: for_linux(v) == Some(true),
        kind: Some("game".into()),
        description: v["description"]
            .as_str()
            .map(ludrift_core::text::plain_from_html)
            .filter(|d| !d.is_empty()),
        about: v["description"]
            .as_str()
            .map(ludrift_core::rich::blocks_from_html)
            .unwrap_or_default(),
        developers: names(&e["developers"]),
        publishers: e["publisher"]["name"]
            .as_str()
            .map(|p| vec![p.to_string()])
            .unwrap_or_default(),
        release_date: e["product"]["globalReleaseDate"]
            .as_str()
            .map(|d| d.chars().take(10).collect()),
        genres: names(&e["tags"]).into_iter().take(5).collect(),
        screenshots: e["screenshots"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s["_links"]["self"]["href"].as_str())
                    .map(|h| h.replace("{formatter}", "ggvgl_2x").replace("{ext}", "jpg"))
                    .filter(|u| u.starts_with("https://"))
                    .take(8)
                    .collect()
            })
            .unwrap_or_default(),
        website: link(v, "store"),
        ..Default::default()
    }
}

/// An installed game's folder, and its `goggame-<id>.info`.
fn own_info(id: &str) -> Result<(PathBuf, Value), String> {
    let gid: u64 = id.parse().map_err(|_| format!("“{id}” isn't a GOG id"))?;
    let dir = installed_everywhere().remove(&gid).ok_or("not installed")?;
    let info = std::fs::read_to_string(dir.join(format!("goggame-{id}.info")))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null);
    Ok((dir, info))
}

/// The programs a `goggame-<id>.info` lists to start (a game, its settings, its editor), the primary
/// one first; not its manuals and web pages.
pub fn ways_of(dir: &Path, info: &Value) -> Vec<(ludrift_core::StoreWay, Value)> {
    if dir.join("start.sh").is_file() {
        return Vec::new();
    }
    let mut tasks: Vec<&Value> = info["playTasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["path"].is_string()
                && t["type"].as_str().is_none_or(|k| k == "FileTask")
                && t["category"].as_str() != Some("document")
                && t["isHidden"] != true
        })
        .collect();
    tasks.sort_by_key(|t| t["isPrimary"] != true);
    let mut out: Vec<(ludrift_core::StoreWay, Value)> = Vec::new();
    for t in tasks {
        let path = t["path"].as_str().unwrap_or_default().replace('\\', "/");
        let detail = format!("{path} {}", t["arguments"].as_str().unwrap_or_default())
            .trim()
            .to_string();
        let named = t["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or("Play")
            .to_string();
        let name = match out.iter().any(|(w, _)| w.name == named) {
            true => format!("{named} ({detail})"),
            false => named,
        };
        out.push((ludrift_core::StoreWay { name, detail }, t.clone()));
    }
    out
}

/// The primary play task of a `goggame-<id>.info` (start.sh for a Linux build).
pub fn command_for(dir: &Path, info: &Value) -> Result<LaunchCommand, String> {
    if dir.join("start.sh").is_file() {
        let mut cmd = LaunchCommand::new(dir.join("start.sh"));
        cmd.working_dir = Some(dir.to_path_buf());
        cmd.is_game_process = true;
        return Ok(cmd);
    }
    let tasks = info["playTasks"]
        .as_array()
        .ok_or("the game's info lists nothing to play")?;
    let task = tasks
        .iter()
        .find(|t| t["isPrimary"].as_bool() == Some(true))
        .or_else(|| tasks.first())
        .ok_or("the game's info lists nothing to play")?;
    task_command(dir, task)
}

/// The command of one play task.
fn task_command(dir: &Path, task: &Value) -> Result<LaunchCommand, String> {
    let file = task["path"]
        .as_str()
        .ok_or("the game's play task has no file")?;
    // the names are Windows': upper and lower case may differ from the file's
    let here = |name: &str| {
        ludrift_core::files::find(dir, name).unwrap_or_else(|| dir.join(name.replace('\\', "/")))
    };
    let mut cmd = LaunchCommand::new(here(file));
    if let Some(args) = task["arguments"].as_str() {
        cmd.args.extend(ludrift_core::text::words(args));
    }
    cmd.working_dir = Some(match task["workingDir"].as_str() {
        Some(w) if !w.is_empty() => here(w),
        _ => dir.to_path_buf(),
    });
    cmd.is_game_process = true;
    Ok(cmd)
}

/// Removes a game's folder: one folder right inside Ludrift's GOG games, never through a link.
fn remove_game(games: &Path, dir: &Path) -> Result<(), String> {
    let plain = dir.parent() == Some(games)
        && std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !m.is_symlink());
    if !plain {
        return Err(format!(
            "{} isn't a game folder of Ludrift's.",
            dir.display()
        ));
    }
    std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// The build in a game's folder, from its `goggame-<id>.info`.
pub fn build_of(dir: &Path, id: u64) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(format!("goggame-{id}.info"))).ok()?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    v["buildId"].as_str().map(str::to_string)
}

/// The newest build GOG has of a game on a branch (empty: the one everybody gets): its id and version
/// name.
fn newest_build(id: u64, branch: &str) -> Option<(String, String)> {
    newest_of(&versions::fetch(id, None).ok()?, branch)
}

/// The newest build of a branch in GOG's list. `None`: it isn't there (it may need its password).
pub fn newest_of(builds: &Value, branch: &str) -> Option<(String, String)> {
    let b = builds["items"]
        .as_array()?
        .iter()
        .find(|b| b["branch"].as_str().unwrap_or("") == branch)?;
    Some((
        b["build_id"].as_str()?.to_string(),
        b["version_name"].as_str().unwrap_or("").trim().to_string(),
    ))
}

/// What to call the update of an installed game; `None` when it's up to date (or can't be told).
pub fn update_for(installed: Option<String>, newest: Option<(String, String)>) -> Option<String> {
    let (build, version) = newest?;
    (installed? != build).then_some(if version.is_empty() { build } else { version })
}

fn valid_id(id: &str) -> Result<u64, String> {
    id.parse().map_err(|_| format!("“{id}” isn't a GOG id"))
}

/// A GOG id, with Ludrift signed in to GOG.
fn valid(id: &str) -> Result<u64, String> {
    let gid = valid_id(id)?;
    if !signed_in() {
        return Err("GOG sign-in needed".into());
    }
    Ok(gid)
}

fn folder_of(id: u64) -> Result<PathBuf, String> {
    installed_everywhere()
        .remove(&id)
        .ok_or_else(|| "It isn't installed.".into())
}

/// gogdl's own folder for Ludrift (its records of what it installed): left to itself, it would use
/// the one Heroic's gogdl uses.
fn gogdl_dir() -> PathBuf {
    ludrift_core::dirs::config().join("gog")
}

/// Runs one of gogdl's downloads (`download`, `update`, `repair`) into `path`, telling its progress.
fn download(
    what: &str,
    id: &str,
    path: &Path,
    progress: &ludrift_core::Progress,
) -> Result<(), String> {
    download_to(what, id, path, &gogdl_dir(), &[], progress)
}

/// The same with gogdl's records in the folder `config`, and more words for it.
fn download_to(
    what: &str,
    id: &str,
    path: &Path,
    config: &Path,
    more: &[&str],
    progress: &ludrift_core::Progress,
) -> Result<(), String> {
    let auth = gogdl_auth()?;
    let gogdl = ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::GOGDL,
    )?;
    let mut command = std::process::Command::new(gogdl);
    command
        .env("GOGDL_CONFIG_PATH", config)
        .arg("--auth-config-path")
        .arg(&auth)
        .args([what, id, "--platform", "windows", "--lang", "en-US"])
        .arg("--with-dlcs")
        .args(more)
        .arg("--path")
        .arg(path);
    // an installed game's support files: where gogdl put them. Not told, its repair looks for them
    // forever (it only finds the default when it installs)
    if what != "download" {
        command.arg("--support").arg(path.join("gog-support"));
    }
    let (mut total, mut last, mut problem) = (0u64, String::new(), None::<String>);
    let status = ludrift_core::runner::follow(&mut command, &|| progress.stopped(), |line| {
        progress.line(line);
        match download_line(line) {
            Some(DownloadLine::Size(n)) => total = n,
            Some(DownloadLine::Percent(p)) => {
                let scale = if total > 0 { total } else { 100_000 };
                progress.at((scale as f64 * p / 100.0) as u64, scale);
            }
            None => {}
        }
        if let Some((_, what)) = line
            .split_once("ERROR: ")
            .or_else(|| line.split_once("CRITICAL: "))
        {
            problem = Some(what.trim().to_string());
        }
        if !line.trim().is_empty() {
            last = line.trim().to_string();
        }
    })
    .map_err(|e| format!("can't run gogdl: {e}"))?;
    take_back(&auth);
    if progress.stopped() {
        return Err(ludrift_core::STOPPED.into());
    }
    if status.success() {
        return Ok(());
    }
    Err(format!("gogdl: {}", problem.unwrap_or(last)))
}

/// Downloads GOG's Windows components into `to` (what's there already stays).
fn components(ids: &[String], to: &Path) -> Result<(), String> {
    let gogdl = ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::GOGDL,
    )?;
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    // anyone may have them: gogdl wants a sign-in file, an empty one does
    let nobody = to.join("nobody.json");
    std::fs::write(&nobody, "{}").map_err(|e| format!("{}: {e}", nobody.display()))?;
    let mut last = String::new();
    let mut command = std::process::Command::new(gogdl);
    command
        .env("GOGDL_CONFIG_PATH", gogdl_dir())
        .arg("--auth-config-path")
        .arg(&nobody)
        .args(["redist", "--ids", &ids.join(","), "--path"])
        .arg(to);
    let status = ludrift_core::runner::follow(&mut command, &|| false, |l| last = l.to_string())
        .map_err(|e| format!("can't run gogdl: {e}"))?;
    match status.success() {
        true => Ok(()),
        false => Err(format!("gogdl: {last}")),
    }
}

pub struct GogStore;

impl Store for GogStore {
    fn id(&self) -> &'static str {
        "gog"
    }

    fn name(&self) -> &'static str {
        "GOG"
    }

    /// The account's games (when signed in), installed ones from `PC_Games/GOG`.
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        if !signed_in() {
            return Ok(Vec::new());
        }
        let here = installed_everywhere();
        let ids = owned()?;
        Ok(ids
            .into_iter()
            .filter_map(|id| {
                let mut game = game_of(id, &product(id).ok()??, here.get(&id).cloned())?;
                if let Some(dir) = &game.install_dir {
                    let branch = versions::branch(&game.id, dir);
                    game.update = update_for(build_of(dir, id), newest_build(id, &branch));
                }
                Some(game)
            })
            .collect())
    }

    /// [`Store::games`] asks the account every time, and leaves out what GOG doesn't tell the name of:
    /// here that's said.
    fn ask_account(&self) -> Result<(), String> {
        let failed: Vec<String> = owned()?
            .into_iter()
            .filter_map(|id| product(id).err())
            .collect();
        not_looked_up(&failed)
    }

    fn redeems(&self) -> Option<ludrift_core::Redeems> {
        Some(ludrift_core::Redeems::Page)
    }

    /// On GOG's own page: its page has a check that a person redeems it.
    fn redeem(
        &self,
        code: &str,
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<ludrift_core::Redeemed, String> {
        let code = ludrift_core::codes::in_address(code);
        Ok(ludrift_core::Redeemed::on_page(format!(
            "https://www.gog.com/redeem/{code}"
        )))
    }

    fn signed_out(&self) -> bool {
        !signed_in()
    }

    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        let id: u64 = id.parse().map_err(|_| format!("“{id}” isn't a GOG id"))?;
        Ok(product(id)?.map(|v| details_of(&v)))
    }

    /// From GOG's public product and price APIs (kept a day), owned as the account's list says.
    fn dlc(&self, id: &str) -> Result<Vec<ludrift_core::Dlc>, String> {
        dlc::dlc(id)
    }

    /// gogdl downloads it into `PC_Games/GOG`, telling its progress.
    fn install(
        &self,
        id: &str,
        library: &Path,
        progress: &ludrift_core::Progress,
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        let gid = valid(id)?;
        let dir = games_dir(library);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        download("download", id, &dir, progress)?;
        installed(&dir)
            .contains_key(&gid)
            .then_some(())
            .ok_or_else(|| "gogdl didn't install it.".into())
    }

    fn update(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        let gid = valid(id)?;
        let dir = folder_of(gid)?;
        let before = build_of(&dir, gid);
        let branch = versions::branch(id, &dir);
        let newest = newest_build(gid, &branch);
        let more = match branch.as_str() {
            "" => Vec::new(),
            // not in the list, gogdl would take the game back to the branch everybody gets
            b if newest.is_none() => {
                return Err(format!(
                    "“{b}” isn't in GOG's list now, or it needs its password: choose it again in Versions."
                ));
            }
            b => vec!["--branch", b],
        };
        download_to("update", id, &dir, &gogdl_dir(), &more, progress)?;
        // gogdl can stop on a problem and still end well
        match (before, build_of(&dir, gid), newest) {
            (Some(old), Some(now), Some((newest, _))) if now == old && now != newest => {
                Err("gogdl ended, but the game is still the old version.".into())
            }
            _ => Ok(()),
        }
    }

    /// gogdl checks every file against its record of the install, then downloads the damaged and
    /// missing ones. Without that record (a game moved in), the game's files are downloaded again.
    fn repair(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        let gid = valid(id)?;
        let dir = folder_of(gid)?;
        let known = gogdl_dir()
            .join("heroic_gogdl/manifests")
            .join(id)
            .is_file();
        if known {
            download("repair", id, &dir, progress)?;
        } else {
            // the same build again, not the newest one
            let words = versions::the_same(id, &dir)?;
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            download_to("update", id, &dir, &gogdl_dir(), &words, progress)?;
        }
        setup::again(&dir);
        Ok(())
    }

    fn versions(&self) -> Option<&dyn ludrift_core::versions::Versions> {
        Some(self)
    }

    /// The game is where its folder is: nothing else keeps its place.
    fn move_to(
        &self,
        id: &str,
        library: &Path,
        progress: &ludrift_core::Progress,
    ) -> Result<(), String> {
        let from = folder_of(valid(id)?)?;
        let to = games_dir(library).join(from.file_name().ok_or("It has no folder.")?);
        ludrift_core::files::move_folder(&from, &to, progress)?.finish()
    }

    fn uninstall(&self, id: &str) -> Result<(), String> {
        let gid = valid(id)?;
        let dir = folder_of(gid)?;
        let library = ludrift_core::prefs::Prefs::load()
            .library_of(&dir)
            .ok_or("It isn't in one of Ludrift's libraries.")?;
        remove_game(&games_dir(&library), &dir)?;
        let _ = std::fs::remove_file(gogdl_dir().join("heroic_gogdl/manifests").join(id));
        Ok(())
    }

    /// From the game's own files: no launcher.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        let (dir, info) = own_info(id)?;
        command_for(&dir, &info)
    }

    fn setup_key(&self, id: &str, prepared: bool) -> Option<String> {
        setup::key(
            &gogdl_dir(),
            id,
            &folder_of(valid_id(id).ok()?).ok()?,
            prepared,
        )
    }

    fn setup(&self, id: &str, prepared: bool) -> Result<Vec<LaunchCommand>, String> {
        let dir = folder_of(valid_id(id)?)?;
        let tools = ludrift_runtimes::runtimes_dir().join("tools");
        setup::steps(&gogdl_dir(), id, &dir, &tools, prepared, &components)
    }

    fn ways(&self, id: &str) -> Vec<ludrift_core::StoreWay> {
        own_info(id)
            .map(|(dir, info)| ways_of(&dir, &info))
            .unwrap_or_default()
            .into_iter()
            .map(|(way, _)| way)
            .collect()
    }

    fn launch_way(&self, id: &str, way: &str) -> Result<LaunchCommand, String> {
        let (dir, info) = own_info(id)?;
        let (_, task) = ways_of(&dir, &info)
            .into_iter()
            .find(|(w, _)| w.name == way)
            .ok_or_else(|| format!("It can't be started as “{way}” any more."))?;
        task_command(&dir, &task)
    }
}

/// A file of a game's offline installers and extras, as Ludrift's downloads name it:
/// `gog://<product>/<installer or bonus>/<file>`.
fn file_link(downlink: &str) -> Option<String> {
    let (product, rest) = downlink.strip_prefix(PRODUCTS)?.split_once("/downlink/")?;
    let link = format!("gog://{product}/{rest}");
    (file_address(&link).is_some()).then_some(link)
}

/// Where GOG gives the address of a file named by [`file_link`].
fn file_address(link: &str) -> Option<String> {
    let mut parts = link.strip_prefix("gog://")?.split('/');
    let (product, kind, file) = (parts.next()?, parts.next()?, parts.next()?);
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    (parts.next().is_none()
        && product.chars().all(|c| c.is_ascii_digit())
        && plain(product)
        && plain(kind)
        && plain(file))
    .then(|| format!("{PRODUCTS}{product}/downlink/{kind}/{file}"))
}

const PRODUCTS: &str = "https://api.gog.com/products/";

/// One installer (or an extra: a manual, a soundtrack) of a game, to keep.
#[derive(Debug, PartialEq, Serialize)]
pub struct Installer {
    pub name: String,
    /// installer, patch, language pack, or what kind of extra (manuals, audio…).
    pub kind: String,
    /// windows, mac, linux; none for an extra.
    pub os: Option<String>,
    /// "English"; none for an extra.
    pub language: Option<String>,
    pub version: Option<String>,
    pub size_bytes: u64,
    /// Its files, to give to `downloads add`.
    pub links: Vec<String>,
}

/// What GOG's product data offers to download, the installers first.
pub fn installers_of(v: &Value) -> Vec<Installer> {
    let text = |i: &Value, k: &str| i[k].as_str().map(str::trim).map(str::to_string);
    let mut out = Vec::new();
    for (list, kind) in [
        ("installers", "installer"),
        ("patches", "patch"),
        ("language_packs", "language pack"),
        ("bonus_content", ""),
    ] {
        for i in v["downloads"][list].as_array().into_iter().flatten() {
            let links: Vec<String> = i["files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| file_link(f["downlink"].as_str()?))
                .collect();
            if links.is_empty() {
                continue;
            }
            out.push(Installer {
                name: text(i, "name").unwrap_or_default(),
                kind: match kind {
                    "" => text(i, "type").unwrap_or_else(|| "extra".into()),
                    k => k.into(),
                },
                os: text(i, "os").filter(|_| !kind.is_empty()),
                language: text(i, "language_full").filter(|_| !kind.is_empty()),
                version: text(i, "version").filter(|v| !v.is_empty()),
                size_bytes: i["total_size"].as_u64().unwrap_or(0),
                links,
            });
        }
    }
    out
}

/// GOG's answer at an address of its API, as the signed-in user.
fn ask(url: &str) -> Result<Value, String> {
    let token = token()?;
    let text = agent()
        .get(url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(401 | 403 | 404) => {
                "GOG doesn't give it: is the game in your library there?".to_string()
            }
            e => format!("GOG didn't answer: {e}"),
        })?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("GOG: {e}"))?;
    serde_json::from_str(&text).map_err(|_| "GOG sent no data".into())
}

/// A file's name and checksum, from the description GOG keeps beside it.
fn name_and_md5(xml: &str) -> (Option<String>, Option<String>) {
    let head = xml.split('>').next().unwrap_or_default();
    let value = |key: &str| {
        let (_, rest) = head.split_once(&format!(" {key}=\""))?;
        let v = rest.split('"').next()?;
        (!v.is_empty()).then(|| ludrift_core::text::plain_from_html(v))
    };
    let md5 = value("md5").filter(|m| m.len() == 32 && m.chars().all(|c| c.is_ascii_hexdigit()));
    (value("name"), md5)
}

/// The address a file is at for now, its name, and its checksum.
fn resolve(link: &str) -> Result<Value, String> {
    let address = file_address(link).ok_or_else(|| format!("{link} isn't a GOG file."))?;
    let v = ask(&address)?;
    let url = v["downlink"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .ok_or("GOG gave no address for it.")?;
    // an extra may have no description: its name is in its address then
    let described = v["checksum"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .and_then(|u| agent().get(u).call().ok()?.body_mut().read_to_string().ok())
        .map(|xml| name_and_md5(&xml));
    let (name, md5) = described.unwrap_or_default();
    Ok(serde_json::json!({ "url": url, "name": name, "md5": md5 }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProductInput {
    /// The game's GOG id, as `game info` shows it (1207660973).
    id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LinkInput {
    /// A file's link, as `gog installers` shows it.
    link: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SignInInput {
    /// The address GOG's sign-in page ended on (or just its code=… part). Leave it out: Ludrift's
    /// sign-in window opens and takes it itself.
    #[serde(default)]
    code: Option<String>,
}

pub struct GogModule;

impl Module for GogModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "gog",
            name: "GOG",
            summary: "GOG with Ludrift's own sign-in: the account's games, started from their own files.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(GogStore);
        r.action(action(
            "gog.status",
            "Shows whether Ludrift is signed in to GOG, and where its GOG games are installed.",
            Safety::Reads,
            |_, _: NoInput| {
                Ok(serde_json::json!({
                    "signed_in": signed_in(),
                    "games_folder": games_dir(&ludrift_core::prefs::Prefs::load().folder()),
                    "sign_in_page": SIGN_IN_URL,
                }))
            },
        ));
        r.action(action(
            "gog.installers",
            "Lists a game's offline installers and extras (manuals, soundtracks) on GOG, yours to keep: give a file's link to downloads add.",
            Safety::Reads,
            |_, i: ProductInput| {
                ask(&format!("{PRODUCTS}{}?expand=downloads", i.id))
                    .map(|v| installers_of(&v))
                    .map_err(ActionError::Failed)
            },
        ));
        r.action(action(
            "gog.link",
            "Gives the address a GOG file is at for a while (the downloads ask for it themselves).",
            Safety::NeverForAi,
            |_, i: LinkInput| resolve(&i.link).map_err(ActionError::Failed),
        ));
        r.action(action(
            "gog.sign-in",
            "Signs Ludrift in to GOG: opens Ludrift's sign-in window and takes the code when you've signed in (or give the address GOG's page ended on).",
            Safety::NeverForAi,
            |_, i: SignInInput| {
                let address = match i.code.filter(|c| !c.trim().is_empty()) {
                    Some(c) => c,
                    None => {
                        ludrift_core::runner::sign_in_window(
                            "Sign in to GOG",
                            SIGN_IN_URL,
                            "embed.gog.com/on_login_success",
                            false,
                        )
                        .map_err(ActionError::Failed)?
                        .0
                    }
                };
                let code = code_from(&address)
                    .ok_or_else(|| ActionError::BadInput("No code in that address.".into()))?;
                sign_in(&code).map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "signed_in": true }))
            },
        ));
        r.action(action(
            "gog.sign-out",
            "Signs Ludrift out of GOG (its tokens are deleted).",
            Safety::NeverForAi,
            |_, _: NoInput| {
                let _ = std::fs::remove_file(auth_file());
                Ok(serde_json::json!({ "signed_in": false }))
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_another_public_build() {
        let builds = serde_json::json!({ "items": [
            { "build_id": "9", "branch": "beta", "version_name": "2.0b" },
            { "build_id": "7", "branch": null, "version_name": "1.4 " },
            { "build_id": "5", "branch": null, "version_name": "1.3" },
        ]});
        let newest = newest_of(&builds, "");
        assert_eq!(newest, Some(("7".into(), "1.4".into())));
        assert_eq!(
            update_for(Some("5".into()), newest.clone()).as_deref(),
            Some("1.4")
        );
        assert_eq!(update_for(Some("7".into()), newest.clone()), None);
        // a game without its build number, or GOG not answering: nothing to say
        assert_eq!(update_for(None, newest), None);
        assert_eq!(update_for(Some("5".into()), None), None);
    }

    #[test]
    fn only_a_games_own_folder_is_removed() {
        let d = tempfile::tempdir().unwrap();
        let games = d.path().join("GOG");
        let game = games.join("Game");
        std::fs::create_dir_all(game.join("data")).unwrap();
        let outside = d.path().join("Precious");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, games.join("Link")).unwrap();
        assert!(remove_game(&games, &outside).is_err());
        assert!(remove_game(&games, &games.join("Link")).is_err());
        assert!(remove_game(&games, &games).is_err());
        remove_game(&games, &game).unwrap();
        assert!(!game.exists() && outside.exists() && games.exists());
    }

    use serde_json::json;

    #[test]
    fn a_games_other_programs() {
        let d = tempfile::tempdir().unwrap();
        let info = json!({ "playTasks": [
            { "name": "Settings", "type": "FileTask", "category": "tool", "path": "setup\\config.exe" },
            { "name": "Alone", "type": "FileTask", "category": "game", "isPrimary": true,
              "path": "DOSBOX\\DOSBox.exe",
              "arguments": "-conf \"..\\a b.conf\" -c exit \"\"", "workingDir": "DOSBOX" },
            { "name": "Manual", "type": "FileTask", "category": "document", "path": "manual.pdf" },
            { "name": "Forum", "type": "URLTask", "link": "https://gog.com" },
            { "name": "Patch", "type": "FileTask", "path": "p.exe", "isHidden": true },
        ]});
        let ways = ways_of(d.path(), &info);
        let names: Vec<&str> = ways.iter().map(|(w, _)| w.name.as_str()).collect();
        assert_eq!(names, ["Alone", "Settings"]);
        assert_eq!(ways[1].0.detail, "setup/config.exe");
        let cmd = task_command(d.path(), &ways[0].1).unwrap();
        assert_eq!(cmd.program, d.path().join("DOSBOX/DOSBox.exe"));
        assert_eq!(cmd.args, ["-conf", "..\\a b.conf", "-c", "exit", ""]);
    }

    #[test]
    fn installers_and_extras() {
        let file =
            |d: &str| json!([{ "id": "x", "size": 5, "downlink": format!("{PRODUCTS}{d}") }]);
        let v = json!({ "downloads": {
            "installers": [
                { "id": "installer_windows_en", "name": "Alone", "os": "windows", "language": "en",
                  "language_full": "English", "version": "1.0 CS", "total_size": 144703488,
                  "files": file("12/downlink/installer/en1installer0") },
                { "name": "Odd", "os": "windows", "files": [{ "downlink": "https://evil.example/x" }] },
            ],
            "patches": [], "language_packs": [],
            "bonus_content": [{ "id": 55623, "name": "AITD 3 manual", "type": "manuals",
                "total_size": 11534336, "files": file("12/downlink/product_bonus/55623") }],
        }});
        let all = installers_of(&v);
        assert_eq!(all.len(), 2, "only GOG's own files");
        assert_eq!(all[0].links, ["gog://12/installer/en1installer0"]);
        assert_eq!(all[0].language.as_deref(), Some("English"));
        assert_eq!((all[1].kind.as_str(), &all[1].os), ("manuals", &None));
        assert_eq!(
            file_address(&all[1].links[0]).unwrap(),
            "https://api.gog.com/products/12/downlink/product_bonus/55623"
        );
        for bad in [
            "gog://12/installer",
            "gog://12/../user",
            "gog://x/installer/a",
            "gog://12/a/b/c",
        ] {
            assert_eq!(file_address(bad), None, "{bad}");
        }
        let xml = "<file name=\"setup_alone_(28191).exe\" available=\"1\" md5=\"cda469d7ab60708290907b43e66dedb8\" chunks=\"14\">\r\n<chunk md5=\"0\">";
        assert_eq!(
            name_and_md5(xml),
            (
                Some("setup_alone_(28191).exe".into()),
                Some("cda469d7ab60708290907b43e66dedb8".into())
            )
        );
        assert_eq!(name_and_md5("no xml"), (None, None));
    }

    #[test]
    fn codes_from_the_landing_address() {
        assert_eq!(
            code_from("https://embed.gog.com/on_login_success?origin=client&code=AbC-12_x")
                .as_deref(),
            Some("AbC-12_x")
        );
        assert_eq!(code_from(" AbC123 ").as_deref(), Some("AbC123"));
        assert_eq!(code_from("bad code!"), None);
    }

    #[test]
    fn games_gog_tells_nothing_about_are_told() {
        assert_eq!(not_looked_up(&[]), Ok(()));
        let why = |n: usize| not_looked_up(&vec!["GOG didn't answer: timeout".into(); n]);
        assert_eq!(
            why(1).unwrap_err(),
            "One of your games couldn't be looked up. GOG didn't answer: timeout"
        );
        assert!(why(3).unwrap_err().starts_with("3 of your games"));
    }

    #[test]
    fn products_become_games_and_details() {
        let v = json!({"description": "<p>A <b>witcher</b>.</p>",
            "_links": {"boxArtImage": {"href": "https://img/box"}, "logo": {"href": "https://img/logo"},
                       "galaxyBackgroundImage": {"href": "https://img/bg"}, "store": {"href": "https://www.gog.com/en/game/w"}},
            "_embedded": {"productType": "GAME", "product": {"title": "The Witcher", "globalReleaseDate": "2007-10-26T00:00:00+02:00"},
                          "developers": [{"name": "CD PROJEKT RED"}], "publisher": {"name": "CD PROJEKT"},
                          "tags": [{"name": "RPG"}]}});
        let g = game_of(1207658924, &v, None).unwrap();
        assert_eq!(g.name, "The Witcher");
        assert_eq!(g.art.cover.as_deref(), Some("https://img/box"));
        assert!(!g.installed);
        let d = details_of(&v);
        assert_eq!(d.description.as_deref(), Some("A witcher."));
        assert_eq!(d.release_date.as_deref(), Some("2007-10-26"));
        assert_eq!(d.developers, ["CD PROJEKT RED"]);
        // which systems it's for: not told here
        assert_eq!((g.linux, d.native_linux), (None, false));
        let on = |systems: &[&str]| {
            let systems = systems
                .iter()
                .map(|s| json!({"operatingSystem": {"name": s}}));
            let systems: Vec<Value> = systems.collect();
            let v = json!({"_embedded": {"product": {"title": "Silence"},
                "supportedOperatingSystems": systems}});
            let game = game_of(1, &v, None).unwrap();
            (game.linux, details_of(&v).native_linux)
        };
        assert_eq!(on(&["windows", "linux", "osx"]), (Some(true), true));
        assert_eq!(on(&["windows", "osx"]), (Some(false), false));
        let dlc = json!({"_embedded": {"productType": "DLC", "product": {"title": "x"}}});
        assert!(game_of(1, &dlc, None).is_none());
    }

    #[test]
    fn descriptions_keep_their_pictures_and_videos() {
        // GOG's answer of December 2026, trimmed
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/product-1207658924.json"
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let d = details_of(&v);
        use ludrift_core::Block;
        let kinds: Vec<&str> = d
            .about
            .iter()
            .map(|b| match b {
                Block::Heading { .. } => "heading",
                Block::Paragraph { .. } => "paragraph",
                Block::List { .. } => "list",
                Block::Image { .. } => "image",
                Block::Video { .. } => "video",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "image",
                "paragraph",
                "paragraph",
                "video",
                "heading",
                "paragraph",
                "list",
                "video"
            ]
        );
        assert_eq!(
            d.about[0],
            Block::Image {
                url: "https://items.gog.com/the_witcher_4/W4WLEN.png".into(),
                link: Some("https://www.gog.com/game/the_witcher_4".into())
            }
        );
        assert_eq!(
            d.about[3],
            Block::Video {
                webm: None,
                mp4: Some("https://items.gog.com/the_witcher/W1_2-2e-gif-bd8f7.mp4".into()),
                poster: None,
                looping: true
            }
        );
        assert_eq!(
            d.about[4],
            Block::Heading {
                text: "KEY FEATURES".into(),
                level: 3
            }
        );
        let Block::List { items, .. } = &d.about[6] else {
            panic!()
        };
        assert_eq!(items.len(), 2);
        assert!(
            d.description
                .unwrap()
                .starts_with("The Witcher is a role-playing game")
        );
    }

    #[test]
    fn download_progress_lines() {
        assert_eq!(
            download_line("[DOWNLOAD] INFO: Download size: 2.50 GiB"),
            Some(DownloadLine::Size((2.5 * 1024.0 * 1024.0 * 1024.0) as u64))
        );
        assert_eq!(
            download_line("[PROGRESS] INFO: = Progress: 42.10 1024/2433, Running for 00:01:02"),
            Some(DownloadLine::Percent(42.10))
        );
        assert_eq!(
            download_line("= Progress: 7.5% (3/40)"),
            Some(DownloadLine::Percent(7.5))
        );
        assert_eq!(download_line("starting"), None);
    }

    #[test]
    fn installed_games_and_their_play_task() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("The Witcher");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("goggame-1207658924.info"), "{}").unwrap();
        let found = installed(d.path());
        assert_eq!(found.get(&1207658924), Some(&game));
        let info = json!({"playTasks": [{"isPrimary": true, "path": "System\\witcher.exe", "arguments": "-x", "workingDir": "System"}]});
        let cmd = command_for(&game, &info).unwrap();
        assert_eq!(cmd.program, game.join("System/witcher.exe"));
        assert_eq!(cmd.args, ["-x"]);
        assert!(cmd.is_game_process);
    }
}
