//! Games installed with Ludrift's own TwintailLauncher (SPEC.md section 9): Genshin Impact, Honkai,
//! Zenless Zone Zero and the others it installs. Its data lives in Ludrift's folder
//! (`Launchers/Twintail/data`), apart from a Twintail the user may have; its database is read read-only.
//!
//! A game starts **without Twintail** when nothing is lost (SPEC.md section 2): through umu, with
//! Ludrift's own per-game settings and what its manifest says it needs ([`needs`]). It starts in the
//! prefix Twintail made for it (the game's login and data are there), else in Ludrift's own. It goes
//! through Twintail when Twintail does something Ludrift doesn't yet: a game that needs a program of
//! Twintail's, mods (XXMI), the FPS unlocker, or an update that's waiting.
//!
//! Twintail learns of a game's newer version only when it's opened, so Ludrift asks GitHub itself
//! ([`newest`]). HoYoverse's games are installed, updated and repaired by Ludrift ([`kept`]), without
//! Twintail. The others are updated by Twintail, in its window: an update opens it.
//!
//! Twintail itself is Ludrift's own copy too: fetched from its GitHub releases (its Debian package,
//! unpacked into `Launchers/Twintail/app`; nothing is installed system-wide). A Twintail the user
//! installed is never used.

use ludrift_core::{
    ActionError, Art, LaunchCommand, Leftover, Module, ModuleInfo, NoInput, Progress, Question,
    Registrar, Safety, Store, StoreGame, Voice, action,
    runner::{TWINTAIL_MANIFEST, TWINTAIL_UPDATE},
};
use ludrift_sophon::web::Internet;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub mod kept;
pub mod needs;
pub mod newest;
use kept::Desk;
use needs::Needs;
use newest::Source;

/// Where Twintail is published.
const REPO: &str = "TwintailTeam/TwintailLauncher";
/// The release file Ludrift takes: the Debian package for x86-64.
const PACKAGE: &str = "_amd64.deb";

/// Ludrift's own Twintail: `<main folder>/Launchers/Twintail`.
pub fn launcher_dir() -> PathBuf {
    ludrift_core::prefs::Prefs::load().twintail_dir()
}

/// Its program, inside the unpacked package (Twintail finds its resources in `../lib/twintaillauncher`).
pub fn program(launcher: &Path) -> PathBuf {
    launcher.join("app/usr/bin/twintaillauncher")
}

