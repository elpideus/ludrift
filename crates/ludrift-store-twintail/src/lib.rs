//! Games installed with TwintailLauncher (SPEC.md section 9): Genshin Impact, Honkai, Zenless Zone
//! Zero and the others it installs. Read from Twintail's database (read only, so Twintail can keep
//! running).
//!
//! A game starts **without Twintail** when nothing is lost (SPEC.md section 2): with the Proton
//! build, prefix, variables, arguments and pre-launch command Twintail set for it, through umu. It
//! goes through Twintail when Twintail does something Ludrift doesn't: a game that needs Twintail's
//! patch (jadeite), mods (XXMI), the FPS unlocker, Gamescope or a custom launch command, or an update
//! that's waiting.

use ludrift_core::{Art, LaunchCommand, Module, ModuleInfo, Registrar, Store, StoreGame};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

/// Twintail's program.
pub const PROGRAM: &str = "/usr/bin/twintaillauncher";

/// Twintail's database: `$LUDRIFT_TWINTAIL_DB`, else `~/.local/share/twintaillauncher/storage.db`.
pub fn database() -> PathBuf {
    if let Some(p) = std::env::var_os("LUDRIFT_TWINTAIL_DB") {
        return PathBuf::from(p);
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
                .join(".local/share")
        });
    data.join("twintaillauncher/storage.db")
}

/// "GenshinImpact (Global)" → "Genshin Impact"; other regions stay ("Genshin Impact (China)").
pub fn nice_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in raw.trim().chars() {
        if c.is_uppercase() && prev.is_some_and(|p| p.is_lowercase()) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out.trim_end_matches(" (Global)").trim().to_string()
}

/// The installed games in Twintail's database.
pub fn games(db: &Path) -> Result<Vec<StoreGame>, String> {
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Twintail's database: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT i.id, COALESCE(m.display_name, i.name), i.directory, i.game_icon, \
             i.game_background, CAST(i.last_played_time AS INTEGER), i.total_playtime \
             FROM install i LEFT JOIN manifest m ON m.id = i.manifest_id \
             ORDER BY i.sort_order",
        )
        .map_err(|e| format!("Twintail's database: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            let text = |i: usize| -> rusqlite::Result<Option<String>> {
                Ok(r.get::<_, Option<String>>(i)?.filter(|s| !s.is_empty()))
            };
            let last: Option<i64> = r.get(5)?;
            let seconds: Option<i64> = r.get(6)?;
            Ok(StoreGame {
                id: r.get(0)?,
                name: nice_name(&r.get::<_, String>(1)?),
                installed: true,
                install_dir: text(2)?.map(PathBuf::from),
                size_bytes: None,
                playtime_minutes: seconds.unwrap_or(0).max(0) as u64 / 60,
                last_played: last.filter(|t| *t > 0).map(|t| t as u64),
                art: Art {
                    cover: None,
                    hero: text(4)?,
                    logo: None,
                    icon: text(3)?,
                },
            })
        })
        .map_err(|e| format!("Twintail's database: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Twintail's database: {e}"))
}

pub struct TwintailStore;

impl Store for TwintailStore {
    fn id(&self) -> &'static str {
        "twintail"
    }

    fn name(&self) -> &'static str {
        "Twintail"
    }

    fn games(&self) -> Result<Vec<StoreGame>, String> {
        games(&database())
    }

    /// The game started directly when nothing is lost, else through Twintail
    /// (`twintaillauncher --install=<id>`).
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err(format!("“{id}” isn't a Twintail install id"));
        }
        let db = database();
        match install(&db, id).and_then(|i| direct(db.parent().unwrap_or(&db), &i)) {
            Ok(cmd) => Ok(cmd),
            Err(why) => {
                eprintln!("ludrift: {id}: starting through Twintail ({why})");
                if !Path::new(PROGRAM).is_file() {
                    return Err("TwintailLauncher not installed.".into());
                }
                Ok(LaunchCommand::new(PROGRAM).arg(format!("--install={id}")))
            }
        }
    }
}

