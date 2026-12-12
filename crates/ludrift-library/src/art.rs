//! Game art from the web (Epic's and GOG's covers, for example), kept in `~/.cache/ludrift/art`:
//! fetched once, then read from disk. Steam's art is already on disk and never comes here.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The biggest picture Ludrift fetches.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("art")
}

/// The file a URL is kept in: a stable hash of the URL (FNV-1a), with the URL's extension.
pub fn file_for(dir: &Path, url: &str) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| ["jpg", "jpeg", "png", "webp", "gif"].contains(&e.as_str()))
        .unwrap_or_else(|| "img".into());
    dir.join(format!("{h:016x}.{ext}"))
}

/// The local copy of a URL, if it was fetched before.
pub fn cached(url: &str) -> Option<PathBuf> {
    let f = file_for(&cache_dir(), url);
    f.is_file().then_some(f)
}

/// Art as front ends get it: a web address becomes its local copy once that exists.
pub fn local(art: Option<String>) -> Option<String> {
    match art {
        Some(u) if u.starts_with("https://") => {
            Some(cached(&u).map_or(u, |p| p.display().to_string()))
        }
        other => other,
    }
}

/// Fetches a picture into the cache (once) and gives its local path. Only https.
pub fn fetch(url: &str) -> Result<PathBuf, String> {
    if !url.starts_with("https://") {
        return Err(format!("not an https address: {url}"));
    }
    let dir = cache_dir();
    let file = file_for(&dir, url);
    if file.is_file() {
        return Ok(file);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("can't fetch {url}: {e}"))?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't fetch {url}: {e}"))?;
    if bytes.is_empty() {
        return Err(format!("{url}: empty"));
    }
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_stable_and_keep_the_extension() {
        let d = Path::new("/c");
        let a = file_for(d, "https://example.com/a/cover.JPG?w=300");
        assert_eq!(a, file_for(d, "https://example.com/a/cover.JPG?w=300"));
        assert_eq!(a.extension().unwrap(), "jpg");
        assert_ne!(a, file_for(d, "https://example.com/a/cover.JPG?w=600"));
        assert_eq!(
            file_for(d, "https://cdn.example.com/item/abc")
                .extension()
                .unwrap(),
            "img"
        );
        assert!(fetch("http://example.com/x.jpg").is_err(), "only https");
    }
}
