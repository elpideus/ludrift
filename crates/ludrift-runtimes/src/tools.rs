//! Single-program tools Ludrift fetches and keeps itself (users install only Ludrift): legendary
//! for Epic Games, gogdl for GOG downloads, yt-dlp for YouTube's streams. Each lives in
//! `<Runtimes>/tools/<name>`, with its version beside it, fetched from the tool's GitHub releases
//! the first time it's needed.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A tool: one program in a GitHub release.
pub struct Tool {
    pub name: &'static str,
    repo: &'static str,
    /// The release file to take.
    asset: &'static str,
    /// The release's list of SHA-256 sums, when it has one: the download must match it.
    sums: Option<&'static str>,
}

/// legendary: downloads, updates and prepares launches of Epic Games games, without Epic's launcher.
pub const LEGENDARY: Tool = Tool {
    name: "legendary",
    repo: "legendary-gl/legendary",
    asset: "legendary_linux_x64",
    sums: None,
};

/// gogdl: downloads and updates GOG games, without GOG Galaxy.
pub const GOGDL: Tool = Tool {
    name: "gogdl",
    repo: "Heroic-Games-Launcher/heroic-gogdl",
    asset: "gogdl_linux_x86_64",
    sums: None,
};

/// yt-dlp: finds a YouTube video's streams, for Ludrift's own player. Its standalone build, with
/// its own Python inside.
pub const YT_DLP: Tool = Tool {
    name: "yt-dlp",
    repo: "yt-dlp/yt-dlp",
    asset: if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    },
    sums: Some("SHA2-256SUMS"),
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

/// When GitHub was last asked for the tool's newest release.
pub fn checked(runtimes: &Path, tool: &Tool) -> Option<SystemTime> {
    std::fs::metadata(checked_file(runtimes, tool))
        .and_then(|m| m.modified())
        .ok()
}

fn checked_file(runtimes: &Path, tool: &Tool) -> PathBuf {
    runtimes
        .join("tools")
        .join(format!("{}.checked", tool.name))
}

/// The tool, fetched first when Ludrift doesn't have it.
pub fn ensure(runtimes: &Path, tool: &Tool) -> Result<PathBuf, String> {
    let p = path(runtimes, tool);
    if p.is_file() {
        return Ok(p);
    }
    let _turn = turn(runtimes, tool)?;
    // another Ludrift may have fetched it meanwhile
    if p.is_file() {
        return Ok(p);
    }
    fetch_newest(runtimes, tool).map(|(p, _)| p)
}

/// One Ludrift at a time fetches a tool; the others wait for it.
fn turn(runtimes: &Path, tool: &Tool) -> Result<Option<std::fs::File>, String> {
    let dir = runtimes.join("tools");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    ludrift_core::files::lock(&dir.join(format!(".{}.lock", tool.name)), &|| false)
}

/// Whether GitHub wasn't asked for the tool's newest release in the last `every` (or ever).
pub fn due(runtimes: &Path, tool: &Tool, every: Duration) -> bool {
    checked(runtimes, tool)
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_none_or(|age| age >= every)
}

/// Fetches the tool's newest release when it's newer than Ludrift's copy. `Some(version)`: it was.
pub fn update_if_newer(runtimes: &Path, tool: &Tool) -> Result<Option<String>, String> {
    let release = latest(tool)?;
    // the one that waited finds it done
    let _turn = turn(runtimes, tool)?;
    let had = version(runtimes, tool).filter(|_| path(runtimes, tool).is_file());
    let newer = had.as_deref() != Some(release.tag.as_str());
    if newer {
        install_release(runtimes, tool, &release)?;
    }
    mark_checked(runtimes, tool);
    Ok(newer.then_some(release.tag))
}

/// Fetches the tool's newest release.
pub fn update(runtimes: &Path, tool: &Tool) -> Result<(PathBuf, String), String> {
    let _turn = turn(runtimes, tool)?;
    fetch_newest(runtimes, tool)
}

fn fetch_newest(runtimes: &Path, tool: &Tool) -> Result<(PathBuf, String), String> {
    let release = latest(tool)?;
    let p = install_release(runtimes, tool, &release)?;
    mark_checked(runtimes, tool);
    Ok((p, release.tag))
}

fn mark_checked(runtimes: &Path, tool: &Tool) {
    // written anew, so its time is now
    let _ = std::fs::write(checked_file(runtimes, tool), "");
}

/// A tool's newest release: its tag and where its files are.
struct Release {
    tag: String,
    asset: String,
    sums: Option<String>,
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent("ludrift")
        .build()
        .new_agent()
}

