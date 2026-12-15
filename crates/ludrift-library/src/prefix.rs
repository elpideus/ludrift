//! Wine prefix tools (SPEC.md section 10): where a game's prefix is and how big, running a program
//! or winetricks inside it, backing it up and restoring it, resetting it (saves kept), deleting it. A Windows game outside Steam has its prefix in
//! `<main folder>/Prefixes`; a Steam game's is Steam's own (`compatdata/<app id>/pfx`).

use crate::model::GameInfo;
use crate::umu;
use ludrift_core::{Context, LaunchCommand};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Whose prefix it is: Ludrift's (through umu), or a store's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    Ludrift,
    Steam,
}

#[derive(Debug, Serialize)]
pub struct Prefix {
    pub game: String,
    pub path: PathBuf,
    pub owner: Owner,
    pub exists: bool,
    pub size_bytes: u64,
}

/// A game's prefix: Steam's for a Steam copy, else Ludrift's.
pub fn locate(info: &GameInfo) -> Prefix {
    let name = info.summary.name.clone();
    let steam = info
        .copies
        .iter()
        .find(|c| c.store == "steam" && c.installed)
        .and_then(|c| {
            // <library>/steamapps/common/<Game> → <library>/steamapps/compatdata/<id>/pfx
            let dir = c.install_dir.clone()?;
            Some(
                dir.parent()?
                    .parent()?
                    .join("compatdata")
                    .join(&c.store_id)
                    .join("pfx"),
            )
        });
    let (path, owner) = match steam {
        Some(p) => (p, Owner::Steam),
        None => (umu::prefix_dir(&name), Owner::Ludrift),
    };
    Prefix {
        game: name,
        exists: path.is_dir(),
        size_bytes: if path.is_dir() { dir_size(&path) } else { 0 },
        path,
        owner,
    }
}

/// The bytes a folder takes, without following links (Proton links many files to the runtime).
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(meta) = e.path().symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(e.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    total
}

/// Ludrift's own prefixes only: the tools below don't touch a store's.
fn own(p: &Prefix) -> Result<(), String> {
    match p.owner {
        Owner::Ludrift => Ok(()),
        Owner::Steam => Err(format!(
            "{}'s prefix belongs to Steam. Use protontricks for it.",
            p.game
        )),
    }
}

/// The command that runs a program (or umu's `winetricks`) inside a game's prefix.
pub fn command(
    cx: &Context,
    info: &GameInfo,
    program: &str,
    args: &[String],
) -> Result<LaunchCommand, String> {
    let p = locate(info);
    own(&p)?;
    // the game's own Proton build, as its launches use
    let copy = info.copies.iter().find(|c| c.store != "steam");
    let runtime = copy.and_then(|c| crate::launch::chosen_runtime(cx, c, &info.summary.name));
    let mut env = umu::env_for(cx, &info.summary.name, runtime.as_deref());
    if let Some(c) = copy
        && let Err(e) = umu::ready(cx, c, &info.summary.name, &env, &|| false)
    {
        eprintln!("ludrift: {}'s prefix: {e}", info.summary.name);
    }
    let umu = umu::umu(cx, env.get("PROTONPATH").map(String::as_str))?;
    env.extend(umu.env);
    // what winetricks downloads is kept for the next game
    let downloads = ludrift_core::dirs::cache().join("winetricks");
    env.insert("W_CACHE".into(), downloads.display().to_string());
    let mut cmd = LaunchCommand::new(umu.program);
    cmd.args.push(program.to_string());
    cmd.args.extend(args.iter().cloned());
    cmd.env = env;
    cmd.working_dir = Path::new(program).parent().map(Path::to_path_buf);
    Ok(cmd)
}

/// Deletes a game's prefix (and with it, saves kept there).
pub fn delete(info: &GameInfo) -> Result<PathBuf, String> {
    let p = locate(info);
    own(&p)?;
    if !p.exists {
        return Err(format!("{} has no prefix.", p.game));
    }
    std::fs::remove_dir_all(&p.path).map_err(|e| format!("{}: {e}", p.path.display()))?;
    Ok(p.path)
}

// ------------------------------------------------------------------------------------------ backups

/// A backup of a prefix.
#[derive(Debug, Serialize)]
pub struct Backup {
    pub file: PathBuf,
    pub size_bytes: u64,
    /// When it was made (Unix seconds).
    pub made: u64,
}

/// What is archived: Ludrift's prefix folder, or Steam's `compatdata/<id>` (its prefix and what
/// Proton keeps beside it).
fn root_of(p: &Prefix) -> PathBuf {
    match p.owner {
        Owner::Ludrift => p.path.clone(),
        Owner::Steam => p
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| p.path.clone()),
    }
}