/// The Twintail version Ludrift fetched.
pub fn version(launcher: &Path) -> Option<String> {
    std::fs::read_to_string(launcher.join("version"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Brings Ludrift's Twintail to its newest release: fetched and put in place of the old one only
/// when it isn't that release already. Gives the version, and whether it was fetched.
pub fn update(launcher: &Path) -> Result<(String, bool), String> {
    let (tag, url) = ludrift_runtimes::tools::newest_release(REPO, PACKAGE)?;
    remember_newest(launcher, &tag);
    if is_current(launcher, &tag) {
        return Ok((tag, false));
    }
    let deb = ludrift_runtimes::tools::download(&url)?;
    put_in_place(launcher, &deb, &tag)?;
    Ok((tag, true))
}

/// Ludrift's Twintail is there, and it's release `tag`.
fn is_current(launcher: &Path, tag: &str) -> bool {
    program(launcher).is_file() && version(launcher).as_deref() == Some(tag)
}

/// How long the newest release Twintail's project has is taken as known, before GitHub is asked
/// again.
const NEWEST_FOR: std::time::Duration = std::time::Duration::from_secs(60 * 60);

fn newest_file(launcher: &Path) -> PathBuf {
    launcher.join("newest")
}

fn remember_newest(launcher: &Path, tag: &str) {
    let _ = std::fs::create_dir_all(launcher);
    let _ = std::fs::write(newest_file(launcher), tag);
}

/// The newest release Twintail's project has, as last asked (`within`: asked no longer ago).
fn known_newest(launcher: &Path, within: Option<std::time::Duration>) -> Option<String> {
    let file = newest_file(launcher);
    if let Some(within) = within {
        let age = std::fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| std::time::SystemTime::now().duration_since(t).ok())?;
        if age > within {
            return None;
        }
    }
    std::fs::read_to_string(file)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// The newest release Twintail's project has: GitHub is asked at most once an hour.
pub fn newest(launcher: &Path) -> Result<String, String> {
    if let Some(tag) = known_newest(launcher, Some(NEWEST_FOR)) {
        return Ok(tag);
    }
    let (tag, _) = ludrift_runtimes::tools::newest_release(REPO, PACKAGE)?;
    remember_newest(launcher, &tag);
    Ok(tag)
}

/// Unpacks a Twintail package next to the current one, then swaps them.
fn put_in_place(launcher: &Path, deb: &[u8], version: &str) -> Result<(), String> {
    let new = launcher.join("app.new");
    let _ = std::fs::remove_dir_all(&new);
    ludrift_runtimes::tools::deb_unpack(deb, &new)?;
    if !new.join("usr/bin/twintaillauncher").is_file() {
        let _ = std::fs::remove_dir_all(&new);
        return Err("The package has no usr/bin/twintaillauncher.".into());
    }
    let app = launcher.join("app");
    let old = launcher.join("app.old");
    let _ = std::fs::remove_dir_all(&old);
    if app.exists() {
        std::fs::rename(&app, &old).map_err(|e| format!("{}: {e}", app.display()))?;
    }
    std::fs::rename(&new, &app).map_err(|e| format!("{}: {e}", app.display()))?;
    let _ = std::fs::remove_dir_all(&old);
    std::fs::write(launcher.join("version"), version).ok();
    Ok(())
}

/// System libraries Twintail's window needs that this PC doesn't have (they come from the
/// distribution's packages).
pub fn missing_libraries() -> Vec<&'static str> {
    const DIRS: [&str; 4] = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
    ];
    [
        ("libwebkit2gtk-4.1.so.0", "webkit2gtk-4.1"),
        ("libgtk-3.so.0", "gtk3"),
    ]
    .into_iter()
    .filter(|(file, _)| !DIRS.iter().any(|d| Path::new(d).join(file).exists()))
    .map(|(_, package)| package)
    .collect()
}

/// Twintail's state, for the setup and `ludrift twintail status`.
#[derive(Debug, Serialize)]
pub struct Status {
    /// Ludrift has its own Twintail.
    pub installed: bool,
    pub version: Option<String>,
    /// The newest release Twintail's project has, as last asked (none: not asked yet).
    pub newest: Option<String>,
    pub program: PathBuf,
    /// Its own data folder.
    pub data: PathBuf,
    /// System packages its window needs that are missing.
    pub missing: Vec<&'static str>,
    pub games: usize,
}

fn status() -> Status {
    let launcher = launcher_dir();
    let program = program(&launcher);
    Status {
        installed: program.is_file(),
        version: version(&launcher),
        newest: known_newest(&launcher, None),
        program,
        data: data_home(),
        missing: missing_libraries(),
        games: games(&database(), &|_| None).map_or(0, |g| g.len()),
    }
}

/// Ludrift's Twintail with its own data folder, never the user's.
fn twintail_command(args: &[String]) -> Result<LaunchCommand, String> {
    let program = program(&launcher_dir());
    if !program.is_file() {
        return Err(
            "Twintail isn't installed. Install it in Ludrift's setup or: ludrift twintail install"
                .into(),
        );
    }
    let mut cmd = LaunchCommand::new(&program);
    for a in args {
        cmd = cmd.arg(a.clone());
    }
    cmd.env
        .insert("XDG_DATA_HOME".into(), data_home().display().to_string());
    Ok(cmd)
}

/// Opens Twintail's window. One that's open already comes to the front: Twintail runs once.
fn open_window() -> Result<(), String> {
    let cmd = twintail_command(&[])?;
    let mut child = std::process::Command::new(&cmd.program)
        .args(&cmd.args)
        .envs(&cmd.env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Twintail didn't start: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Ludrift's own Twintail data: `<main folder>/Launchers/Twintail/data` (its XDG data folder), apart
/// from a Twintail the user may have (SPEC.md section 2).
pub fn data_home() -> PathBuf {
    ludrift_core::prefs::Prefs::load().twintail_data()
}

/// Its database: `$LUDRIFT_TWINTAIL_DB`, else `<data_home>/twintaillauncher/storage.db`.
pub fn database() -> PathBuf {
    if let Some(p) = std::env::var_os("LUDRIFT_TWINTAIL_DB") {
        return PathBuf::from(p);
    }
    data_home().join("twintaillauncher/storage.db")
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

/// The installed games in Twintail's database. `newest`: the newest version its project's GitHub
/// has of a game, when that's known; Twintail's own copy of the manifest counts too.
pub fn games(
    db: &Path,
    newest: &dyn Fn(&Source) -> Option<String>,
) -> Result<Vec<StoreGame>, String> {
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Twintail's database: {e}"))?;
    let data = db.parent().unwrap_or(db);
    let mut stmt = conn
        .prepare(
            "SELECT i.id, COALESCE(m.display_name, i.name), i.directory, i.game_icon, \
             i.game_background, CAST(i.last_played_time AS INTEGER), i.total_playtime, \
             i.version, i.ignore_updates, r.github_id, m.filename \
             FROM install i LEFT JOIN manifest m ON m.id = i.manifest_id \
             LEFT JOIN repository r ON r.id = m.repository_id \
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
            let ignores = r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0;
            // what its update is looked for by, unless its updates are turned off
            let version = text(7)?.unwrap_or_default();
            let updates = match (text(9)?, text(10)?) {
                (Some(repo), Some(file)) if !ignores && !version.is_empty() => {
                    Some(Source { repo, file })
                }
                _ => None,
            };
            let game = StoreGame {
                id: r.get(0)?,
                name: nice_name(&r.get::<_, String>(1)?),
                installed: true,
                install_dir: text(2)?.map(PathBuf::from),
                size_bytes: None,
                update: None,
                playtime_minutes: seconds.unwrap_or(0).max(0) as u64 / 60,
                last_played: last.filter(|t| *t > 0).map(|t| t as u64),
                art: Art {
                    cover: None,
                    hero: text(4)?,
                    logo: None,
                    icon: text(3)?,
                },
            };
            Ok((game, version, updates))
        })
        .map_err(|e| format!("Twintail's database: {e}"))?;
    let rows = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Twintail's database: {e}"))?;
    // closed before GitHub is asked: Twintail may want to write to it meanwhile
    drop(stmt);
    drop(conn);
    Ok(rows
        .into_iter()
        .map(|(mut game, version, updates)| {
            game.update = updates.and_then(|source| {
                let there = on_disk(data, &source).and_then(|m| latest_of(&m));
                update_of(&version, [there, newest(&source)])
            });
            if let (None, Some(dir)) = (&game.update, &game.install_dir) {
                game.update = kept::unfinished(dir, &version);
            }
            game
        })
        .collect())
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
        let mut all = games(&database(), &newest::of)?;
        with_desk(|d| d.add_to(&mut all, &newest::of));
        Ok(all)
    }

    fn has_pages(&self) -> bool {
        false
    }

    /// The game started directly when nothing is lost, else through Twintail
    /// (`twintaillauncher --install=<id>`). That starts the version that's there, update or not, with
    /// Twintail's window hidden: when an update waits, the window opens instead, and ludrift-run is
    /// told which update, to see it through. A game Ludrift updates itself waits for that instead.
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if !kept::is_id(id) {
            return Err(format!("“{id}” isn't the id of a game"));
        }
        let db = database();
        let data = db.parent().unwrap_or(&db);
        let i = row(&db, id)?;
        if i.is_none()
            && let Some((i, manifest)) = with_desk(|d| d.install_of(id))
        {
            return own_start(&i, &manifest, newest::of(&i.source));
        }
        if let Some(i) = &i {
            whole(i)?;
        }
        let i = i.ok_or("Twintail doesn't have it".to_string());
        let ours = i.as_ref().is_ok_and(|i| kept::is_ours(&i.source));
        let mut manifest = None;
        let found = i.and_then(|i| {
            manifest = Some(manifest_file(data, &i.source));
            let newest = match i.ignore_updates {
                true => None,
                false => newest::of(&i.source),
            };
            direct(data, &i, newest)
        });
        let mut cmd = match found {
            Ok(Start::Directly(cmd)) => return Ok(cmd),
            Ok(Start::Update(version)) if ours => return Err(update_first(&version)),
            Ok(Start::Update(version)) => {
                eprintln!("ludrift: {id}: update {version} is waiting in Twintail");
                let mut cmd = twintail_command(&[])?;
                cmd.env.insert(TWINTAIL_UPDATE.into(), version);
                cmd
            }
            Err(why) => {
                eprintln!("ludrift: {id}: starting through Twintail ({why})");
                twintail_command(&[format!("--install={id}")])?
            }
        };
        if let Some(file) = manifest {
            cmd.env
                .insert(TWINTAIL_MANIFEST.into(), file.display().to_string());
        }
        Ok(cmd)
    }

    fn runtime(&self, id: &str) -> Option<String> {
        needs_of(id)?.build(&runner_lists(database().parent()?))
    }

    fn setup_key(&self, id: &str, prepared: bool) -> Option<String> {
        let needs = needs_of(id)?;
        let components = needs.components(prepared);
        (!components.is_empty()).then(|| format!("components: {}", components.join(" ")))
    }

    /// Its Windows components, with umu's winetricks: one at a time, as umu leaves all of them out
    /// when one is there already.
    fn setup(&self, id: &str, prepared: bool) -> Result<Vec<LaunchCommand>, String> {
        let needs = needs_of(id).unwrap_or_default();
        Ok(needs
            .components(prepared)
            .into_iter()
            .map(|c| LaunchCommand::new("winetricks").arg(c))
            .collect())
    }

    fn updates_in_window(&self, id: &str) -> bool {
        !self.cares_for(id)
    }

    fn cares_for(&self, id: &str) -> bool {
        with_desk(|d| d.keeps(id))
    }

    fn install(
        &self,
        id: &str,
        library: &Path,
        progress: &Progress,
        _ask: &dyn Fn(&Question) -> bool,
    ) -> Result<(), String> {
        with_desk(|d| d.install(id, library, progress))
    }

    fn update(&self, id: &str, progress: &Progress) -> Result<(), String> {
        match self.updates_in_window(id) {
            true => open_window(),
            false => with_desk(|d| d.update(id, progress)),
        }
    }

    fn repair(&self, id: &str, progress: &Progress) -> Result<(), String> {
        with_desk(|d| match d.keeps(id) {
            true => d.repair(id, progress),
            false => Err("Only Twintail can check this game's files.".into()),
        })
    }

    fn move_to(&self, id: &str, library: &Path, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.move_to(id, library, progress))
    }

    fn uninstall(&self, id: &str) -> Result<(), String> {
        let was = games(&database(), &|_| None)?;
        with_desk(|d| d.uninstall(id, was.iter().find(|g| g.id == id)))
    }

    fn leftover(&self, id: &str) -> Option<Leftover> {
        with_desk(|d| d.leftover(id))
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        with_desk(|d| d.discard(id))
    }

    fn voices(&self, id: &str) -> Result<Vec<Voice>, String> {
        with_desk(|d| d.voices(id))
    }

    fn choose_voices(&self, id: &str, voices: &[String]) -> Result<(), String> {
        with_desk(|d| d.choose_voices(id, voices))
    }

    fn ahead(&self, id: &str) -> Result<Option<(String, bool)>, String> {
        match self.cares_for(id) {
            true => with_desk(|d| d.ahead(id)),
            false => Ok(None),
        }
    }

    fn prepare(&self, id: &str, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.prepare(id, progress))
    }
}

