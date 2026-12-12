//! Single-program tools Ludrift fetches and keeps itself (users install only Ludrift): legendary
//! for Epic Games, gogdl for GOG downloads. Each lives in `<Runtimes>/tools/<name>`, with its version beside it, fetched from
//! the tool's GitHub releases the first time it's needed.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A tool: one program in a GitHub release.
pub struct Tool {
    pub name: &'static str,
    repo: &'static str,
    /// The release file to take.
    asset: &'static str,
}

/// legendary: downloads, updates and prepares launches of Epic Games games, without Epic's launcher.
pub const LEGENDARY: Tool = Tool {
    name: "legendary",
    repo: "legendary-gl/legendary",
    asset: "legendary_linux_x64",
};

/// gogdl: downloads and updates GOG games, without GOG Galaxy.
pub const GOGDL: Tool = Tool {
    name: "gogdl",
    repo: "Heroic-Games-Launcher/heroic-gogdl",
    asset: "gogdl_linux_x86_64",
};

/// Where a tool is kept.
pub fn path(runtimes: &Path, tool: &Tool) -> PathBuf {
    runtimes.join("tools").join(tool.name)
}

/// Its version, as fetched.
pub fn version(runtimes: &Path, tool: &Tool) -> Option<String> {
    std::fs::read_to_string(
        runtimes
            .join("tools")
            .join(format!("{}.version", tool.name)),
    )
    .ok()
    .map(|v| v.trim().to_string())
}

/// The tool, fetched first when Ludrift doesn't have it.
pub fn ensure(runtimes: &Path, tool: &Tool) -> Result<PathBuf, String> {
    let p = path(runtimes, tool);
    if p.is_file() {
        return Ok(p);
    }
    update(runtimes, tool).map(|(p, _)| p)
}

/// Fetches the tool's newest release.
pub fn update(runtimes: &Path, tool: &Tool) -> Result<(PathBuf, String), String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent("ludrift")
        .build()
        .new_agent();
    let text = agent
        .get(format!(
            "https://api.github.com/repos/{}/releases/latest",
            tool.repo
        ))
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("can't reach GitHub for {}: {e}", tool.name))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("GitHub sent bad JSON: {e}"))?;
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    let url = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str() == Some(tool.asset))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| format!("{} {tag} has no {}", tool.name, tool.asset))?
        .to_string();
    let mut bytes = Vec::new();
    agent
        .get(&url)
        .call()
        .map_err(|e| format!("can't download {}: {e}", tool.name))?
        .body_mut()
        .as_reader()
        .take(256 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't download {}: {e}", tool.name))?;
    install_bytes(runtimes, tool, &bytes, &tag).map(|p| (p, tag))
}

/// The newest release of a GitHub project: its tag and the bytes of the file whose name ends with
/// `suffix` (at most 256 MB).
pub fn fetch_release(repo: &str, suffix: &str) -> Result<(String, Vec<u8>), String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent("ludrift")
        .build()
        .new_agent();
    let text = agent
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("GitHub didn't answer for {repo}: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("GitHub sent bad JSON: {e}"))?;
    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
    let url = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(suffix)))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| format!("{repo} {tag} has no *{suffix} file"))?
        .to_string();
    let mut bytes = Vec::new();
    agent
        .get(&url)
        .call()
        .map_err(|e| format!("Download failed: {e}"))?
        .body_mut()
        .as_reader()
        .take(256 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Download failed: {e}"))?;
    Ok((tag, bytes))
}

