//! Websites' icons, for links and sellers: fetched from the site itself (never from an icon
//! service, which would learn what the user looks at), kept in `~/.cache/ludrift/favicons/` as
//! `<host>.png` for 30 days. An SVG is kept as `<host>.svg` when the site has nothing else. A site
//! without an icon is asked again a day later.

use ludrift_core::rich::{Token, tokens, web_address};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const FRESH_FOR: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const FAILED_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// The most of a home page read: icons are named in its head.
const PAGE_BYTES: u64 = 512 * 1024;
const ICON_BYTES: u64 = 1024 * 1024;
/// Icons tried at most, for one site.
const TRIES: usize = 6;
/// Icons are kept at most this wide and high.
const MAX_SIDE: u32 = 128;
/// Names the program, nothing about the user.
const USER_AGENT: &str = "Ludrift/0.1 (Linux game launcher)";

pub fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("favicons")
}

/// An answer from the web: the address it came from in the end (after redirects), and its bytes.
pub struct Answer {
    pub url: String,
    pub bytes: Vec<u8>,
}

/// Fetches an address, reading at most so many bytes.
pub type Get<'a> = dyn Fn(&str, u64) -> Result<Answer, String> + 'a;

/// The local icon of the site `url` is on.
pub fn fetch(url: &str) -> Result<PathBuf, String> {
    fetch_with(&cache_dir(), url, &get)
}

/// [`fetch`], keeping icons in `dir` and fetching with `get`.
pub fn fetch_with(dir: &Path, url: &str, get: &Get<'_>) -> Result<PathBuf, String> {
    let (origin, host) = site(url).ok_or_else(|| format!("not a web address: {url}"))?;
    let png = dir.join(format!("{host}.png"));
    let svg = dir.join(format!("{host}.svg"));
    let none = dir.join(format!("{host}.none"));
    let kept = [&png, &svg].into_iter().find(|f| f.is_file()).cloned();
    if let Some(f) = &kept
        && younger(f, FRESH_FOR)
    {
        return Ok(f.clone());
    }
    if younger(&none, FAILED_FOR) {
        return kept.ok_or_else(|| format!("{host} has no icon"));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (file, bytes) = match find(&origin, &host, get) {
        Some(Icon::Png(bytes)) => (png.clone(), bytes),
        Some(Icon::Svg(bytes)) => (svg.clone(), bytes),
        None => {
            let _ = std::fs::write(&none, b"");
            // an older icon, while the site doesn't give one
            return kept.ok_or_else(|| format!("{host} has no icon"));
        }
    };
    let part = file.with_extension("part");
    std::fs::write(&part, &bytes).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    for other in [&png, &svg, &none] {
        if *other != file {
            let _ = std::fs::remove_file(other);
        }
    }
    Ok(file)
}

fn younger(file: &Path, than: Duration) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < than)
}

/// A site's origin (`https://www.gog.com`) and its host for a file name (`www.gog.com`).
fn site(url: &str) -> Option<(String, String)> {
    let url = web_address(url)?;
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?.to_ascii_lowercase();
    let host = authority.split(':').next()?.trim_end_matches('.');
    let ok = !host.is_empty()
        && !host.starts_with('.')
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    ok.then(|| (format!("{scheme}://{authority}"), host.to_string()))
}

/// `https://host:port`, from any address on it.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    Some(format!("{scheme}://{authority}"))
}

/// An icon's address in a page, made whole.
fn resolve(page: &str, href: &str) -> Option<String> {
    let href = href.trim();
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return web_address(href);
    }
    let (scheme, _) = page.split_once("://")?;
    if let Some(rest) = href.strip_prefix("//") {
        return web_address(&format!("{scheme}://{rest}"));
    }
    if lower.starts_with("data:") || (href.contains(':') && !href.starts_with('/')) {
        return None;
    }
    let origin = origin_of(page)?;
    if href.starts_with('/') {
        return web_address(&format!("{origin}{href}"));
    }
    // beside the page
    let path = page[origin.len()..].split(['?', '#']).next().unwrap_or("");
    let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
    web_address(&format!("{origin}{folder}/{href}"))
}

/// The icons a home page names, the best first: pictures of 64 pixels or a little more, then
/// bigger ones, then smaller ones and ones of unknown size, then SVGs. Only what its head says.
pub fn icon_links(html: &str, page: &str) -> Vec<String> {
    let mut found: Vec<((u8, u32), String)> = Vec::new();
    for token in tokens(html) {
        let Token::Tag(tag) = token else { continue };
        if tag.name == "body" || (tag.name == "head" && tag.closing) {
            break;
        }
        if tag.name != "link" || tag.closing {
            continue;
        }
        let rel = tag.attr("rel").unwrap_or("").to_ascii_lowercase();
        let rel: Vec<&str> = rel.split_whitespace().collect();
        let touch = rel
            .iter()
            .any(|r| *r == "apple-touch-icon" || *r == "apple-touch-icon-precomposed");
        if !touch && !rel.contains(&"icon") {
            continue;
        }
        let Some(url) = tag.attr("href").and_then(|h| resolve(page, h)) else {
            continue;
        };
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = tag.attr("type").unwrap_or("").to_ascii_lowercase();
        let svg = kind.contains("svg") || path.ends_with(".svg");
        // the biggest of "16x16 32x32"; Apple's icons are 180 when they don't say
        let size = tag
            .attr("sizes")
            .unwrap_or("")
            .split_whitespace()
            .filter_map(|s| {
                s.to_ascii_lowercase()
                    .split_once('x')?
                    .0
                    .parse::<u32>()
                    .ok()
            })
            .max()
            .or(touch.then_some(180));
        let rank = match size {
            _ if svg => (3, 0),
            Some(s) if s >= 64 => (0, s - 64),
            Some(s) if s >= 32 => (1, 64 - s),
            Some(s) => (2, 64 - s.min(64)),
            None => (2, 0),
        };
        if !found.iter().any(|(_, u)| *u == url) {
            found.push((rank, url));
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, url)| url).collect()
}

