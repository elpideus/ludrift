//! Ludrift's libraries in its Steam. The main one is Steam's own folder (its `steamapps` is a link
//! to `PC_Games/Steam/steamapps`); one on another drive is a Steam library in its `PC_Games/Steam`.
//! Games there keep their Proton prefixes in the main library: an unplugged drive takes no saves
//! along.
//!
//! Everything here happens while Steam is closed: it reads its libraries when it starts.

use crate::instance::Instance;
use ludrift_core::Progress;
use ludrift_core::files::{self, Moved};
use ludrift_core::prefs::Prefs;
use ludrift_steam::Vdf;
use std::fs;
use std::path::{Path, PathBuf};

/// Where a library keeps its Steam games.
fn steam_dir(library: &Path) -> PathBuf {
    library.join("PC_Games/Steam")
}

/// The folder Steam knows a library by: its own for the main one.
pub fn folder_of(steam: &Instance, library: &Path) -> PathBuf {
    if library == Prefs::load().folder() {
        steam.root()
    } else {
        steam_dir(library)
    }
}

/// Makes Steam's libraries Ludrift's: those of the preferences, no other.
pub fn sync(steam: &Instance) -> Result<(), String> {
    let all = Prefs::load().library_folders();
    let main = steam_dir(&all[0]);
    steam.ensure_games_folder(&main)?;
    for library in &all[1..] {
        // never made where a drive isn't connected
        if library.is_dir() {
            prepare(&steam_dir(library), &main)?;
        }
    }
    let others: Vec<PathBuf> = all[1..].iter().map(|l| steam_dir(l)).collect();
    steam.set_libraries(&others)
}

/// Makes a library's folders, its prefixes a link to the main one's. A prefix folder of its own
/// (from a Steam the user moved in) stays. Never for the main one itself.
pub fn prepare(dir: &Path, main: &Path) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let apps = dir.join("steamapps");
    fs::create_dir_all(&apps).map_err(|e| told(&apps, e))?;
    let (link, prefixes) = (apps.join("compatdata"), main.join("steamapps/compatdata"));
    fs::create_dir_all(&prefixes).map_err(|e| told(&prefixes, e))?;
    if link.is_symlink() && fs::read_link(&link).is_ok_and(|to| to != prefixes) {
        // the main folder is somewhere else now
        fs::remove_file(&link).map_err(|e| told(&link, e))?;
    }
    if fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink(&prefixes, &link).map_err(|e| told(&link, e))?;
    }
    Ok(())
}

/// The `steamapps` an installed game (or one being installed) is in.
pub fn apps_of(root: &Path, app: u64) -> Option<PathBuf> {
    ludrift_steam::libraries(root)
        .into_iter()
        .map(|l| l.join("steamapps"))
        .find(|a| a.join(manifest(app)).is_file())
}

fn manifest(app: u64) -> String {
    format!("appmanifest_{app}.acf")
}

/// A game's name and folder name, from its manifest.
pub(crate) fn named(apps: &Path, app: u64) -> Result<(String, String), String> {
    let text = fs::read_to_string(apps.join(manifest(app)))
        .map_err(|_| format!("Steam game {app} isn't installed."))?;
    let v = Vdf::parse(&text);
    let field = |k: &str| {
        v.path(&["AppState", k])
            .and_then(Vdf::str)
            .unwrap_or("")
            .to_string()
    };
    let (name, dir) = (field("name"), field("installdir"));
    // only a plain folder name inside steamapps/common
    if dir.is_empty() || dir == "." || dir == ".." || dir.contains('/') {
        return Err(format!("{name}: its manifest names no folder."));
    }
    Ok((name, dir))
}

