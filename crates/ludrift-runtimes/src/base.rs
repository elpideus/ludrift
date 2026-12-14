//! The Windows folder ("prefix") new games start from (SPEC.md section 10). One is prepared per
//! Proton build, with what games outside Steam expect to be there: the Visual C++ runtimes and
//! DirectX's extra parts (its shader and effects libraries, XAudio, XInput), installed with
//! Microsoft's own installers as Steam does for its games. Proton brings the fonts itself. A new
//! game's prefix is a copy of it, which takes no time and no room on btrfs, XFS and bcachefs.
//!
//! The prepared ones are in `<main folder>/Prefixes/.base`, one per build. The installers are kept in
//! Ludrift's cache (or taken from Ludrift's Steam, when it has them): nothing is downloaded twice.

use crate::umu;
use ludrift_core::prefs::Prefs;
use ludrift_core::{Context, Event, files, playing};
use std::fs::File;
use std::io::Read as _;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The folder of the prepared prefixes, in the one of the games' prefixes.
pub const FOLDER: &str = ".base";
/// In a prepared prefix: what it's made of ([`recipe`]).
const MARK: &str = ".ludrift-base";
/// Counted up when what goes in changes.
const CONTENTS: u32 = 1;

/// An installer, and where to get it.
struct Piece {
    /// Its place in the redistributables Ludrift's Steam keeps for its games.
    in_steam: &'static str,
    file: &'static str,
    url: &'static str,
    /// For a file that never changes: its size in bytes.
    size: Option<u64>,
    args: &'static [&'static str],
}

const VISUAL_CPP: [Piece; 2] = [
    Piece {
        in_steam: "vcredist/2022/VC_redist.x64.exe",
        file: "vc_redist.x64.exe",
        url: "https://aka.ms/vs/17/release/vc_redist.x64.exe",
        size: None,
        args: &["/install", "/quiet", "/norestart"],
    },
    Piece {
        in_steam: "vcredist/2022/VC_redist.x86.exe",
        file: "vc_redist.x86.exe",
        url: "https://aka.ms/vs/17/release/vc_redist.x86.exe",
        size: None,
        args: &["/install", "/quiet", "/norestart"],
    },
];

/// The June 2010 DirectX parts: an archive that unpacks itself, and the installer inside.
const DIRECTX: Piece = Piece {
    in_steam: "DirectX/Jun2010/DXSETUP.exe",
    file: "directx_Jun2010_redist.exe",
    url: "https://download.microsoft.com/download/8/4/A/84A35BF1-DAFE-4AE8-82AF-AD2AE20B6B14/directx_Jun2010_redist.exe",
    size: Some(100_275_120),
    args: &["/silent"],
};
/// Where it unpacks, seen from Windows and in the prefix.
const DIRECTX_TEMP: (&str, &str) = ("C:\\ludrift-directx", "drive_c/ludrift-directx");

/// Where a build's prepared prefix is.
pub fn dir_of(prefixes: &Path, proton: &Path) -> PathBuf {
    let name = proton.file_name().unwrap_or_default().to_string_lossy();
    let name: String = name
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect();
    prefixes.join(FOLDER).join(name)
}

/// What a build's prefix is made of now: Proton's prefix version and what goes in. `None`: not a
/// Proton build.
fn recipe(proton: &Path) -> Option<String> {
    let script = std::fs::read_to_string(proton.join("proton")).ok()?;
    let version = script
        .lines()
        .find_map(|l| l.strip_prefix("CURRENT_PREFIX_VERSION="))
        .map(|v| v.trim().trim_matches('"').to_string())
        .or_else(|| std::fs::read_to_string(proton.join("version")).ok())?;
    Some(format!(
        "{}\n{CONTENTS}\n{}",
        version.trim(),
        proton.display()
    ))
}

/// Whether a build's prepared prefix is there, and still as it would be made now.
pub fn ready(prefixes: &Path, proton: &Path) -> bool {
    recipe(proton).is_some_and(|want| {
        std::fs::read_to_string(dir_of(prefixes, proton).join(MARK)).is_ok_and(|has| has == want)
    })
}

/// Removes the prepared prefixes of builds that are gone.
pub fn tidy(prefixes: &Path) {
    for dir in crate::list_dirs(&prefixes.join(FOLDER)) {
        let Ok(mark) = std::fs::read_to_string(dir.join(MARK)) else {
            continue;
        };
        if !mark.lines().nth(2).is_some_and(|p| Path::new(p).is_dir()) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Whether this process's play session was asked to stop: a game that waits for its prefix.
fn stopped() -> bool {
    playing::sessions()
        .iter()
        .any(|s| s.pid == std::process::id() && playing::stop_asked(s))
}

/// Makes the prefix `to` (which mustn't exist) from the build's prepared one, which is made first
/// when it isn't there yet. `name` is what Downloads calls it meanwhile.
pub fn start(cx: &Context, proton: &Path, to: &Path, name: &str) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists.", to.display()));
    }
    let prefixes = Prefs::load().prefixes();
    prepare(cx, proton, name)?;
    copy(&dir_of(&prefixes, proton), to)
}

