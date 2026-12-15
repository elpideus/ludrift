//! Ludrift's own umu-launcher (users install only Ludrift: SPEC.md section 2). It's fetched from
//! umu's releases (the small "zipapp" archive holding `umu-run`) into `<Runtimes>/umu/`, and
//! replaced when a newer one comes out. A umu-launcher the system already has is used as well.
//!
//! umu keeps the Linux runtime its games run in (about 700 MB) in a folder of Ludrift's
//! (`<Runtimes>/tools/umu`), not in the one other launchers use. When Ludrift's Steam has that
//! runtime already, umu gets a copy of it instead of downloading it ([`env`]).

use ludrift_core::{files, playing};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPO: &str = "Open-Wine-Components/umu-launcher";

/// Where Ludrift keeps its umu: `<Runtimes>/umu/umu-run`.
pub fn managed(runtimes: &Path) -> PathBuf {
    runtimes.join("umu").join("umu-run")
}

/// The umu-run to use: Ludrift's own, else the system's. `None`: neither is there yet.
pub fn find(runtimes: &Path) -> Option<PathBuf> {
    let own = managed(runtimes);
    if own.is_file() {
        return Some(own);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join("umu-run"))
            .find(|p| p.is_file())
    })
}

/// The version of Ludrift's umu (from the `version` file written at install).
pub fn version(runtimes: &Path) -> Option<String> {
    std::fs::read_to_string(runtimes.join("umu").join("version"))
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// The newest release: (version, archive address).
fn latest() -> Result<(String, String), String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("ludrift")
        .build()
        .new_agent();
    let text = agent
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("can't reach GitHub for umu-launcher: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("GitHub sent bad JSON: {e}"))?;
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    let url = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| {
            a["name"]
                .as_str()
                .is_some_and(|n| n.ends_with("-zipapp.tar"))
        })
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or("umu-launcher's newest release has no zipapp archive")?
        .to_string();
    Ok((tag, url))
}

