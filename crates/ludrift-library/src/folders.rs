//! Ludrift's libraries: the main folder, and a Ludrift folder on every other drive the user added
//! (games only: launchers, runtimes, prefixes and clips stay in the main one). Games of all of them
//! show as one library. Removing one only forgets it: no file is touched.

use crate::{db, queries};
use ludrift_core::{files, prefs::Prefs};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// One library.
#[derive(Debug, Serialize)]
pub struct Library {
    pub folder: PathBuf,
    /// The main Ludrift folder.
    pub main: bool,
    /// Its drive is there now.
    pub there: bool,
    /// Free and whole size of its drive, in bytes.
    pub free: u64,
    pub total: u64,
    /// Installed games in it, and their size.
    pub games: usize,
    pub bytes: u64,
    /// Offered first when a game is installed.
    pub preferred: bool,
}

/// The installed games' folders, with their sizes.
fn installed() -> Result<Vec<(PathBuf, u64)>, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    queries::install_dirs(&conn).map_err(|e| e.to_string())
}

/// Every library, the main one first.
pub fn list() -> Result<Vec<Library>, String> {
    let prefs = Prefs::load();
    let games = installed()?;
    let preferred = preferred(&prefs);
    Ok(prefs
        .library_folders()
        .into_iter()
        .enumerate()
        .map(|(i, folder)| {
            let there = there(&folder, i == 0);
            let (free, total) = there
                .then(|| files::space(nearest(&folder)))
                .flatten()
                .unwrap_or((0, 0));
            let here = games.iter().filter(|(d, _)| d.starts_with(&folder));
            Library {
                main: i == 0,
                there,
                free,
                total,
                games: here.clone().count(),
                bytes: here.map(|(_, b)| b).sum(),
                preferred: preferred == folder,
                folder,
            }
        })
        .collect())
}

/// The main folder is made when it's first needed; another library that's gone is an unplugged drive.
fn there(folder: &Path, main: bool) -> bool {
    main || folder.is_dir()
}

/// The folder itself, or the closest one above it that exists.
fn nearest(folder: &Path) -> &Path {
    folder
        .ancestors()
        .find(|a| a.is_dir())
        .unwrap_or(Path::new("/"))
}

/// The library offered first: the one the last game went into, else the main one.
pub fn preferred(prefs: &Prefs) -> PathBuf {
    let all = prefs.library_folders();
    prefs
        .install_to
        .as_ref()
        .map(PathBuf::from)
        .filter(|p| all.contains(p) && there(p, *p == all[0]))
        .unwrap_or_else(|| all[0].clone())
}

/// The library to put a game in: the asked one, else the one offered first.
pub fn choose(to: Option<&str>) -> Result<PathBuf, String> {
    let prefs = Prefs::load();
    let Some(to) = to else {
        return Ok(preferred(&prefs));
    };
    let folder = PathBuf::from(to.trim_end_matches('/'));
    let all = prefs.library_folders();
    if !all.contains(&folder) {
        return Err(format!("{to} isn't one of Ludrift's libraries."));
    }
    if !there(&folder, folder == all[0]) {
        return Err(format!("{to} isn't there: is its drive connected?"));
    }
    Ok(folder)
}

/// Offers `folder` first from now on.
pub fn remember(folder: &Path) {
    let mut prefs = Prefs::load();
    if prefs.library_folders().len() > 1 {
        prefs.install_to = Some(folder.display().to_string());
        let _ = prefs.save();
    }
}

/// The library for a folder the user picked: itself when it's already a Ludrift folder or empty,
/// else a `Ludrift` folder in it (a drive, a folder with other things).
fn library_in(picked: &Path) -> PathBuf {
    let named = picked
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("ludrift"));
    let empty = std::fs::read_dir(picked).is_ok_and(|mut d| d.next().is_none());
    if named || picked.join("PC_Games").is_dir() || empty {
        picked.to_path_buf()
    } else {
        picked.join("Ludrift")
    }
}

