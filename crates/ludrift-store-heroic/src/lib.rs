//! Epic Games and GOG: the libraries are read from an existing Heroic Games Launcher (the games of
//! your accounts, which are installed and where, Heroic's playtime, the store's art), and the games
//! start **without Heroic** (SPEC.md section 2: store launchers stay closed):
//!
//! - Epic: Ludrift's own legendary prepares the launch (the sign-in exchange, the game's
//!   parameters) and exits; Ludrift starts the game itself, through umu.
//! - GOG: games are DRM-free; Ludrift reads the game's own `goggame-<id>.info` and starts it.
//!
//! A game Heroic installed keeps what Heroic set for it: its prefix (where the saves are), its Proton
//! build, its wrapper script, its variables and arguments. Heroic's sign-in is reused. When a direct
//! start isn't possible, the game starts through Heroic instead, so it always starts.
//!
//! Heroic's files (native or Flatpak):
//! - `store_cache/legendary_library.json`, `store_cache/gog_library.json`: every game of the account
//! - `legendaryConfig/legendary/installed.json`: installed Epic games, with sizes in bytes
//! - `gog_store/installed.json`: installed GOG games
//! - `store/timestamp.json`: playtime per game (`totalPlayed` minutes, `lastPlayed` ISO time)

use ludrift_core::{
    Art, GameDetails, LaunchCommand, Module, ModuleInfo, NoInput, Registrar, Safety, Store,
    StoreGame, action,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The two stores Heroic knows that Ludrift reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Epic,
    Gog,
}

impl Kind {
    fn runner(self) -> &'static str {
        match self {
            Kind::Epic => "legendary",
            Kind::Gog => "gog",
        }
    }

    fn library_file(self) -> &'static str {
        match self {
            Kind::Epic => "store_cache/legendary_library.json",
            Kind::Gog => "store_cache/gog_library.json",
        }
    }
}