/// Copies a prepared prefix for a game.
fn copy(base: &Path, to: &Path) -> Result<(), String> {
    let part = to.with_file_name(format!(
        ".{}.new",
        to.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&part);
    let skip = |p: &Path| [MARK, "pfx.lock"].iter().any(|n| p == Path::new(n));
    let done = files::clone_folder(base, &part, &skip)
        .and_then(|()| own_identity(&part))
        .and_then(|()| std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display())));
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    done
}

/// Each Windows has an id of its own, that some games look at: the copy gets a new one.
fn own_identity(prefix: &Path) -> Result<(), String> {
    const KEY: &str = "\"MachineGuid\"=\"";
    let file = prefix.join("system.reg");
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    // Wine's registry files aren't always UTF-8
    let text = std::fs::read(&file).map_err(told)?;
    let id = std::fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(told)?;
    let Some(from) = text
        .windows(KEY.len())
        .position(|w| w == KEY.as_bytes())
        .map(|i| i + KEY.len())
    else {
        return Ok(());
    };
    let Some(len) = text[from..].iter().position(|b| *b == b'"') else {
        return Ok(());
    };
    let new = [&text[..from], id.trim().as_bytes(), &text[from + len..]].concat();
    std::fs::write(&file, new).map_err(told)
}

/// Prepares a build's prefix, unless it's ready. Another Ludrift that's at it is waited for.
pub fn prepare(cx: &Context, proton: &Path, name: &str) -> Result<(), String> {
    let prefixes = Prefs::load().prefixes();
    if ready(&prefixes, proton) {
        return Ok(());
    }
    let want = recipe(proton).ok_or_else(|| format!("{} isn't a Proton.", proton.display()))?;
    let dir = dir_of(&prefixes, proton);
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let parent = prefixes.join(FOLDER);
    std::fs::create_dir_all(&parent).map_err(|e| told(&parent, e))?;
    let at = |done: u64| {
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": "prepare", "done": done, "total": 100 }),
        ));
    };
    at(0);
    let result = (|| {
        let _turn = turn(&dir.with_extension("lock"))?;
        if ready(&prefixes, proton) {
            return Ok(());
        }
        let part = dir.with_extension("new");
        let _ = std::fs::remove_dir_all(&part);
        let made = make(cx, proton, &part, &at).and_then(|()| {
            std::fs::write(part.join(MARK), &want).map_err(|e| told(&part, e))?;
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::rename(&part, &dir).map_err(|e| told(&dir, e))
        });
        if made.is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
        made
    })();
    at(100);
    result
}

