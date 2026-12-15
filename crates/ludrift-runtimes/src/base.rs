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
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The folder of the prepared prefixes, in the one of the games' prefixes.
pub const FOLDER: &str = ".base";
/// In a prepared prefix: what it's made of ([`recipe`]).
const MARK: &str = ".ludrift-base";
/// Counted up when what goes in changes.
const CONTENTS: u32 = 2;

/// An installer of Microsoft's, and where to get it.
struct Piece {
    file: &'static str,
    url: &'static str,
    /// The file's SHA-256; none for one Microsoft still renews.
    sha256: Option<&'static str>,
    args: &'static str,
}

const fn piece(
    file: &'static str,
    url: &'static str,
    sha256: Option<&'static str>,
    args: &'static str,
) -> Piece {
    Piece {
        file,
        url,
        sha256,
        args,
    }
}

/// Every Visual C++ runtime since 2005 (2022's is also 2015's, 2017's and 2019's), for 32-bit and
/// 64-bit games.
#[rustfmt::skip]
const VISUAL_CPP: [Piece; 12] = [
    piece("vc2005_x86.exe", "https://download.microsoft.com/download/8/B/4/8B42259F-5D70-43F4-AC2E-4B208FD8D66A/vcredist_x86.EXE", Some("8648c5fc29c44b9112fe52f9a33f80e7fc42d10f3b5b42b2121542a13e44adfd"), "/q"),
    piece("vc2005_x64.exe", "https://download.microsoft.com/download/8/B/4/8B42259F-5D70-43F4-AC2E-4B208FD8D66A/vcredist_x64.EXE", Some("4487570bd86e2e1aac29db2a1d0a91eb63361fcaac570808eb327cd4e0e2240d"), "/q"),
    piece("vc2008_x86.exe", "https://download.microsoft.com/download/5/D/8/5D8C65CB-C849-4025-8E95-C3966CAFD8AE/vcredist_x86.exe", Some("8742bcbf24ef328a72d2a27b693cc7071e38d3bb4b9b44dec42aa3d2c8d61d92"), "/q"),
    piece("vc2008_x64.exe", "https://download.microsoft.com/download/5/D/8/5D8C65CB-C849-4025-8E95-C3966CAFD8AE/vcredist_x64.exe", Some("c5e273a4a16ab4d5471e91c7477719a2f45ddadb76c7f98a38fa5074a6838654"), "/q"),
    piece("vc2010_x86.exe", "https://download.microsoft.com/download/5/B/C/5BC5DBB3-652D-4DCE-B14A-475AB85EEF6E/vcredist_x86.exe", Some("31d32fa39d52cac9a765a43660431f7a127eee784b54b2f5e2af3e2b763a1af8"), "/q /norestart"),
    piece("vc2010_x64.exe", "https://download.microsoft.com/download/A/8/0/A80747C3-41BD-45DF-B505-E9710D2744E0/vcredist_x64.exe", Some("2fddbc3aaaab784c16bc673c3bae5f80929d5b372810dbc28649283566d33255"), "/q /norestart"),
    piece("vc2012_x86.exe", "https://download.microsoft.com/download/1/6/B/16B06F60-3B20-4FF2-B699-5E9B7962F9AE/VSU_4/vcredist_x86.exe", Some("b924ad8062eaf4e70437c8be50fa612162795ff0839479546ce907ffa8d6e386"), "/install /quiet /norestart"),
    piece("vc2012_x64.exe", "https://download.microsoft.com/download/1/6/B/16B06F60-3B20-4FF2-B699-5E9B7962F9AE/VSU_4/vcredist_x64.exe", Some("681be3e5ba9fd3da02c09d7e565adfa078640ed66a0d58583efad2c1e3cc4064"), "/install /quiet /norestart"),
    piece("vc2013_x86.exe", "https://download.microsoft.com/download/0/5/6/056dcda9-d667-4e27-8001-8a0c6971d6b1/vcredist_x86.exe", Some("89f4e593ea5541d1c53f983923124f9fd061a1c0c967339109e375c661573c17"), "/install /quiet /norestart"),
    piece("vc2013_x64.exe", "https://download.microsoft.com/download/0/5/6/056dcda9-d667-4e27-8001-8a0c6971d6b1/vcredist_x64.exe", Some("20e2645b7cd5873b1fa3462b99a665ac8d6e14aae83ded9d875fea35ffdd7d7e"), "/install /quiet /norestart"),
    piece("vc2022_x86.exe", "https://aka.ms/vs/17/release/vc_redist.x86.exe", None, "/install /quiet /norestart"),
    piece("vc2022_x64.exe", "https://aka.ms/vs/17/release/vc_redist.x64.exe", None, "/install /quiet /norestart"),
];

