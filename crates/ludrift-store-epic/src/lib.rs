//! Epic Games, Ludrift's own way (SPEC.md section 2): its own legendary (fetched into
//! `<Runtimes>/tools`) with its own sign-in (`~/.config/ludrift/legendary`): Epic's login page in the
//! browser, then the code it shows goes into Ludrift. The account's games come from legendary;
//! legendary prepares each launch (the sign-in exchange, the game's parameters) and exits, and
//! Ludrift starts the game itself, through umu. No other launcher is read.

use ludrift_core::{
    ActionError, Art, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety,
    Store, StoreGame, action,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Epic's login page; it ends on a page showing `{"authorizationCode": "…"}`.
pub const SIGN_IN_URL: &str = "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode";

/// legendary's folder for Ludrift: its sign-in and its game data.
pub fn config_dir() -> PathBuf {
    ludrift_core::dirs::config().join("legendary")
}

pub fn signed_in() -> bool {
    config_dir().join("user.json").is_file()
}

fn games_dir() -> PathBuf {
    ludrift_core::prefs::Prefs::load()
        .folder()
        .join("PC_Games/Epic")
}

fn cache_file() -> PathBuf {
    ludrift_core::dirs::cache().join("epic/library.json")
}

/// The code at the end of Epic's sign-in: the JSON the page shows, or just the code.
pub fn code_from(text: &str) -> Option<String> {
    let text = text.trim();
    let code = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v["authorizationCode"].as_str().map(str::to_string))
        .unwrap_or_else(|| text.trim_matches('"').to_string());
    (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric())).then_some(code)
}

/// Ludrift's legendary, fetched the first time it's needed.
fn legendary() -> Result<PathBuf, String> {
    ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::LEGENDARY,
    )
}

/// Runs legendary with Ludrift's own folder; its standard output.
fn run(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(legendary()?)
        .args(args)
        .env("LEGENDARY_CONFIG_PATH", config_dir())
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("can't run legendary: {e}"))?;
    // legendary may write its tokens again (a refresh): keep them private
    keep_private(&config_dir());
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "legendary: {}",
            err.lines().last().unwrap_or("failed").trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The JSON in legendary's output (it may print other lines first).
fn json_in(text: &str) -> Result<Value, String> {
    let start = text.find(['[', '{']).ok_or("legendary printed no data")?;
    serde_json::from_str(&text[start..]).map_err(|e| format!("legendary's data: {e}"))
}

/// Signs in with the code from Epic's sign-in page.
pub fn sign_in(code: &str) -> Result<(), String> {
    run(&["auth", "--code", code]).map(|_| ())
}

/// legendary's folder holds the account's tokens: only the user may read it.
fn keep_private(dir: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let user = dir.join("user.json");
    if user.exists() {
        let _ = std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o600));
    }
}

/// A size as legendary prints it ("41.23 GiB") in bytes.
fn bytes_of(text: &str) -> Option<u64> {
    let mut it = text.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    let mult = match it.next()? {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((n * mult) as u64)
}

/// What one line of `legendary install` says about the download: its size, or how far it got
/// (percent).
#[derive(Debug, PartialEq)]
pub enum InstallLine {
    Size(u64),
    Percent(f64),
}

pub fn install_line(line: &str) -> Option<InstallLine> {
    if let Some(rest) = line.split("Download size:").nth(1) {
        return bytes_of(rest.trim()).map(InstallLine::Size);
    }
    let rest = line.split("Progress:").nth(1)?;
    let pct = rest.trim().split('%').next()?.trim().parse::<f64>().ok()?;
    Some(InstallLine::Percent(pct))
}

/// A key image of a game's metadata, by type.
fn image(meta: &Value, kind: &str) -> Option<String> {
    meta["keyImages"]
        .as_array()?
        .iter()
        .find(|i| i["type"].as_str() == Some(kind))
        .and_then(|i| i["url"].as_str())
        .filter(|u| u.starts_with("https://"))
        .map(str::to_string)
}

/// The account's games from `legendary list --json` and `list-installed --json`.
pub fn games_from(owned: &Value, installed: &Value) -> Vec<StoreGame> {
    let installed: HashMap<String, &Value> = installed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| Some((g["app_name"].as_str()?.to_string(), g)))
        .collect();
    owned
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| {
            let id = g["app_name"].as_str()?.to_string();
            let meta = &g["metadata"];
            // add-ons name the game they belong to
            if !meta["mainGameItem"].is_null() {
                return None;
            }
            let name = g["app_title"]
                .as_str()
                .or_else(|| meta["title"].as_str())?
                .to_string();
            let inst = installed.get(&id);
            Some(StoreGame {
                installed: inst.is_some(),
                install_dir: inst
                    .and_then(|i| i["install_path"].as_str())
                    .map(PathBuf::from),
                size_bytes: inst.and_then(|i| i["install_size"].as_u64()),
                playtime_minutes: 0,
                last_played: None,
                art: Art {
                    cover: image(meta, "DieselGameBoxTall"),
                    hero: image(meta, "DieselGameBox"),
                    logo: image(meta, "DieselGameBoxLogo"),
                    icon: image(meta, "Thumbnail"),
                },
                id,
                name,
            })
        })
        .collect()
}