/// Does something with the games Ludrift looks after itself, where they really are.
fn with_desk<T>(f: impl FnOnce(&Desk) -> T) -> T {
    static WEB: LazyLock<Internet> = LazyLock::new(Internet::default);
    f(&Desk {
        db: &database(),
        records: &ludrift_core::dirs::data().join("twintail"),
        libraries: &ludrift_core::prefs::Prefs::load().library_folders(),
        web: &*WEB,
        manifest: &newest::manifest,
        twintail_runs: &|| runs(&launcher_dir()),
    })
}

/// Whether Ludrift's own Twintail runs: another one is the user's.
fn runs(launcher: &Path) -> bool {
    let Ok(ours) = std::fs::canonicalize(program(launcher)) else {
        return false;
    };
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .any(|p| std::fs::read_link(p.path().join("exe")).is_ok_and(|exe| exe == ours))
}

fn update_first(version: &str) -> String {
    format!("Version {version} is out, and it only plays the newest one. Update it first.")
}

/// An update that replaced files one by one and was stopped has to be finished first.
fn whole(i: &Install) -> Result<(), String> {
    match kept::unfinished(&i.directory, &i.version) {
        Some(_) => Err("Its update stopped halfway. Update it again to finish.".into()),
        None => Ok(()),
    }
}