/// The June 2010 DirectX parts: an archive that unpacks itself, with its installer inside.
const DIRECTX: Piece = piece(
    "directx_Jun2010_redist.exe",
    "https://download.microsoft.com/download/8/4/A/84A35BF1-DAFE-4AE8-82AF-AD2AE20B6B14/directx_Jun2010_redist.exe",
    Some("053f76dcbb28802e23341b6a787e3b0791c0fa5c8d4d011b1044172dbf89c73b"),
    "/silent",
);
/// Where the installers stand while they work, seen from Windows and in the prefix.
const STAGE: (&str, &str) = ("C:\\ludrift-setup", "drive_c/ludrift-setup");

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
        let _turn = files::lock(&parent.join(".lock"), &stopped)?.ok_or(ludrift_core::STOPPED)?;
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

/// Makes one, in `prefix`.
fn make(cx: &Context, proton: &Path, prefix: &Path, at: &dyn Fn(u64)) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let cache = ludrift_core::dirs::cache().join("redistributables");
    // everything is here before anything is made
    let steams_directx = steams_directx();
    let mut pieces: Vec<&Piece> = VISUAL_CPP.iter().collect();
    if steams_directx.is_none() {
        pieces.push(&DIRECTX);
    }
    let mut files = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        files.push((get(cx, p, &cache)?, p.file));
        at((i as u64 + 1) * 35 / pieces.len() as u64);
    }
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
            // Proton's helper for playing menus with a gamepad: nobody is there
            ("PROTON_USE_XALIA", "0".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .chain(umu::env(&runtimes, Some(proton)))
        .collect(),
    };
    windows.run("createprefix", &[], &|_| ())?;
    if !prefix.join("system.reg").is_file() {
        return Err(format!(
            "Proton didn't make the Windows folder (its log: {}).",
            log_file().display()
        ));
    }
    at(45);
    // the installers run one after the other, from one script: starting Proton for each would take
    // twice as long
    let stage = prefix.join(STAGE.1);
    std::fs::create_dir_all(&stage).map_err(|e| told(&stage, e))?;
    for (file, name) in &files {
        files::clone_file(file, &stage.join(name)).map_err(|e| told(file, e))?;
    }
    if let Some(d) = &steams_directx {
        files::clone_folder(d, &stage.join("directx"), &|_| false)?;
    }
    let script = stage.join("setup.bat");
    std::fs::write(&script, setup_script(steams_directx.is_none()))
        .map_err(|e| told(&script, e))?;
    let shell = "C:\\windows\\system32\\cmd.exe";
    let steps = stage.join("steps");
    windows.run(shell, &["/c", &format!("{}\\setup.bat", STAGE.0)], &|_| {
        let done = std::fs::metadata(&steps).map_or(0, |m| m.len());
        at(45 + done.min(STEPS) * 50 / STEPS);
    })?;
    std::fs::remove_dir_all(&stage).map_err(|e| told(&stage, e))?;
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
    let local = prefix.join("drive_c/users/steamuser/AppData/Local");
    let inside = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten();
    for e in inside(&local.join("Temp")).chain(inside(&local)) {
        let (p, name) = (e.path(), e.file_name());
        if p.is_dir() && p.parent() != Some(&local) {
            let _ = std::fs::remove_dir_all(p);
        } else if p.is_file()
            && (p.parent() != Some(&local) || name.to_string_lossy().starts_with("dd_vcredist"))
        {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

/// How many lines the script adds to its `steps` file, one character each.
const STEPS: u64 = VISUAL_CPP.len() as u64 + 1;

/// The script that runs the installers. `unpack`: DirectX is the archive, else its folder is there.
fn setup_script(unpack: bool) -> String {
    let mut lines = vec!["@echo off".to_string(), format!("cd /d {}", STAGE.0)];
    let step = "<nul set /p=.>>steps".to_string();
    for p in &VISUAL_CPP {
        lines.push(format!("start /wait {} {}", p.file, p.args));
        lines.push(step.clone());
    }
    if unpack {
        let to = format!("{}\\directx", STAGE.0);
        lines.push(format!("start /wait {} /Q /T:{to}", DIRECTX.file));
    }
    lines.push(format!("start /wait directx\\DXSETUP.exe {}", DIRECTX.args));
    lines.push(step);
    lines.join("\r\n") + "\r\n"
}

/// Whether a file is in a folder, its name in any case.
fn there(dir: &Path, file: &str) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| {
        d.any(|e| e.is_ok_and(|e| e.file_name().eq_ignore_ascii_case(file) && e.path().is_file()))
    })
}