/// Where a game's prefix backups go: `<main folder>/Backups/Prefixes/<its folder>`.
pub fn backups_dir(p: &Prefix) -> PathBuf {
    let name = match p.owner {
        Owner::Ludrift => umu::folder_name(&p.game),
        Owner::Steam => format!(
            "{}-steam-{}",
            umu::folder_name(&p.game),
            root_of(p).file_name().unwrap_or_default().to_string_lossy()
        ),
    };
    ludrift_core::prefs::Prefs::load()
        .folder()
        .join("Backups/Prefixes")
        .join(name)
}

/// A file name for now, in local time: `2026-12-15 01.45.09`.
fn stamp(secs: u64) -> String {
    // SAFETY: localtime_r only fills the struct it's given
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = secs as libc::time_t;
        libc::localtime_r(&t, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Not while the game runs: it writes there.
fn not_running(info: &GameInfo) -> Result<(), String> {
    if ludrift_core::playing::sessions()
        .iter()
        .any(|s| s.game == Some(info.summary.id))
    {
        return Err(format!("{} is running: close it first.", info.summary.name));
    }
    Ok(())
}

/// The backups kept of each game's prefix: older ones go when a new one is made.
const KEPT: usize = 5;

/// Archives a prefix folder into `dir` (zstd when it's there, else gzip). Only the newest [`KEPT`]
/// backups stay.
fn archive(root: &Path, dir: &Path) -> Result<Backup, String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(dir).map_err(|e| told(dir, e))?;
    let zstd = which("zstd");
    let name = |at: u64| format!("{}.tar.{}", stamp(at), if zstd { "zst" } else { "gz" });
    // two in the same second: the second one is named a second later, so names stay in order
    let mut made = now();
    while dir.join(name(made)).exists() {
        made += 1;
    }
    let file = dir.join(name(made));
    let part = file.with_extension("part");
    let (parent, name) = (
        root.parent().ok_or("no folder around it")?,
        root.file_name().ok_or("no folder name")?,
    );
    let status = std::process::Command::new("tar")
        .arg("--create")
        .arg("--file")
        .arg(&part)
        .args(if zstd {
            vec!["--use-compress-program", "zstd -T0 -3"]
        } else {
            vec!["--gzip"]
        })
        .arg("-C")
        .arg(parent)
        .arg(name)
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "tar couldn't archive {} ({status}).",
            root.display()
        ));
    }
    std::fs::rename(&part, &file).map_err(|e| told(&file, e))?;
    for old in in_dir(dir).into_iter().skip(KEPT) {
        let _ = std::fs::remove_file(old.file);
    }
    Ok(Backup {
        size_bytes: std::fs::metadata(&file).map_or(0, |m| m.len()),
        file,
        made,
    })
}

fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

/// Backs up a game's prefix (Ludrift's or its Steam's).
pub fn backup(info: &GameInfo) -> Result<Backup, String> {
    let p = locate(info);
    if !p.exists {
        return Err(format!("{} has no prefix.", p.game));
    }
    not_running(info)?;
    archive(&root_of(&p), &backups_dir(&p))
}

/// A game's prefix backups, newest first.
pub fn backups(info: &GameInfo) -> Vec<Backup> {
    in_dir(&backups_dir(&locate(info)))
}

/// The backups in a folder, newest first (their names tell the time).
fn in_dir(dir: &Path) -> Vec<Backup> {
    let mut out: Vec<Backup> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| {
            let n = f.to_string_lossy();
            n.ends_with(".tar.zst") || n.ends_with(".tar.gz")
        })
        .map(|file| {
            let meta = std::fs::metadata(&file).ok();
            Backup {
                size_bytes: meta.as_ref().map_or(0, |m| m.len()),
                made: meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs()),
                file,
            }
        })
        .collect();
    out.sort_by(|a, b| b.file.cmp(&a.file));
    out
}

/// Puts a backup back in the prefix's place. What was there is backed up first. Gives that backup.
pub fn restore(info: &GameInfo, file: &Path) -> Result<Option<Backup>, String> {
    let p = locate(info);
    let dir = backups_dir(&p);
    if file.parent() != Some(dir.as_path()) || !file.is_file() {
        return Err(format!(
            "{} isn't one of {}'s backups.",
            file.display(),
            p.game
        ));
    }
    not_running(info)?;
    let root = root_of(&p);
    let parent = root.parent().ok_or("no folder around it")?.to_path_buf();
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    // unpacked beside it first: a broken archive changes nothing
    let unpacked = parent.join(format!(
        ".{}.restoring",
        root.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked).map_err(|e| told(&unpacked, e))?;
    let zstd = file.to_string_lossy().ends_with(".zst");
    let status = std::process::Command::new("tar")
        .arg("--extract")
        .arg("--file")
        .arg(file)
        .args(if zstd {
            vec!["--use-compress-program", "zstd -d"]
        } else {
            vec!["--gzip"]
        })
        .arg("-C")
        .arg(&unpacked)
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?;
    let inside = unpacked.join(root.file_name().unwrap_or_default());
    if !status.success() || !inside.is_dir() {
        let _ = std::fs::remove_dir_all(&unpacked);
        return Err(format!("{} didn't unpack.", file.display()));
    }
    let before = match p.exists {
        true => Some(archive(&root, &dir)?),
        false => None,
    };
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| told(&root, e))?;
    }
    std::fs::rename(&inside, &root).map_err(|e| told(&root, e))?;
    let _ = std::fs::remove_dir_all(&unpacked);
    Ok(before)
}