/// A game's page details from its legendary metadata.
pub fn details_from(owned: &Value, id: &str) -> Option<GameDetails> {
    let g = owned
        .as_array()?
        .iter()
        .find(|g| g["app_name"].as_str() == Some(id))?;
    let meta = &g["metadata"];
    Some(GameDetails {
        kind: Some("game".into()),
        description: meta["description"]
            .as_str()
            .map(ludrift_core::text::plain_from_html)
            .filter(|d| !d.is_empty()),
        developers: meta["developer"]
            .as_str()
            .map(|d| vec![d.to_string()])
            .unwrap_or_default(),
        ..Default::default()
    })
}

/// The command in legendary's launch JSON: the game's file in its folder, with the game's, Epic's
/// and the user's parameters.
pub fn launch_from(v: &Value) -> Result<LaunchCommand, String> {
    let dir = v["game_directory"]
        .as_str()
        .ok_or("legendary gave no game folder")?;
    let exe = v["game_executable"]
        .as_str()
        .ok_or("legendary gave no game file")?;
    let mut cmd = LaunchCommand::new(Path::new(dir).join(exe.replace('\\', "/")));
    for key in ["game_parameters", "egl_parameters", "user_parameters"] {
        if let Some(list) = v[key].as_array() {
            cmd.args
                .extend(list.iter().filter_map(|a| a.as_str().map(str::to_string)));
        }
    }
    if let Some(env) = v["environment"].as_object() {
        for (k, val) in env {
            if let Some(val) = val.as_str() {
                cmd.env.insert(k.clone(), val.to_string());
            }
        }
    }
    cmd.working_dir = Some(PathBuf::from(
        v["working_directory"].as_str().unwrap_or(dir),
    ));
    cmd.is_game_process = true;
    Ok(cmd)
}

pub struct EpicStore;