/// What Twintail keeps about one install.
#[derive(Clone, Debug, Default)]
pub struct Install {
    pub version: String,
    pub directory: PathBuf,
    pub runner_path: String,
    pub runner_version: String,
    pub prefix: String,
    pub env_vars: String,
    pub pre_launch: String,
    pub launch_command: String,
    pub launch_args: String,
    pub xxmi: bool,
    pub fps_unlock: bool,
    pub gamemode: bool,
    pub mangohud: bool,
    pub gamescope: bool,
    pub ignore_updates: bool,
    /// The game's manifest: `manifests/<repo>/<file>`.
    pub manifest: PathBuf,
}

fn install(db: &Path, id: &str) -> Result<Install, String> {
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Twintail's database: {e}"))?;
    conn.query_row(
        "SELECT i.version, i.directory, i.runner_path, i.runner_version, i.runner_prefix_path, \
         i.env_vars, i.pre_launch_command, i.launch_command, i.launch_args, i.use_xxmi, \
         i.use_fps_unlock, i.use_gamemode, i.use_mangohud, i.use_gamescope, i.ignore_updates, \
         r.github_id, m.filename FROM install i JOIN manifest m ON m.id = i.manifest_id \
         JOIN repository r ON r.id = m.repository_id WHERE i.id = ?1",
        [id],
        |r| {
            let t = |i: usize| -> rusqlite::Result<String> {
                Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default())
            };
            let b = |i: usize| -> rusqlite::Result<bool> {
                Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0) != 0)
            };
            Ok(Install {
                version: t(0)?,
                directory: PathBuf::from(t(1)?),
                runner_path: t(2)?,
                runner_version: t(3)?,
                prefix: t(4)?,
                env_vars: t(5)?,
                pre_launch: t(6)?,
                launch_command: t(7)?,
                launch_args: t(8)?,
                xxmi: b(9)?,
                fps_unlock: b(10)?,
                gamemode: b(11)?,
                mangohud: b(12)?,
                gamescope: b(13)?,
                ignore_updates: b(14)?,
                manifest: Path::new("manifests").join(t(15)?).join(t(16)?),
            })
        },
    )
    .map_err(|e| format!("Twintail's database: {e}"))
}

/// "7.2.10" is newer than "7.2.9".
fn newer(a: &str, than: &str) -> bool {
    let parts = |s: &str| -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter_map(|x| x.parse().ok())
            .collect()
    };
    parts(a) > parts(than)
}

