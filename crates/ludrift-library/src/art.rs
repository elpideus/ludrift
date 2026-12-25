//! Game art from the web (Epic's and GOG's covers, for example), kept in `~/.cache/ludrift/art`:
//! fetched once, then read from disk. Steam's art is already on disk and never comes here.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The biggest picture Ludrift fetches.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// How long an address that gave nothing isn't asked again.
const GONE_FOR: Duration = Duration::from_secs(14 * 24 * 3600);
/// The most memory an animated picture may take: the window keeps all its frames ready to draw.
const MAX_FRAMES_BYTES: u64 = 512 * 1024 * 1024;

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
        .filter(|e| ["jpg", "jpeg", "png", "webp", "gif", "webm"].contains(&e.as_str()))
        .unwrap_or_else(|| "img".into());
    dir.join(format!("{h:016x}.{ext}"))
}

/// The local copy of a URL, if it was fetched before.
pub fn cached(url: &str) -> Option<PathBuf> {
    let f = file_for(&cache_dir(), url);
    f.is_file().then_some(f)
}

/// The mark that an address gives nothing any more (404), beside where its picture would be.
fn mark(dir: &Path, url: &str) -> PathBuf {
    file_for(dir, url).with_extension("gone")
}

fn marked(dir: &Path, url: &str) -> bool {
    std::fs::metadata(mark(dir, url))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < GONE_FOR)
}

/// Whether a picture's address was found to give nothing: it counts as no picture.
pub fn gone(picture: &str) -> bool {
    picture.starts_with("https://") && marked(&cache_dir(), picture)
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
    get(url)?.ok_or_else(|| format!("{url} gives no picture."))
}

/// The same, telling an address that gives nothing (`None`) from a site that doesn't answer.
pub fn get(url: &str) -> Result<Option<PathBuf>, String> {
    if !url.starts_with("https://") {
        return Err(format!("not an https address: {url}"));
    }
    let dir = cache_dir();
    let file = file_for(&dir, url);
    if file.is_file() {
        return Ok(Some(file));
    }
    if marked(&dir, url) {
        return Ok(None);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent();
    let nothing = || {
        // (kept with the pictures: a cache that's emptied asks again)
        std::fs::write(mark(&dir, url), "").map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(None)
    };
    let mut resp = match agent.get(url).call() {
        Ok(r) => r,
        // (Epic's servers say 403 for a picture that isn't there)
        Err(ureq::Error::StatusCode(403 | 404 | 410)) => return nothing(),
        Err(e) => return Err(format!("can't fetch {url}: {e}")),
    };
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't fetch {url}: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!(
            "{url} is larger than {} MB, the most Ludrift fetches for a picture.",
            MAX_BYTES >> 20
        ));
    }
    if bytes.is_empty() {
        return nothing();
    }
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(file))
}

/// The frames of an animated WebP and the size of each; `None`: it isn't one.
fn frames(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let number = |b: &[u8]| b.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
    let (mut at, mut size, mut count) = (12, None, 0);
    while let Some(head) = bytes.get(at..at + 8) {
        match &head[..4] {
            // the canvas: its sides less one, three bytes each, after four of flags
            b"VP8X" => {
                let sides = bytes.get(at + 12..at + 18)?;
                size = Some((number(&sides[..3]) + 1, number(&sides[3..]) + 1));
            }
            b"ANMF" => count += 1,
            _ => {}
        }
        let long = number(&head[4..]) as usize;
        at += 8 + long + long % 2;
    }
    let (width, height) = size?;
    (count > 0).then_some((width, height, count))
}

/// Refuses an animated picture that would take too much memory to draw.
pub fn check_weight(file: &Path) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let Some((width, height, count)) = frames(&bytes) else {
        return Ok(());
    };
    let weight = width * height * 4 * count;
    if weight <= MAX_FRAMES_BYTES {
        return Ok(());
    }
    Err(format!(
        "Too heavy to show: {count} frames of {width}×{height} take {} MB of memory. The most is {} MB.",
        weight >> 20,
        MAX_FRAMES_BYTES >> 20
    ))
}

/// Whether a file is a picture that can be read.
pub fn is_picture(file: &Path) -> bool {
    image::ImageReader::open(file)
        .and_then(|r| r.with_guessed_format())
        .is_ok_and(|r| r.into_dimensions().is_ok())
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

    #[test]
    fn an_address_that_gave_nothing_counts_as_none_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let url = "https://example.com/cover.jpg";
        assert!(!marked(dir.path(), url));
        let file = mark(dir.path(), url);
        assert_ne!(file, file_for(dir.path(), url));
        std::fs::write(&file, "").unwrap();
        assert!(marked(dir.path(), url));
        assert!(!marked(dir.path(), "https://example.com/other.jpg"));
        // asked again after some time
        let old = std::time::SystemTime::now() - GONE_FOR - Duration::from_secs(60);
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(old).unwrap();
        assert!(!marked(dir.path(), url));
    }

    /// An animated WebP's outline: its canvas, and frames with nothing in them.
    fn webp(width: u32, height: u32, frames: usize) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0".to_vec();
        for side in [width - 1, height - 1] {
            b.extend(&side.to_le_bytes()[..3]);
        }
        for _ in 0..frames {
            // an odd length: padded to an even one
            b.extend(b"ANMF\x03\0\0\0abc\0");
        }
        b
    }

    #[test]
    fn a_picture_with_too_many_frames_is_refused() {
        assert_eq!(frames(&webp(600, 900, 66)), Some((600, 900, 66)));
        assert_eq!(frames(&webp(600, 900, 0)), None, "a still one");
        assert_eq!(frames(b"\x89PNG\r\n\x1a\n"), None);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.webp");
        std::fs::write(&file, webp(600, 900, 66)).unwrap();
        assert!(check_weight(&file).is_ok());
        std::fs::write(&file, webp(3840, 1240, 60)).unwrap();
        let why = check_weight(&file).unwrap_err();
        assert!(why.contains("60 frames of 3840×1240 take 1089 MB"), "{why}");
    }
}