/// The folder of DirectX's installer, when Ludrift's Steam has it for its games ("Steamworks Common
/// Redistributables").
fn steams_directx() -> Option<PathBuf> {
    ludrift_steam::installed_apps(&crate::ludrift_steam_root())
        .into_iter()
        .find(|a| a.id == 228980 && a.fully_installed)
        .map(|a| a.install_dir.join("_CommonRedist/DirectX/Jun2010"))
        .filter(|d| d.join("DXSETUP.exe").is_file())
}

/// An installer's file: the one kept from before, or downloaded now.
fn get(cx: &Context, p: &Piece, cache: &Path) -> Result<PathBuf, String> {
    let file = cache.join(p.file);
    if whole(&file, p) {
        return Ok(file);
    }
    if stopped() {
        return Err(ludrift_core::STOPPED.into());
    }
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let _ = std::fs::remove_file(&file);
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
        return Err(format!("{} isn't as Microsoft made it. Try again.", p.file));
    }
    if got != file {
        std::fs::rename(&got, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(file)
}

/// The file Microsoft made; for one that's renewed now and then: a Windows program at least.
fn whole(file: &Path, p: &Piece) -> bool {
    use sha2::Digest as _;
    let Ok(bytes) = std::fs::read(file) else {
        return false;
    };
    match p.sha256 {
        Some(want) => {
            let sum = sha2::Sha256::digest(&bytes);
            sum.iter().map(|b| format!("{b:02x}")).collect::<String>() == want
        }
        None => bytes.starts_with(b"MZ") && bytes.len() > 1 << 20,
    }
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
    /// Runs one to its end; `going` is called now and then meanwhile. The program's own failure isn't
    /// an error: what it should have made is looked for afterwards.
    fn run(&self, program: &str, args: &[&str], going: &dyn Fn(Duration)) -> Result<(), String> {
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
            going(started.elapsed());
            std::thread::sleep(Duration::from_millis(250));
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
        let f = d.path().join("x.exe");
        let newest = VISUAL_CPP.last().unwrap();
        std::fs::write(&f, b"<html>sorry</html>").unwrap();
        assert!(!whole(&f, newest));
        let mut program = b"MZ".to_vec();
        program.resize(2 << 20, 0);
        std::fs::write(&f, &program).unwrap();
        assert!(whole(&f, newest));
        // the others never change: neither does their checksum
        assert!(!whole(&f, &DIRECTX));
        let known = piece(
            "x.exe",
            "",
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            "",
        );
        std::fs::write(&f, b"abc").unwrap();
        assert!(whole(&f, &known));
        let sums = VISUAL_CPP.iter().chain([&DIRECTX]).filter_map(|p| p.sha256);
        assert!(sums.into_iter().all(|s| s.len() == 64));
    }

    #[test]
    fn one_script_runs_the_installers() {
        let script = setup_script(false);
        assert!(script.contains("start /wait vc2005_x86.exe /q\r\n"));
        assert!(script.contains("start /wait vc2022_x64.exe /install /quiet /norestart\r\n"));
        assert!(script.ends_with("directx\\DXSETUP.exe /silent\r\n<nul set /p=.>>steps\r\n"));
        assert!(!script.contains("/T:"));
        assert!(setup_script(true).contains("/Q /T:C:\\ludrift-setup\\directx\r\n"));
        assert_eq!(script.matches(">>steps").count() as u64, STEPS);
    }

    #[test]
    fn windows_names_are_found_in_any_case() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("d3dcompiler_43.dll"), "").unwrap();
        assert!(there(d.path(), "D3DCompiler_43.dll"));
        assert!(!there(d.path(), "mfc140.dll"));
    }
}
