//! Wine prefix tools (SPEC.md section 10): where a game's prefix is and how big, running a program
//! or winetricks inside it, backing it up and restoring it, resetting it (saves kept), deleting it. A Windows game outside Steam has its prefix in
//! `<main folder>/Prefixes`; a Steam game's is Steam's own (`compatdata/<app id>/pfx`).

use crate::model::GameInfo;
use crate::umu;
use ludrift_core::{Context, LaunchCommand};
use ludrift_installers::links;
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
    /// None: not measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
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
        size_bytes: None,
        path,
        owner,
    }
}

/// The same with its size: every file in it is looked at.
pub fn measured(info: &GameInfo) -> Prefix {
    let p = locate(info);
    Prefix {
        size_bytes: Some(if p.exists { dir_size(&p.path) } else { 0 }),
        ..p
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
    let copy = crate::launch::own_copy(info);
    let runtime = copy.and_then(|c| crate::launch::runtime_for(cx, c, &info.summary.name));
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

/// Deletes a game's prefix (and with it, saves kept there). Not one another game uses too.
pub fn delete(conn: &rusqlite::Connection, info: &GameInfo) -> Result<PathBuf, String> {
    let name = &info.summary.name;
    // Ludrift's own, also when a Steam copy is installed beside
    if info.copies.iter().all(|c| c.store == "steam") {
        own(&locate(info))?;
    }
    let path = umu::prefix_dir(name);
    if !path.is_dir() {
        return Err(format!("{name} has no prefix."));
    }
    not_running(info)?;
    crate::care::busy(info.summary.id, name)?;
    let others = crate::shared::others(conn, info.summary.id, &path)?;
    if !others.is_empty() {
        return Err(format!(
            "{name}'s prefix stays: {} uses it too.",
            others.join(", ")
        ));
    }
    if !crate::runs::marked(&format!("WINEPREFIX={}", path.display())).is_empty() {
        return Err(format!(
            "{name}'s prefix stays: a program is still running in it."
        ));
    }
    std::fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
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
/// backups stay, and `keep` (the one being put back).
fn archive(root: &Path, dir: &Path, keep: Option<&Path>) -> Result<Backup, String> {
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
        if Some(old.file.as_path()) != keep {
            let _ = std::fs::remove_file(old.file);
        }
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
    archive(&root_of(&p), &backups_dir(&p), None)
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

/// Deletes one of a game's backups.
pub fn delete_backup(info: &GameInfo, file: &Path) -> Result<(), String> {
    remove_from(&backups_dir(&locate(info)), file)
}

/// Deletes a backup in `dir`: only one that's listed there.
fn remove_from(dir: &Path, file: &Path) -> Result<(), String> {
    if !in_dir(dir).iter().any(|b| b.file == file) {
        return Err(format!("{} isn't one of its backups.", file.display()));
    }
    std::fs::remove_file(file).map_err(|e| format!("{}: {e}", file.display()))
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
        true => Some(archive(&root, &dir, Some(file))?),
        false => None,
    };
    if root.exists() {
        std::fs::remove_dir_all(&root).map_err(|e| told(&root, e))?;
    }
    std::fs::rename(&inside, &root).map_err(|e| told(&root, e))?;
    let _ = std::fs::remove_dir_all(&unpacked);
    Ok(before)
}

/// Makes a Ludrift prefix new (from the prepared one of its Proton build), keeping what's the
/// user's and the game's ([`bring_back`]). What was there is backed up first. Gives that backup.
pub fn reset(cx: &Context, info: &GameInfo) -> Result<Backup, String> {
    let p = locate(info);
    own(&p)?;
    if !p.exists {
        return Err(format!("{} has no prefix.", p.game));
    }
    not_running(info)?;
    let before = archive(&p.path, &backups_dir(&p), None)?;
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let old = beside(&p.path, "old");
    // one a reset cut short left: kept, under another name
    if old.exists() {
        let kept = beside(&p.path, &format!("old-{}", now()));
        std::fs::rename(&old, &kept).map_err(|e| told(&old, e))?;
    }
    std::fs::rename(&p.path, &old).map_err(|e| told(&p.path, e))?;
    let copy = crate::launch::own_copy(info);
    let runtime = copy.and_then(|c| crate::launch::runtime_for(cx, c, &info.summary.name));
    let env = umu::env_for(cx, &info.summary.name, runtime.as_deref());
    let made = match copy {
        Some(_) => umu::make_new(cx, &info.summary.name, &env),
        None => Err("it has no copy to start".into()),
    };
    if let Err(e) = made.and_then(|()| match p.path.join("system.reg").is_file() {
        true => Ok(()),
        false => Err("there's no Proton build to make it with".into()),
    }) {
        // as it was
        let _ = std::fs::remove_dir_all(&p.path);
        std::fs::rename(&old, &p.path).map_err(|e| told(&p.path, e))?;
        return Err(format!("{}'s prefix wasn't made new: {e}", p.game));
    }
    let own = info.own.is_some();
    bring_back(&old, &p.path, own).map_err(|e| {
        format!(
            "{}'s prefix was made new, but what was in it didn't all come back: {e}. It's in {}.",
            p.game,
            old.display()
        )
    })?;
    let _ = std::fs::remove_dir_all(&old);
    // what the store wants done once runs again in the new one (else at the next start)
    if let Some(c) = copy {
        let _ = umu::ready(cx, c, &info.summary.name, &env, &|| false);
    }
    Ok(before)
}

/// A hidden folder beside a prefix: `.<its name>.<what>`.
pub(crate) fn beside(prefix: &Path, what: &str) -> PathBuf {
    prefix.with_file_name(format!(
        ".{}.{what}",
        prefix.file_name().unwrap_or_default().to_string_lossy()
    ))
}

/// The parts of HKEY_CURRENT_USER that are Windows's and Wine's own: a new prefix's stay.
const SYSTEM_KEYS: [&str; 5] = ["Wine", "Microsoft", "Classes", "Policies", "Valve"];

/// Moves what's the user's and the games' from an old prefix into a new one: the users' folders
/// whole (saves, settings), what the new one hasn't in `ProgramData`, and the registry keys games
/// keep in HKEY_CURRENT_USER (Unity's saves, for one). For a game its own installer put there
/// (`installed`), also what that installer did: its folders on the drive, and its keys in
/// HKEY_LOCAL_MACHINE.
pub(crate) fn bring_back(old: &Path, new: &Path, installed: bool) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let users = Path::new("drive_c/users");
    let (from, to) = (old.join(users), new.join(users));
    if from.is_dir() {
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&from, &to).map_err(|e| told(&to, e))?;
    }
    let data = Path::new("drive_c/ProgramData");
    add_missing(&old.join(data), &new.join(data))?;
    let keys = |file: &str| {
        let (from, to) = (old.join(file), new.join(file));
        if let (Ok(was), Ok(is)) = (std::fs::read(&from), std::fs::read(&to)) {
            std::fs::write(&to, with_game_keys(&is, &was)).map_err(|e| told(&to, e))?;
        }
        Ok::<_, String>(())
    };
    keys("user.reg")?;
    if installed {
        keys("system.reg")?;
        let drive = Path::new("drive_c");
        for e in std::fs::read_dir(old.join(drive))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name();
            if name.eq_ignore_ascii_case("windows") {
                continue;
            }
            let (a, b) = (e.path(), new.join(drive).join(&name));
            if b.symlink_metadata().is_err() {
                std::fs::rename(&a, &b).map_err(|e| told(&b, e))?;
            } else {
                add_missing(&a, &b)?;
            }
        }
    }
    Ok(())
}