/// Heroic's configuration folder: `$LUDRIFT_HEROIC_DIR`, else the native one, else the Flatpak one.
pub fn heroic_dir(home: &Path) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LUDRIFT_HEROIC_DIR") {
        return Some(PathBuf::from(dir));
    }
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    [
        xdg.join("heroic"),
        home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic"),
    ]
    .into_iter()
    .find(|d| d.join("store_cache").is_dir())
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// The account's games from Heroic's library cache.
fn library(dir: &Path, kind: Kind) -> Vec<Value> {
    let Some(v) = read_json(&dir.join(kind.library_file())) else {
        return Vec::new();
    };
    let list = match kind {
        Kind::Epic => v.get("library"),
        Kind::Gog => v.get("games"),
    };
    list.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Installed sizes in bytes, by app name (Epic: legendary's own file has exact sizes).
fn installed_sizes(dir: &Path, kind: Kind) -> HashMap<String, u64> {
    let mut sizes = HashMap::new();
    match kind {
        Kind::Epic => {
            if let Some(Value::Object(m)) =
                read_json(&dir.join("legendaryConfig/legendary/installed.json"))
            {
                for (app, e) in m {
                    if let Some(n) = e.get("install_size").and_then(Value::as_u64) {
                        sizes.insert(app, n);
                    }
                }
            }
        }
        Kind::Gog => {
            if let Some(list) = read_json(&dir.join("gog_store/installed.json"))
                .and_then(|v| v.get("installed").cloned())
                .and_then(|v| v.as_array().cloned())
            {
                for e in list {
                    let app = e.get("appName").and_then(Value::as_str);
                    let size = e.get("install_size").and_then(size_of);
                    if let (Some(app), Some(n)) = (app, size) {
                        sizes.insert(app.to_string(), n);
                    }
                }
            }
        }
    }
    sizes
}

/// A size as Heroic writes it: bytes, or text like "41.23 GiB".
fn size_of(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        return Some(n);
    }
    let text = v.as_str()?.trim();
    let (num, unit) = text.split_once(' ')?;
    let n: f64 = num.parse().ok()?;
    let mult = match unit {
        "B" => 1.0,
        "KiB" | "KB" => 1024.0,
        "MiB" | "MB" => 1024.0 * 1024.0,
        "GiB" | "GB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" | "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((n * mult) as u64)
}

/// Playtime Heroic recorded: app name → (minutes, last played as Unix seconds).
fn playtimes(dir: &Path) -> HashMap<String, (u64, Option<u64>)> {
    let Some(Value::Object(m)) = read_json(&dir.join("store/timestamp.json")) else {
        return HashMap::new();
    };
    m.into_iter()
        .map(|(app, e)| {
            let minutes = e.get("totalPlayed").and_then(Value::as_u64).unwrap_or(0);
            let last = e
                .get("lastPlayed")
                .and_then(Value::as_str)
                .and_then(unix_time);
            (app, (minutes, last))
        })
        .collect()
}

/// "2026-12-10T19:03:21.263Z" as Unix seconds (UTC; the fraction is dropped).
fn unix_time(iso: &str) -> Option<u64> {
    let (date, time) = iso.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, mo, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time
        .trim_end_matches('Z')
        .split(':')
        .map(|x| x.split('.').next().unwrap_or("0").parse::<i64>());
    let (h, mi, s) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    // days from civil (Howard Hinnant)
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + mi * 60 + s).ok()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The games of one store, as Ludrift's library takes them.
pub fn games(dir: &Path, kind: Kind) -> Vec<StoreGame> {
    let sizes = installed_sizes(dir, kind);
    let played = playtimes(dir);
    library(dir, kind)
        .into_iter()
        .filter(|g| !g.get("is_dlc").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|g| {
            let id = text(&g, "app_name")?;
            let name = text(&g, "title").unwrap_or_else(|| id.clone());
            let installed = g
                .get("is_installed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let install = g.get("install");
            let install_dir = installed
                .then(|| install.and_then(|i| text(i, "install_path")))
                .flatten()
                .map(PathBuf::from);
            let size_bytes = sizes.get(&id).copied().or_else(|| {
                installed
                    .then(|| {
                        install
                            .and_then(|i| i.get("install_size"))
                            .and_then(size_of)
                    })
                    .flatten()
            });
            let (playtime_minutes, last_played) = played.get(&id).copied().unwrap_or((0, None));
            Some(StoreGame {
                art: Art {
                    // Heroic's "square" art is the tall box art; its "cover" is the wide one
                    cover: text(&g, "art_square"),
                    hero: text(&g, "art_background").or_else(|| text(&g, "art_cover")),
                    logo: text(&g, "art_logo"),
                    icon: text(&g, "art_icon"),
                },
                id,
                name,
                installed,
                install_dir,
                size_bytes,
                playtime_minutes,
                last_played,
            })
        })
        .collect()
}

/// What the store says about a game, from Heroic's cache.
fn details(dir: &Path, kind: Kind, id: &str) -> Option<GameDetails> {
    let g = library(dir, kind)
        .into_iter()
        .find(|g| g.get("app_name").and_then(Value::as_str) == Some(id))?;
    let extra = g.get("extra");
    let about = extra.and_then(|e| e.get("about"));
    let description = about
        .and_then(|a| text(a, "description"))
        .or_else(|| about.and_then(|a| text(a, "shortDescription")))
        .map(|d| ludrift_core::text::plain_from_html(&d));
    let reqs = extra
        .and_then(|e| e.get("reqs"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let req = |which: &str| -> Option<String> {
        let lines: Vec<String> = reqs
            .iter()
            .filter_map(|r| {
                let title = text(r, "title")?;
                let value = text(r, which)?;
                Some(format!("• {title}: {value}"))
            })
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    };
    let list = |key: &str| -> Vec<String> {
        extra
            .and_then(|e| e.get(key))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    Some(GameDetails {
        kind: Some("game".into()),
        description: description.filter(|d| d != text(&g, "title").as_deref().unwrap_or("")),
        developers: text(&g, "developer").into_iter().collect(),
        publishers: Vec::new(),
        release_date: extra.and_then(|e| text(e, "releaseDate")),
        genres: list("genres"),
        requirements_minimum: req("minimum"),
        requirements_recommended: req("recommended"),
        screenshots: Vec::new(),
        trailers: Vec::new(),
        website: text(&g, "store_url").filter(|u| u.starts_with("https://")),
        ..Default::default()
    })
}

/// Heroic itself: its program, to start games through it.
fn heroic_program() -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join("heroic"))
            .find(|p| p.is_file())
    })
}

/// A store read from Heroic.
pub struct HeroicStore {
    kind: Kind,
    /// Where Heroic's files are (for tests); `None`: found at each call.
    dir: Option<PathBuf>,
}

impl HeroicStore {
    pub fn new(kind: Kind) -> HeroicStore {
        HeroicStore { kind, dir: None }
    }

    /// A store reading Heroic's files from `dir` (tests).
    pub fn at(kind: Kind, dir: PathBuf) -> HeroicStore {
        HeroicStore {
            kind,
            dir: Some(dir),
        }
    }

    fn dir(&self) -> Option<PathBuf> {
        self.dir.clone().or_else(|| heroic_dir(&home()))
    }
}

impl Store for HeroicStore {
    fn id(&self) -> &'static str {
        match self.kind {
            Kind::Epic => "epic",
            Kind::Gog => "gog",
        }
    }

    fn name(&self) -> &'static str {
        match self.kind {
            Kind::Epic => "Epic Games",
            Kind::Gog => "GOG",
        }
    }

    fn games(&self) -> Result<Vec<StoreGame>, String> {
        // no Heroic: no games, not an error (the library reads every store at each refresh)
        Ok(self.dir().map(|d| games(&d, self.kind)).unwrap_or_default())
    }

    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        Ok(self.dir().and_then(|d| details(&d, self.kind, id)))
    }

    /// The game started directly (legendary for Epic, the game's own file for GOG), else through
    /// Heroic.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        {
            return Err(format!("“{id}” isn't a {} app id", self.name()));
        }
        let dir = self.dir();
        let direct = match self.kind {
            Kind::Epic => epic_launch(id, dir.as_deref()),
            Kind::Gog => dir
                .as_deref()
                .ok_or_else(|| "Heroic's GOG library isn't here".to_string())
                .and_then(|d| gog_launch(d, id)),
        };
        match direct {
            Ok(mut cmd) => {
                if let Some(d) = &dir {
                    apply_heroic_settings(d, id, &mut cmd);
                }
                Ok(cmd)
            }
            Err(why) => {
                eprintln!("ludrift: {id}: starting through Heroic ({why})");
                heroic_launch(id, self.kind)
            }
        }
    }
}

