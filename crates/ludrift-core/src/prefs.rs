//! Ludrift's own preferences (not a game's settings): `~/.config/ludrift/ludrift.toml`.
//!
//! Only what the engine itself needs lives here. Front ends keep their own preferences elsewhere.

use crate::engine::AiAccess;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What Ludrift does while a game runs, undone after it. All on until the user says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhilePlaying {
    /// Installs, updates and repairs wait until the game is closed.
    pub pause_downloads: bool,
    /// The performance power profile (not on battery).
    pub performance: bool,
    /// The desktop's other notifications are kept quiet. Ludrift's own still show.
    pub quiet: bool,
    /// Feral's GameMode hears of the game, when it's installed.
    pub gamemode: bool,
}

impl Default for WhilePlaying {
    fn default() -> Self {
        WhilePlaying {
            pause_downloads: true,
            performance: true,
            quiet: true,
            gamemode: true,
        }
    }
}

/// How Ludrift keeps itself up to date (a release installed from GitHub; one built from source
/// updates with its source).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Updates {
    /// New versions are downloaded and installed by themselves; each starts when Ludrift does.
    #[default]
    Automatic,
    /// Ludrift tells when there is a new version; the user installs it.
    Notify,
    /// Ludrift never looks.
    Off,
}

/// Where a game's logo sits on its page's wide art.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum LogoPlace {
    /// Where its maker put it (Steam tells); at the bottom left when it isn't known.
    #[default]
    Maker,
    BottomLeft,
    Center,
}

/// The preferences file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// What AI assistants may do. `allow` is never saved: it lasts until Ludrift closes.
    pub ai_access: AiAccess,
    /// The main Ludrift folder (launchers, games, prefixes, runtimes, clips: SPEC.md section 6).
    /// Unset: `~/Games/Ludrift`.
    pub folder: Option<String>,
    /// The other libraries: Ludrift folders on other drives, for games only.
    pub libraries: Vec<String>,
    /// The library the last game was installed into, offered first the next time.
    pub install_to: Option<String>,
    /// The Proton build for Windows games that don't pick one (its name, as `runtimes list` shows
    /// it). Unset: the newest GE-Proton found.
    pub runtime: Option<String>,
    /// The first-start setup was finished (or skipped).
    pub setup_done: bool,
    /// Downloads run only between these hours. Unset: at any time.
    pub download_hours: Option<crate::waiting::Hours>,
    /// The music installers play is muted.
    pub mute_installers: bool,
    /// What Ludrift does while a game runs.
    pub while_playing: WhilePlaying,
    /// A folder a sync program keeps the same on your computers: the library syncs through it.
    /// Unset: no syncing.
    pub sync_folder: Option<String>,
    /// The kinds of pictures (cover, hero, logo, icon) that come from SteamGridDB first, with your
    /// key; the stores' after it.
    pub art_from_steamgriddb: Vec<String>,
    /// A picture a game's store doesn't have isn't looked for anywhere else.
    pub art_only_from_stores: bool,
    /// Where the logos sit on the games' pages, for those that don't say (`games.logo_place`).
    pub logo_place: LogoPlace,
    /// A game's name stands at the bottom left of its page's picture while its logo is set to the
    /// middle, for the games that don't say (`games.name_with_logo`).
    pub name_with_logo: bool,
    /// The Proton and Wine sources whose newest build Ludrift brings by itself, the older ones going
    /// when nothing is set to them (`runtimes sources` lists their ids).
    pub runtimes_kept_new: Vec<String>,
    /// How Ludrift keeps itself up to date.
    pub updates: Updates,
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

    /// Every library, the main folder first. One whose drive isn't there now is listed too.
    pub fn library_folders(&self) -> Vec<PathBuf> {
        let main = self.folder();
        let mut all = vec![main];
        for l in &self.libraries {
            let l = PathBuf::from(l);
            if !all.contains(&l) {
                all.push(l);
            }
        }
        all
    }

    /// The library a path is in.
    pub fn library_of(&self, path: &Path) -> Option<PathBuf> {
        self.library_folders()
            .into_iter()
            .find(|l| path.starts_with(l))
    }

    /// Makes `folder` a library, when it isn't one yet.
    pub fn add_library(&mut self, folder: &Path) {
        if !self.library_folders().iter().any(|l| l == folder) {
            self.libraries.push(folder.display().to_string());
        }
    }

    /// The Windows folders ("prefixes") of the games outside Steam, one per game.
    pub fn prefixes(&self) -> PathBuf {
        self.folder().join("Prefixes")
    }

    /// Ludrift's own Steam: its private home folder (`<main folder>/Launchers/Steam/home`). Its data
    /// is in `.local/share/Steam` under it. Being its own home keeps it apart from any Steam the user
    /// has: the two never see each other (SPEC.md section 2).
    pub fn steam_home(&self) -> PathBuf {
        self.folder().join("Launchers").join("Steam").join("home")
    }

    /// The data of the TwintailLauncher that older Ludrifts had for its games
    /// (`<main folder>/Launchers/Twintail/data`): they're taken over from there.
    pub fn twintail_data(&self) -> PathBuf {
        self.folder().join("Launchers/Twintail/data")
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
    fn libraries_are_the_main_folder_and_the_others() {
        let mut p = Prefs {
            folder: Some("/a/Ludrift".into()),
            ..Prefs::default()
        };
        p.add_library(Path::new("/b/Ludrift"));
        p.add_library(Path::new("/b/Ludrift"));
        p.add_library(Path::new("/a/Ludrift"));
        // a test run may set LUDRIFT_FOLDER: only the others are checked exactly
        assert_eq!(p.libraries, ["/b/Ludrift"]);
        assert_eq!(p.library_folders().len(), 2);
        assert_eq!(
            p.library_of(Path::new("/b/Ludrift/PC_Games/GOG/X")),
            Some(PathBuf::from("/b/Ludrift"))
        );
        assert_eq!(p.library_of(Path::new("/b/LudriftX")), None);
    }

    #[test]
    fn saves_and_loads_but_never_saves_allow() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ludrift.toml");
        assert_eq!(Prefs::load_from(&file), Prefs::default());
        let p = Prefs {
            ai_access: AiAccess::ReadOnly,
            folder: Some("~/Play".into()),
            libraries: vec!["/mnt/HDD/Ludrift".into()],
            install_to: None,
            runtime: Some("GE-Proton10-25".into()),
            setup_done: true,
            download_hours: crate::waiting::Hours::parse("23:30-07:00"),
            mute_installers: true,
            while_playing: WhilePlaying {
                quiet: false,
                ..WhilePlaying::default()
            },
            sync_folder: Some("/home/you/Sync".into()),
            art_from_steamgriddb: vec!["cover".into()],
            art_only_from_stores: true,
            logo_place: LogoPlace::Center,
            name_with_logo: true,
            runtimes_kept_new: vec!["ge-proton".into()],
            updates: Updates::Notify,
        };
        p.save_to(&file).unwrap();
        assert_eq!(Prefs::load_from(&file), p);
        Prefs {
            ai_access: AiAccess::Allow,
            ..Prefs::default()
        }
        .save_to(&file)
        .unwrap();
        assert_eq!(Prefs::load_from(&file).ai_access, AiAccess::Ask);
        std::fs::write(&file, "ai_access = 7").unwrap();
        assert_eq!(Prefs::load_from(&file), Prefs::default());
    }
}
