//! Ludrift's own Steam (SPEC.md section 2): a Steam client of its own in
//! `<main folder>/Launchers/Steam`, with a private home folder, so it never sees (or disturbs) a Steam
//! the user may have. Installed from Valve's bootstrap; the user signs in once, inside it.
//!
//! Its private home matters for the programs it starts: `ludrift-run` (in every game's launch options)
//! gets Ludrift's real folders and the real home through variables, and gives the game the real home
//! back, so native games keep their saves where they always are.

use ludrift_core::prefs::Prefs;
use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Valve's Steam bootstrap (the same archive distributions package).
const BOOTSTRAP: &str = "https://repo.steampowered.com/steam/archive/stable/steam_latest.tar.gz";

/// The variables that carry the real home and folders across Ludrift's Steam (see `ludrift-run`).
pub const REAL_HOME: &str = "LUDRIFT_REAL_HOME";
const XDG: [&str; 3] = ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"];

/// A Steam client living in its own home folder.
/// How Ludrift always starts its Steam: no main window, no friends list, no chat.
pub const HIDDEN: [&str; 3] = ["-silent", "-nofriendsui", "-nochatui"];

/// What has Ludrift's Steam.
#[derive(Clone, Debug, PartialEq)]
pub enum Busy {
    /// A game runs in it.
    Game(String),
    /// Its own window downloads a game.
    Download(String),
    /// Ludrift itself: a download, a game that starts or ends, a sign-in.
    Ludrift,
}

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Busy::Game(name) => write!(f, "{name} runs in Ludrift's Steam: close it first."),
            Busy::Download(name) => write!(
                f,
                "Steam's own window is downloading {name}: try again when it's done."
            ),
            Busy::Ludrift => {
                write!(
                    f,
                    "Ludrift's Steam is busy (a game or a download): try again after it."
                )
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub home: PathBuf,
}

impl Instance {
    /// Ludrift's own Steam.
    pub fn ludrift() -> Instance {
        Instance {
            home: Prefs::load().steam_home(),
        }
    }

    /// Its data: `<home>/.local/share/Steam`.
    pub fn root(&self) -> PathBuf {
        self.home.join(".local/share/Steam")
    }

    pub fn steam_sh(&self) -> PathBuf {
        self.root().join("steam.sh")
    }

    pub fn installed(&self) -> bool {
        self.steam_sh().is_file()
    }

    /// The account signed in to it, once the user signed in.
    pub fn account(&self) -> Option<u32> {
        ludrift_steam::active_user(&self.root())
    }

    pub fn running(&self) -> bool {
        ludrift_steam::steam_running(&self.root())
    }

    /// What has it, if anything. One that serves nobody is closed first: its own window left open (it
    /// stays in the background when it's closed), or one whose Ludrift has ended.
    pub fn busy(&self) -> Option<Busy> {
        if !self.running() {
            return None;
        }
        let proc = Path::new("/proc");
        if let Some(app) = game_in(proc, &self.root()) {
            return Some(Busy::Game(self.name_of(app)));
        }
        match owner(proc, &self.steam_sh()) {
            Owner::Ludrift => return Some(Busy::Ludrift),
            Owner::User => {
                if let Some(app) = self.downloading() {
                    return Some(Busy::Download(self.name_of(app)));
                }
            }
            // what it downloads goes on when it's asked for again
            Owner::Gone => {}
        }
        self.shutdown_and_wait();
        self.running().then_some(Busy::Ludrift)
    }

    fn name_of(&self, app: u64) -> String {
        ludrift_steam::app_info(&self.root(), app)
            .map(|a| a.name)
            .unwrap_or_else(|| format!("Steam game {app}"))
    }

    /// The game it downloads now, from its log: the game's record says the same of one that was
    /// stopped.
    fn downloading(&self) -> Option<u64> {
        use std::io::{Seek as _, SeekFrom};
        let mut log = std::fs::File::open(self.root().join("logs/content_log.txt")).ok()?;
        let long = log.metadata().ok()?.len();
        log.seek(SeekFrom::Start(long.saturating_sub(1 << 20)))
            .ok()?;
        let mut end = Vec::new();
        log.read_to_end(&mut end).ok()?;
        downloading_in(&String::from_utf8_lossy(&end))
    }

    /// The game it says is running.
    pub fn running_app(&self) -> Option<u64> {
        ludrift_steam::running_app(&self.home)
    }

