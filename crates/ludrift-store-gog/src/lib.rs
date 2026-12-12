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

const CLIENT_ID: &str = "46899977096215655";
const CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const REDIRECT: &str = "https://embed.gog.com/on_login_success?origin=client";

/// GOG's login page; it ends on an address with `code=…`.
pub const SIGN_IN_URL: &str = "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2";

fn auth_file() -> PathBuf {
    ludrift_core::dirs::config().join("gog/auth.json")
}

fn games_dir() -> PathBuf {
    ludrift_core::prefs::Prefs::load()
        .folder()
        .join("PC_Games/GOG")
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

/// A product's data from GOG's public API, kept a week.
fn product(id: u64) -> Option<Value> {
    let file = cache_dir().join(format!("product-{id}.json"));
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600));
    if fresh
        && let Some(v) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
    {
        return Some(v);
    }
    let text = agent()
        .get(format!("https://api.gog.com/v2/games/{id}?locale=en-US"))
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    std::fs::create_dir_all(cache_dir()).ok();
    std::fs::write(&file, &text).ok();
    Some(v)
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
    // GOG lists the systems it sells the game for
    let native_linux = e["supportedOperatingSystems"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s["operatingSystem"]["name"].as_str() == Some("linux"));
    GameDetails {
        native_linux,
        kind: Some("game".into()),
        description: v["description"]
            .as_str()
            .map(ludrift_core::text::plain_from_html)
            .filter(|d| !d.is_empty()),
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
    let file = task["path"]
        .as_str()
        .ok_or("the game's play task has no file")?;
    let mut cmd = LaunchCommand::new(dir.join(file.replace('\\', "/")));
    if let Some(args) = task["arguments"].as_str() {
        cmd.args.extend(args.split_whitespace().map(str::to_string));
    }
    cmd.working_dir = Some(match task["workingDir"].as_str() {
        Some(w) => dir.join(w.replace('\\', "/")),
        None => dir.to_path_buf(),
    });
    cmd.is_game_process = true;
    Ok(cmd)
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
        let here = installed(&games_dir());
        let ids = owned()?;
        Ok(ids
            .into_iter()
            .filter_map(|id| game_of(id, &product(id)?, here.get(&id).cloned()))
            .collect())
    }

    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        let id: u64 = id.parse().map_err(|_| format!("“{id}” isn't a GOG id"))?;
        Ok(product(id).map(|v| details_of(&v)))
    }

    /// gogdl downloads it into `PC_Games/GOG`, telling its progress.
    fn install(
        &self,
        id: &str,
        progress: &dyn Fn(u64, u64),
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        use std::io::BufRead as _;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("“{id}” isn't a GOG id"));
        }
        let auth = gogdl_auth()?;
        let gogdl = ludrift_runtimes::tools::ensure(
            &ludrift_runtimes::runtimes_dir(),
            &ludrift_runtimes::tools::GOGDL,
        )?;
        let dir = games_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut child = std::process::Command::new(gogdl)
            .arg("--auth-config-path")
            .arg(&auth)
            .args([
                "download",
                id,
                "--platform",
                "windows",
                "--lang",
                "en-US",
                "--path",
            ])
            .arg(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't run gogdl: {e}"))?;
        let mut total = 0u64;
        let mut last = String::new();
        if let Some(err) = child.stderr.take() {
            for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                match download_line(&line) {
                    Some(DownloadLine::Size(n)) => total = n,
                    Some(DownloadLine::Percent(p)) => {
                        let scale = if total > 0 { total } else { 100_000 };
                        progress((scale as f64 * p / 100.0) as u64, scale);
                    }
                    None => {}
                }
                if !line.trim().is_empty() {
                    last = line;
                }
            }
        }
        let status = child.wait().map_err(|e| format!("gogdl: {e}"))?;
        if !status.success() {
            return Err(format!("gogdl: {}", last.trim()));
        }
        Ok(())
    }

    /// From the game's own files: no launcher.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        let gid: u64 = id.parse().map_err(|_| format!("“{id}” isn't a GOG id"))?;
        let dir = installed(&games_dir())
            .remove(&gid)
            .ok_or("not installed")?;
        let info: Value = std::fs::read_to_string(dir.join(format!("goggame-{id}.info")))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        command_for(&dir, &info)
    }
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
                    "games_folder": games_dir(),
                    "sign_in_page": SIGN_IN_URL,
                }))
            },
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
    use serde_json::json;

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
        let dlc = json!({"_embedded": {"productType": "DLC", "product": {"title": "x"}}});
        assert!(game_of(1, &dlc, None).is_none());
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