/// Puts the `umu-run` found in an unpacked release into `<Runtimes>/umu/`, replacing an older one.
pub fn install_unpacked(
    unpacked: &Path,
    runtimes: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    let found =
        find_file(unpacked, "umu-run", 4).ok_or("the umu-launcher archive holds no umu-run")?;
    let dir = runtimes.join("umu");
    let tmp = runtimes.join("umu.new");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::copy(&found, tmp.join("umu-run")).map_err(|e| format!("{}: {e}", found.display()))?;
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(tmp.join("umu-run"), std::fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;
    std::fs::write(tmp.join("version"), version).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(managed(runtimes))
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

/// Fetches the newest umu-launcher into `<Runtimes>/umu/` (when it's newer than Ludrift's).
pub fn update(runtimes: &Path, cache: &Path) -> Result<(PathBuf, String), String> {
    let (tag, url) = latest()?;
    if version(runtimes).as_deref() == Some(tag.as_str()) && managed(runtimes).is_file() {
        return Ok((managed(runtimes), tag));
    }
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let archive = cache.join("umu-launcher-zipapp.tar");
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent("ludrift")
        .build()
        .new_agent();
    let mut bytes = Vec::new();
    agent
        .get(&url)
        .call()
        .map_err(|e| format!("can't download umu-launcher: {e}"))?
        .body_mut()
        .as_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't download umu-launcher: {e}"))?;
    std::fs::write(&archive, &bytes).map_err(|e| format!("{}: {e}", archive.display()))?;
    let unpacked = cache.join("umu-unpacked");
    let _ = std::fs::remove_dir_all(&unpacked);
    std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    let ok = std::process::Command::new("tar")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked)
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?
        .success();
    std::fs::remove_file(&archive).ok();
    if !ok {
        return Err("the umu-launcher archive didn't unpack".into());
    }
    let result = install_unpacked(&unpacked, runtimes, &tag);
    let _ = std::fs::remove_dir_all(&unpacked);
    Ok((result?, tag))
}

/// Windows programs (setup ones mostly) add themselves to the desktop's application menu through
/// this part of Wine: Ludrift makes its games' entries itself.
pub const NO_MENU_ENTRIES: (&str, &str) = ("WINEDLLOVERRIDES", "winemenubuilder.exe=d");

/// umu's environment: where it keeps its files, and for a Proton build whose runtime Ludrift's
/// Steam has, that copy, kept as Steam's is. Nothing it runs adds to the application menu.
pub fn env(runtimes: &Path, proton: Option<&Path>) -> Vec<(String, String)> {
    let folders = runtimes.join("tools");
    let mut env = vec![
        (
            "UMU_FOLDERS_PATH".to_string(),
            folders.display().to_string(),
        ),
        (NO_MENU_ENTRIES.0.into(), NO_MENU_ENTRIES.1.into()),
    ];
    let steams = proton.and_then(runtime_of).and_then(|(id, name)| {
        ludrift_steam::installed_apps(&crate::ludrift_steam_root())
            .into_iter()
            .find(|a| a.id == id && a.fully_installed && !a.update_waits)
            .map(|a| (a.install_dir, folders.join("umu").join(name)))
    });
    if let Some((steams, ours)) = steams {
        match same_runtime(&steams, &ours, playing::anyone()) {
            // umu looks for a newer one itself otherwise
            Ok(()) => env.push(("UMU_RUNTIME_UPDATE".into(), "0".into())),
            Err(e) => eprintln!("ludrift: Steam's Linux runtime isn't used for umu: {e}"),
        }
    }
    env
}

/// The Linux runtime a Proton build runs in: its Steam app id, and umu's name for it.
fn runtime_of(proton: &Path) -> Option<(u64, &'static str)> {
    let text = std::fs::read_to_string(proton.join("toolmanifest.vdf")).ok()?;
    let id: u64 = crate::vdf_value(&text, "require_tool_appid")?
        .parse()
        .ok()?;
    let name = match id {
        1391110 => "steamrt2",
        1628350 => "steamrt3",
        4183110 => "steamrt4",
        _ => return None,
    };
    Some((id, name))
}

/// Makes `ours` a copy of Steam's runtime, unless it is one already. While a game runs, the one it
/// may run in stays.
fn same_runtime(steams: &Path, ours: &Path, busy: bool) -> Result<(), String> {
    const ENTRY: &str = "_v2-entry-point";
    let version = |dir: &Path| std::fs::read_to_string(dir.join("VERSIONS.txt")).ok();
    let want = version(steams).ok_or("it has no version")?;
    if !steams.join(ENTRY).is_file() || !steams.join("mtree.txt.gz").is_file() {
        return Err("it isn't whole".into());
    }
    if version(ours).as_ref() == Some(&want) || (busy && ours.is_dir()) {
        return Ok(());
    }
    // one Ludrift at a time (two games starting at once would take each other's folders away)
    if let Some(dir) = ours.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let lock = ours.with_file_name(format!(
        ".{}.lock",
        ours.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _turn = files::lock(&lock, &|| false)?;
    if version(ours).as_ref() == Some(&want) {
        return Ok(());
    }
    let told = |e: std::io::Error| format!("{}: {e}", ours.display());
    let part = ours.with_extension("new");
    let old = ours.with_extension("old");
    for d in [&part, &old] {
        let _ = std::fs::remove_dir_all(d);
    }
    // `var` is where Steam's running games keep theirs; umu checks the copy itself the first time
    files::clone_folder(steams, &part, &|p| p.starts_with("var"))?;
    std::os::unix::fs::symlink(ENTRY, part.join("umu")).map_err(told)?;
    if ours.is_dir() {
        std::fs::rename(ours, &old).map_err(told)?;
    }
    std::fs::rename(&part, ours).map_err(told)?;
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_umu_from_an_unpacked_release() {
        let d = tempfile::tempdir().unwrap();
        let unpacked = d.path().join("unpacked/umu");
        std::fs::create_dir_all(&unpacked).unwrap();
        std::fs::write(unpacked.join("umu-run"), "#!/usr/bin/env python3\n").unwrap();
        let runtimes = d.path().join("Runtimes");
        assert_eq!(find(&runtimes).filter(|p| p.starts_with(&runtimes)), None);
        let path = install_unpacked(&d.path().join("unpacked"), &runtimes, "1.4.4").unwrap();
        assert_eq!(path, managed(&runtimes));
        assert_eq!(version(&runtimes).as_deref(), Some("1.4.4"));
        assert_eq!(
            find(&runtimes),
            Some(managed(&runtimes)),
            "Ludrift's own comes first"
        );
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "it can run");
    }

    #[test]
    fn steams_runtime_serves_umu_too() {
        let d = tempfile::tempdir().unwrap();
        let (steams, ours) = (d.path().join("SLR"), d.path().join("tools/umu/steamrt4"));
        for dir in ["pressure-vessel", "var/tmp-1"] {
            std::fs::create_dir_all(steams.join(dir)).unwrap();
        }
        std::fs::write(steams.join("var/tmp-1/big"), "x").unwrap();
        std::fs::write(steams.join("VERSIONS.txt"), "steamrt4 1\n").unwrap();
        assert!(same_runtime(&steams, &ours, false).is_err(), "half of it");
        for f in ["_v2-entry-point", "mtree.txt.gz"] {
            std::fs::write(steams.join(f), "x").unwrap();
        }
        same_runtime(&steams, &ours, true).unwrap();
        assert!(ours.join("umu").is_file(), "umu's name for the way in");
        assert!(ours.join("pressure-vessel").is_dir() && !ours.join("var").exists());
        // the same version: left as it is (umu notes that it checked it)
        std::fs::write(ours.join(".installed.ok"), "ok").unwrap();
        same_runtime(&steams, &ours, false).unwrap();
        assert!(ours.join(".installed.ok").exists());
        // Steam has a newer one: taken once no game runs in the old one
        std::fs::write(steams.join("VERSIONS.txt"), "steamrt4 2\n").unwrap();
        let version = || std::fs::read_to_string(ours.join("VERSIONS.txt")).unwrap();
        same_runtime(&steams, &ours, true).unwrap();
        assert_eq!(version(), "steamrt4 1\n");
        same_runtime(&steams, &ours, false).unwrap();
        assert_eq!(version(), "steamrt4 2\n");
        assert!(!ours.join(".installed.ok").exists());
        // nothing else is left there (but the hidden lock)
        let left = std::fs::read_dir(ours.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .count();
        assert_eq!(left, 1);
    }

    #[test]
    fn a_proton_build_names_its_runtime() {
        let d = tempfile::tempdir().unwrap();
        let manifest = |id: &str| {
            let text = format!("\"manifest\"\n{{\n  \"require_tool_appid\" \"{id}\"\n}}\n");
            std::fs::write(d.path().join("toolmanifest.vdf"), text).unwrap();
            runtime_of(d.path())
        };
        assert_eq!(manifest("4183110"), Some((4183110, "steamrt4")));
        assert_eq!(manifest("1628350"), Some((1628350, "steamrt3")));
        assert_eq!(manifest("1"), None);
    }
}