/// Moves into `to` what's in `from` that `to` hasn't, folder by folder.
fn add_missing(from: &Path, to: &Path) -> Result<(), String> {
    for e in std::fs::read_dir(from).into_iter().flatten().flatten() {
        let (a, b) = (e.path(), to.join(e.file_name()));
        let is_dir = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_dir());
        if b.symlink_metadata().is_err() {
            if let Some(dir) = b.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::rename(&a, &b).map_err(|e| format!("{}: {e}", b.display()))?;
        } else if is_dir(&a) && is_dir(&b) {
            add_missing(&a, &b)?;
        }
    }
    Ok(())
}

/// A registry file's sections (`[key] time` and its values), as bytes: Wine's files aren't always
/// UTF-8. The first is what comes before any key.
fn sections(text: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![0];
    let mut at = 0;
    for line in text.split_inclusive(|b| *b == b'\n') {
        if at > 0 && line.first() == Some(&b'[') {
            starts.push(at);
        }
        at += line.len();
    }
    starts.push(text.len());
    starts.windows(2).map(|w| &text[w[0]..w[1]]).collect()
}

/// A section's key, as the file writes it (`Software\\Unity\\Game`).
fn key_of(section: &[u8]) -> Option<&[u8]> {
    let line = section.split(|b| *b == b'\n').next()?;
    let end = line.iter().rposition(|b| *b == b']')?;
    (line.first() == Some(&b'[')).then(|| &line[1..end])
}