/// The command that starts an install directly, or why it needs Twintail. `data` is Twintail's
/// folder (the one holding `storage.db` and `manifests/`).
pub fn direct(data: &Path, i: &Install) -> Result<LaunchCommand, String> {
    let manifest: serde_json::Value = std::fs::read_to_string(data.join(&i.manifest))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or("the game's manifest can't be read")?;
    if manifest["extra"]["switches"]["jadeite"].as_bool() == Some(true) {
        return Err("it needs Twintail's patch".into());
    }
    if i.xxmi || i.fps_unlock {
        return Err("mods or the FPS unlocker are on".into());
    }
    if i.gamescope || !i.launch_command.trim().is_empty() {
        return Err("Twintail starts it its own way".into());
    }
    if let Some(latest) = manifest["latest_version"].as_str()
        && !i.ignore_updates
        && newer(latest, &i.version)
    {
        return Err(format!("update {latest} is waiting"));
    }
    if !i.runner_version.to_ascii_lowercase().contains("proton") {
        return Err("its runner isn't a Proton build".into());
    }
    let exe = manifest["paths"]["exe_filename"]
        .as_str()
        .ok_or("the manifest names no game file")?;
    let program = i.directory.join(exe);
    if !program.is_file() {
        return Err(format!("{} isn't there", program.display()));
    }
    let mut cmd = LaunchCommand::new(&program);
    cmd.working_dir = Some(i.directory.clone());
    cmd.is_game_process = true;
    cmd.env.insert("PROTONPATH".into(), i.runner_path.clone());
    cmd.env.insert("WINEPREFIX".into(), i.prefix.clone());
    for pair in i
        .env_vars
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        if let Some((k, v)) = pair.split_once('=') {
            cmd.env.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    if i.mangohud {
        cmd.env.insert("MANGOHUD".into(), "1".into());
    }
    cmd.args
        .extend(i.launch_args.split_whitespace().map(str::to_string));
    // the pre-launch command runs first, then the game
    if !i.pre_launch.trim().is_empty() {
        cmd.wrapper = vec![
            "sh".into(),
            "-c".into(),
            format!("{}; exec \"$@\"", i.pre_launch.trim()),
            "sh".into(),
        ];
    }
    if i.gamemode {
        cmd.wrapper.push("gamemoderun".into());
    }
    Ok(cmd)
}

/// The Twintail store.
pub struct TwintailModule;

impl Module for TwintailModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "twintail",
            name: "Twintail games",
            summary: "Reads the games installed with TwintailLauncher, and starts them through it.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(TwintailStore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_like_names() {
        assert_eq!(nice_name("GenshinImpact (Global)"), "Genshin Impact");
        assert_eq!(nice_name("HonkaiImpact 3rd (Global)"), "Honkai Impact 3rd");
        assert_eq!(
            nice_name("ZenlessZoneZero (China)"),
            "Zenless Zone Zero (China)"
        );
    }

    #[test]
    fn reads_installs_from_twintails_database() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("storage.db");
        let c = Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE manifest (id TEXT, display_name TEXT);
             CREATE TABLE install (id TEXT, manifest_id TEXT, name TEXT, directory TEXT, game_icon TEXT,
               game_background TEXT, last_played_time TEXT, total_playtime INTEGER, sort_order INTEGER);
             INSERT INTO manifest VALUES ('m1', 'GenshinImpact (Global)');
             INSERT INTO install VALUES ('01a12bb6-45c9', 'm1', 'GenshinImpact 7.2.0 (Global)', '/games/gi',
               'https://x/icon.png', 'https://x/bg.webp', '1796144362', 94418, 0);",
        )
        .unwrap();
        drop(c);
        let g = games(&db).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Genshin Impact");
        assert_eq!(g[0].playtime_minutes, 1573);
        assert_eq!(g[0].last_played, Some(1_796_144_362));
        assert_eq!(g[0].art.icon.as_deref(), Some("https://x/icon.png"));
        assert!(games(&d.path().join("none.db")).unwrap().is_empty());
        assert!(TwintailStore.launch("a;b").is_err());
    }

    #[test]
    fn starts_directly_unless_twintail_is_needed() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("gi");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("GenshinImpact.exe"), "").unwrap();
        let manifest = d.path().join("manifests/T/game-manifests/hk4e_global.json");
        std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        let write = |jadeite: bool, latest: &str| {
            std::fs::write(
                &manifest,
                format!(
                    r#"{{"latest_version": "{latest}", "paths": {{"exe_filename": "GenshinImpact.exe"}},
                       "extra": {{"switches": {{"jadeite": {jadeite}}}}}}}"#
                ),
            )
            .unwrap();
        };
        let i = Install {
            version: "7.2.0".into(),
            directory: game.clone(),
            runner_path: "/tt/runners/11.7-proton-ge".into(),
            runner_version: "11.7-proton-ge".into(),
            prefix: "/tt/prefixes/gi".into(),
            env_vars: "ENABLE_VKBASALT=1;OBS_VKCAPTURE=1".into(),
            pre_launch: "systemctl --user start game-mouse.service".into(),
            mangohud: true,
            manifest: "manifests/T/game-manifests/hk4e_global.json".into(),
            ..Default::default()
        };
        write(false, "7.2.0");
        let cmd = direct(d.path(), &i).unwrap();
        assert_eq!(cmd.program, game.join("GenshinImpact.exe"));
        assert_eq!(cmd.env["PROTONPATH"], "/tt/runners/11.7-proton-ge");
        assert_eq!(cmd.env["WINEPREFIX"], "/tt/prefixes/gi");
        assert_eq!(cmd.env["ENABLE_VKBASALT"], "1");
        assert_eq!(cmd.env["MANGOHUD"], "1");
        assert_eq!(cmd.wrapper[0], "sh");
        assert!(cmd.wrapper[2].starts_with("systemctl --user start game-mouse.service; exec"));

        write(false, "7.3.0");
        assert!(direct(d.path(), &i).unwrap_err().contains("update 7.3.0"));
        write(true, "7.2.0");
        assert!(direct(d.path(), &i).unwrap_err().contains("patch"));
        write(false, "7.2.0");
        let mods = Install {
            xxmi: true,
            ..i.clone()
        };
        assert!(direct(d.path(), &mods).is_err());
        assert!(newer("7.2.10", "7.2.9") && !newer("7.2.0", "7.2.0"));
    }
}