/// How a game Ludrift installed itself starts: Twintail doesn't know it.
fn own_start(
    i: &Install,
    manifest: &Value,
    newest: Option<String>,
) -> Result<LaunchCommand, String> {
    if i.version.is_empty() {
        return Err("It isn't installed.".into());
    }
    whole(i)?;
    match start(Some(manifest), i, newest)? {
        Start::Directly(cmd) => Ok(cmd),
        Start::Update(version) => Err(update_first(&version)),
    }
}

/// What Ludrift reads of one Twintail install.
#[derive(Clone, Debug, Default)]
pub struct Install {
    /// As Twintail writes it: "GenshinImpact 7.3.0 (Global)".
    pub name: String,
    pub version: String,
    /// The edition, of a game that has several.
    pub region: String,
    pub directory: PathBuf,
    /// The prefix Twintail makes at its own first start (the game's login and data).
    pub prefix: String,
    /// The DirectX or Vulkan picked in Twintail, as arguments.
    pub graphics: String,
    /// XXMI mods are on.
    pub xxmi: bool,
    pub fps_unlock: bool,
    pub ignore_updates: bool,
    /// Where the game's manifest comes from.
    pub source: Source,
}

/// One of Twintail's installs. `None`: it has no such one.
fn row(db: &Path, id: &str) -> Result<Option<Install>, String> {
    if !db.is_file() {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Twintail's database: {e}"))?;
    // Twintail hasn't always had them
    let later = |column: &str| {
        let ask = format!("SELECT {column} FROM install WHERE id = ?1");
        let text = conn.query_row(&ask, [id], |r| r.get::<_, Option<String>>(0));
        text.ok().flatten().unwrap_or_default()
    };
    let (graphics, region) = (later("graphics_api"), later("region_code"));
    conn.query_row(
        "SELECT i.version, i.directory, i.runner_prefix_path, i.use_xxmi, i.use_fps_unlock, \
         i.ignore_updates, r.github_id, m.filename, i.name FROM install i \
         JOIN manifest m ON m.id = i.manifest_id JOIN repository r ON r.id = m.repository_id \
         WHERE i.id = ?1",
        [id],
        |r| {
            let t = |i: usize| -> rusqlite::Result<String> {
                Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default())
            };
            let b = |i: usize| -> rusqlite::Result<bool> {
                Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0) != 0)
            };
            Ok(Install {
                name: t(8)?,
                version: t(0)?,
                region: region.clone(),
                directory: PathBuf::from(t(1)?),
                prefix: t(2)?,
                graphics: graphics.clone(),
                xxmi: b(3)?,
                fps_unlock: b(4)?,
                ignore_updates: b(5)?,
                source: Source {
                    repo: t(6)?,
                    file: t(7)?,
                },
            })
        },
    )
    .optional()
    .map_err(|e| format!("Twintail's database: {e}"))
}