/// A game's own key: under `Software\\`, not Windows's or Wine's.
fn games_key(key: &[u8]) -> bool {
    let text = String::from_utf8_lossy(key).to_lowercase();
    let Some(rest) = text.strip_prefix("software\\\\") else {
        return false;
    };
    // the keys of 32-bit programs are in a branch of their own
    let first = rest
        .split("\\\\")
        .find(|k| *k != "wow6432node")
        .unwrap_or_default();
    !first.is_empty() && !SYSTEM_KEYS.iter().any(|k| k.to_lowercase() == first)
}

/// Takes out of a prefix's list of installed programs those whose uninstaller is gone, as after
/// Ludrift deleted a game's folder: its installer would take it for installed. Only with nothing
/// running there: Wine writes its own over it.
pub(crate) fn forget_gone(prefix: &Path) {
    for name in ["system.reg", "user.reg"] {
        let file = prefix.join(name);
        let Ok(was) = std::fs::read(&file) else {
            continue;
        };
        // what Windows keeps for itself, Microsoft's runtimes among it, isn't a game's
        let windows_own = ["windows", "ProgramData"].map(|d| prefix.join("drive_c").join(d));
        let kept = without_gone(&was, &|program| {
            links::unix_path(prefix, program).is_some_and(|p| {
                p.symlink_metadata().is_err() && !windows_own.iter().any(|d| p.starts_with(d))
            })
        });
        if kept.len() == was.len() {
            continue;
        }
        let new = prefix.join(format!(".{name}.new"));
        if let Err(e) = std::fs::write(&new, kept).and_then(|()| std::fs::rename(&new, &file)) {
            eprintln!("ludrift: {}: {e}", file.display());
            let _ = std::fs::remove_file(&new);
        }
    }
}

/// A registry file without the programs whose uninstaller `is_gone`.
fn without_gone(reg: &[u8], is_gone: &dyn Fn(&str) -> bool) -> Vec<u8> {
    let listed = |s: &[u8]| {
        let key = String::from_utf8_lossy(key_of(s)?).to_lowercase();
        let (_, name) = key.split_once("\\\\currentversion\\\\uninstall\\\\")?;
        (!name.contains("\\\\")).then(|| uninstaller(s))?
    };
    let kept = sections(reg)
        .into_iter()
        .filter(|s| !listed(s).is_some_and(|program| is_gone(&program)));
    kept.flatten().copied().collect()
}

/// The program that uninstalls one, from its section (`"UninstallString"="\"C:\\Game\\unins000.exe\""`).
/// None: Windows Installer does it, or it isn't told where it is.
fn uninstaller(section: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(section);
    let value = text.lines().find_map(|l| {
        let (name, value) = l.split_once('=')?;
        name.eq_ignore_ascii_case("\"UninstallString\"")
            .then_some(value)
    })?;
    let value = unescaped(value.split_once('"')?.1.rsplit_once('"')?.0);
    let program = match value.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => {
            let end = value.to_ascii_lowercase().find(".exe")? + ".exe".len();
            &value[..end]
        }
    };
    (program.chars().nth(1) == Some(':')).then(|| program.to_string())
}

