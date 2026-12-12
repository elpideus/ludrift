//! Ludrift's own umu-launcher (users install only Ludrift: SPEC.md section 2). It's fetched from
//! umu's releases (the small "zipapp" archive holding `umu-run`) into `<Runtimes>/umu/`, and
//! replaced when a newer one comes out. A umu-launcher the system already has is used as well.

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
}