/// Unpacks a Debian package's files (`usr/…`) into `dir`, which is made. Nothing of the package is
/// installed system-wide and none of its scripts run.
pub fn deb_unpack(deb: &[u8], dir: &Path) -> Result<(), String> {
    // a .deb is an ar archive; the files are in its data.tar.* member
    let data = ar_member(deb, "data.tar")
        .ok_or_else(|| "Not a Debian package (no data.tar inside).".to_string())?;
    let work = tempfile_dir()?;
    let archive = work.join("data.tar");
    let result = std::fs::write(&archive, data)
        .map_err(|e| format!("{}: {e}", archive.display()))
        .and_then(|_| std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display())))
        .and_then(|_| {
            // GNU tar finds the compression (gz, xz, zstd) itself, and keeps files inside `dir`
            let ok = std::process::Command::new("tar")
                .arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(dir)
                .arg("--no-same-owner")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ok {
                Ok(())
            } else {
                Err("The package couldn't be unpacked.".to_string())
            }
        });
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// A fresh folder under the system's temporary folder.
fn tempfile_dir() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!(
        "ludrift-deb-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The first member of an ar archive whose name starts with `prefix`.
fn ar_member<'a>(ar: &'a [u8], prefix: &str) -> Option<&'a [u8]> {
    let mut at = b"!<arch>\n".len();
    if !ar.starts_with(b"!<arch>\n") {
        return None;
    }
    while at + 60 <= ar.len() {
        let header = &ar[at..at + 60];
        let name = std::str::from_utf8(&header[..16]).ok()?.trim_end();
        let size: usize = std::str::from_utf8(&header[48..58])
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let start = at + 60;
        let end = start.checked_add(size)?;
        if end > ar.len() {
            return None;
        }
        if name.trim_end_matches('/').starts_with(prefix) {
            return Some(&ar[start..end]);
        }
        // members start on even offsets
        at = end + (size % 2);
    }
    None
}

/// Puts a downloaded program in place (through a temporary file) and makes it runnable.
pub fn install_bytes(
    runtimes: &Path,
    tool: &Tool,
    bytes: &[u8],
    version: &str,
) -> Result<PathBuf, String> {
    if bytes.len() < 1024 {
        return Err(format!(
            "{}: the download is too small to be the program",
            tool.name
        ));
    }
    let dir = runtimes.join("tools");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let target = path(runtimes, tool);
    let tmp = target.with_extension("new");
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    std::fs::write(dir.join(format!("{}.version", tool.name)), version).ok();
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ar archive with the given members, as `ar` writes it.
    fn ar(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, data) in members {
            out.extend(
                format!(
                    "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                    name,
                    0,
                    0,
                    0,
                    100644,
                    data.len()
                )
                .as_bytes(),
            );
            out.extend(*data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    #[test]
    fn a_program_comes_out_of_a_debian_package() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("usr/bin")).unwrap();
        std::fs::write(root.join("usr/bin/thing"), b"#!/bin/sh\necho hi\n").unwrap();
        let tar = d.path().join("data.tar.gz");
        let made = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&tar)
            .arg("-C")
            .arg(&root)
            .arg(".")
            .status()
            .unwrap();
        assert!(made.success());
        let data = std::fs::read(&tar).unwrap();
        let deb = ar(&[
            ("debian-binary", b"2.0\n"),
            ("control.tar.gz", b"x"),
            ("data.tar.gz", &data),
        ]);
        let into = d.path().join("app");
        deb_unpack(&deb, &into).unwrap();
        assert_eq!(
            std::fs::read(into.join("usr/bin/thing")).unwrap(),
            b"#!/bin/sh\necho hi\n"
        );
        assert!(deb_unpack(b"not a deb", &d.path().join("other")).is_err());
    }

    #[test]
    fn keeps_a_tool_runnable_with_its_version() {
        let d = tempfile::tempdir().unwrap();
        assert!(install_bytes(d.path(), &LEGENDARY, b"tiny", "0.21.1").is_err());
        let p = install_bytes(d.path(), &LEGENDARY, &vec![0u8; 4096], "0.21.1").unwrap();
        assert_eq!(p, d.path().join("tools/legendary"));
        assert_eq!(version(d.path(), &LEGENDARY).as_deref(), Some("0.21.1"));
        assert_eq!(
            ensure(d.path(), &LEGENDARY).unwrap(),
            p,
            "no download once it's there"
        );
    }
}
