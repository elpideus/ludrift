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

    /// Makes `folder` one of its library folders (Ludrift's `PC_Games/Steam`), while it's closed.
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