    /// Its environment: its own home (and XDG folders inside it), and Ludrift's real folders and
    /// home passed along for the programs it starts.
    pub fn env(&self) -> BTreeMap<String, String> {
        let mut env = BTreeMap::new();
        let real_home = std::env::var("HOME").unwrap_or_default();
        env.insert("HOME".into(), self.home.display().to_string());
        for (var, sub) in XDG.iter().zip([".local/share", ".config", ".cache"]) {
            // the real value goes along (empty: it wasn't set), for ludrift-run to give back
            env.insert(
                format!("LUDRIFT_REAL_{var}"),
                std::env::var(var).unwrap_or_default(),
            );
            env.insert((*var).into(), self.home.join(sub).display().to_string());
        }
        env.insert(REAL_HOME.into(), real_home);
        for (var, dir) in [
            ("LUDRIFT_CONFIG_DIR", ludrift_core::dirs::config()),
            ("LUDRIFT_DATA_DIR", ludrift_core::dirs::data()),
            ("LUDRIFT_STATE_DIR", ludrift_core::dirs::state()),
            ("LUDRIFT_CACHE_DIR", ludrift_core::dirs::cache()),
            ("LUDRIFT_FOLDER", Prefs::load().folder()),
        ] {
            env.insert(var.into(), dir.display().to_string());
        }
        env
    }

    /// A command running its `steam.sh` in its environment, detached from whoever starts it.
    pub fn command(&self) -> std::process::Command {
        // what an earlier crash left waits no longer
        self.end_crash_reporters();
        // a normal start never opens the interface's debugging port (only an install's private
        // network does)
        crate::cdp::disable(&self.root());
        let mut c = std::process::Command::new(self.steam_sh());
        // what a game started from another Steam would leak into this one
        for var in [
            "SteamAppId",
            "SteamGameId",
            "STEAM_COMPAT_DATA_PATH",
            "STEAM_RUNTIME",
        ] {
            c.env_remove(var);
        }
        c.envs(self.env())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        {
            use std::os::unix::process::CommandExt as _;
            c.process_group(0);
        }
        c
    }

    /// Steam out of sight: no main window (`-silent`), no friends list or chat, and the private bus
    /// of `session` (no tray icon, no notifications). Its sign-in is the only window it may show.
    pub fn hidden_command(&self, session: &crate::hidden::Session) -> std::process::Command {
        let mut c = self.command();
        session.apply(&mut c);
        c.args(HIDDEN);
        c
    }