/// Why games don't run from a file system; `None` when they do.
fn unfit(kind: &str) -> Option<&'static str> {
    match kind {
        "ntfs" | "ntfs3" | "fuseblk" | "exfat" | "vfat" | "msdos" => Some(
            "It's a Windows drive (NTFS or FAT): Windows games don't run reliably from one on Linux.",
        ),
        "iso9660" | "udf" | "squashfs" => Some("It can't be written to."),
        _ => None,
    }
}

/// Makes a library in the folder the user picked. Gives its folder.
pub fn add(picked: &str) -> Result<PathBuf, String> {
    let picked = PathBuf::from(picked.trim());
    if !picked.is_absolute() || !picked.is_dir() {
        return Err(format!("{} isn't a folder.", picked.display()));
    }
    let folder = library_in(&picked);
    let mut prefs = Prefs::load();
    for l in prefs.library_folders() {
        if l == folder {
            return Err(format!("{} is already a library.", folder.display()));
        }
        if l.starts_with(&folder) || folder.starts_with(&l) {
            return Err(format!(
                "{} and the library {} are inside one another.",
                folder.display(),
                l.display()
            ));
        }
    }
    if let Some(why) = files::filesystem(&picked).as_deref().and_then(unfit) {
        return Err(why.into());
    }
    let games = folder.join("PC_Games");
    std::fs::create_dir_all(&games)
        .map_err(|e| format!("Ludrift can't write there ({}): {e}", games.display()))?;
    prefs.add_library(&folder);
    prefs.save().map_err(|e| format!("not saved: {e}"))?;
    Ok(folder)
}

/// Forgets a library. Only an empty one, or one whose drive is gone: its files stay as they are.
pub fn remove(folder: &str) -> Result<(), String> {
    let folder = PathBuf::from(folder.trim_end_matches('/'));
    let mut prefs = Prefs::load();
    if folder == prefs.folder() {
        return Err("The main folder can't be removed.".into());
    }
    let before = prefs.libraries.len();
    prefs.libraries.retain(|l| Path::new(l) != folder);
    if prefs.libraries.len() == before {
        return Err(format!(
            "{} isn't one of Ludrift's libraries.",
            folder.display()
        ));
    }
    let games = installed()?
        .iter()
        .filter(|(d, _)| d.starts_with(&folder))
        .count();
    if games > 0 && folder.is_dir() {
        return Err(format!(
            "It has {games} {}: move or uninstall {} first.",
            if games == 1 { "game" } else { "games" },
            if games == 1 { "it" } else { "them" }
        ));
    }
    if prefs.install_to.as_deref().map(Path::new) == Some(&folder) {
        prefs.install_to = None;
    }
    prefs.save().map_err(|e| format!("not saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_gets_a_ludrift_folder_of_its_own() {
        let d = tempfile::tempdir().unwrap();
        let p = |s: &str| d.path().join(s);
        std::fs::create_dir_all(p("drive/Photos")).unwrap();
        std::fs::create_dir_all(p("empty")).unwrap();
        std::fs::create_dir_all(p("Ludrift/x")).unwrap();
        std::fs::create_dir_all(p("old/PC_Games")).unwrap();
        assert_eq!(library_in(&p("drive")), p("drive/Ludrift"));
        assert_eq!(library_in(&p("empty")), p("empty"));
        assert_eq!(library_in(&p("Ludrift")), p("Ludrift"));
        assert_eq!(library_in(&p("old")), p("old"));
    }

    #[test]
    fn windows_drives_are_refused() {
        assert!(unfit("ntfs3").is_some() && unfit("exfat").is_some());
        assert!(unfit("btrfs").is_none() && unfit("ext4").is_none());
    }

    #[test]
    fn the_space_of_a_folder_not_made_yet_is_its_drives() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(nearest(&d.path().join("a/b")), d.path());
    }
}