/// Removes an installed game: its folder, its workshop files and Steam's record of it. Saves in its
/// Proton prefix (`compatdata`) and the cloud stay.
pub fn remove_game(root: &Path, app: u64) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let apps = apps_of(root, app).ok_or_else(|| format!("Steam game {app} isn't installed."))?;
    let folder = apps.join("common").join(named(&apps, app)?.1);
    if folder.exists() {
        fs::remove_dir_all(&folder).map_err(|e| told(&folder, e))?;
    }
    let id = app.to_string();
    for rest in ["shadercache", "workshop/content"] {
        let _ = fs::remove_dir_all(apps.join(rest).join(&id));
    }
    remove_download(&apps, app);
    let _ = fs::remove_file(workshop(&apps, app));
    let file = apps.join(manifest(app));
    fs::remove_file(&file).map_err(|e| told(&file, e))
}

/// Deletes what Steam downloaded of a game and didn't put in place yet, with its record of which
/// pieces are there: a record that stays makes the next install leave them out, and fail at the end.
pub(crate) fn remove_download(apps: &Path, app: u64) {
    let downloading = apps.join("downloading");
    let _ = fs::remove_dir_all(downloading.join(app.to_string()));
    // one for each depot: state_<app>_<depot>.patch
    let ours = format!("state_{app}_");
    for e in fs::read_dir(downloading).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&ours) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Before a first install into `apps`: a record of pieces that aren't there (Ludrift before 0.3.3 left
/// it when it deleted them) goes.
pub fn forget_lost_download(apps: &Path, app: u64) {
    let there = apps.join("downloading").join(app.to_string());
    if files::size(&there).unwrap_or(0) == 0 {
        remove_download(apps, app);
    }
}

/// Steam's record of a game's workshop files.
fn workshop(apps: &Path, app: u64) -> PathBuf {
    apps.join(format!("workshop/appworkshop_{app}.acf"))
}