/// Makes a Ludrift prefix new (from the prepared one of its Proton build), keeping the user's folder
/// (saves, settings of the game). What was there is backed up first. Gives that backup.
pub fn reset(cx: &Context, info: &GameInfo) -> Result<Backup, String> {
    let p = locate(info);
    own(&p)?;
    if !p.exists {
        return Err(format!("{} has no prefix.", p.game));
    }
    not_running(info)?;
    let before = archive(&p.path, &backups_dir(&p))?;
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let old = p.path.with_file_name(format!(
        ".{}.old",
        p.path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(&p.path, &old).map_err(|e| told(&p.path, e))?;
    let copy = info.copies.iter().find(|c| c.store != "steam");
    let runtime = copy.and_then(|c| crate::launch::chosen_runtime(cx, c, &info.summary.name));
    let env = umu::env_for(cx, &info.summary.name, runtime.as_deref());
    let made = match copy {
        Some(c) => umu::ready(cx, c, &info.summary.name, &env, &|| false),
        None => Err("it has no copy to start".into()),
    };
    if let Err(e) = made {
        // as it was
        let _ = std::fs::remove_dir_all(&p.path);
        let _ = std::fs::rename(&old, &p.path);
        return Err(format!("{}'s prefix wasn't made new: {e}", p.game));
    }
    // the user's folder comes back
    let users = Path::new("drive_c/users/steamuser");
    let (from, to) = (old.join(users), p.path.join(users));
    if from.is_dir() {
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&from, &to).map_err(|e| told(&to, e))?;
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_count_files_not_links() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("drive_c/windows")).unwrap();
        std::fs::write(d.path().join("drive_c/windows/a.dll"), vec![0u8; 1000]).unwrap();
        std::os::unix::fs::symlink(
            d.path().join("drive_c/windows/a.dll"),
            d.path().join("drive_c/link.dll"),
        )
        .unwrap();
        assert_eq!(dir_size(d.path()), 1000);
    }

    #[test]
    fn a_prefix_is_archived_and_put_back_whole() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Prefixes/Doom");
        let save = root.join("drive_c/users/steamuser/Saved Games/doom.sav");
        std::fs::create_dir_all(save.parent().unwrap()).unwrap();
        std::fs::write(&save, b"level 3").unwrap();
        std::os::unix::fs::symlink(".", root.join("pfx")).unwrap();
        let dir = d.path().join("Backups/Prefixes/Doom");
        let b = archive(&root, &dir).unwrap();
        assert!(b.size_bytes > 0 && b.file.starts_with(&dir));
        let name = b.file.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.ends_with(".tar.zst") || name.ends_with(".tar.gz"),
            "{name}"
        );
        assert_eq!(name.find(".tar"), Some("2026-12-15 01.45.09".len()));
        // only the newest few stay
        for n in 0..7 {
            std::fs::write(dir.join(format!("2000-01-0{n} 00.00.00.tar.gz")), b"x").unwrap();
        }
        let again = archive(&root, &dir).unwrap();
        let left = in_dir(&dir);
        assert_eq!(left.len(), KEPT);
        assert_eq!(left[0].file, again.file);
        assert_eq!(left[1].file, b.file);
        // the game breaks its prefix
        std::fs::write(&save, b"broken").unwrap();
        std::fs::write(root.join("junk.reg"), b"x").unwrap();
        let p = Prefix {
            game: "Doom".into(),
            path: root.clone(),
            owner: Owner::Ludrift,
            exists: true,
            size_bytes: 0,
        };
        assert_eq!(root_of(&p), root);
        // restore's own steps, without a library around it
        let unpacked = d.path().join("Prefixes/.Doom.restoring");
        std::fs::create_dir_all(&unpacked).unwrap();
        let zstd = name.ends_with(".zst");
        let ok = std::process::Command::new("tar")
            .arg("--extract")
            .arg("--file")
            .arg(&b.file)
            .args(if zstd {
                vec!["--use-compress-program", "zstd -d"]
            } else {
                vec!["--gzip"]
            })
            .arg("-C")
            .arg(&unpacked)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let back = unpacked.join("Doom/drive_c/users/steamuser/Saved Games/doom.sav");
        assert_eq!(std::fs::read(back).unwrap(), b"level 3");
        assert_eq!(
            std::fs::read_link(unpacked.join("Doom/pfx")).unwrap(),
            Path::new(".")
        );
        assert!(!unpacked.join("Doom/junk.reg").exists());
    }

    #[test]
    fn backup_names_tell_the_time() {
        let s = stamp(0);
        assert_eq!(s.len(), "1970-01-01 00.00.00".len());
        assert!(s.starts_with("1970-01-01") || s.starts_with("1969-12-31"));
    }
}