    /// Asks it to close, and waits until it has (up to a minute).
    pub fn shutdown_and_wait(&self) {
        // `-shutdown` with no Steam running would start one just to close it
        if !self.running() {
            self.end_crash_reporters();
            return;
        }
        let _ = self.command().arg("-shutdown").status();
        let started = std::time::Instant::now();
        while self.running() && started.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_secs(1));
        }
        self.end_crash_reporters();
    }

    /// Ends the crash reporters its crashes left (`steamerrorreporter`): one waits for ever after
    /// its Steam has gone, and Discord and the like show it as a game being played. Only this
    /// Steam's (by the program's file, inside its folder); another Steam's are never touched.
    pub fn end_crash_reporters(&self) {
        for pid in crash_reporters(Path::new("/proc"), &self.root()) {
            // SAFETY: a plain signal to a process found just now
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }

    /// Installs it from Valve's bootstrap (its first start then updates Steam and asks to sign in).
    pub fn install(&self, cache: &Path) -> Result<PathBuf, String> {
        if self.installed() {
            return Ok(self.root());
        }
        std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .new_agent();
        let mut bytes = Vec::new();
        agent
            .get(BOOTSTRAP)
            .call()
            .map_err(|e| format!("can't download Steam: {e}"))?
            .body_mut()
            .as_reader()
            .take(256 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("can't download Steam: {e}"))?;
        let archive = cache.join("steam_latest.tar.gz");
        std::fs::write(&archive, &bytes).map_err(|e| format!("{}: {e}", archive.display()))?;
        let unpacked = cache.join("steam-launcher");
        let _ = std::fs::remove_dir_all(&unpacked);
        std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        untar(&archive, &unpacked)?;
        std::fs::remove_file(&archive).ok();
        let result = self.install_bootstrap(&unpacked);
        let _ = std::fs::remove_dir_all(&unpacked);
        result
    }

    /// Unpacks the bootstrap found in an unpacked `steam_latest` into its data folder.
    pub fn install_bootstrap(&self, unpacked: &Path) -> Result<PathBuf, String> {
        let bootstrap = find_file(unpacked, "bootstraplinux_ubuntu12_32.tar.xz", 3)
            .ok_or("Valve's archive holds no Steam bootstrap")?;
        let root = self.root();
        std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        untar(&bootstrap, &root)?;
        if !self.installed() {
            return Err("the Steam bootstrap holds no steam.sh".into());
        }
        Ok(root)
    }

    /// Makes Ludrift's games folder (`PC_Games/Steam`) the place of Steam's own library, while it's
    /// closed: Steam's `steamapps` becomes a link to `<games>/steamapps`. What Steam had in its own
    /// `steamapps` moves over.
    pub fn ensure_games_folder(&self, games: &Path) -> Result<(), String> {
        let target = games.join("steamapps");
        std::fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        let own = self.root().join("steamapps");
        let linked = std::fs::read_link(&own).is_ok_and(|to| to == target);
        if !linked {
            if own.is_symlink() {
                std::fs::remove_file(&own).map_err(|e| format!("{}: {e}", own.display()))?;
            } else if own.is_dir() {
                for entry in std::fs::read_dir(&own)
                    .map_err(|e| format!("{}: {e}", own.display()))?
                    .flatten()
                {
                    let to = target.join(entry.file_name());
                    if to.exists() {
                        // the games folder's copy wins (a marker, an older file)
                        continue;
                    }
                    std::fs::rename(entry.path(), &to)
                        .map_err(|e| format!("{}: {e}", entry.path().display()))?;
                }
                // empty now, except what the games folder already had: those stay out of the way
                let leftovers = own.with_file_name("steamapps.before-ludrift");
                if std::fs::remove_dir(&own).is_err() {
                    std::fs::rename(&own, &leftovers)
                        .map_err(|e| format!("{}: {e}", own.display()))?;
                }
            }
            std::os::unix::fs::symlink(&target, &own)
                .map_err(|e| format!("{}: {e}", own.display()))?;
        }
        // the root library is the games folder now: no library marker
        let _ = std::fs::remove_file(target.join("libraryfolder.vdf"));
        Ok(())
    }

    /// Makes Steam's own folder and `others` its only library folders, while it's closed. Steam
    /// keeps the list twice and reads them when it starts.
    pub fn set_libraries(&self, others: &[PathBuf]) -> Result<(), String> {
        for file in ["config/libraryfolders.vdf", "steamapps/libraryfolders.vdf"] {
            let file = self.root().join(file);
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let new = with_libraries(&text, &self.root(), others);
            if new == text {
                continue;
            }
            let told = |e: std::io::Error| format!("{}: {e}", file.display());
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(told)?;
            }
            let tmp = file.with_extension("vdf.ludrift-tmp");
            std::fs::write(&tmp, &new).map_err(told)?;
            std::fs::rename(&tmp, &file).map_err(told)?;
        }
        Ok(())
    }
}

/// `libraryfolders.vdf` with these libraries only: Steam's own folder (entry 0) and `others`. What
/// Steam wrote about those it has already stays.
pub fn with_libraries(text: &str, root: &Path, others: &[PathBuf]) -> String {
    use ludrift_steam::Vdf;
    if text.is_empty() && others.is_empty() {
        // a Steam that never ran makes it itself
        return String::new();
    }
    let mut v = Vdf::parse(text);
    let old = std::mem::take(v.map_at(&["libraryfolders"]));
    let known = |folder: &Path| {
        old.iter()
            .map(|(_, l)| l)
            .find(|l| {
                l.get("path")
                    .and_then(Vdf::str)
                    .is_some_and(|p| Path::new(p) == folder)
            })
            .cloned()
    };
    *v.map_at(&["libraryfolders"]) = std::iter::once(root)
        .chain(others.iter().map(PathBuf::as_path))
        .enumerate()
        .map(|(n, folder)| {
            let entry = known(folder).unwrap_or_else(|| {
                Vdf::Map(vec![
                    ("path".into(), Vdf::Str(folder.display().to_string())),
                    ("label".into(), Vdf::Str(String::new())),
                    ("apps".into(), Vdf::Map(Vec::new())),
                ])
            });
            (n.to_string(), entry)
        })
        .collect();
    v.to_text()
}