/// Puts an installed game into another library: its folder, its workshop files, a prefix the old
/// library kept itself, then Steam's record of it. The originals go last; failed or stopped, all is
/// as it was. Its shaders aren't taken along: Steam makes them again.
pub fn move_game(from: &Path, to: &Path, app: u64, progress: &Progress) -> Result<(), String> {
    let (name, dir) = named(from, app)?;
    let id = app.to_string();
    // Steam leaves empty folders there after a check
    let downloading = from.join("downloading").join(&id);
    if files::size(&downloading).is_ok_and(|s| s > 0) {
        return Err(format!(
            "{name} has an unfinished download: update it first."
        ));
    }
    if to.join(manifest(app)).exists() {
        return Err(format!("{name} is already there."));
    }
    let mut parts = vec![(from.join("common").join(&dir), to.join("common").join(&dir))];
    let items = format!("workshop/content/{id}");
    if from.join(&items).is_dir() {
        parts.push((from.join(&items), to.join(&items)));
    }
    let prefixes = |apps: &Path| {
        let p = apps.join("compatdata");
        fs::canonicalize(&p).unwrap_or(p).join(&id)
    };
    let (prefix, new_prefix) = (prefixes(from), prefixes(to));
    if prefix != new_prefix && prefix.is_dir() {
        // the prefix the game uses now takes the place of one left from an earlier install
        set_aside(&new_prefix)?;
        parts.push((prefix, new_prefix));
    }
    let sizes: Vec<u64> = parts
        .iter()
        .map(|(p, _)| files::size(p))
        .collect::<Result<_, _>>()?;
    let (all, mut before) = (sizes.iter().sum::<u64>(), 0);
    let mut moved: Vec<Moved> = Vec::new();
    let mut result = Ok(());
    for ((a, b), size) in parts.iter().zip(&sizes) {
        let at = |done: u64, _| progress.at(before + done, all);
        match files::move_folder(a, b, &Progress::new(&at, &|| progress.stopped())) {
            Ok(m) => moved.push(m),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
        before += size;
    }
    let result = result.and_then(|()| {
        if workshop(from, app).is_file() {
            copy_file(&workshop(from, app), &workshop(to, app))?;
        }
        copy_file(&from.join(manifest(app)), &to.join(manifest(app)))
    });
    if let Err(e) = result {
        let _ = fs::remove_file(to.join(manifest(app)));
        let _ = fs::remove_file(workshop(to, app));
        for m in moved.into_iter().rev() {
            m.undo()?;
        }
        return Err(e);
    }
    let old = from.join(manifest(app));
    fs::remove_file(&old).map_err(|e| format!("{}: {e}", old.display()))?;
    let _ = fs::remove_file(workshop(from, app));
    let _ = fs::remove_dir_all(from.join("shadercache").join(&id));
    remove_download(from, app);
    moved.into_iter().try_for_each(Moved::finish)
}

/// Renames a folder that's in the way: `<name>.old`, `<name>.old2`…
fn set_aside(folder: &Path) -> Result<(), String> {
    if !folder.exists() {
        return Ok(());
    }
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let free = (1..)
        .map(|n| match n {
            1 => folder.with_file_name(format!("{name}.old")),
            n => folder.with_file_name(format!("{name}.old{n}")),
        })
        .find(|p| !p.exists())
        .expect("a free name");
    fs::rename(folder, &free).map_err(|e| format!("{}: {e}", folder.display()))
}

/// Copies a small file, whole or not at all.
fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
    }
    let tmp = to.with_extension("acf.ludrift-tmp");
    fs::copy(from, &tmp).map_err(|e| told(&tmp, e))?;
    fs::rename(&tmp, to).map_err(|e| told(to, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: u64 = 268910;

    fn installed(apps: &Path) {
        let game = apps.join("common/Cuphead");
        fs::create_dir_all(game.join("Cuphead_Data")).unwrap();
        fs::write(game.join("Cuphead.exe"), "MZ").unwrap();
        fs::create_dir_all(apps.join("shadercache/268910")).unwrap();
        fs::create_dir_all(apps.join("workshop/content/268910/1")).unwrap();
        fs::write(apps.join("workshop/appworkshop_268910.acf"), "w").unwrap();
        fs::write(
            apps.join(manifest(APP)),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"268910\"\n\t\"name\"\t\t\"Cuphead\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Cuphead\"\n}\n",
        )
        .unwrap();
    }

    fn quiet() -> Progress<'static> {
        Progress::new(&|_, _| (), &|| false)
    }

    #[test]
    fn a_library_keeps_its_prefixes_in_the_main_one() {
        let d = tempfile::tempdir().unwrap();
        let (main, other) = (d.path().join("main"), d.path().join("other"));
        prepare(&other, &main).unwrap();
        prepare(&other, &main).unwrap();
        let link = other.join("steamapps/compatdata");
        assert_eq!(
            fs::read_link(&link).unwrap(),
            main.join("steamapps/compatdata")
        );
        // the main folder moved: the link follows
        let elsewhere = d.path().join("elsewhere");
        prepare(&other, &elsewhere).unwrap();
        assert_eq!(
            fs::read_link(&link).unwrap(),
            elsewhere.join("steamapps/compatdata")
        );
        // prefixes of its own stay
        let moved_in = d.path().join("moved-in");
        fs::create_dir_all(moved_in.join("steamapps/compatdata/1")).unwrap();
        prepare(&moved_in, &main).unwrap();
        assert!(moved_in.join("steamapps/compatdata/1").is_dir());
    }

    #[test]
    fn a_game_moves_with_everything_it_needs() {
        let d = tempfile::tempdir().unwrap();
        let (main, other) = (d.path().join("main"), d.path().join("other"));
        prepare(&other, &main).unwrap();
        let (from, to) = (main.join("steamapps"), other.join("steamapps"));
        installed(&from);
        fs::create_dir_all(from.join("compatdata/268910/pfx")).unwrap();
        fs::create_dir_all(from.join("downloading/268910/empty")).unwrap();
        move_game(&from, &to, APP, &quiet()).unwrap();
        assert!(to.join("common/Cuphead/Cuphead.exe").is_file());
        assert!(to.join("workshop/content/268910/1").is_dir());
        assert!(to.join("workshop/appworkshop_268910.acf").is_file());
        assert!(to.join(manifest(APP)).is_file());
        // its prefix is where it was, and seen from there too
        assert!(from.join("compatdata/268910/pfx").is_dir());
        assert!(to.join("compatdata/268910/pfx").is_dir());
        for gone in [
            "common/Cuphead",
            "workshop/content/268910",
            "workshop/appworkshop_268910.acf",
            "shadercache/268910",
            "downloading/268910",
            "appmanifest_268910.acf",
        ] {
            assert!(!from.join(gone).exists(), "{gone}");
        }
        // back again
        move_game(&to, &from, APP, &quiet()).unwrap();
        assert!(
            from.join("common/Cuphead/Cuphead.exe").is_file() && !to.join(manifest(APP)).exists()
        );
    }

    #[test]
    fn a_library_with_prefixes_of_its_own_gives_the_games_along() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("moved-in"), d.path().join("main"));
        installed(&from);
        fs::create_dir_all(from.join("compatdata/268910/pfx/new")).unwrap();
        fs::create_dir_all(to.join("compatdata/268910/pfx/old")).unwrap();
        move_game(&from, &to, APP, &quiet()).unwrap();
        assert!(to.join("compatdata/268910/pfx/new").is_dir());
        assert!(to.join("compatdata/268910.old/pfx/old").is_dir());
        assert!(!from.join("compatdata/268910").exists());
    }

    #[test]
    fn a_move_that_fails_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("a"), d.path().join("b"));
        installed(&from);
        // something else's workshop files are in the way
        fs::create_dir_all(to.join("workshop/content/268910")).unwrap();
        assert!(move_game(&from, &to, APP, &quiet()).is_err());
        assert!(from.join("common/Cuphead/Cuphead.exe").is_file());
        assert!(from.join(manifest(APP)).is_file());
        assert!(!to.join("common/Cuphead").exists() && !to.join(manifest(APP)).exists());
        // and not while a download is half done
        fs::create_dir_all(from.join("downloading/268910")).unwrap();
        fs::write(from.join("downloading/268910/part"), "half").unwrap();
        assert!(
            move_game(&from, &d.path().join("c"), APP, &quiet())
                .unwrap_err()
                .contains("unfinished")
        );
    }

    #[test]
    fn a_game_is_removed_from_the_library_its_in() {
        let d = tempfile::tempdir().unwrap();
        let (root, other) = (d.path().join("root"), d.path().join("other"));
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            crate::instance::with_libraries("", &root, std::slice::from_ref(&other)),
        )
        .unwrap();
        installed(&other.join("steamapps"));
        let downloading = other.join("steamapps/downloading");
        fs::create_dir_all(downloading.join("268910")).unwrap();
        for record in ["state_268910_268911.patch", "state_2689_2690.patch"] {
            fs::write(downloading.join(record), "pieces").unwrap();
        }
        assert_eq!(apps_of(&root, APP), Some(other.join("steamapps")));
        remove_game(&root, APP).unwrap();
        // what was downloaded goes with Steam's record of it; another game's stays
        assert!(!downloading.join("268910").exists());
        assert!(!downloading.join("state_268910_268911.patch").exists());
        assert!(downloading.join("state_2689_2690.patch").exists());
        assert!(!other.join("steamapps/common/Cuphead").exists());
        assert!(!other.join("steamapps/workshop/content/268910").exists());
        assert!(apps_of(&root, APP).is_none() && remove_game(&root, APP).is_err());
    }

    #[test]
    fn a_record_of_pieces_that_are_gone_is_forgotten() {
        let d = tempfile::tempdir().unwrap();
        let downloading = d.path().join("downloading");
        let record = downloading.join("state_268910_268911.patch");
        fs::create_dir_all(downloading.join("268910")).unwrap();
        fs::write(&record, "pieces").unwrap();
        // they're there: Steam goes on from them
        fs::write(downloading.join("268910/part"), "half").unwrap();
        forget_lost_download(d.path(), APP);
        assert!(record.exists() && downloading.join("268910/part").exists());
        fs::remove_file(downloading.join("268910/part")).unwrap();
        forget_lost_download(d.path(), APP);
        assert!(!record.exists());
        forget_lost_download(&d.path().join("none"), APP);
    }
}