fn latest(tool: &Tool) -> Result<Release, String> {
    let text = agent(Duration::from_secs(30))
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
    let file = |name: &str| {
        v["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"].as_str() == Some(name))
            .and_then(|a| a["browser_download_url"].as_str())
            .map(str::to_string)
    };
    let asset =
        file(tool.asset).ok_or_else(|| format!("{} {tag} has no {}", tool.name, tool.asset))?;
    let sums = match tool.sums {
        Some(name) => Some(file(name).ok_or_else(|| format!("{} {tag} has no {name}", tool.name))?),
        None => None,
    };
    Ok(Release { tag, asset, sums })
}

fn install_release(runtimes: &Path, tool: &Tool, release: &Release) -> Result<PathBuf, String> {
    let agent = agent(Duration::from_secs(300));
    let download = |url: &str| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        agent
            .get(url)
            .call()
            .map_err(|e| format!("can't download {}: {e}", tool.name))?
            .body_mut()
            .as_reader()
            .take(256 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("can't download {}: {e}", tool.name))?;
        Ok(bytes)
    };
    let bytes = download(&release.asset)?;
    if let Some(url) = &release.sums {
        let sums = String::from_utf8(download(url)?).unwrap_or_default();
        let want = sum_of(&sums, tool.asset)
            .ok_or_else(|| format!("{} {}: no sum for {}", tool.name, release.tag, tool.asset))?;
        if sha256(&bytes) != want {
            return Err(format!(
                "{} {}: the download doesn't match its sum",
                tool.name, release.tag
            ));
        }
    }
    install_bytes(runtimes, tool, &bytes, &release.tag)
}

/// The sum given for `name` in a list of `<sum>  <name>` lines (sha256sum's), in lowercase.
fn sum_of(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (sum, file) = l.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| sum.to_ascii_lowercase())
    })
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The newest release of a GitHub project: its tag, and the address of its file whose name ends
/// with `suffix`.
pub fn newest_release(repo: &str, suffix: &str) -> Result<(String, String), String> {
    let text = agent(Duration::from_secs(30))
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
    Ok((tag, url))
}

/// A small text file's content, when it comes within `within`.
pub fn text(url: &str, within: Duration) -> Result<String, String> {
    agent(within)
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("{url}: {e}"))
}

/// A release file's bytes (at most 256 MB).
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    agent(Duration::from_secs(300))
        .get(url)
        .call()
        .map_err(|e| format!("Download failed: {e}"))?
        .body_mut()
        .as_reader()
        .take(256 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Download failed: {e}"))?;
    Ok(bytes)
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
    // a name of its own: another Ludrift may be writing too
    let tmp = dir.join(format!(".{}.{}.new", tool.name, std::process::id()));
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

    #[test]
    fn a_tool_checked_lately_isnt_asked_for_again() {
        let d = tempfile::tempdir().unwrap();
        let p = install_bytes(d.path(), &YT_DLP, &vec![0u8; 4096], "2026.12.12").unwrap();
        assert_eq!(checked(d.path(), &YT_DLP), None);
        assert!(due(d.path(), &YT_DLP, Duration::from_secs(60)));
        mark_checked(d.path(), &YT_DLP);
        let when = checked(d.path(), &YT_DLP).unwrap();
        assert!(SystemTime::now().duration_since(when).unwrap() < Duration::from_secs(60));
        let day = Duration::from_secs(24 * 60 * 60);
        assert!(!due(d.path(), &YT_DLP, day));
        assert!(due(d.path(), &YT_DLP, Duration::ZERO));
        assert_eq!(ensure(d.path(), &YT_DLP).unwrap(), p);
        assert_eq!(version(d.path(), &YT_DLP).as_deref(), Some("2026.12.12"));
        // nothing left behind but the tool, its version and when it was checked
        let mut names: Vec<String> = std::fs::read_dir(d.path().join("tools"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["yt-dlp", "yt-dlp.checked", "yt-dlp.version"]);
    }

    #[test]
    fn downloads_are_checked_against_their_sums() {
        let sums = "64dc23fc  yt-dlp\n57FB976D  yt-dlp_linux\n13bfe554 *yt-dlp_linux_aarch64\n";
        assert_eq!(sum_of(sums, "yt-dlp_linux").as_deref(), Some("57fb976d"));
        assert_eq!(sum_of(sums, "yt-dlp").as_deref(), Some("64dc23fc"));
        assert_eq!(
            sum_of(sums, "yt-dlp_linux_aarch64").as_deref(),
            Some("13bfe554")
        );
        assert_eq!(sum_of(sums, "yt-dlp_macos"), None);
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