/// Holds a lock file until it's dropped.
fn turn(file: &Path) -> Result<File, String> {
    let f = File::create(file).map_err(|e| format!("{}: {e}", file.display()))?;
    // SAFETY: flock takes the open descriptor of `f`
    while unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if stopped() {
            return Err(ludrift_core::STOPPED.into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(f)
}

/// Makes one, in `prefix`.
fn make(cx: &Context, proton: &Path, prefix: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    let steam = steam_redistributables();
    let cache = ludrift_core::dirs::cache().join("redistributables");
    let get = |p: &Piece| piece(cx, p, steam.as_deref(), &cache);
    // everything is here before anything is made
    let visual_cpp = [get(&VISUAL_CPP[0])?, get(&VISUAL_CPP[1])?];
    at(15);
    let directx = get(&DIRECTX)?;
    at(40);
    let runtimes = crate::runtimes_dir();
    let umu = match umu::find(&runtimes) {
        Some(p) => p,
        None => umu::update(&runtimes, &ludrift_core::dirs::cache().join("runtimes"))?.0,
    };
    let windows = Windows {
        umu,
        env: [
            ("WINEPREFIX", prefix.display().to_string()),
            ("PROTONPATH", proton.display().to_string()),
            ("GAMEID", "umu-default".into()),
            ("STORE", "none".into()),
            ("PROTON_VERB", "waitforexitandrun".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .chain(umu::env(&runtimes, Some(proton)))
        .collect(),
    };
    windows.run("createprefix", &[])?;
    if !prefix.join("system.reg").is_file() {
        return Err(
            "Proton didn't make the Windows folder (its log: ".to_string()
                + &log_file().display().to_string()
                + ").",
        );
    }
    at(60);
    for (file, piece) in visual_cpp.iter().zip(&VISUAL_CPP) {
        windows.run(&file.display().to_string(), piece.args)?;
    }
    at(75);
    if directx.ends_with("DXSETUP.exe") {
        windows.run(&directx.display().to_string(), DIRECTX.args)?;
    } else {
        let to = format!("/T:{}", DIRECTX_TEMP.0);
        windows.run(&directx.display().to_string(), &["/Q", &to])?;
        let setup = prefix.join(DIRECTX_TEMP.1).join("DXSETUP.exe");
        windows.run(&setup.display().to_string(), DIRECTX.args)?;
        let _ = std::fs::remove_dir_all(prefix.join(DIRECTX_TEMP.1));
    }
    at(95);
    for (what, file) in [
        ("Visual C++", "mfc140.dll"),
        ("DirectX", "D3DCompiler_43.dll"),
    ] {
        if !there(&prefix.join("drive_c/windows/system32"), file) {
            return Err(format!(
                "{what} didn't install (its log: {}).",
                log_file().display()
            ));
        }
    }
    // what the installers leave behind
    let temp = prefix.join("drive_c/users/steamuser/AppData/Local/Temp");
    for e in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let p = e.path();
        let _ = match p.is_dir() {
            true => std::fs::remove_dir_all(p),
            false => std::fs::remove_file(p),
        };
    }
    Ok(())
}

/// Whether a file is in a folder, its name in any case.
fn there(dir: &Path, file: &str) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| {
        d.any(|e| e.is_ok_and(|e| e.file_name().eq_ignore_ascii_case(file) && e.path().is_file()))
    })
}

/// The redistributables of Ludrift's Steam ("Steamworks Common Redistributables"), when it has them.
fn steam_redistributables() -> Option<PathBuf> {
    ludrift_steam::installed_apps(&crate::ludrift_steam_root())
        .into_iter()
        .find(|a| a.id == 228980 && a.fully_installed)
        .map(|a| a.install_dir.join("_CommonRedist"))
}

/// An installer's file: Steam's, the one kept from before, or downloaded now.
fn piece(cx: &Context, p: &Piece, steam: Option<&Path>, cache: &Path) -> Result<PathBuf, String> {
    if let Some(f) = steam.map(|s| s.join(p.in_steam)).filter(|f| f.is_file()) {
        return Ok(f);
    }
    let file = cache.join(p.file);
    if whole(&file, p) {
        return Ok(file);
    }
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let got = cx
        .call(
            "downloads.fetch",
            serde_json::json!({ "url": p.url, "folder": cache, "name": p.file }),
        )
        .ok()
        .and_then(|v| v["path"].as_str().map(PathBuf::from));
    let got = match got {
        Some(f) => f,
        None => fetch(p, cache)?,
    };
    if !whole(&got, p) {
        let _ = std::fs::remove_file(&got);
        return Err(format!(
            "{} didn't arrive whole from Microsoft. Try again.",
            p.file
        ));
    }
    if got != file {
        std::fs::rename(&got, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(file)
}

/// A Windows program, with the size it should have.
fn whole(file: &Path, p: &Piece) -> bool {
    let mut first = [0u8; 2];
    let size = std::fs::metadata(file).map_or(0, |m| m.len());
    File::open(file).is_ok_and(|mut f| f.read_exact(&mut first).is_ok())
        && &first == b"MZ"
        && size > 1 << 20
        && p.size.is_none_or(|s| s == size)
}

/// Without the download engine: one connection, no resuming.
fn fetch(p: &Piece, cache: &Path) -> Result<PathBuf, String> {
    let told = |e: String| format!("can't download {}: {e}", p.file);
    let part = cache.join(format!("{}.part", p.file));
    let mut answer = crate::agent(Duration::from_secs(1800))
        .get(p.url)
        .call()
        .map_err(|e| told(e.to_string()))?;
    File::create(&part)
        .and_then(|mut f| std::io::copy(&mut answer.body_mut().as_reader(), &mut f))
        .map_err(|e| told(e.to_string()))?;
    Ok(part)
}

/// What umu and the installers print.
pub fn log_file() -> PathBuf {
    ludrift_core::dirs::state().join("logs/windows-files.log")
}

/// Runs Windows programs in the prefix being made.
struct Windows {
    umu: PathBuf,
    env: Vec<(String, String)>,
}

impl Windows {
    /// Runs one to its end. An installer's own failure isn't an error: what it should have
    /// installed is looked for afterwards.
    fn run(&self, program: &str, args: &[&str]) -> Result<(), String> {
        let log = log_file();
        let _ = log.parent().map(std::fs::create_dir_all);
        // each time from the start: the first program makes the prefix
        let out = File::options()
            .create(true)
            .write(true)
            .append(program != "createprefix")
            .truncate(program == "createprefix")
            .open(&log);
        let mut c = Command::new(&self.umu);
        c.arg(program)
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null());
        match out.and_then(|f| Ok((f.try_clone()?, f))) {
            Ok((a, b)) => c.stdout(a).stderr(b),
            Err(_) => c.stdout(Stdio::null()).stderr(Stdio::null()),
        };
        let mut child = c
            .spawn()
            .map_err(|e| format!("can't start {}: {e}", self.umu.display()))?;
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {}
                Err(e) => return Err(e.to_string()),
            }
            let late = started.elapsed() > Duration::from_secs(15 * 60);
            if late || stopped() {
                // umu passes it on to what it runs
                // SAFETY: the child is ours and not waited for yet, so its pid is still its own
                unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
                let _ = child.wait();
                return Err(match late {
                    true => format!("{program} didn't end."),
                    false => ludrift_core::STOPPED.into(),
                });
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proton(dir: &Path, version: &str) -> PathBuf {
        let p = dir.join("Proton - Experimental");
        std::fs::create_dir_all(&p).unwrap();
        let script = format!("import os\nCURRENT_PREFIX_VERSION=\"{version}\"\n");
        std::fs::write(p.join("proton"), script).unwrap();
        p
    }

    #[test]
    fn a_prepared_prefix_is_kept_until_proton_changes() {
        let d = tempfile::tempdir().unwrap();
        let prefixes = d.path().join("Prefixes");
        let build = proton(d.path(), "11.0-100");
        let dir = dir_of(&prefixes, &build);
        assert_eq!(dir, prefixes.join(".base/Proton_-_Experimental"));
        assert!(!ready(&prefixes, &build));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MARK), recipe(&build).unwrap()).unwrap();
        assert!(ready(&prefixes, &build));
        tidy(&prefixes);
        assert!(dir.exists());
        // a newer Proton makes its prefixes another way
        proton(d.path(), "11.0-200");
        assert!(!ready(&prefixes, &build));
        // gone: its prepared prefix goes too
        std::fs::remove_dir_all(&build).unwrap();
        tidy(&prefixes);
        assert!(!dir.exists());
        assert_eq!(recipe(&build), None);
    }

    #[test]
    fn a_game_gets_a_copy_that_is_its_own() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("base");
        std::fs::create_dir_all(base.join("drive_c/windows")).unwrap();
        std::fs::write(base.join("drive_c/windows/a.dll"), b"MZ").unwrap();
        std::os::unix::fs::symlink(".", base.join("pfx")).unwrap();
        std::fs::write(base.join(MARK), "x").unwrap();
        std::fs::write(base.join("pfx.lock"), "").unwrap();
        // a registry file, with a byte that isn't UTF-8
        let reg = b"[Cryptography] 1\n\"Name\"=\"\xe8\"\n\"MachineGuid\"=\"old-id\"\n\"b\"=\"c\"\n";
        std::fs::write(base.join("system.reg"), reg).unwrap();
        let game = d.path().join("Cuphead");
        copy(&base, &game).unwrap();
        assert!(game.join("pfx/drive_c/windows/a.dll").is_file());
        assert!(!game.join(MARK).exists() && !game.join("pfx.lock").exists());
        let new = std::fs::read(game.join("system.reg")).unwrap();
        let id = new.len() - reg.len() + "old-id".len();
        assert_eq!(id, 36, "a new id");
        assert!(new.starts_with(&reg[..43]) && new.ends_with(b"\"\n\"b\"=\"c\"\n"));
        assert_eq!(std::fs::read(base.join("system.reg")).unwrap(), reg);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn installers_are_checked_before_they_run() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("vc_redist.x64.exe");
        std::fs::write(&f, b"<html>sorry</html>").unwrap();
        assert!(!whole(&f, &VISUAL_CPP[0]));
        let mut program = b"MZ".to_vec();
        program.resize(2 << 20, 0);
        std::fs::write(&f, &program).unwrap();
        assert!(whole(&f, &VISUAL_CPP[0]));
        // the DirectX archive never changes: neither does its size
        assert!(!whole(&f, &DIRECTX));
    }

    #[test]
    fn windows_names_are_found_in_any_case() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("d3dcompiler_43.dll"), "").unwrap();
        assert!(there(d.path(), "D3DCompiler_43.dll"));
        assert!(!there(d.path(), "mfc140.dll"));
    }
}