/// Where the manifest of each of Twintail's installs comes from.
fn sources(db: &Path) -> Result<Vec<(String, Source)>, String> {
    if !db.is_file() {
        return Ok(Vec::new());
    }
    let read = || {
        let conn = Connection::open_with_flags(
            db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let mut stmt = conn.prepare(
            "SELECT i.id, r.github_id, m.filename FROM install i \
             JOIN manifest m ON m.id = i.manifest_id JOIN repository r ON r.id = m.repository_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let (id, repo, file) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok((id, Source { repo, file }))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    };
    read().map_err(|e| format!("Twintail's database: {e}"))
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

/// Where Twintail keeps its own copy of a game's manifest, in its folder `data`.
fn manifest_file(data: &Path, source: &Source) -> PathBuf {
    data.join("manifests").join(&source.repo).join(&source.file)
}

/// Twintail's own copy of a game's manifest, as of its last start. Only read: Twintail pulls it with
/// git.
fn on_disk(data: &Path, source: &Source) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(manifest_file(data, source)).ok()?;
    serde_json::from_str(&text).ok()
}

/// A manifest without its versions: what it tells about the game itself.
fn about(manifest: &Value) -> Value {
    let mut about = manifest.clone();
    if let Some(all) = about.as_object_mut() {
        all.retain(|k, _| matches!(k.as_str(), "biz" | "latest_version" | "paths" | "extra"));
    }
    if let Some(extra) = about["extra"].as_object_mut() {
        extra.remove("preload");
    }
    about
}

/// The newest version a manifest names.
fn latest_of(manifest: &serde_json::Value) -> Option<String> {
    manifest["latest_version"].as_str().map(str::to_string)
}

/// The newest of the versions `known`, when it's newer than the one installed.
fn update_of(installed: &str, known: [Option<String>; 2]) -> Option<String> {
    known
        .into_iter()
        .flatten()
        .reduce(|a, b| if newer(&b, &a) { b } else { a })
        .filter(|latest| newer(latest, installed))
}

/// How an install starts, when it can without Twintail's own start.
#[derive(Debug)]
pub enum Start {
    Directly(LaunchCommand),
    /// This version is out: Twintail puts it in first.
    Update(String),
}

/// Whether there's a prefix in a folder Twintail names (it only makes it at its first start).
fn is_prefix(folder: &str) -> bool {
    let folder = Path::new(folder);
    folder.is_absolute()
        && ["drive_c", "pfx/drive_c"]
            .iter()
            .any(|c| folder.join(c).is_dir())
}

/// What an installed game needs, as Twintail's own copy of its manifest says.
fn needs_of(id: &str) -> Option<Needs> {
    let db = database();
    let manifest = match row(&db, id).ok()? {
        Some(i) => on_disk(db.parent()?, &i.source)?,
        None => with_desk(|d| d.install_of(id))?.1,
    };
    Some(Needs::of(&manifest)).filter(|n| n.twintail.is_none())
}

/// Where Twintail keeps its lists of Proton and Wine builds, in its folder `data`.
fn runner_lists(data: &Path) -> PathBuf {
    data.join("manifests/TwintailTeam/runner-manifests")
}

/// The command that starts an install directly, or the update it waits for, or why Twintail has to
/// start it. `data` is Twintail's folder (the one holding `storage.db` and `manifests/`); `newest` is
/// the newest version known from GitHub.
pub fn direct(data: &Path, i: &Install, newest: Option<String>) -> Result<Start, String> {
    start(on_disk(data, &i.source).as_ref(), i, newest)
}

/// The same, with the game's manifest.
fn start(manifest: Option<&Value>, i: &Install, newest: Option<String>) -> Result<Start, String> {
    if !i.ignore_updates {
        let there = manifest.and_then(latest_of);
        if let Some(latest) = update_of(&i.version, [there, newest]) {
            return Ok(Start::Update(latest));
        }
    }
    let manifest = manifest.ok_or("the game's manifest can't be read")?;
    let needs = Needs::of(manifest);
    if let Some(why) = needs.twintail {
        return Err(why.into());
    }
    if i.xxmi || i.fps_unlock {
        return Err("mods or the FPS unlocker are on".into());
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
    // Twintail's prefix, when it made one (the game's login and data are there), else Ludrift's.
    // Twintail's variables, pre-launch command and Proton choice aren't taken; Ludrift's own
    // per-game settings decide those
    if is_prefix(&i.prefix) {
        cmd.env.insert("WINEPREFIX".into(), i.prefix.clone());
    }
    needs.add_to(&mut cmd, &i.graphics);
    // through Proton's steam.exe, as Twintail starts them: umu's own starter is the default, and
    // from it Genshin wants its Windows driver and closes (driverError.log: "Error [4,643,0]")
    cmd.env.insert("UMU_USE_STEAM".into(), "1".into());
    Ok(Start::Directly(cmd))
}

/// A game Ludrift can install itself.
#[derive(Serialize)]
struct Offer {
    game: &'static str,
    name: &'static str,
    library: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct GameInput {
    /// As `twintail.games` names it: `hk4e_global`.
    game: String,
}

/// The Twintail store.
pub struct TwintailModule;

impl Module for TwintailModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "twintail",
            name: "Twintail games",
            summary: "Ludrift's own TwintailLauncher: its games (Genshin Impact, Honkai, Zenless Zone Zero…), started directly when nothing is lost.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(TwintailStore);
        r.action(action(
            "twintail.status",
            "Shows Ludrift's own Twintail: installed or not, its version, its data folder, its games.",
            Safety::Reads,
            |_, _: NoInput| Ok(status()),
        ));
        r.action(action(
            "twintail.check",
            "Asks GitHub for Twintail's newest release (at most once an hour), then shows Ludrift's own Twintail as twintail.status does; `newest` is that release.",
            Safety::Reads,
            |_, _: NoInput| {
                newest(&launcher_dir()).map_err(ActionError::failed)?;
                Ok(status())
            },
        ));
        r.action(action(
            "twintail.install",
            "Fetches Twintail, or its newest release when Ludrift's isn't it, into Ludrift's Launchers folder. Nothing is installed system-wide.",
            Safety::Changes,
            |_, _: NoInput| {
                update(&launcher_dir()).map_err(ActionError::failed)?;
                Ok(status())
            },
        ));
        r.action(action(
            "twintail.games",
            "The games Ludrift can install itself, without an account or Twintail; `library`: the id one is in the library by.",
            Safety::Reads,
            |_, _: NoInput| {
                kept::GAMES
                    .iter()
                    .map(|(game, name)| {
                        let source = kept::source(game);
                        let library = with_desk(|d| d.added(&source))?;
                        Ok(Offer { game, name, library })
                    })
                    .collect::<Result<Vec<_>, String>>()
                    .map_err(ActionError::failed)
            },
        ));
        r.action(action(
            "twintail.add",
            "Puts one of `twintail.games` in the library, to be installed like any other game. Nothing is downloaded yet.",
            Safety::Changes,
            |_, i: GameInput| {
                let id = with_desk(|d| d.add(&i.game)).map_err(ActionError::failed)?;
                Ok(serde_json::json!({ "store": "twintail", "id": id }))
            },
        ));
        r.action(action(
            "twintail.open",
            "Opens Ludrift's Twintail, to install or update its games.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                open_window().map_err(ActionError::failed)?;
                Ok("Twintail opened.")
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Debian package holding `files`, built here (nothing downloaded).
    fn package(files: &[(&str, &str)]) -> Vec<u8> {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        for (path, text) in files {
            let f = root.join(path);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let tar = d.path().join("data.tar.gz");
        assert!(
            std::process::Command::new("tar")
                .arg("-czf")
                .arg(&tar)
                .arg("-C")
                .arg(&root)
                .arg(".")
                .status()
                .unwrap()
                .success()
        );
        let data = std::fs::read(&tar).unwrap();
        let mut deb = b"!<arch>\n".to_vec();
        for (name, bytes) in [("debian-binary", b"2.0\n".to_vec()), ("data.tar.gz", data)] {
            deb.extend(
                format!(
                    "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    0,
                    0,
                    0,
                    100644,
                    bytes.len()
                )
                .as_bytes(),
            );
            let odd = bytes.len() % 2 == 1;
            deb.extend(bytes);
            if odd {
                deb.push(b'\n');
            }
        }
        deb
    }

    #[test]
    fn twintail_is_unpacked_into_its_own_folder_and_replaced_whole() {
        let d = tempfile::tempdir().unwrap();
        let launcher = d.path().join("Launchers/Twintail");
        let v1 = package(&[
            ("usr/bin/twintaillauncher", "v1"),
            ("usr/lib/twintaillauncher/resources/old.json", "{}"),
        ]);
        put_in_place(&launcher, &v1, "ttl-v1").unwrap();
        assert_eq!(std::fs::read_to_string(program(&launcher)).unwrap(), "v1");
        assert!(
            launcher
                .join("app/usr/lib/twintaillauncher/resources/old.json")
                .is_file()
        );
        assert_eq!(version(&launcher).as_deref(), Some("ttl-v1"));

        let v2 = package(&[("usr/bin/twintaillauncher", "v2")]);
        put_in_place(&launcher, &v2, "ttl-v2").unwrap();
        assert_eq!(std::fs::read_to_string(program(&launcher)).unwrap(), "v2");
        assert!(
            !launcher
                .join("app/usr/lib/twintaillauncher/resources/old.json")
                .exists()
        );
        assert!(!launcher.join("app.old").exists() && !launcher.join("app.new").exists());

        // a package without Twintail's program leaves the current one alone
        let wrong = package(&[("usr/bin/other", "x")]);
        assert!(put_in_place(&launcher, &wrong, "ttl-v3").is_err());
        assert_eq!(std::fs::read_to_string(program(&launcher)).unwrap(), "v2");
        assert_eq!(version(&launcher).as_deref(), Some("ttl-v2"));
    }

    #[test]
    fn the_newest_release_is_fetched_only_when_it_isnt_there() {
        let d = tempfile::tempdir().unwrap();
        let launcher = d.path().join("Launchers/Twintail");
        // nothing there: whatever is newest is to fetch
        assert!(!is_current(&launcher, "ttl-v2"));
        put_in_place(
            &launcher,
            &package(&[("usr/bin/twintaillauncher", "v2")]),
            "ttl-v2",
        )
        .unwrap();
        assert!(is_current(&launcher, "ttl-v2"));
        assert!(!is_current(&launcher, "ttl-v3"));
        // the release's tag but no program (a broken copy): fetched again
        std::fs::remove_file(program(&launcher)).unwrap();
        assert!(!is_current(&launcher, "ttl-v2"));
    }

    #[test]
    fn the_newest_release_is_remembered_for_an_hour() {
        let d = tempfile::tempdir().unwrap();
        let launcher = d.path().join("Launchers/Twintail");
        assert_eq!(known_newest(&launcher, None), None);
        remember_newest(&launcher, "ttl-v3\n");
        assert_eq!(known_newest(&launcher, None).as_deref(), Some("ttl-v3"));
        assert_eq!(
            known_newest(&launcher, Some(NEWEST_FOR)).as_deref(),
            Some("ttl-v3")
        );
        // asked too long ago: asked again (the status still says what was last heard)
        let old = std::time::SystemTime::now() - NEWEST_FOR * 2;
        std::fs::File::options()
            .write(true)
            .open(newest_file(&launcher))
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert_eq!(known_newest(&launcher, Some(NEWEST_FOR)), None);
        assert_eq!(known_newest(&launcher, None).as_deref(), Some("ttl-v3"));
    }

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
            "CREATE TABLE repository (id TEXT, github_id TEXT);
             CREATE TABLE manifest (id TEXT, repository_id TEXT, display_name TEXT, filename TEXT);
             CREATE TABLE install (id TEXT, manifest_id TEXT, version TEXT, name TEXT, directory TEXT,
               game_icon TEXT, game_background TEXT, ignore_updates BOOL, last_played_time TEXT,
               total_playtime INTEGER, sort_order INTEGER);
             INSERT INTO repository VALUES ('r1', 'T/game-manifests');
             INSERT INTO manifest VALUES ('m1', 'r1', 'GenshinImpact (Global)', 'hk4e_global.json');
             INSERT INTO install VALUES ('01a12bb6-45c9', 'm1', '7.2.0', 'GenshinImpact 7.2.0 (Global)',
               '/games/gi', 'https://x/icon.png', 'https://x/bg.webp', 0, '1796144362', 94418, 0);",
        )
        .unwrap();
        let g = games(&db, &|_| None).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "Genshin Impact");
        assert_eq!(g[0].playtime_minutes, 1573);
        assert_eq!(g[0].last_played, Some(1_796_144_362));
        assert_eq!(g[0].art.icon.as_deref(), Some("https://x/icon.png"));
        assert!(
            games(&d.path().join("none.db"), &|_| None)
                .unwrap()
                .is_empty()
        );
        assert!(TwintailStore.launch("a;b").is_err());

        // its update: what GitHub says, or Twintail's own copy when that's newer
        let update = |github: Option<&str>| {
            let asked = |s: &Source| {
                assert_eq!(
                    (&*s.repo, &*s.file),
                    ("T/game-manifests", "hk4e_global.json")
                );
                // Twintail can write to its database meanwhile
                c.execute_batch("BEGIN EXCLUSIVE; COMMIT").unwrap();
                github.map(str::to_string)
            };
            games(&db, &asked).unwrap().remove(0).update
        };
        assert_eq!(update(None), None, "offline, and Twintail has no copy");
        assert_eq!(update(Some("7.2.0")), None);
        assert_eq!(update(Some("7.3.0")).as_deref(), Some("7.3.0"));
        on_disk_says(d.path(), "7.3.0", false);
        assert_eq!(update(None).as_deref(), Some("7.3.0"), "offline");
        assert_eq!(update(Some("7.2.0")).as_deref(), Some("7.3.0"));
        assert_eq!(update(Some("7.10.0")).as_deref(), Some("7.10.0"));
        c.execute_batch("UPDATE install SET ignore_updates = 1")
            .unwrap();
        assert_eq!(update(Some("7.10.0")), None, "its updates are turned off");
        // a game whose repository is gone from the database is still there
        c.execute_batch("DELETE FROM repository").unwrap();
        assert_eq!(update(Some("7.10.0")), None);
    }

    /// Twintail's own copy of Genshin's manifest, in its folder `data`.
    fn on_disk_says(data: &Path, latest: &str, jadeite: bool) {
        let dir = data.join("manifests/T/game-manifests");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("hk4e_global.json"),
            format!(
                r#"{{"latest_version": "{latest}", "paths": {{"exe_filename": "GenshinImpact.exe"}},
                   "extra": {{"switches": {{"jadeite": {jadeite}}}}}}}"#
            ),
        )
        .unwrap();
    }

    #[test]
    fn starts_directly_unless_twintail_is_needed() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("gi");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("GenshinImpact.exe"), "").unwrap();
        let prefix = d.path().join("prefixes/gi");
        std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
        let i = Install {
            version: "7.2.0".into(),
            directory: game.clone(),
            prefix: prefix.display().to_string(),
            source: Source {
                repo: "T/game-manifests".into(),
                file: "hk4e_global.json".into(),
            },
            ..Default::default()
        };
        // how it starts, by what GitHub said last
        let start = |i: &Install, github: Option<&str>| {
            direct(d.path(), i, github.map(str::to_string)).map(|s| match s {
                Start::Directly(_) => "directly".to_string(),
                Start::Update(v) => v,
            })
        };
        assert!(start(&i, None).unwrap_err().contains("manifest"));
        on_disk_says(d.path(), "7.2.0", false);
        let Ok(Start::Directly(cmd)) = direct(d.path(), &i, None) else {
            panic!("it's up to date");
        };
        assert_eq!(cmd.program, game.join("GenshinImpact.exe"));
        assert_eq!(cmd.env["WINEPREFIX"], i.prefix);
        assert_eq!(cmd.env["UMU_USE_STEAM"], "1", "started from steam.exe");
        assert_eq!(cmd.env.len(), 2, "only the prefix comes from Twintail");
        assert!(cmd.wrapper.is_empty());
        // one Twintail hasn't made yet (it does at its own first start): Ludrift's own
        let fresh = Install {
            prefix: d.path().join("prefixes/new").display().to_string(),
            ..i.clone()
        };
        let Ok(Start::Directly(cmd)) = direct(d.path(), &fresh, None) else {
            panic!("it's up to date");
        };
        assert!(!cmd.env.contains_key("WINEPREFIX"));

        // an update either knows of is put in first; what's older or the same changes nothing
        assert_eq!(start(&i, Some("7.2.0")).unwrap(), "directly");
        assert_eq!(start(&i, Some("7.1.0")).unwrap(), "directly");
        assert_eq!(start(&i, Some("7.3.0")).unwrap(), "7.3.0");
        on_disk_says(d.path(), "7.3.0", false);
        assert_eq!(start(&i, None).unwrap(), "7.3.0");
        assert_eq!(start(&i, Some("7.2.0")).unwrap(), "7.3.0");
        assert_eq!(start(&i, Some("7.4.0")).unwrap(), "7.4.0");
        let ignores = Install {
            ignore_updates: true,
            ..i.clone()
        };
        assert_eq!(start(&ignores, Some("7.4.0")).unwrap(), "directly");

        on_disk_says(d.path(), "7.2.0", true);
        assert!(start(&i, None).unwrap_err().contains("patch"));
        assert_eq!(start(&i, Some("7.3.0")).unwrap(), "7.3.0");
        on_disk_says(d.path(), "7.2.0", false);
        let mods = Install {
            xxmi: true,
            ..i.clone()
        };
        assert!(start(&mods, None).is_err());
        assert!(newer("7.2.10", "7.2.9") && !newer("7.2.0", "7.2.0"));
    }
}
