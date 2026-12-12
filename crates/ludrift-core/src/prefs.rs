//! Ludrift's own preferences (not a game's settings): `~/.config/ludrift/ludrift.toml`.
//!
//! Only what the engine itself needs lives here. Front ends keep their own preferences elsewhere.

use crate::engine::AiAccess;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The preferences file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// What AI assistants may do. `allow` is never saved: it lasts until Ludrift closes.
    pub ai_access: AiAccess,
    /// The main Ludrift folder (launchers, games, prefixes, runtimes, clips: SPEC.md section 6).
    /// Unset: `~/Games/Ludrift`.
    pub folder: Option<String>,
    /// The Proton build for Windows games that don't pick one (its name, as `runtimes list` shows
    /// it). Unset: the newest GE-Proton found.
    pub runtime: Option<String>,
    /// The first-start setup was finished (or skipped).
    pub setup_done: bool,
}

/// Where the preferences file is.
pub fn path() -> PathBuf {
    crate::dirs::config().join("ludrift.toml")
}

impl Prefs {
    /// The main Ludrift folder: `$LUDRIFT_FOLDER`, else the saved one, else `~/Games/Ludrift`.
    pub fn folder(&self) -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        if let Some(f) = std::env::var_os("LUDRIFT_FOLDER").filter(|f| !f.is_empty()) {
            return PathBuf::from(f);
        }
        match self.folder.as_deref() {
            Some("~") => home,
            Some(f) => f
                .strip_prefix("~/")
                .map(|rest| home.join(rest))
                .unwrap_or_else(|| PathBuf::from(f)),
            None => home.join("Games/Ludrift"),
        }
    }

    /// Ludrift's own Steam: its private home folder (`<main folder>/Launchers/Steam/home`). Its data
    /// is in `.local/share/Steam` under it. Being its own home keeps it apart from any Steam the user
    /// has: the two never see each other (SPEC.md section 2).
    pub fn steam_home(&self) -> PathBuf {
        self.folder().join("Launchers").join("Steam").join("home")
    }

    /// Ludrift's own TwintailLauncher: `<main folder>/Launchers/Twintail`, apart from any Twintail
    /// the user has.
    pub fn twintail_dir(&self) -> PathBuf {
        self.folder().join("Launchers").join("Twintail")
    }

    /// Its program, inside the package Ludrift unpacked there (Twintail finds its resources in
    /// `../lib/twintaillauncher`).
    pub fn twintail_program(&self) -> PathBuf {
        self.twintail_dir().join("app/usr/bin/twintaillauncher")
    }

    /// Its data: the XDG data folder it runs with (`<Twintail>/data`). Its own files are in
    /// `twintaillauncher` under it.
    pub fn twintail_data(&self) -> PathBuf {
        self.twintail_dir().join("data")
    }

    /// Reads the preferences. A missing or broken file gives the defaults (and a broken one is
    /// reported on stderr, not fatal).
    pub fn load() -> Prefs {
        Prefs::load_from(&path())
    }

    pub fn load_from(file: &Path) -> Prefs {
        let Ok(text) = std::fs::read_to_string(file) else {
            return Prefs::default();
        };
        toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("ludrift: {} ignored: {e}", file.display());
            Prefs::default()
        })
    }

    /// Writes the preferences (to a temporary file first, then renamed over the old one).
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&path())
    }

    pub fn save_to(&self, file: &Path) -> std::io::Result<()> {
        let mut saved = self.clone();
        if saved.ai_access == AiAccess::Allow {
            saved.ai_access = AiAccess::Ask;
        }
        let text = toml::to_string(&saved).map_err(std::io::Error::other)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_but_never_saves_allow() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ludrift.toml");
        assert_eq!(Prefs::load_from(&file), Prefs::default());
        let p = Prefs {
            ai_access: AiAccess::ReadOnly,
            folder: Some("~/Play".into()),
            runtime: Some("GE-Proton10-25".into()),
            setup_done: true,
        };
        p.save_to(&file).unwrap();
        assert_eq!(Prefs::load_from(&file), p);
        Prefs {
            ai_access: AiAccess::Allow,
            folder: None,
            runtime: None,
            setup_done: false,
        }
        .save_to(&file)
        .unwrap();
        assert_eq!(Prefs::load_from(&file).ai_access, AiAccess::Ask);
        std::fs::write(&file, "ai_access = 7").unwrap();
        assert_eq!(Prefs::load_from(&file), Prefs::default());
    }
}