fn untar(archive: &Path, into: &Path) -> Result<(), String> {
    let ok = std::process::Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?
        .success();
    if ok {
        Ok(())
    } else {
        Err(format!("{} didn't unpack", archive.display()))
    }
}

fn find_file(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
        if depth > 1 && p.is_dir() {
            subdirs.push(p);
        }
    }
    subdirs.iter().find_map(|d| find_file(d, name, depth - 1))
}

/// Who started a running Steam.
#[derive(Debug, PartialEq)]
enum Owner {
    /// A Ludrift that still runs.
    Ludrift,
    /// One that has ended.
    Gone,
    /// The user: its own window.
    User,
}

/// Who started the Steam of `steam_sh`: Ludrift gives its own a private bus, named after its process
/// ([`crate::hidden::Session`]); its window has the desktop's.
fn owner(proc: &Path, steam_sh: &Path) -> Owner {
    use std::os::unix::ffi::OsStrExt as _;
    let bus = |pid: &Path| -> Option<String> {
        // `bash …/steam.sh -silent …`
        let line = std::fs::read(pid.join("cmdline")).ok()?;
        line.split(|b| *b == 0)
            .take(2)
            .any(|a| a == steam_sh.as_os_str().as_bytes())
            .then_some(())?;
        let vars = std::fs::read(pid.join("environ")).ok()?;
        let bus = vars
            .split(|b| *b == 0)
            .find_map(|v| v.strip_prefix(b"DBUS_SESSION_BUS_ADDRESS="))
            .unwrap_or_default();
        Some(String::from_utf8_lossy(bus).into_owned())
    };
    let starter = |bus: &str| -> Option<u32> {
        let (pid, _) = bus.split_once("/ludrift/steam-")?.1.split_once('-')?;
        pid.parse().ok()
    };
    let lives = |pid: u32| {
        std::fs::read_to_string(proc.join(pid.to_string()).join("comm"))
            .is_ok_and(|name| name.starts_with("ludrift"))
    };
    let all: Vec<Owner> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| bus(&e.path()))
        .map(|bus| match starter(&bus) {
            Some(pid) if lives(pid) => Owner::Ludrift,
            Some(_) => Owner::Gone,
            None => Owner::User,
        })
        .collect();
    // asked for its window, a Ludrift's stays that one's; one that isn't seen isn't judged
    if all.is_empty() || all.contains(&Owner::Ludrift) {
        Owner::Ludrift
    } else if all.contains(&Owner::User) {
        Owner::User
    } else {
        Owner::Gone
    }
}

/// The game that runs in the Steam in `root`: Steam starts each one through its `reaper`
/// (`…/reaper SteamLaunch AppId=N -- …`), which stays until it ends. (Its registry doesn't always say.)
fn game_in(proc: &Path, root: &Path) -> Option<u64> {
    let root = format!("{}/", root.display());
    std::fs::read_dir(proc).ok()?.flatten().find_map(|e| {
        let line = std::fs::read(e.path().join("cmdline")).ok()?;
        let line = String::from_utf8_lossy(&line);
        let args: Vec<&str> = line.split('\0').collect();
        args.windows(3).find_map(|a| {
            (a[0].starts_with(&root) && a[0].ends_with("/reaper") && a[1] == "SteamLaunch")
                .then(|| a[2].strip_prefix("AppId=")?.parse().ok())?
        })
    })
}

/// The game a Steam downloads, at the end of its log of downloads.
fn downloading_in(log: &str) -> Option<u64> {
    let mut now = BTreeMap::new();
    for line in log.lines() {
        // it was started again: what an earlier one did is over
        if line.contains("] Client version: ") {
            now.clear();
        }
        let Some((app, state)) = line
            .split_once("] AppID ")
            .and_then(|(_, rest)| rest.split_once(" App update changed : "))
        else {
            continue;
        };
        if let Ok(app) = app.parse::<u64>() {
            now.insert(app, state.trim() != "None");
        }
    }
    now.into_iter().find_map(|(app, runs)| runs.then_some(app))
}