enum Icon {
    Png(Vec<u8>),
    Svg(Vec<u8>),
}

fn looks_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    head.contains("<svg") && !head.contains("<html")
}

/// The site's icon: what its home page names, else its `/favicon.ico`, else the main site's
/// (`store.epicgames.com`: `www.epicgames.com`). A picture of 32 pixels or more is taken at once;
/// else the biggest found, else an SVG.
fn find(origin: &str, host: &str, get: &Get<'_>) -> Option<Icon> {
    let mut tries = Vec::new();
    let mut home = origin.to_string();
    if let Ok(page) = get(&format!("{origin}/"), PAGE_BYTES) {
        home = origin_of(&page.url).unwrap_or(home);
        tries.extend(icon_links(&String::from_utf8_lossy(&page.bytes), &page.url));
    }
    tries.push(format!("{home}/favicon.ico"));
    tries.push(format!("{origin}/favicon.ico"));
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() > 2 && labels[0] != "www" {
        tries.push(format!("https://www.{}/favicon.ico", labels[1..].join(".")));
    }
    let mut seen = Vec::new();
    tries.retain(|t| {
        let new = !seen.contains(t);
        seen.push(t.clone());
        new
    });
    let (mut best, mut svg): (Option<image::DynamicImage>, Option<Vec<u8>>) = (None, None);
    for url in tries.iter().take(TRIES) {
        let Ok(answer) = get(url, ICON_BYTES) else {
            continue;
        };
        if looks_svg(&answer.bytes) {
            svg.get_or_insert(answer.bytes);
            continue;
        }
        let Ok(picture) = image::load_from_memory(&answer.bytes) else {
            continue;
        };
        let side = picture.width().min(picture.height());
        if side >= 32 {
            return png(picture).map(Icon::Png);
        }
        if best
            .as_ref()
            .is_none_or(|b| side > b.width().min(b.height()))
        {
            best = Some(picture);
        }
    }
    best.and_then(png)
        .map(Icon::Png)
        .or_else(|| svg.map(Icon::Svg))
}

/// A picture as a PNG, at most [`MAX_SIDE`] pixels wide and high.
fn png(picture: image::DynamicImage) -> Option<Vec<u8>> {
    let picture = if picture.width() > MAX_SIDE || picture.height() > MAX_SIDE {
        picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        picture
    };
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(picture.to_rgba8())
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}