/// Through Heroic itself (when Ludrift can't start the game directly).
fn heroic_launch(id: &str, kind: Kind) -> Result<LaunchCommand, String> {
    let url = format!("heroic://launch?appName={id}&runner={}", kind.runner());
    Ok(match heroic_program() {
        Some(heroic) => LaunchCommand::new(heroic).arg(url),
        None => LaunchCommand::new("xdg-open").arg(url),
    })
}

/// legendary's sign-in: Heroic's when it signed in, else Ludrift's own.
fn legendary_config(heroic: Option<&Path>) -> Option<PathBuf> {
    let heroic = heroic.map(|d| d.join("legendaryConfig/legendary"));
    let own = ludrift_core::dirs::config().join("legendary");
    heroic
        .into_iter()
        .chain(std::iter::once(own))
        .find(|d| d.join("user.json").is_file())
}

/// An Epic game, prepared by legendary (`launch --json`: it signs in, then prints what to start).
fn epic_launch(id: &str, heroic: Option<&Path>) -> Result<LaunchCommand, String> {
    let config = legendary_config(heroic).ok_or("Epic Games sign-in needed")?;
    let legendary = ludrift_runtimes::tools::ensure(
        &ludrift_runtimes::runtimes_dir(),
        &ludrift_runtimes::tools::LEGENDARY,
    )?;
    let run = |extra: &[&str]| -> Result<Value, String> {
        let out = std::process::Command::new(&legendary)
            .args(["launch", id, "--json", "--skip-version-check"])
            .args(extra)
            .env("LEGENDARY_CONFIG_PATH", &config)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("can't run legendary: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        // the JSON is the last thing it prints
        let start = text.find('{').ok_or_else(|| {
            let err = String::from_utf8_lossy(&out.stderr);
            format!("legendary: {}", err.lines().last().unwrap_or("no answer"))
        })?;
        serde_json::from_str(&text[start..]).map_err(|e| format!("legendary's answer: {e}"))
    };
    // signed-in first; offline when Epic can't be reached (games that allow it still start)
    let v = run(&[]).or_else(|_| run(&["--offline"]))?;
    launch_from_legendary(&v)
}

/// The command in legendary's launch JSON: the game's file in its folder, with the game's, Epic's
/// and your parameters.
pub fn launch_from_legendary(v: &Value) -> Result<LaunchCommand, String> {
    let dir = text(v, "game_directory").ok_or("legendary gave no game folder")?;
    let exe = text(v, "game_executable").ok_or("legendary gave no game file")?;
    let mut cmd = LaunchCommand::new(Path::new(&dir).join(exe.replace('\\', "/")));
    for key in ["game_parameters", "egl_parameters", "user_parameters"] {
        if let Some(list) = v.get(key).and_then(Value::as_array) {
            cmd.args
                .extend(list.iter().filter_map(|a| a.as_str().map(str::to_string)));
        }
    }
    if let Some(Value::Object(env)) = v.get("environment") {
        for (k, val) in env {
            if let Some(val) = val.as_str() {
                cmd.env.insert(k.clone(), val.to_string());
            }
        }
    }
    cmd.working_dir = Some(PathBuf::from(text(v, "working_directory").unwrap_or(dir)));
    cmd.is_game_process = true;
    Ok(cmd)
}

/// A GOG game, from its own `goggame-<id>.info` (GOG games are DRM-free: no launcher needed).
fn gog_launch(heroic: &Path, id: &str) -> Result<LaunchCommand, String> {
    let game = library(heroic, Kind::Gog)
        .into_iter()
        .find(|g| g.get("app_name").and_then(Value::as_str) == Some(id))
        .ok_or("not in Heroic's GOG library")?;
    let dir = game
        .get("install")
        .and_then(|i| text(i, "install_path"))
        .map(PathBuf::from)
        .ok_or("not installed")?;
    // a Linux build starts with its start.sh
    if dir.join("start.sh").is_file() {
        let mut cmd = LaunchCommand::new(dir.join("start.sh"));
        cmd.working_dir = Some(dir);
        cmd.is_game_process = true;
        return Ok(cmd);
    }
    let info = read_json(&dir.join(format!("goggame-{id}.info")))
        .ok_or_else(|| format!("no goggame-{id}.info in the game's folder"))?;
    gog_command(&dir, &info)
}

/// The primary play task of a `goggame-<id>.info`.
pub fn gog_command(dir: &Path, info: &Value) -> Result<LaunchCommand, String> {
    let tasks = info
        .get("playTasks")
        .and_then(Value::as_array)
        .ok_or("the game's info lists nothing to play")?;
    let task = tasks
        .iter()
        .find(|t| t.get("isPrimary").and_then(Value::as_bool) == Some(true))
        .or_else(|| tasks.first())
        .ok_or("the game's info lists nothing to play")?;
    let file = text(task, "path").ok_or("the game's play task has no file")?;
    let mut cmd = LaunchCommand::new(dir.join(file.replace('\\', "/")));
    if let Some(args) = text(task, "arguments") {
        cmd.args.extend(args.split_whitespace().map(str::to_string));
    }
    cmd.working_dir = Some(match text(task, "workingDir") {
        Some(w) => dir.join(w.replace('\\', "/")),
        None => dir.to_path_buf(),
    });
    cmd.is_game_process = true;
    Ok(cmd)
}

/// What Heroic set for a game it installed: its prefix, its Proton build, its variables, its
/// arguments and its wrapper scripts.
fn apply_heroic_settings(heroic: &Path, id: &str, cmd: &mut LaunchCommand) {
    let Some(file) = read_json(&heroic.join("GamesConfig").join(format!("{id}.json"))) else {
        return;
    };
    let Some(g) = file.get(id) else { return };
    if let Some(prefix) = text(g, "winePrefix") {
        cmd.env.insert("WINEPREFIX".into(), prefix);
    }
    let wine = g.get("wineVersion");
    if wine.and_then(|w| text(w, "type")).as_deref() == Some("proton")
        && let Some(bin) = wine.and_then(|w| text(w, "bin"))
        && let Some(proton_dir) = Path::new(&bin).parent()
    {
        cmd.env
            .insert("PROTONPATH".into(), proton_dir.display().to_string());
    }
    if let Some(list) = g.get("enviromentOptions").and_then(Value::as_array) {
        for e in list {
            if let (Some(k), Some(v)) = (text(e, "key"), text(e, "value")) {
                cmd.env.insert(k, v);
            }
        }
    }
    if let Some(args) = text(g, "launcherArgs") {
        cmd.args.extend(args.split_whitespace().map(str::to_string));
    }
    if let Some(list) = g.get("wrapperOptions").and_then(Value::as_array) {
        for w in list {
            if let Some(exe) = text(w, "exe") {
                cmd.wrapper.push(exe);
                if let Some(args) = text(w, "args") {
                    cmd.wrapper
                        .extend(args.split_whitespace().map(str::to_string));
                }
            }
        }
    }
}

#[derive(Serialize)]
struct Status {
    /// Heroic's folder, when found.
    heroic: Option<String>,
    epic_games: usize,
    epic_installed: usize,
    gog_games: usize,
    gog_installed: usize,
}

/// The Epic Games and GOG stores, read from Heroic.
pub struct HeroicModule;

impl Module for HeroicModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "heroic",
            name: "Epic Games and GOG",
            summary: "Reads your Epic Games and GOG libraries from Heroic, and starts the games directly (legendary for Epic).",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(HeroicStore::new(Kind::Epic));
        r.store(HeroicStore::new(Kind::Gog));
        r.action(action(
            "heroic.status",
            "Shows where Heroic is and how many Epic Games and GOG games it lists.",
            Safety::Reads,
            |_, _: NoInput| {
                let dir = heroic_dir(&home());
                let count = |kind: Kind| -> (usize, usize) {
                    let g = dir.as_deref().map(|d| games(d, kind)).unwrap_or_default();
                    (g.len(), g.iter().filter(|x| x.installed).count())
                };
                let (epic_games, epic_installed) = count(Kind::Epic);
                let (gog_games, gog_installed) = count(Kind::Gog);
                Ok(Status {
                    heroic: dir.map(|d| d.display().to_string()),
                    epic_games,
                    epic_installed,
                    gog_games,
                    gog_installed,
                })
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(dir: &Path, rel: &str, v: Value) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, v.to_string()).unwrap();
    }

    fn heroic() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        write(
            dir,
            "store_cache/legendary_library.json",
            json!({"library": [
                {"app_name": "Sugar", "title": "Rocket League", "is_installed": true,
                 "art_square": "https://example.com/tall.jpg", "art_cover": "https://example.com/wide.jpg",
                 "developer": "Psyonix", "install": {"install_path": "/games/rl", "install_size": "41.23 GiB"},
                 "extra": {"about": {"description": "<p>Soccer with <b>cars</b>.</p>"},
                           "reqs": [{"title": "OS", "minimum": "Windows 10", "recommended": "Windows 11"}],
                           "genres": ["Sports"]},
                 "store_url": "https://store.epicgames.com/p/rocket-league"},
                {"app_name": "Owned1", "title": "Owned Game", "is_installed": false, "install": {}},
                {"app_name": "Dlc1", "title": "A DLC", "is_dlc": true}
            ]}),
        );
        write(
            dir,
            "legendaryConfig/legendary/installed.json",
            json!({"Sugar": {"install_size": 44267336990u64}}),
        );
        write(
            dir,
            "store_cache/gog_library.json",
            json!({"games": [
                {"app_name": "1207658924", "title": "Unreal Gold", "is_installed": true,
                 "install": {"install_path": "/games/unreal", "install_size": "512.0 MiB"}}
            ]}),
        );
        write(
            dir,
            "store/timestamp.json",
            json!({"Sugar": {"lastPlayed": "2026-12-10T19:03:21.263Z", "totalPlayed": 2656}}),
        );
        d
    }

    #[test]
    fn reads_epic_and_gog_from_heroic() {
        let d = heroic();
        let epic = games(d.path(), Kind::Epic);
        assert_eq!(epic.len(), 2, "DLC left out");
        let rl = &epic[0];
        assert!(rl.installed);
        assert_eq!(
            rl.size_bytes,
            Some(44_267_336_990),
            "legendary's exact size wins"
        );
        assert_eq!(rl.playtime_minutes, 2656);
        assert_eq!(rl.last_played, Some(1_796_929_401));
        assert_eq!(
            rl.art.cover.as_deref(),
            Some("https://example.com/tall.jpg")
        );
        assert_eq!(rl.install_dir.as_deref(), Some(Path::new("/games/rl")));
        assert!(!epic[1].installed);
        assert_eq!(epic[1].install_dir, None);

        let gog = games(d.path(), Kind::Gog);
        assert_eq!(gog[0].size_bytes, Some(512 * 1024 * 1024));

        let det = details(d.path(), Kind::Epic, "Sugar").unwrap();
        assert_eq!(det.description.as_deref(), Some("Soccer with cars."));
        assert_eq!(
            det.requirements_minimum.as_deref(),
            Some("• OS: Windows 10")
        );
        assert_eq!(det.developers, ["Psyonix"]);
        assert_eq!(det.genres, ["Sports"]);
    }

    #[test]
    fn starts_games_without_heroic() {
        let d = heroic();
        // GOG: the game's own info file
        let dir = d.path().join("unreal");
        std::fs::create_dir_all(&dir).unwrap();
        let info = json!({"playTasks": [
            {"isPrimary": false, "path": "Manual.pdf"},
            {"isPrimary": true, "type": "FileTask", "path": "System\\Unreal.exe", "arguments": "-nointro", "workingDir": "System"}
        ]});
        let cmd = gog_command(&dir, &info).unwrap();
        assert_eq!(cmd.program, dir.join("System/Unreal.exe"));
        assert_eq!(cmd.args, ["-nointro"]);
        assert_eq!(cmd.working_dir, Some(dir.join("System")));
        assert!(cmd.is_game_process);

        // Epic: legendary's launch JSON
        let v = json!({"game_directory": "/games/rl", "game_executable": "Binaries\\Win64\\Launcher.exe",
            "game_parameters": ["-epicapp=Sugar"], "egl_parameters": ["-AUTH_PASSWORD=x"], "user_parameters": [],
            "environment": {"SteamAppId": "252950"}, "working_directory": "/games/rl/Binaries/Win64"});
        let cmd = launch_from_legendary(&v).unwrap();
        assert_eq!(
            cmd.program,
            Path::new("/games/rl/Binaries/Win64/Launcher.exe")
        );
        assert_eq!(cmd.args, ["-epicapp=Sugar", "-AUTH_PASSWORD=x"]);
        assert_eq!(cmd.env["SteamAppId"], "252950");

        // what Heroic set for the game stays
        write(
            d.path(),
            "GamesConfig/Sugar.json",
            json!({"Sugar": {"winePrefix": "/p/RL", "wineVersion": {"bin": "/t/GE/proton", "type": "proton"},
                "wrapperOptions": [{"exe": "/bin/rl-launch", "args": "--fast"}], "enviromentOptions": [{"key": "DXVK_HUD", "value": "fps"}]}}),
        );
        let mut cmd = launch_from_legendary(&v).unwrap();
        apply_heroic_settings(d.path(), "Sugar", &mut cmd);
        assert_eq!(cmd.env["WINEPREFIX"], "/p/RL");
        assert_eq!(cmd.env["PROTONPATH"], "/t/GE");
        assert_eq!(cmd.env["DXVK_HUD"], "fps");
        assert_eq!(cmd.wrapper, ["/bin/rl-launch", "--fast"]);
        assert!(
            HeroicStore::at(Kind::Gog, d.path().into())
                .launch("a b")
                .is_err()
        );
    }

    #[test]
    fn iso_times() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2026-12-10T19:03:21.263Z"), Some(1_796_929_401));
    }
}
