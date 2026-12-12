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
