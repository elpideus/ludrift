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

mod versions;

/// Epic's login page; it ends on a page showing `{"authorizationCode": "…"}`.
pub const SIGN_IN_URL: &str = "https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D34a02cf8f4414e29b15921876da36f9a%26responseType%3Dcode";

/// legendary's folder for Ludrift: its sign-in and its game data.
pub fn config_dir() -> PathBuf {
    ludrift_core::dirs::config().join("legendary")
}

pub fn signed_in() -> bool {
    config_dir().join("user.json").is_file()
}

/// Where a library keeps its Epic games.
fn games_dir(library: &Path) -> PathBuf {
    library.join("PC_Games/Epic")
}

fn cache_file() -> PathBuf {
    ludrift_core::dirs::cache().join("epic/library.json")
}

/// A JSON file; Null when it's missing or unreadable.
fn json_file(file: &Path) -> Value {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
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
        return Err(failure(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Why legendary failed, from what it wrote: a sign-in that ran out and no connection in words, else
/// its last line.
fn failure(err: &str) -> String {
    let last = err.lines().map(str::trim).rfind(|l| !l.is_empty());
    let last = last.unwrap_or("failed");
    if err.contains("credentials are no longer valid") || err.contains("No saved credentials") {
        "The sign-in has run out: Epic Games sign-in needed.".into()
    } else if ["request for login failed", "ConnectionError", "Timeout"]
        .iter()
        .any(|w| err.contains(w))
    {
        "Epic Games didn't answer: check the internet connection.".into()
    } else {
        format!("legendary: {}", said(last))
    }
}

/// An Epic app id, with Ludrift signed in to Epic.
fn valid(id: &str) -> Result<(), String> {
    plain(id)?;
    if !signed_in() {
        return Err("Epic Games sign-in needed".into());
    }
    Ok(())
}

/// legendary's record of an installed game; `None` when it isn't installed.
fn record(id: &str) -> Result<Option<Value>, String> {
    let installed = json_in(&run(&["list-installed", "--json"])?)?;
    Ok(installed
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["app_name"].as_str() == Some(id))
        .cloned())
}

fn installed_version(id: &str) -> Result<Option<String>, String> {
    Ok(record(id)?.map(|g| g["version"].as_str().unwrap_or("").to_string()))
}

fn install_path(id: &str) -> Result<Option<PathBuf>, String> {
    Ok(record(id)?.and_then(|g| g["install_path"].as_str().map(PathBuf::from)))
}

/// What a stopped install of `id` left in the libraries: legendary puts a game in
/// `PC_Games/Epic/<the folder Epic names>` and goes on from what's there. Never an installed game's
/// folder, nor one inside it or around it.
fn leftover_in(config: &Path, libraries: &[PathBuf], id: &str) -> Option<PathBuf> {
    let installed = json_file(&config.join("installed.json"));
    if !installed[id].is_null() {
        return None;
    }
    let taken: Vec<PathBuf> = installed
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, g)| g["install_path"].as_str().map(PathBuf::from))
        .collect();
    let meta = json_file(&config.join("metadata").join(format!("{id}.json")));
    let folder = meta["metadata"]["customAttributes"]["FolderName"]["value"]
        .as_str()
        .unwrap_or(id);
    if folder.is_empty() || folder == "." || folder == ".." || folder.contains('/') {
        return None;
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    libraries
        .iter()
        .map(|l| games_dir(l).join(folder))
        .filter(|d| d.is_dir())
        .find(|d| {
            let d = real(d);
            !taken
                .iter()
                .map(|t| real(t))
                .any(|t| t.starts_with(&d) || d.starts_with(&t))
        })
}

/// legendary's record of how far an install got: it goes on from there.
fn resume_file(config: &Path, id: &str) -> PathBuf {
    config.join("tmp").join(format!("{id}.resume"))
}

/// Deletes what a stopped install of `id` left: its folders, and legendary's record of them.
fn discard_in(config: &Path, libraries: &[PathBuf], id: &str) -> Result<(), String> {
    if !json_file(&config.join("installed.json"))[id].is_null() {
        return Err("It's installed: uninstall it instead.".into());
    }
    while let Some(dir) = leftover_in(config, libraries, id) {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let resume = resume_file(config, id);
    if resume.exists() {
        std::fs::remove_file(&resume).map_err(|e| format!("{}: {e}", resume.display()))?;
    }
    Ok(())
}

/// An Epic app id's shape, signed in or not.
fn plain(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    {
        return Err(format!("“{id}” isn't an Epic Games app id"));
    }
    Ok(())
}

/// Runs one of legendary's downloads, telling its progress. Gives what legendary said last, or the
/// last problem it named: it goes on past many (a damaged file it then repairs) and can also end well
/// after giving up, so whoever calls this looks at the result. A critical one is a failure.
fn download(args: &[&str], progress: &ludrift_core::Progress) -> Result<String, String> {
    download_in(&config_dir(), args, progress)
}

/// The same with legendary's settings in another folder.
fn download_in(
    config: &Path,
    args: &[&str],
    progress: &ludrift_core::Progress,
) -> Result<String, String> {
    let (mut total, mut last) = (0u64, String::new());
    let (mut problem, mut fatal) = (None::<String>, false);
    let status = ludrift_core::runner::follow(
        std::process::Command::new(legendary()?)
            .args(args)
            .env("LEGENDARY_CONFIG_PATH", config),
        &|| progress.stopped(),
        |line| {
            progress.line(line);
            match install_line(line) {
                Some(InstallLine::Size(n)) => total = n,
                // the total isn't known yet (or files are checked): tell it in parts of 100 000
                Some(InstallLine::Percent(p)) => {
                    let scale = if total > 0 { total } else { 100_000 };
                    progress.at((scale as f64 * p / 100.0) as u64, scale);
                }
                Some(InstallLine::Checked(p)) => progress.at((1000.0 * p) as u64, 100_000),
                Some(InstallLine::Problem(p)) => {
                    problem = Some(p);
                    fatal |= line.contains("CRITICAL: ");
                }
                None => {}
            }
            if !line.trim().is_empty() {
                last = said(line).to_string();
            }
        },
    )
    .map_err(|e| format!("can't run legendary: {e}"))?;
    keep_private(&config_dir());
    if progress.stopped() {
        return Err(ludrift_core::STOPPED.into());
    }
    let said = problem.unwrap_or(last);
    if fatal || !status.success() {
        return Err(format!("legendary: {said}"));
    }
    Ok(said)
}

/// A line of legendary's log without its frame: "[cli] INFO: Finished." says "Finished.".
fn said(line: &str) -> &str {
    ["INFO: ", "WARNING: ", "ERROR: ", "CRITICAL: "]
        .iter()
        .find_map(|level| line.split_once(level))
        .map_or(line, |(_, rest)| rest)
        .trim()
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
    /// How much of the installed files is checked (percent), before a repair.
    Checked(f64),
    /// A problem it names; it may go on all the same.
    Problem(String),
}

pub fn install_line(line: &str) -> Option<InstallLine> {
    if let Some(rest) = line.split("Verification progress:").nth(1) {
        let pct = rest.split_once('(')?.1.split('%').next()?;
        return pct.trim().parse().ok().map(InstallLine::Checked);
    }
    if line.contains("CRITICAL: ") || line.contains("ERROR: ") {
        return Some(InstallLine::Problem(said(line).to_string()));
    }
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

/// Whether a game's folder is there.
fn here(folder: &Path) -> bool {
    cfg!(test) || folder.is_dir()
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
            // on a drive that isn't there now: not installed, for the moment
            let inst = installed.get(&id).filter(|i| {
                i["install_path"]
                    .as_str()
                    .is_none_or(|p| here(Path::new(p)))
            });
            Some(StoreGame {
                installed: inst.is_some(),
                install_dir: inst
                    .and_then(|i| i["install_path"].as_str())
                    .map(PathBuf::from),
                size_bytes: inst.and_then(|i| i["install_size"].as_u64()),
                // the account's list names the newest version of each game
                update: inst.and_then(|i| {
                    let newest = g["asset_infos"][i["platform"].as_str().unwrap_or("Windows")]
                        ["build_version"]
                        .as_str()?;
                    (i["version"].as_str() != Some(newest)).then(|| newest.to_string())
                }),
                // Epic has no Linux games
                linux: Some(false),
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
    let title = g["app_title"].as_str().or_else(|| meta["title"].as_str());
    // most have only the title again there
    let told = meta["description"].as_str().filter(|d| {
        let letters = |s: &str| -> String {
            let plain = ludrift_core::text::plain_from_html(s);
            let kept = plain.chars().filter(|c| c.is_alphanumeric());
            kept.flat_map(char::to_lowercase).collect()
        };
        letters(d) != letters(title.unwrap_or_default())
    });
    Some(GameDetails {
        title: title.map(str::to_string),
        kind: Some("game".into()),
        description: told
            .map(ludrift_core::text::plain_from_html)
            .filter(|d| !d.is_empty()),
        about: told
            .map(ludrift_core::rich::blocks_from_html)
            .unwrap_or_default(),
        developers: meta["developer"]
            .as_str()
            .map(|d| vec![d.to_string()])
            .unwrap_or_default(),
        ..Default::default()
    })
}

/// A game's DLC, from Ludrift's copy of the account's list (`legendary list --json`, kept when the
/// library reads Epic) and legendary's own files; no network. The game's catalog entry lists every
/// DLC (`dlcItemList`). The account's own: the game's `dlcs` (those with files to install) and
/// legendary's entitlements. One with files the list doesn't have isn't the account's; one without
/// files may be (legendary doesn't list those), so it's "can't tell". Epic's prices aren't read.
pub fn dlc_from(
    library: &Value,
    entitlements: &Value,
    installed: &Value,
    id: &str,
) -> Vec<ludrift_core::Dlc> {
    let Some(game) = library
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["app_name"].as_str() == Some(id))
    else {
        return Vec::new();
    };
    // catalog id → legendary's app name, of the account's DLC with files
    let with_files: HashMap<&str, &str> = game["dlcs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| Some((d["metadata"]["id"].as_str()?, d["app_name"].as_str()?)))
        .collect();
    let entitled: Vec<&str> = entitlements
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["catalogItemId"].as_str())
        .collect();
    // legendary's installed.json (by app name), or `list-installed --json` (a list)
    let is_installed = |app: &str| {
        installed.get(app).is_some()
            || installed
                .as_array()
                .is_some_and(|a| a.iter().any(|i| i["app_name"].as_str() == Some(app)))
    };
    let game_installed = is_installed(id);
    let mut items: Vec<&Value> = game["metadata"]["dlcItemList"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    // the newest first: the catalog's dates stand in for the release
    items.sort_by(|a, b| b["creationDate"].as_str().cmp(&a["creationDate"].as_str()));
    items
        .into_iter()
        .filter_map(|item| {
            let cid = item["id"].as_str()?;
            let name = item["title"]
                .as_str()
                .map(str::trim)
                .filter(|t| !t.is_empty())?;
            let files = with_files.get(cid);
            let owned = if files.is_some() || entitled.contains(&cid) {
                Some(true)
            } else if item["entitlementType"].as_str() == Some("EXECUTABLE") {
                Some(false)
            } else {
                None
            };
            let sold = item["unsearchable"].as_bool() != Some(true)
                && item["status"].as_str().is_none_or(|s| s == "ACTIVE");
            if !sold && owned != Some(true) {
                return None;
            }
            let installed = match (owned, files) {
                (Some(true), Some(app)) => Some(is_installed(app)),
                // nothing to install: it's there with the game
                (Some(true), None) => Some(game_installed),
                (Some(false), _) => Some(false),
                (None, _) => None,
            };
            Some(ludrift_core::Dlc {
                store: "epic".into(),
                id: cid.to_string(),
                name: name.to_string(),
                picture: image(item, "DieselGameBox")
                    .or_else(|| image(item, "DieselGameBoxWide"))
                    .or_else(|| image(item, "OfferImageWide")),
                owned,
                installed,
                ..Default::default()
            })
        })
        .collect()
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

    /// The account's games (when signed in). legendary asks Epic for them every time (it keeps only
    /// what it knows about each). Its answer is kept for the game pages.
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

    fn redeems(&self) -> Option<ludrift_core::Redeems> {
        Some(ludrift_core::Redeems::Page)
    }

    /// On Epic's own page: in the browser where they're signed in to Epic's store.
    fn redeem(
        &self,
        code: &str,
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<ludrift_core::Redeemed, String> {
        let code = ludrift_core::codes::in_address(code);
        Ok(ludrift_core::Redeemed::on_page(format!(
            "https://store.epicgames.com/redeem?code={code}"
        )))
    }

    fn signed_out(&self) -> bool {
        !signed_in()
    }

    /// Its list has a line about some games, and only the title of most.
    fn has_pages(&self) -> bool {
        false
    }

    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        Ok(details_from(&json_file(&cache_file()), id))
    }

    /// From the account's list as the library last read it, and legendary's files.
    fn dlc(&self, id: &str) -> Result<Vec<ludrift_core::Dlc>, String> {
        Ok(dlc_from(
            &json_file(&cache_file()),
            &json_file(&config_dir().join("entitlements.json")),
            &json_file(&config_dir().join("installed.json")),
            id,
        ))
    }

    /// legendary downloads it into `PC_Games/Epic`, telling its progress.
    fn install(
        &self,
        id: &str,
        library: &Path,
        progress: &ludrift_core::Progress,
        _ask: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        valid(id)?;
        if let Some(dir) = install_path(id)?.filter(|d| !d.exists()) {
            return Err(format!(
                "It's installed in {}, which isn't there: is its drive connected?",
                dir.display()
            ));
        }
        let dir = games_dir(library);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let base = dir.display().to_string();
        let said = download(
            &["install", id, "-y", "--skip-sdl", "--base-path", &base],
            progress,
        )?;
        installed_version(id)?
            .map(|_| ())
            .ok_or_else(|| format!("legendary didn't install it: {said}"))
    }

    fn update(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        valid(id)?;
        let before = installed_version(id)?.ok_or("It isn't installed.")?;
        let said = download(
            &["update", id, "-y", "--skip-sdl", "--update-only"],
            progress,
        )?;
        // legendary can stop on a problem and still end well
        if installed_version(id)?.as_deref() == Some(&before) && !said.contains("up to date") {
            return Err(format!("It's still version {before}. legendary: {said}"));
        }
        Ok(())
    }

    /// legendary checks every file, then downloads the damaged and missing ones.
    fn repair(&self, id: &str, progress: &ludrift_core::Progress) -> Result<(), String> {
        valid(id)?;
        installed_version(id)?.ok_or("It isn't installed.")?;
        download(&["repair", id, "-y", "--skip-sdl"], progress).map(|_| ())
    }

    fn versions(&self) -> Option<&dyn ludrift_core::versions::Versions> {
        Some(self)
    }

    /// Ludrift moves the folder; legendary only writes down the new place.
    fn move_to(
        &self,
        id: &str,
        library: &Path,
        progress: &ludrift_core::Progress,
    ) -> Result<(), String> {
        valid(id)?;
        let from = install_path(id)?.ok_or("It isn't installed.")?;
        let base = games_dir(library);
        let to = base.join(from.file_name().ok_or("It has no folder.")?);
        let moved = ludrift_core::files::move_folder(&from, &to, progress)?;
        let told = run(&["move", "--skip-move", id, &base.display().to_string()]);
        if install_path(id).ok().flatten().as_ref() == Some(&to) {
            return moved.finish();
        }
        moved.undo()?;
        Err(match told {
            Err(e) => e,
            Ok(_) => "legendary didn't take the new place.".into(),
        })
    }

    fn uninstall(&self, id: &str) -> Result<(), String> {
        valid(id)?;
        run(&["-y", "uninstall", "--skip-uninstaller", id])?;
        match installed_version(id)? {
            None => Ok(()),
            Some(_) => Err("legendary couldn't remove it.".into()),
        }
    }

    /// The game's folder in a library, with no record of it in legendary's installed games.
    fn leftover(&self, id: &str) -> Option<ludrift_core::Leftover> {
        plain(id).ok()?;
        let libraries = ludrift_core::prefs::Prefs::load().library_folders();
        let folder = leftover_in(&config_dir(), &libraries, id)?;
        Some(ludrift_core::Leftover {
            bytes: ludrift_core::files::size(&folder).unwrap_or(0),
            folder,
        })
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        plain(id)?;
        let libraries = ludrift_core::prefs::Prefs::load().library_folders();
        discard_in(&config_dir(), &libraries, id)
    }

    /// legendary prepares the launch (signed in, else offline) and exits; Ludrift starts the game.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        valid(id)?;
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
                    "games_folder": games_dir(&ludrift_core::prefs::Prefs::load().folder()),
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
    fn a_failure_is_told_in_words() {
        // as legendary 0.21 writes them
        let out = "[Core] ERROR: Stored credentials are no longer valid! Please login again.\n\
                   [cli] ERROR: Login failed, cannot continue!\n";
        assert!(failure(out).ends_with("Epic Games sign-in needed."));
        let offline = "[Core] ERROR: HTTP request for login failed: ConnectionError(…), please try \
                       again later.\n[cli] ERROR: Login failed, cannot continue!\n";
        assert!(failure(offline).starts_with("Epic Games didn't answer"));
        assert_eq!(
            failure("[cli] INFO: Logging in...\n[cli] ERROR: No such app\n\n"),
            "legendary: No such app"
        );
        assert_eq!(failure(""), "legendary: failed");
    }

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
        assert_eq!(g[0].linux, Some(false));
        assert_eq!(g[0].art.cover.as_deref(), Some("https://img/tall"));
        let d = details_from(&owned, "Sugar").unwrap();
        assert_eq!(d.description.as_deref(), Some("Cars."));
        assert_eq!(ludrift_core::rich::plain_text(&d.about), "Cars.");
        assert_eq!(d.developers, ["Psyonix"]);
        // the title again tells nothing
        let owned = json!([{"app_name": "Sugar", "app_title": "Rocket League®", "metadata": {
            "description": "Rocket League", "developer": "Psyonix LLC"}}]);
        let d = details_from(&owned, "Sugar").unwrap();
        assert_eq!((d.description, d.about.len()), (None, 0));
        assert_eq!(d.developers, ["Psyonix LLC"]);
    }

    #[test]
    fn dlc_from_the_catalog_and_the_accounts_list() {
        let item = |id: &str, title: &str, kind: &str, date: &str| {
            json!({"id": id, "title": title, "entitlementType": kind, "creationDate": date,
                "status": "ACTIVE", "unsearchable": false,
                "keyImages": [{"type": "DieselGameBox", "url": format!("https://img/{id}")}]})
        };
        let mut withdrawn = item("c5", "Gone", "EXECUTABLE", "2020-01-01");
        withdrawn["unsearchable"] = true.into();
        let library = json!([{
            "app_name": "Game",
            "metadata": {"dlcItemList": [
                item("c1", "Expansion", "EXECUTABLE", "2024-05-01"),
                item("c2", "Skins", "AUDIENCE", "2023-01-01"),
                item("c3", "Other expansion", "EXECUTABLE", "2025-01-01"),
                item("c4", "Coins", "ENTITLEMENT", "2022-01-01"),
                withdrawn,
                item("c6", "Owned withdrawn", "AUDIENCE", "2019-01-01"),
            ]},
            "dlcs": [{"app_name": "GameDlc1", "metadata": {"id": "c1"}}],
        }]);
        let entitlements = json!([{"catalogItemId": "c4"}, {"catalogItemId": "c6"}]);
        let installed = json!({"Game": {}, "GameDlc1": {}});
        let list = dlc_from(&library, &entitlements, &installed, "Game");
        let row: Vec<_> = list
            .iter()
            .map(|d| (d.id.as_str(), d.owned, d.installed))
            .collect();
        // newest first; the withdrawn one only when owned
        assert_eq!(
            row,
            [
                ("c3", Some(false), Some(false)),
                ("c1", Some(true), Some(true)),
                ("c2", None, None),
                ("c4", Some(true), Some(true)),
                ("c6", Some(true), Some(true)),
            ]
        );
        assert_eq!(list[0].picture.as_deref(), Some("https://img/c3"));
        assert!(list.iter().all(|d| d.store == "epic" && d.price.is_none()));
        // the game not installed: neither is its DLC
        let list = dlc_from(&library, &entitlements, &json!({}), "Game");
        assert!(list.iter().all(|d| d.installed != Some(true)));
        assert!(dlc_from(&library, &entitlements, &installed, "Other").is_empty());
        assert!(dlc_from(&Value::Null, &Value::Null, &Value::Null, "Game").is_empty());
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
        assert_eq!(
            install_line("Verification progress: 12/40 (30.5%) [210.0 MiB/s]\t"),
            Some(InstallLine::Checked(30.5))
        );
        assert_eq!(
            install_line("[cli] CRITICAL: Login failed!"),
            Some(InstallLine::Problem("Login failed!".into()))
        );
    }

    #[test]
    fn an_update_is_a_newer_version_in_the_list() {
        let owned = json!([
            { "app_name": "A", "app_title": "A", "metadata": {},
              "asset_infos": { "Windows": { "build_version": "1.2" } } },
            { "app_name": "B", "app_title": "B", "metadata": {},
              "asset_infos": { "Windows": { "build_version": "3" } } },
            { "app_name": "C", "app_title": "C", "metadata": {}, "asset_infos": {} },
        ]);
        let installed = json!([
            { "app_name": "A", "version": "1.1", "platform": "Windows" },
            { "app_name": "B", "version": "3", "platform": "Windows" },
            { "app_name": "C", "version": "1", "platform": "Windows" },
        ]);
        let updates: Vec<_> = games_from(&owned, &installed)
            .into_iter()
            .map(|g| g.update)
            .collect();
        assert_eq!(updates, [Some("1.2".into()), None, None]);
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

    #[test]
    fn a_stopped_install_is_found_and_deleted_and_nothing_else() {
        let t = tempfile::tempdir().unwrap();
        let config = t.path().join("legendary");
        let (one, two) = (t.path().join("one"), t.path().join("two"));
        let libraries = [one.clone(), two.clone()];
        let write = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        // Rocket League, stopped halfway in the second library; Fortnite installed in the first
        let rl = two.join("PC_Games/Epic/rocketleague");
        write(rl.join("Binaries/game.exe"), "half");
        write(config.join("tmp/Sugar.resume"), "abc:Binaries/game.exe");
        write(
            config.join("metadata/Sugar.json"),
            r#"{"metadata":{"customAttributes":{"FolderName":{"value":"rocketleague"}}}}"#,
        );
        let fortnite = one.join("PC_Games/Epic/Fortnite");
        write(fortnite.join("game.exe"), "whole");
        write(
            config.join("installed.json"),
            &json!({"Fortnite": {"install_path": fortnite}}).to_string(),
        );
        assert_eq!(leftover_in(&config, &libraries, "Sugar"), Some(rl.clone()));
        // installed: nothing is left over
        assert_eq!(leftover_in(&config, &libraries, "Fortnite"), None);
        assert!(discard_in(&config, &libraries, "Fortnite").is_err());
        // a game whose folder name is an installed game's: that one isn't its
        write(
            config.join("metadata/Other.json"),
            r#"{"metadata":{"customAttributes":{"FolderName":{"value":"Fortnite"}}}}"#,
        );
        assert_eq!(leftover_in(&config, &libraries, "Other"), None);
        discard_in(&config, &libraries, "Other").unwrap();
        assert!(fortnite.join("game.exe").exists());
        // with no folder name, it's the app id's
        write(one.join("PC_Games/Epic/Plain/a"), "x");
        assert_eq!(
            leftover_in(&config, &libraries, "Plain"),
            Some(one.join("PC_Games/Epic/Plain"))
        );
        discard_in(&config, &libraries, "Sugar").unwrap();
        assert!(!rl.exists() && !config.join("tmp/Sugar.resume").exists());
        assert!(two.join("PC_Games/Epic").exists());
        assert_eq!(leftover_in(&config, &libraries, "Sugar"), None);
        assert!(fortnite.join("game.exe").exists());
    }
}

#[cfg(test)]
mod real {
    /// What a stopped install left, in a real legendary folder and library, read-only:
    /// LUDRIFT_EPIC_LEGENDARY=…/legendary LUDRIFT_EPIC_LIBRARY=…/Ludrift LUDRIFT_EPIC_GAME=Sugar \
    ///   cargo test -p ludrift-store-epic real_leftover -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_leftover() {
        let var = |v: &str| std::env::var(v).unwrap();
        let config = std::path::PathBuf::from(var("LUDRIFT_EPIC_LEGENDARY"));
        let library = [std::path::PathBuf::from(var("LUDRIFT_EPIC_LIBRARY"))];
        let found = super::leftover_in(&config, &library, &var("LUDRIFT_EPIC_GAME"));
        println!("left over: {found:?}");
        if let Some(f) = found {
            println!("{} bytes", ludrift_core::files::size(&f).unwrap_or(0));
        }
    }

    /// Reads a real copy of the account's list and legendary's folder, read-only:
    /// LUDRIFT_EPIC_LIST=…/library.json LUDRIFT_EPIC_LEGENDARY=…/legendary \
    ///   cargo test -p ludrift-store-epic real_dlc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_dlc() {
        let var = |v: &str| std::path::PathBuf::from(std::env::var(v).unwrap());
        let library = super::json_file(&var("LUDRIFT_EPIC_LIST"));
        let legendary = var("LUDRIFT_EPIC_LEGENDARY");
        let entitlements = super::json_file(&legendary.join("entitlements.json"));
        let installed = super::json_file(&legendary.join("installed.json"));
        for game in library.as_array().unwrap() {
            let id = game["app_name"].as_str().unwrap();
            let list = super::dlc_from(&library, &entitlements, &installed, id);
            if list.iter().any(|d| d.owned == Some(true)) {
                let count = |o: Option<bool>| list.iter().filter(|d| d.owned == o).count();
                println!(
                    "{}: {} DLC, owned {}, not owned {}, can't tell {}",
                    game["app_title"].as_str().unwrap_or(id),
                    list.len(),
                    count(Some(true)),
                    count(Some(false)),
                    count(None)
                );
            }
        }
    }
}