fn get(url: &str, limit: u64) -> Result<Answer, String> {
    use ureq::ResponseExt as _;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut answer = agent.get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let url = answer.get_uri().to_string();
    let mut bytes = Vec::new();
    answer
        .body_mut()
        .as_reader()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(Answer { url, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn picture(side: u32, format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(side, side, image::Rgba([200, 30, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(path).unwrap()
    }

    /// A pretend web: address → answer; `asked` keeps what was fetched.
    struct Web {
        pages: HashMap<String, (String, Vec<u8>)>,
        asked: RefCell<Vec<String>>,
    }

    impl Web {
        fn new(pages: &[(&str, &str, Vec<u8>)]) -> Web {
            Web {
                pages: pages
                    .iter()
                    .map(|(u, end, b)| (u.to_string(), (end.to_string(), b.clone())))
                    .collect(),
                asked: RefCell::new(Vec::new()),
            }
        }

        fn get(&self, url: &str, _limit: u64) -> Result<Answer, String> {
            self.asked.borrow_mut().push(url.to_string());
            match self.pages.get(url) {
                Some((end, bytes)) => Ok(Answer {
                    url: end.clone(),
                    bytes: bytes.clone(),
                }),
                None => Err(format!("{url}: 404")),
            }
        }
    }

    fn side(file: &Path) -> u32 {
        image::open(file).unwrap().width()
    }

    #[test]
    fn icons_a_home_page_names_best_first() {
        // driffle.com's head, December 2026: relative addresses
        let links = icon_links(&fixture("head-driffle.com.html"), "https://driffle.com/it");
        assert_eq!(
            links,
            [
                "https://driffle.com/site-assets/apple-touch-icon.png",
                "https://driffle.com/site-assets/favicon-32x32.png",
                "https://driffle.com/site-assets/favicon.ico",
                "https://driffle.com/site-assets/favicon-16x16.png",
            ]
        );
        // fanatical.com's: a CDN, Safari's mask icon left out
        let links = icon_links(
            &fixture("head-www.fanatical.com.html"),
            "https://www.fanatical.com/en/",
        );
        assert_eq!(
            links[0],
            "https://cdn.fanatical.com/production/icons/fanatical-icon-apple-touch-icon-152x152.png"
        );
        assert_eq!(links.len(), 5);
        assert!(links.iter().all(|l| !l.ends_with(".svg")));
        // only the head counts; addresses beside the page
        let html = "<head><link rel=icon href=\"i/a.png\" sizes=\"any\" type=\"image/svg+xml\">\
            <link rel=\"icon\" href=\"data:image/png;base64,AAAA\"></head><body><link rel=icon href=/b.png sizes=64x64>";
        assert_eq!(
            icon_links(html, "https://x.y/en/home?q=1"),
            ["https://x.y/en/i/a.png"]
        );
    }

    #[test]
    fn the_best_picture_becomes_a_small_png() {
        let dir = tempfile::tempdir().unwrap();
        let web = Web::new(&[
            (
                "https://driffle.com/",
                "https://driffle.com/it",
                fixture("head-driffle.com.html").into_bytes(),
            ),
            (
                "https://driffle.com/site-assets/apple-touch-icon.png",
                "",
                picture(180, image::ImageFormat::Png),
            ),
        ]);
        let get = |u: &str, l: u64| web.get(u, l);
        let file = fetch_with(dir.path(), "https://driffle.com/some/game?x=1", &get).unwrap();
        assert_eq!(file, dir.path().join("driffle.com.png"));
        assert_eq!(side(&file), MAX_SIDE);
        // kept: no second visit
        let asked = web.asked.borrow().len();
        fetch_with(dir.path(), "https://driffle.com/", &get).unwrap();
        assert_eq!(web.asked.borrow().len(), asked);
    }

    #[test]
    fn a_favicon_ico_when_the_home_page_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let web = Web::new(&[(
            "https://www.g2a.com/favicon.ico",
            "",
            picture(48, image::ImageFormat::Ico),
        )]);
        let get = |u: &str, l: u64| web.get(u, l);
        let file = fetch_with(dir.path(), "https://www.g2a.com/x", &get).unwrap();
        assert_eq!(side(&file), 48);
        // the main site's icon for a store's own host
        let web = Web::new(&[(
            "https://www.epicgames.com/favicon.ico",
            "",
            picture(32, image::ImageFormat::Ico),
        )]);
        let get = |u: &str, l: u64| web.get(u, l);
        let file = fetch_with(dir.path(), "https://store.epicgames.com/", &get).unwrap();
        assert_eq!(file, dir.path().join("store.epicgames.com.png"));
    }

    #[test]
    fn small_icons_svgs_and_none() {
        let dir = tempfile::tempdir().unwrap();
        // only a 16-pixel icon: taken anyway
        let web = Web::new(&[(
            "https://small.example/favicon.ico",
            "",
            picture(16, image::ImageFormat::Ico),
        )]);
        let get = |u: &str, l: u64| web.get(u, l);
        assert_eq!(
            side(&fetch_with(dir.path(), "https://small.example", &get).unwrap()),
            16
        );
        // only an SVG: kept as it is
        let svg = b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec();
        let web = Web::new(&[
            (
                "https://vector.example/",
                "https://vector.example/",
                b"<link rel=\"icon\" href=\"/i.svg\">".to_vec(),
            ),
            ("https://vector.example/i.svg", "", svg.clone()),
            // a web page where the icon should be
            (
                "https://vector.example/favicon.ico",
                "",
                b"<html>not here</html>".to_vec(),
            ),
        ]);
        let get = |u: &str, l: u64| web.get(u, l);
        let file = fetch_with(dir.path(), "https://vector.example/a", &get).unwrap();
        assert_eq!(file, dir.path().join("vector.example.svg"));
        assert_eq!(std::fs::read(&file).unwrap(), svg);
        // none: remembered for a day
        let web = Web::new(&[]);
        let get = |u: &str, l: u64| web.get(u, l);
        assert!(fetch_with(dir.path(), "https://none.example/", &get).is_err());
        let asked = web.asked.borrow().len();
        assert!(asked > 0);
        assert!(fetch_with(dir.path(), "https://none.example/", &get).is_err());
        assert_eq!(web.asked.borrow().len(), asked);
    }

    #[test]
    fn only_web_addresses_and_plain_hosts() {
        assert_eq!(
            site("https://user@Www.Gog.com:443/en/game?x"),
            Some(("https://www.gog.com:443".into(), "www.gog.com".into()))
        );
        assert_eq!(site("ftp://x.y"), None);
        assert_eq!(site("https://../etc"), None);
        assert_eq!(site("https://a b/"), None);
        let dir = tempfile::tempdir().unwrap();
        let web = Web::new(&[]);
        let get = |u: &str, l: u64| web.get(u, l);
        assert!(fetch_with(dir.path(), "file:///etc/passwd", &get).is_err());
        assert!(web.asked.borrow().is_empty());
    }
}