/// The crash reporters running from the Steam in `root`: the processes under `proc` whose program
/// is `steamerrorreporter` inside it.
fn crash_reporters(proc: &Path, root: &Path) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let exe = std::fs::read_link(e.path().join("exe")).ok()?;
            (exe.starts_with(root) && exe.file_name().is_some_and(|n| n == "steamerrorreporter"))
                .then_some(pid)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_this_steams_crash_reporters_are_found() {
        let dir = std::env::temp_dir().join(format!("ludrift-reporters-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (proc, ours, theirs) = (dir.join("proc"), dir.join("ours"), dir.join("theirs"));
        for (pid, exe) in [
            ("10", ours.join("linux32/steamerrorreporter")),
            ("11", theirs.join("linux32/steamerrorreporter")),
            ("12", ours.join("steamrt64/steam")),
        ] {
            std::fs::create_dir_all(proc.join(pid)).unwrap();
            std::os::unix::fs::symlink(exe, proc.join(pid).join("exe")).unwrap();
        }
        std::fs::create_dir_all(proc.join("self")).unwrap();
        assert_eq!(crash_reporters(&proc, &ours), vec![10]);
        assert!(crash_reporters(&dir.join("none"), &ours).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder like `/proc`, with a process in it.
    fn process(proc: &Path, pid: u32, name: &str, line: &str, env: &str) {
        let p = proc.join(pid.to_string());
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("comm"), format!("{name}\n")).unwrap();
        std::fs::write(p.join("cmdline"), line.replace(' ', "\0")).unwrap();
        std::fs::write(p.join("environ"), env.replace(' ', "\0")).unwrap();
    }

    #[test]
    fn a_running_steam_tells_who_started_it() {
        let d = tempfile::tempdir().unwrap();
        let (proc, sh) = (d.path().join("proc"), d.path().join("ours/steam.sh"));
        let bus = |starter: u32| {
            format!(
                "HOME=/h DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1/ludrift/steam-{starter}-0/dbus-x,guid=1 A=b"
            )
        };
        // another Steam isn't ours, and one that isn't seen is left alone
        process(&proc, 20, "bash", "bash /theirs/steam.sh -silent", &bus(9));
        assert_eq!(owner(&proc, &sh), Owner::Ludrift);
        let ours = format!("bash {} -silent", sh.display());
        process(&proc, 10, "ludrift-gui", "ludrift-gui", "");
        process(&proc, 30, "bash", &ours, &bus(10));
        assert_eq!(owner(&proc, &sh), Owner::Ludrift);
        // that Ludrift ended, and its number went to another program
        process(&proc, 10, "firefox", "firefox", "");
        assert_eq!(owner(&proc, &sh), Owner::Gone);
        // its own window, from Settings
        let window = format!("bash {} steam://open/main", sh.display());
        let desktop = "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1/bus";
        process(&proc, 30, "bash", &window, desktop);
        assert_eq!(owner(&proc, &sh), Owner::User);
        // the window of one that Ludrift uses
        process(&proc, 11, "ludrift", "ludrift steam play", "");
        process(&proc, 31, "bash", &ours, &bus(11));
        assert_eq!(owner(&proc, &sh), Owner::Ludrift);
    }

    #[test]
    fn a_game_is_seen_by_the_program_steam_starts_it_with() {
        let d = tempfile::tempdir().unwrap();
        let (proc, root) = (d.path().join("proc"), d.path().join("ours"));
        let line = |root: &Path, app: u64| {
            let bin = root.join("steamrt64");
            format!(
                "/bin/mangohud {0}/steam-launch-wrapper -- {0}/reaper SteamLaunch AppId={app} -- game.exe",
                bin.display()
            )
        };
        process(
            &proc,
            1,
            "steam",
            &format!("{}/steamrt64/steam -silent", root.display()),
            "",
        );
        process(&proc, 2, "reaper", &line(Path::new("/theirs"), 5), "");
        assert_eq!(game_in(&proc, &root), None);
        process(&proc, 3, "reaper", &line(&root, 230410), "");
        assert_eq!(game_in(&proc, &root), Some(230410));
        assert_eq!(game_in(&d.path().join("none"), &root), None);
    }

    #[test]
    fn a_download_is_seen_in_steams_log() {
        let log = |lines: &[&str]| {
            let lines = lines.iter().map(|l| format!("[2026-12-23 19:53:07] {l}\n"));
            downloading_in(&lines.collect::<String>())
        };
        let begins = "AppID 1238840 App update changed : Running Update,Downloading,Staging,";
        let ends = "AppID 1238840 App update changed : None";
        assert_eq!(log(&[]), None);
        assert_eq!(
            log(&[begins, "Current download rate: 350.888 Mbps"]),
            Some(1238840)
        );
        assert_eq!(log(&[begins, ends]), None);
        // it crashed, and was started again
        assert_eq!(log(&[begins, "Client version: 1797911173"]), None);
        let other = "AppID 5 App update changed : Running Update,";
        assert_eq!(log(&[begins, other, ends]), Some(5));
    }

    #[test]
    fn the_games_folder_becomes_steams_own_library() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        let steam = Instance { home: home.clone() };
        let root = steam.root();
        let games = d.path().join("PC_Games/Steam");
        std::fs::create_dir_all(root.join("steamapps/sourcemods")).unwrap();
        std::fs::create_dir_all(games.join("steamapps")).unwrap();
        std::fs::write(games.join("steamapps/libraryfolder.vdf"), "marker").unwrap();
        let vdf = format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n}}\n",
            root.display(),
            games.display()
        );
        std::fs::write(root.join("steamapps/libraryfolders.vdf"), &vdf).unwrap();

        steam.ensure_games_folder(&games).unwrap();
        let own = root.join("steamapps");
        assert_eq!(std::fs::read_link(&own).unwrap(), games.join("steamapps"));
        assert!(games.join("steamapps/sourcemods").is_dir());
        assert!(!games.join("steamapps/libraryfolder.vdf").exists());
        // no second entry for it
        steam.set_libraries(&[]).unwrap();
        let libs = ludrift_steam::libraries(&root);
        assert_eq!(libs, std::slice::from_ref(&root));
        // again: nothing changes
        steam.ensure_games_folder(&games).unwrap();
        assert_eq!(std::fs::read_link(&own).unwrap(), games.join("steamapps"));
    }
    use super::*;

    #[test]
    fn its_own_home_and_folders() {
        let s = Instance {
            home: PathBuf::from("/L/Launchers/Steam/home"),
        };
        assert_eq!(
            s.root(),
            Path::new("/L/Launchers/Steam/home/.local/share/Steam")
        );
        let env = s.env();
        assert_eq!(env["HOME"], "/L/Launchers/Steam/home");
        assert_eq!(env["XDG_DATA_HOME"], "/L/Launchers/Steam/home/.local/share");
        assert!(env.contains_key(REAL_HOME) && env.contains_key("LUDRIFT_CONFIG_DIR"));
        assert!(env.contains_key("LUDRIFT_REAL_XDG_DATA_HOME"));
        assert_eq!(
            ludrift_steam::home_of(&s.root()).as_deref(),
            Some(Path::new("/L/Launchers/Steam/home")),
            "its ~/.steam is its own"
        );
    }

    #[test]
    fn installs_from_an_unpacked_bootstrap() {
        let d = tempfile::tempdir().unwrap();
        // a bootstrap archive holding steam.sh, inside an unpacked steam_latest
        let content = d.path().join("content");
        std::fs::create_dir_all(&content).unwrap();
        std::fs::write(content.join("steam.sh"), "#!/bin/sh\n").unwrap();
        let unpacked = d.path().join("unpacked/steam-launcher");
        std::fs::create_dir_all(&unpacked).unwrap();
        assert!(
            std::process::Command::new("tar")
                .arg("-cJf")
                .arg(unpacked.join("bootstraplinux_ubuntu12_32.tar.xz"))
                .arg("-C")
                .arg(&content)
                .arg("steam.sh")
                .status()
                .unwrap()
                .success()
        );
        let s = Instance {
            home: d.path().join("home"),
        };
        assert!(!s.installed());
        s.install_bootstrap(&d.path().join("unpacked")).unwrap();
        assert!(s.installed());
    }

    #[test]
    fn steam_has_ludrifts_libraries_and_no_other() {
        let (root, b, c) = (
            Path::new("/S"),
            PathBuf::from("/B/PC_Games/Steam"),
            PathBuf::from("/C/PC_Games/Steam"),
        );
        let both = with_libraries("", root, &[b.clone(), c.clone()]);
        // what Steam writes about one stays
        let both = both.replacen("\"label\"\t\t\"\"", "\"label\"\t\t\"Steam's\"", 1);
        assert_eq!(with_libraries(&both, root, &[b.clone(), c.clone()]), both);
        let one = with_libraries(&both, root, std::slice::from_ref(&c));
        assert!(one.contains("Steam's") && one.contains("/C/PC_Games") && !one.contains("/B/"));
        // numbered without a gap
        assert!(one.contains("\t\"0\"\n") && one.contains("\t\"1\"\n") && !one.contains("\"2\""));
        assert_eq!(with_libraries("", root, &[]), "");
    }
}
