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
            return;
        }
        let _ = self.command().arg("-shutdown").status();
        let started = std::time::Instant::now();
        while self.running() && started.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_secs(1));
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
    /// closed: Steam's `steamapps` becomes a link to `<games>/steamapps`. With one library Steam
    /// installs straight away, without asking where (its interface asks only when there's a
    /// choice). What Steam had in its own `steamapps` moves over; a second library entry for the
    /// games folder (older Ludrift) is dropped.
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
        // the root library is the games folder now: no second entry for it, and no library marker
        let _ = std::fs::remove_file(target.join("libraryfolder.vdf"));
        let file = target.join("libraryfolders.vdf");
        if let Ok(text) = std::fs::read_to_string(&file) {
            let kept = without_library(&text, games);
            if kept != text {
                std::fs::write(&file, kept).map_err(|e| format!("{}: {e}", file.display()))?;
            }
        }
        Ok(())
    }

    /// Makes `folder` one of its library folders (a games folder on another drive), while it's
    /// closed.
    pub fn ensure_library(&self, folder: &Path) -> Result<(), String> {
        let apps = folder.join("steamapps");
        std::fs::create_dir_all(&apps).map_err(|e| format!("{}: {e}", apps.display()))?;
        let marker = apps.join("libraryfolder.vdf");
        if !marker.exists() {
            let _ = std::fs::write(
                &marker,
                "\"libraryfolder\"\n{\n\t\"contentid\"\t\t\"0\"\n\t\"label\"\t\t\"Ludrift\"\n}\n",
            );
        }
        let file = self.root().join("steamapps/libraryfolders.vdf");
        if ludrift_steam::libraries(&self.root())
            .iter()
            .any(|p| p == folder)
        {
            return Ok(());
        }
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let new = add_library(&text, &self.root(), folder);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, new).map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// `libraryfolders.vdf` without the library at `folder`.
pub fn without_library(text: &str, folder: &Path) -> String {
    let v = ludrift_steam::Vdf::parse(text);
    let Some(libs) = v.path(&["libraryfolders"]) else {
        return text.to_string();
    };
    let want = folder.to_string_lossy();
    let drop: Vec<String> = libs
        .entries()
        .iter()
        .filter(|(_, lib)| {
            lib.get("path")
                .and_then(ludrift_steam::Vdf::str)
                .is_some_and(|p| p.trim_end_matches('/') == want.trim_end_matches('/'))
        })
        .map(|(k, _)| k.to_string())
        .collect();
    if drop.is_empty() {
        return text.to_string();
    }
    // cut each dropped entry's block out of the text, keeping everything else as Steam wrote it
    let mut out = text.to_string();
    for key in drop {
        let head = format!("\t\"{key}\"\n\t{{");
        let Some(start) = out.find(&head) else {
            continue;
        };
        let mut depth = 0i32;
        let mut end = None;
        for (i, c) in out[start..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(start + i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = end {
            let end = if out[end..].starts_with('\n') {
                end + 1
            } else {
                end
            };
            out.replace_range(start..end, "");
        }
    }
    out
}

/// `libraryfolders.vdf` with one more library folder (and Steam's own folder as entry 0 when the
/// file is new).
pub fn add_library(text: &str, root: &Path, folder: &Path) -> String {
    let entry = |n: usize, path: &Path| {
        format!(
            "\t\"{n}\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"label\"\t\t\"\"\n\t\t\"contentid\"\t\t\"0\"\n\t\t\"totalsize\"\t\t\"0\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n",
            path.display()
        )
    };
    if !text.contains("\"libraryfolders\"") {
        return format!(
            "\"libraryfolders\"\n{{\n{}{}}}\n",
            entry(0, root),
            entry(1, folder)
        );
    }
    // the next free number, before the file's last closing brace
    let mut n = 0;
    while text.contains(&format!("\"{n}\"")) {
        n += 1;
    }
    match text.rfind('}') {
        Some(end) => format!("{}{}{}", &text[..end], entry(n, folder), &text[end..]),
        None => text.to_string(),
    }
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

#[cfg(test)]
mod tests {

    #[test]
    fn the_games_folder_becomes_steams_only_library() {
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
    fn adds_ludrifts_library_folder() {
        let new = add_library("", Path::new("/S"), Path::new("/L/PC_Games/Steam"));
        assert!(new.contains("\"0\"") && new.contains("\"path\"\t\t\"/S\""));
        assert!(new.contains("\"1\"") && new.contains("/L/PC_Games/Steam"));
        let again = add_library(&new, Path::new("/S"), Path::new("/M/PC_Games/Steam"));
        assert!(again.contains("\"2\"") && again.contains("/M/PC_Games/Steam"));
        assert_eq!(again.matches("\"libraryfolders\"").count(), 1);
    }
}