/// A text of a registry file, as it is: `\\` and `\"` for those two, `\x` and up to four digits for
/// what isn't English.
fn unescaped(text: &str) -> String {
    let (mut out, mut rest) = (Vec::<u16>::new(), text.chars().peekable());
    while let Some(c) = rest.next() {
        let c = match c {
            '\\' => rest.next().unwrap_or(c),
            c => {
                out.extend(c.encode_utf16(&mut [0; 2]).iter());
                continue;
            }
        };
        if c != 'x' {
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        let mut code = 0;
        for _ in 0..4 {
            let Some(digit) = rest.peek().and_then(|d| d.to_digit(16)) else {
                break;
            };
            code = code * 16 + digit as u16;
            rest.next();
        }
        out.push(code);
    }
    String::from_utf16_lossy(&out)
}

/// A new prefix's `user.reg`, with the games' keys of the old one that it hasn't.
fn with_game_keys(new: &[u8], old: &[u8]) -> Vec<u8> {
    let has: Vec<&[u8]> = sections(new).into_iter().filter_map(key_of).collect();
    let mut out = new.to_vec();
    for section in sections(old) {
        let Some(key) = key_of(section) else {
            continue;
        };
        if games_key(key) && !has.contains(&key) {
            if !out.ends_with(b"\n\n") {
                out.extend_from_slice(if out.ends_with(b"\n") { b"\n" } else { b"\n\n" });
            }
            out.extend_from_slice(section);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_listed_backup_is_deleted() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Game");
        std::fs::create_dir_all(&dir).unwrap();
        let (backup, other) = (dir.join("2026-12-15 01.45.09.tar.zst"), dir.join("notes"));
        std::fs::write(&backup, "a").unwrap();
        std::fs::write(&other, "b").unwrap();
        std::fs::write(d.path().join("outside.tar.zst"), "c").unwrap();
        assert!(remove_from(&dir, &other).is_err());
        assert!(remove_from(&dir, &dir.join("../outside.tar.zst")).is_err());
        remove_from(&dir, &backup).unwrap();
        assert!(!backup.exists() && other.exists());
        assert!(d.path().join("outside.tar.zst").exists());
    }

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
    fn what_was_deleted_isnt_installed_any_more() {
        let d = tempfile::tempdir().unwrap();
        let prefix = d.path().join("prefix");
        let there = d.path().join("Caf\u{e9}/unins000.exe");
        std::fs::create_dir_all(prefix.join("drive_c/Tool")).unwrap();
        std::fs::write(prefix.join("drive_c/Tool/uninst.exe"), b"MZ").unwrap();
        std::fs::create_dir_all(there.parent().unwrap()).unwrap();
        std::fs::write(&there, b"MZ").unwrap();
        let list = r"Software\\Wow6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
        let entry = |key: &str, by: &str| {
            format!(
                "[{list}\\\\{key}] 1798032522\n#time=1dd92e1870c6432\n\"DisplayName\"=\"{key}\"\n\"UninstallString\"={by}\n\n"
            )
        };
        let path = |p: &str| p.replace('/', r"\\").replace('\u{e9}', r"\xe9");
        let root = path(&d.path().display().to_string());
        let gone = [
            entry(
                "Gone_is1",
                &format!(r#""\"Z:{root}\\Gone\\unins000.exe\"""#),
            ),
            entry("Bare", r#""C:\\Gone\\uninst.exe /S""#),
        ];
        let kept = [
            entry(
                "There_is1",
                &format!(r#""\"Z:{}\"""#, path(&there.display().to_string())),
            ),
            entry("Tool", r#"str(2):"C:\\tool\\uninst.exe /S""#),
            entry(
                "Runtime",
                r#""MsiExec.exe /X{0b5169e3-39da-4313-808e-1f9c0407f3bf}""#,
            ),
            entry(
                "Bundle",
                r#""\"C:\\ProgramData\\Package Cache\\{0b51}\\VC_redist.x86.exe\"  /uninstall""#,
            ),
            // the same words elsewhere are a game's own
            "[Software\\\\Game] 1\n\"UninstallString\"=\"C:\\\\Gone\\\\uninst.exe\"\n\n"
                .to_string(),
        ];
        let head =
            "WINE REGISTRY Version 2\n;; All keys relative to \\\\Machine\n\n#arch=win64\n\n";
        let [a, b] = &gone;
        let [w, x, y, y2, z] = &kept;
        let reg = prefix.join("system.reg");
        std::fs::write(&reg, [head, a, w, x, b, y, y2, z].concat()).unwrap();
        forget_gone(&prefix);
        let now = std::fs::read_to_string(&reg).unwrap();
        assert_eq!(now, [head, w, x, y, y2, z].concat());
        assert!(!prefix.join(".system.reg.new").exists());
        // a prefix that isn't made yet
        forget_gone(&d.path().join("nowhere"));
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
        let b = archive(&root, &dir, None).unwrap();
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
        let again = archive(&root, &dir, None).unwrap();
        let left = in_dir(&dir);
        assert_eq!(left.len(), KEPT);
        assert_eq!(left[0].file, again.file);
        assert_eq!(left[1].file, b.file);
        // the oldest one, being put back, stays
        let oldest = left[KEPT - 1].file.clone();
        archive(&root, &dir, Some(&oldest)).unwrap();
        assert!(oldest.exists());
        // the game breaks its prefix
        std::fs::write(&save, b"broken").unwrap();
        std::fs::write(root.join("junk.reg"), b"x").unwrap();
        let p = Prefix {
            game: "Doom".into(),
            path: root.clone(),
            owner: Owner::Ludrift,
            exists: true,
            size_bytes: None,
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
    fn a_new_prefix_gets_back_saves_wherever_games_keep_them() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("old"), d.path().join("new"));
        let put = |p: &Path, text: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put(
            &old.join("drive_c/users/steamuser/AppData/Roaming/Game/save"),
            b"1",
        );
        put(&old.join("drive_c/users/Public/Documents/Game/save"), b"2");
        put(&old.join("drive_c/ProgramData/Game/save"), b"3");
        put(&old.join("drive_c/ProgramData/Microsoft/fresh"), b"broken");
        put(&new.join("drive_c/users/steamuser/Desktop/x"), b"");
        put(&new.join("drive_c/ProgramData/Microsoft/fresh"), b"y");
        let header = b"WINE REGISTRY Version 2\n;; All keys relative to \\\\User\\\\S-1-5-21-0-0-0-1000\n\n#arch=win64\n";
        let unity = b"[Software\\\\Team Cherry\\\\Hollow Knight] 1700000000\n#time=1\n\"slot_h1\"=hex:01,\\\n  02\n\n";
        let wine = b"[Software\\\\Wine\\\\DllOverrides] 1700000000\n\"d3d9\"=\"native\"\n\n";
        put(
            &old.join("user.reg"),
            &[&header[..], b"\n", wine, unity].concat(),
        );
        let fresh = [&header[..], b"\n[Software\\\\Wine] 1\n\n"].concat();
        put(&new.join("user.reg"), &fresh);
        bring_back(&old, &new, false).unwrap();
        let read = |p: &str| std::fs::read(new.join(p)).ok();
        assert_eq!(
            read("drive_c/users/steamuser/AppData/Roaming/Game/save").as_deref(),
            Some(&b"1"[..])
        );
        assert_eq!(
            read("drive_c/users/Public/Documents/Game/save").as_deref(),
            Some(&b"2"[..])
        );
        assert_eq!(
            read("drive_c/ProgramData/Game/save").as_deref(),
            Some(&b"3"[..])
        );
        assert_eq!(
            read("drive_c/ProgramData/Microsoft/fresh").as_deref(),
            Some(&b"y"[..])
        );

        let reg = read("user.reg").unwrap();
        assert!(
            reg.starts_with(&fresh),
            "the new one's keys stay as they are"
        );
        assert!(reg.ends_with(unity), "the game's key came, with its values");
        assert!(
            !String::from_utf8_lossy(&reg).contains("d3d9"),
            "Wine's own keys stay new"
        );
    }

    #[test]
    fn a_game_its_installer_put_in_the_prefix_comes_along() {
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("old"), d.path().join("new"));
        let put = |p: PathBuf, text: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        for (prefix, text) in [(&old, b"old"), (&new, b"new")] {
            put(prefix.join("drive_c/windows/system32/a.dll"), text);
            put(prefix.join("drive_c/Program Files/IE/ie.exe"), text);
        }
        put(old.join("drive_c/Program Files/Doom/doom.exe"), b"game");
        put(old.join("drive_c/GOG Games/Quake/quake.exe"), b"game");
        std::os::unix::fs::symlink("/g/Doom", old.join("drive_c/GOG Games/Doom")).unwrap();
        let head = b"WINE REGISTRY Version 2\n\n";
        let ids = b"[Software\\\\Wow6432Node\\\\id\\\\Doom] 1\n\"path\"=\"C:\"\n\n";
        let windows = b"[Software\\\\Wow6432Node\\\\Microsoft\\\\Broken] 1\n\n";
        put(old.join("system.reg"), &[&head[..], windows, ids].concat());
        put(new.join("system.reg"), head);
        bring_back(&old, &new, true).unwrap();
        let read = |p: &str| std::fs::read(new.join("drive_c").join(p)).ok();
        assert_eq!(read("Program Files/Doom/doom.exe").unwrap(), b"game");
        assert_eq!(read("GOG Games/Quake/quake.exe").unwrap(), b"game");
        assert!(new.join("drive_c/GOG Games/Doom").is_symlink());
        assert_eq!(read("Program Files/IE/ie.exe").unwrap(), b"new");
        assert_eq!(read("windows/system32/a.dll").unwrap(), b"new");
        let reg = std::fs::read(new.join("system.reg")).unwrap();
        assert_eq!(reg, [&head[..], ids].concat());
    }

    #[test]
    fn backup_names_tell_the_time() {
        let s = stamp(0);
        assert_eq!(s.len(), "1970-01-01 00.00.00".len());
        assert!(s.starts_with("1970-01-01") || s.starts_with("1969-12-31"));
    }
}