impl Store for EpicStore {
    fn id(&self) -> &'static str {
        "epic"
    }

    fn name(&self) -> &'static str {
        "Epic Games"
    }

    /// The account's games (when signed in). legendary's answer is kept for the game pages.
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        if !signed_in() {
            return Ok(Vec::new());
        }
        let owned = json_in(&run(&["list", "--json"])?)?;
        let installed = json_in(&run(&["list-installed", "--json"])?).unwrap_or(Value::Null);
        let file = cache_file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        std::fs::write(&file, owned.to_string()).ok();
        Ok(games_from(&owned, &installed))
    }

    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        let owned: Value = std::fs::read_to_string(cache_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        Ok(details_from(&owned, id))
    }

    /// legendary downloads it into `PC_Games/Epic`, telling its progress.
    fn install(
        &self,
        id: &str,
        progress: &dyn Fn(u64, u64),
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        use std::io::BufRead as _;
        if !signed_in() {
            return Err("Epic Games sign-in needed".into());
        }
        let dir = games_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut child = std::process::Command::new(legendary()?)
            .args(["install", id, "-y", "--skip-sdl", "--base-path"])
            .arg(&dir)
            .env("LEGENDARY_CONFIG_PATH", config_dir())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("can't run legendary: {e}"))?;
        let mut total = 0u64;
        let mut last = String::new();
        if let Some(err) = child.stderr.take() {
            for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                match install_line(&line) {
                    Some(InstallLine::Size(n)) => total = n,
                    Some(InstallLine::Percent(p)) => {
                        // the total isn't known yet: tell it in parts of 100 000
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
        let status = child.wait().map_err(|e| format!("legendary: {e}"))?;
        if !status.success() {
            return Err(format!("legendary: {}", last.trim()));
        }
        Ok(())
    }

    /// legendary prepares the launch (signed in, else offline) and exits; Ludrift starts the game.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        {
            return Err(format!("“{id}” isn't an Epic Games app id"));
        }
        if !signed_in() {
            return Err("Epic Games sign-in needed".into());
        }
        let base = ["launch", id, "--json", "--skip-version-check"];
        let v = run(&base)
            .or_else(|_| run(&[&base[..], &["--offline"]].concat()))
            .and_then(|t| json_in(&t))?;
        launch_from(&v)
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SignInInput {
    /// What Epic's sign-in page showed (its JSON, or just the authorizationCode). Leave it out:
    /// Ludrift's sign-in window opens and takes it itself.
    #[serde(default)]
    code: Option<String>,
}

pub struct EpicModule;

impl Module for EpicModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "epic",
            name: "Epic Games",
            summary: "Epic Games with Ludrift's own legendary and sign-in: the account's games, started without Epic's launcher.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(EpicStore);
        r.action(action(
            "epic.status",
            "Shows whether Ludrift is signed in to Epic Games, and where its Epic games are installed.",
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
            "epic.sign-in",
            "Signs Ludrift in to Epic Games: opens Ludrift's sign-in window and takes the code when you've signed in (or give the code Epic's page showed).",
            Safety::NeverForAi,
            |_, i: SignInInput| {
                let text = match i.code.filter(|c| !c.trim().is_empty()) {
                    Some(c) => c,
                    None => {
                        ludrift_core::runner::sign_in_window(
                            "Sign in to Epic Games",
                            SIGN_IN_URL,
                            "/id/api/redirect",
                            true,
                        )
                        .map_err(ActionError::Failed)?
                        .1
                    }
                };
                let code = code_from(&text)
                    .ok_or_else(|| ActionError::BadInput("No code in that text.".into()))?;
                sign_in(&code).map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "signed_in": true }))
            },
        ));
        r.action(action(
            "epic.sign-out",
            "Signs Ludrift out of Epic Games.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                run(&["auth", "--delete"]).map_err(ActionError::Failed)?;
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
    fn codes_from_the_page() {
        assert_eq!(
            code_from(r#"{"redirectUrl":"x","authorizationCode":"abc123DEF","sid":null}"#)
                .as_deref(),
            Some("abc123DEF")
        );
        assert_eq!(code_from(" abc123 ").as_deref(), Some("abc123"));
        assert_eq!(code_from("not a code"), None);
    }

    #[test]
    fn games_from_legendary() {
        let owned = json!([
            {"app_name": "Sugar", "app_title": "Rocket League", "metadata": {
                "keyImages": [{"type": "DieselGameBoxTall", "url": "https://img/tall"}],
                "description": "<p>Cars.</p>", "developer": "Psyonix"}},
            {"app_name": "Dlc1", "app_title": "A DLC", "metadata": {"mainGameItem": {"id": "x"}}}
        ]);
        let installed = json!([{"app_name": "Sugar", "install_path": "/L/PC_Games/Epic/RL", "install_size": 44267336990u64}]);
        let g = games_from(&owned, &installed);
        assert_eq!(g.len(), 1, "add-ons left out");
        assert!(g[0].installed);
        assert_eq!(g[0].size_bytes, Some(44_267_336_990));
        assert_eq!(g[0].art.cover.as_deref(), Some("https://img/tall"));
        let d = details_from(&owned, "Sugar").unwrap();
        assert_eq!(d.description.as_deref(), Some("Cars."));
        assert_eq!(d.developers, ["Psyonix"]);
    }

    #[test]
    fn install_progress_lines() {
        assert_eq!(
            install_line("[cli] INFO: Download size: 30.00 GiB (Compression savings: 25.0%)"),
            Some(InstallLine::Size(30 * 1024 * 1024 * 1024))
        );
        assert_eq!(
            install_line(
                "[DLManager] INFO: = Progress: 9.57% (43/449), Running for 00:00:13, ETA: 00:02:02"
            ),
            Some(InstallLine::Percent(9.57))
        );
        assert_eq!(install_line("[cli] INFO: Preparing download..."), None);
    }

    #[test]
    fn launch_json_becomes_a_command() {
        let v = json!({"game_directory": "/g/rl", "game_executable": "Binaries\\Win64\\Launcher.exe",
            "game_parameters": ["-epicapp=Sugar"], "egl_parameters": ["-AUTH_PASSWORD=x"], "user_parameters": [],
            "environment": {"SteamAppId": "252950"}, "working_directory": "/g/rl/Binaries/Win64"});
        let cmd = launch_from(&v).unwrap();
        assert_eq!(cmd.program, Path::new("/g/rl/Binaries/Win64/Launcher.exe"));
        assert_eq!(cmd.args, ["-epicapp=Sugar", "-AUTH_PASSWORD=x"]);
        assert!(cmd.is_game_process);
        assert!(EpicStore.launch("a b").is_err());
    }
}
