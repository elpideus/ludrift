//! A YouTube video in Ludrift's own player (`videos.stream`). yt-dlp, Ludrift's own copy (fetched
//! from its GitHub releases like Ludrift's other tools, `ludrift_runtimes::tools`, and kept
//! current), lists the video's streams; the best picture up to 1080p, H.264 or VP9, is taken with
//! its sound.
//!
//! Above 360p YouTube keeps the sound apart from the picture. Its HLS streams come in pieces a few
//! seconds long: GStreamer seeks in them and keeps picture and sound together. (In YouTube's plain
//! files it can't seek, and a second file's sound doesn't follow a seek.) So Ludrift writes a small
//! HLS playlist of its own, in its cache, naming the picture's streams (the best first; the smaller
//! ones serve a slow connection) and the sound's. The player opens it as any HLS trailer. A video
//! with no HLS stream plays from a file holding both, when YouTube gives one.
//!
//! Only the video's id goes to YouTube. yt-dlp reads no configuration, plugins or cookies, runs no
//! JavaScript runtime of the system's, and keeps its cache in Ludrift's. YouTube's addresses expire
//! (in about 6 hours) and work only from the connection that asked, so an answer is kept an hour at
//! most.

use crate::DAY;
use ludrift_core::VideoStream;
use ludrift_runtimes::tools;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Pictures up to this size: their height, or their width when upright.
const MAX_SIDE: u64 = 1080;
/// An answer is kept this long at most (seconds)…
const KEEP: i64 = 60 * 60;
/// …and not once YouTube's addresses expire sooner than this.
const MARGIN: i64 = 10 * 60;
/// yt-dlp gets this long to answer.
const TIMEOUT: Duration = Duration::from_secs(60);
/// After yt-dlp fails, a newer one is looked for when GitHub wasn't asked for this long.
const RECHECK: Duration = Duration::from_secs(60 * 60);

/// What the player plays for the YouTube video at `url` (an address or its id). `fresh`: ask
/// YouTube again even when an answer from the last hour is kept.
pub fn stream(
    url: &str,
    fresh: bool,
    cache_dir: &Path,
    runtimes: &Path,
) -> Result<VideoStream, String> {
    let id = video_id(url).ok_or_else(|| format!("Not a YouTube video: {url}"))?;
    let ask = |id: &str| ask_yt_dlp(id, runtimes, &cache_dir.join("yt-dlp"));
    stream_with(&id, fresh, cache_dir, &ask)
}

/// `ask`: yt-dlp's answer for a video id.
pub(crate) fn stream_with(
    id: &str,
    fresh: bool,
    cache_dir: &Path,
    ask: &dyn Fn(&str) -> Result<Value, String>,
) -> Result<VideoStream, String> {
    let dir = cache_dir.join("youtube");
    let file = dir.join(format!("{id}.json"));
    let now = now();
    if !fresh
        && let Some(kept) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Kept>(&t).ok())
            .filter(|k| k.usable(now) && k.stream.id == id)
    {
        return kept.put(&dir);
    }
    tidy(&dir);
    let (mut stream, playlist) = pick(&ask(id)?)?;
    stream.id = id.to_string();
    let kept = Kept {
        saved: now,
        stream,
        playlist,
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Ok(text) = serde_json::to_string(&kept) {
        let _ = std::fs::write(&file, text);
    }
    kept.put(&dir)
}

/// An answer, as kept in the cache.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// When yt-dlp gave it (Unix seconds).
    saved: i64,
    stream: VideoStream,
    /// Ludrift's HLS playlist of the video. None: `stream.url` is YouTube's file itself.
    playlist: Option<String>,
}

impl Kept {
    fn usable(&self, now: i64) -> bool {
        (0..KEEP).contains(&(now - self.saved))
            && self.stream.expires.is_none_or(|e| e - now > MARGIN)
    }

    /// The stream, its playlist written where the player reads it.
    fn put(mut self, dir: &Path) -> Result<VideoStream, String> {
        if let Some(text) = &self.playlist {
            let file = dir.join(format!("{}.m3u8", self.stream.id));
            let part = dir.join(format!(".{}.{}.m3u8", self.stream.id, std::process::id()));
            std::fs::create_dir_all(dir)
                .and_then(|_| std::fs::write(&part, text))
                .and_then(|_| std::fs::rename(&part, &file))
                .map_err(|e| format!("{}: {e}", file.display()))?;
            self.stream.url = file_uri(&file);
        }
        Ok(self.stream)
    }
}

/// Removes what's older than a day: its addresses have long expired.
fn tidy(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > DAY);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// YouTube's id for a video, from its address (`watch?v=`, `youtu.be/`, `shorts/`, `embed/`,
/// `live/`) or the id itself.
pub(crate) fn video_id(text: &str) -> Option<String> {
    let is_id = |s: &str| {
        s.len() == 11
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let text = text.trim();
    if is_id(text) {
        return Some(text.to_string());
    }
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let id = match host {
        "youtu.be" => path.split(['?', '#', '/']).next(),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => {
            match path.strip_prefix("watch") {
                Some(query) => query
                    .trim_start_matches('?')
                    .split(['&', '#'])
                    .find_map(|kv| kv.strip_prefix("v=")),
                None => ["shorts/", "embed/", "live/", "v/"]
                    .iter()
                    .find_map(|p| path.strip_prefix(p))
                    .and_then(|r| r.split(['?', '#', '/']).next()),
            }
        }
        _ => None,
    }?;
    is_id(id).then(|| id.to_string())
}

/// The picture's codecs the player decodes (`ludrift_video::missing` checks both).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Codec {
    Vp9,
    /// Ahead of VP9 at the same size: the graphics card decodes it nearly everywhere.
    H264,
}

/// One of YouTube's pictures.
struct Picture<'a> {
    url: &'a str,
    hls: bool,
    codec: Codec,
    /// As YouTube names it (`avc1.64002A`), for the playlist.
    codecs: &'a str,
    /// Its sound's codec, when the sound comes in it.
    sound: Option<&'a str>,
    width: u64,
    height: u64,
    fps: Option<f64>,
    kbps: Option<f64>,
}

impl<'a> Picture<'a> {
    fn of(f: &'a Value) -> Option<Picture<'a>> {
        let codecs = f["vcodec"].as_str()?;
        let codec = match codecs.split('.').next()? {
            "avc1" | "avc3" | "h264" => Codec::H264,
            "vp09" | "vp9" => Codec::Vp9,
            _ => return None,
        };
        // HDR pictures would show washed out
        let sdr = f["dynamic_range"].as_str().is_none_or(|r| r == "SDR");
        if !sdr || f["has_drm"].as_bool() == Some(true) {
            return None;
        }
        let (width, height) = (f["width"].as_u64()?, f["height"].as_u64()?);
        if width.min(height) > MAX_SIDE || width == 0 || height == 0 {
            return None;
        }
        let protocol = f["protocol"].as_str().unwrap_or("");
        Some(Picture {
            url: usable_url(f)?,
            hls: protocol.starts_with("m3u8"),
            codec,
            codecs,
            sound: sound_codec(f),
            width,
            height,
            fps: f["fps"].as_f64().filter(|r| *r > 0.0),
            kbps: f["tbr"].as_f64().filter(|r| *r > 0.0),
        })
    }

    /// Better first: bigger, smoother, H.264, more bits.
    fn rank(&self) -> (u64, u64, Codec, u64) {
        (
            self.width.min(self.height),
            self.fps.unwrap_or(0.0).round() as u64,
            self.codec,
            self.kbps.unwrap_or(0.0) as u64,
        )
    }

    /// Its bits a second, for the playlist; a guess from its size when YouTube doesn't say.
    fn bits(&self) -> u64 {
        match self.kbps {
            Some(k) => (k * 1000.0) as u64,
            None => self.width * self.height * self.fps.unwrap_or(30.0) as u64 / 10,
        }
    }
}

/// The address, when it's one to hand on: https, nothing that would break a playlist's line.
fn usable_url(f: &Value) -> Option<&str> {
    f["url"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .filter(|u| !u.contains(['"', '\n', '\r', ' ']))
}

/// The sound's codec in a format: None when it has none. yt-dlp leaves it out (null) for HLS sound
/// it hasn't looked into.
fn sound_codec(f: &Value) -> Option<&str> {
    f["acodec"].as_str().filter(|c| *c != "none")
}

fn is_sound(f: &Value) -> bool {
    f["vcodec"].as_str() == Some("none") && f["acodec"].as_str() != Some("none")
}

/// The sound to play with HLS pictures: the original language first, then the better one.
fn hls_sound(formats: &[Value]) -> Option<&Value> {
    formats
        .iter()
        .filter(|f| {
            is_sound(f)
                && f["protocol"]
                    .as_str()
                    .is_some_and(|p| p.starts_with("m3u8"))
        })
        .filter(|f| usable_url(f).is_some())
        .max_by_key(|f| {
            let note = f["format_note"].as_str().unwrap_or("").to_lowercase();
            (
                f["language_preference"].as_i64().unwrap_or(0),
                note.contains("original"),
                f["source_preference"].as_i64().unwrap_or(0),
                note.contains("high"),
                f["tbr"].as_f64().unwrap_or(0.0) as u64,
            )
        })
}

/// What to play from yt-dlp's answer, and Ludrift's playlist for it (None: the url is YouTube's
/// file itself).
fn pick(info: &Value) -> Result<(VideoStream, Option<String>), String> {
    let id = info["id"].as_str().unwrap_or("").to_string();
    let status = info["live_status"].as_str();
    if info["is_live"].as_bool() == Some(true) || status == Some("is_live") {
        return Err("Live streams don't play here.".into());
    }
    if status == Some("is_upcoming") {
        return Err("This video isn't out yet.".into());
    }
    let formats = info["formats"].as_array().map_or(&[][..], Vec::as_slice);
    let pictures: Vec<Picture> = formats.iter().filter_map(Picture::of).collect();
    let any_sound = formats.iter().any(is_sound);
    let mut stream = VideoStream {
        id,
        duration_secs: info["duration"].as_f64(),
        ..VideoStream::default()
    };
    // HLS: the picture's streams with their sound, or with the sound apart
    if let Some(top) = pictures.iter().filter(|p| p.hls).max_by_key(|p| p.rank()) {
        let apart = hls_sound(formats);
        if top.sound.is_some() || apart.is_some() || !any_sound {
            let muxed = top.sound.is_some();
            let mut family: Vec<&Picture> = pictures
                .iter()
                .filter(|p| p.hls && p.codec == top.codec && p.sound.is_some() == muxed)
                .collect();
            family.sort_by_key(|p| std::cmp::Reverse(p.rank()));
            family.dedup_by_key(|p| (p.width, p.height, p.fps.map(|f| f.round() as u64)));
            let apart = apart.filter(|_| !muxed);
            let mut urls: Vec<&str> = family.iter().map(|p| p.url).collect();
            urls.extend(apart.and_then(usable_url));
            stream.width = top.width as u32;
            stream.height = top.height as u32;
            stream.fps = top.fps;
            stream.sound = muxed || apart.is_some();
            stream.expires = urls.iter().filter_map(|u| expires(u)).min();
            return Ok((stream, Some(playlist(&family, apart))));
        }
    }
    // a file holding picture and sound
    let files = pictures.iter().filter(|p| !p.hls && p.sound.is_some());
    if let Some(file) = files.max_by_key(|p| p.rank()) {
        stream.url = file.url.to_string();
        stream.width = file.width as u32;
        stream.height = file.height as u32;
        stream.fps = file.fps;
        stream.sound = true;
        stream.expires = expires(file.url);
        return Ok((stream, None));
    }
    Err("YouTube gave no stream Ludrift plays.".into())
}

/// Ludrift's HLS playlist: the pictures, best first, and the sound apart when there's one.
fn playlist(pictures: &[&Picture], sound: Option<&Value>) -> String {
    let mut text = String::from("#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    let sound_url = sound.and_then(usable_url);
    if let Some(url) = sound_url {
        text.push_str(&format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound\",NAME=\"Sound\",DEFAULT=YES,AUTOSELECT=YES,URI=\"{url}\"\n"
        ));
    }
    let sound_kbps = sound.map_or(0.0, |s| s["tbr"].as_f64().unwrap_or(128.0));
    let plain = |c: &&str| c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.');
    for p in pictures {
        let mut attrs = vec![
            format!("BANDWIDTH={}", p.bits() + (sound_kbps * 1000.0) as u64),
            format!("RESOLUTION={}x{}", p.width, p.height),
        ];
        if let Some(fps) = p.fps {
            attrs.push(format!("FRAME-RATE={fps:.3}"));
        }
        let codecs: Vec<&str> = [Some(p.codecs), p.sound.or(sound.and_then(sound_codec))]
            .into_iter()
            .flatten()
            .filter(plain)
            .collect();
        attrs.push(format!("CODECS=\"{}\"", codecs.join(",")));
        if sound_url.is_some() {
            attrs.push("AUDIO=\"sound\"".into());
        }
        text.push_str(&format!(
            "#EXT-X-STREAM-INF:{}\n{}\n",
            attrs.join(","),
            p.url
        ));
    }
    text
}

/// When a YouTube address stops working (`…/expire/1797383774/…` or `…&expire=1797383774`).
fn expires(url: &str) -> Option<i64> {
    ["/expire/", "?expire=", "&expire="].iter().find_map(|key| {
        let at = url.find(key)? + key.len();
        let digits: String = url[at..].chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// `file://` and the path, percent-encoded.
fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                uri.push(b as char)
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

/// yt-dlp's answer for the video, from Ludrift's copy. A newer yt-dlp is looked for once a day,
/// after the answer (nobody waits on it), and at once when yt-dlp fails: YouTube changes, and a
/// yt-dlp that follows comes out within days.
fn ask_yt_dlp(id: &str, runtimes: &Path, cache: &Path) -> Result<Value, String> {
    let tool = &tools::YT_DLP;
    let yt_dlp = tools::ensure(runtimes, tool)?;
    let failed = match run_yt_dlp(&yt_dlp, id, cache) {
        Ok(info) => {
            if tools::due(runtimes, tool, DAY) {
                let runtimes = runtimes.to_path_buf();
                std::thread::spawn(move || {
                    if let Err(e) = tools::update_if_newer(&runtimes, &tools::YT_DLP) {
                        eprintln!("ludrift: yt-dlp not updated: {e}");
                    }
                });
            }
            return Ok(info);
        }
        Err(e) => e,
    };
    if tools::due(runtimes, tool, RECHECK)
        && let Ok(Some(_)) = tools::update_if_newer(runtimes, tool)
    {
        return run_yt_dlp(&yt_dlp, id, cache);
    }
    Err(failed)
}

/// Runs yt-dlp for one video, reading nothing of the user's: no configuration, plugins, cookies or
/// JavaScript runtime. Its cache goes in `cache`.
fn run_yt_dlp(yt_dlp: &Path, id: &str, cache: &Path) -> Result<Value, String> {
    use std::os::unix::process::CommandExt as _;
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let mut child = Command::new(yt_dlp)
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-js-runtimes",
            "--no-playlist",
            "--dump-single-json",
            "--no-progress",
            "--socket-timeout",
            "20",
            "--cache-dir",
        ])
        .arg(cache)
        .arg("--")
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .current_dir(cache)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // its own group: stopped with the program it starts inside
        .process_group(0)
        .spawn()
        .map_err(|e| format!("yt-dlp didn't start: {e}"))?;
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(64 * 1024 * 1024).read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                stop_group(&mut child);
                break None;
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    let Some(status) = status else {
        return Err("YouTube didn't answer in time.".into());
    };
    if !status.success() {
        return Err(yt_dlp_error(&err).unwrap_or_else(|| format!("yt-dlp stopped ({status}).")));
    }
    serde_json::from_slice(&out).map_err(|e| format!("yt-dlp's answer is unreadable: {e}."))
}

/// Stops yt-dlp and what it started: asked first, then made to.
fn stop_group(child: &mut std::process::Child) {
    let group = -(child.id() as i32);
    // SAFETY: kill only sends a signal to the group yt-dlp leads
    unsafe { libc::kill(group, libc::SIGTERM) };
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(2) {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: as above
    unsafe { libc::kill(group, libc::SIGKILL) };
    let _ = child.wait();
}

/// yt-dlp's error, in plain words: what YouTube said, without yt-dlp's advice on its options.
fn yt_dlp_error(stderr: &str) -> Option<String> {
    let line = stderr
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("ERROR:"))?
        .trim();
    // `[youtube] <id>: …`
    let said = line
        .strip_prefix('[')
        .and_then(|r| r.split_once("] "))
        .map_or(line, |(_, rest)| rest);
    let said = match said.split_once(": ") {
        Some((id, rest)) if video_id(id).as_deref() == Some(id) => rest,
        _ => said,
    };
    let lower = said.to_lowercase();
    if [
        "urlopen error",
        "name resolution",
        "timed out",
        "connection",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        return Some("YouTube didn't answer.".into());
    }
    let kept: Vec<&str> = said
        .split(". ")
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains("--") && !s.contains("http"))
        .collect();
    let text = kept.join(". ");
    let text = text.trim_end_matches('.');
    (!text.is_empty()).then(|| format!("YouTube: {text}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        let path = format!(
            "{}/tests/fixtures/yt-dlp-8WP6qnR5NXM.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn ids_from_addresses() {
        let id = Some("8WP6qnR5NXM".to_string());
        for text in [
            "8WP6qnR5NXM",
            " https://www.youtube.com/watch?v=8WP6qnR5NXM ",
            "https://www.youtube.com/watch?feature=share&v=8WP6qnR5NXM&t=30s",
            "http://m.youtube.com/watch?v=8WP6qnR5NXM",
            "youtube.com/watch?v=8WP6qnR5NXM",
            "https://youtu.be/8WP6qnR5NXM?t=12",
            "https://www.youtube.com/shorts/8WP6qnR5NXM",
            "https://www.youtube.com/embed/8WP6qnR5NXM?autoplay=1",
            "https://www.youtube-nocookie.com/embed/8WP6qnR5NXM",
            "https://www.youtube.com/live/8WP6qnR5NXM",
        ] {
            assert_eq!(video_id(text), id, "{text}");
        }
        for text in [
            "",
            "8WP6qnR5NX",
            "https://www.youtube.com/watch?v=8WP6qnR5NX",
            "https://vimeo.com/8WP6qnR5NXM",
            "https://evil.example/youtube.com/watch?v=8WP6qnR5NXM",
            "https://www.youtube.com/watch?v=8WP6qnR5NXM%22",
            "https://www.youtube.com/@gameranx",
        ] {
            assert_eq!(video_id(text), None, "{text}");
        }
    }

    #[test]
    fn hls_pictures_up_to_1080p_with_the_sound_apart() {
        let (stream, playlist) = pick(&fixture()).unwrap();
        assert_eq!(stream.id, "8WP6qnR5NXM");
        assert_eq!((stream.width, stream.height), (1920, 1080));
        assert_eq!(stream.fps, Some(60.0));
        assert!(stream.sound);
        assert_eq!(stream.duration_secs, Some(499.0));
        assert_eq!(stream.expires, Some(1_797_383_774));
        let text = playlist.unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[..2], ["#EXTM3U", "#EXT-X-INDEPENDENT-SEGMENTS"]);
        // the better of YouTube's two HLS sounds (234, AAC at 128 kb/s)
        assert!(lines[2].starts_with("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound\","));
        assert!(lines[2].ends_with("/itag/234/source/youtube/playlist/index.m3u8\""));
        // H.264 only (YouTube's 1080p comes in VP9 too), best first, nothing above 1080p
        let variants: Vec<(&str, &str)> = lines[3..]
            .chunks(2)
            .map(|pair| (pair[0], pair[1]))
            .collect();
        // the picture's bits and the sound's (128 kb/s when yt-dlp doesn't say)
        assert_eq!(
            variants[0].0,
            "#EXT-X-STREAM-INF:BANDWIDTH=6339663,RESOLUTION=1920x1080,FRAME-RATE=60.000,\
             CODECS=\"avc1.64002A\",AUDIO=\"sound\""
        );
        let itags: Vec<&str> = variants
            .iter()
            .map(|(_, url)| {
                url.split("/itag/")
                    .nth(1)
                    .unwrap()
                    .split('/')
                    .next()
                    .unwrap()
            })
            .collect();
        assert_eq!(itags, ["312", "311", "231", "230", "229", "269"]);
        assert!(variants.iter().all(|(inf, _)| inf.contains("avc1.")));
    }

    #[test]
    fn without_hls_a_file_with_both() {
        let f = |id: &str, protocol: &str, vcodec: &str, acodec: &str, h: u64| {
            json!({
                "format_id": id, "protocol": protocol, "vcodec": vcodec, "acodec": acodec,
                "width": h * 16 / 9, "height": h, "fps": 30, "tbr": 500,
                "url": format!("https://rr1---sn-test.googlevideo.com/videoplayback?expire=1797383774&itag={id}"),
            })
        };
        let info = json!({
            "id": "aaaaaaaaaaa", "duration": 60, "live_status": "not_live",
            "formats": [
                f("18", "https", "avc1.42001E", "mp4a.40.2", 360),
                f("137", "https", "avc1.640028", "none", 1080),
                f("140", "https", "none", "mp4a.40.2", 0),
                f("22", "https", "av01.0.08M.08", "opus", 720),
            ],
        });
        let (stream, playlist) = pick(&info).unwrap();
        assert_eq!(playlist, None);
        assert!(stream.url.ends_with("&itag=18"));
        assert_eq!(
            (stream.width, stream.height, stream.sound),
            (640, 360, true)
        );
        assert_eq!(stream.expires, Some(1_797_383_774));
    }

    #[test]
    fn a_video_without_sound_and_one_without_streams() {
        let picture = json!({
            "format_id": "312", "protocol": "m3u8_native", "vcodec": "vp09.00.40.08",
            "acodec": "none", "width": 1080, "height": 1920, "fps": 30,
            "url": "https://manifest.googlevideo.com/api/manifest/hls_playlist/expire/1797383774/itag/312/index.m3u8",
        });
        // upright: 1080 wide is 1080p
        let info = json!({"id": "bbbbbbbbbbb", "formats": [picture]});
        let (stream, playlist) = pick(&info).unwrap();
        assert!(!stream.sound);
        assert_eq!((stream.width, stream.height), (1080, 1920));
        let text = playlist.unwrap();
        assert!(!text.contains("EXT-X-MEDIA") && !text.contains("AUDIO="));
        assert!(text.contains("CODECS=\"vp09.00.40.08\""));

        let broken = json!({"id": "ccccccccccc", "formats": [{
            "vcodec": "avc1.64002A", "acodec": "mp4a.40.2", "protocol": "https",
            "width": 1920, "height": 1080, "url": "https://example.com/a\"\n#EXT-X-ENDLIST",
        }]});
        assert_eq!(
            pick(&broken).unwrap_err(),
            "YouTube gave no stream Ludrift plays."
        );
        let live = json!({"id": "ddddddddddd", "is_live": true, "formats": []});
        assert_eq!(pick(&live).unwrap_err(), "Live streams don't play here.");
        let soon = json!({"id": "eeeeeeeeeee", "live_status": "is_upcoming"});
        assert_eq!(pick(&soon).unwrap_err(), "This video isn't out yet.");
    }

    #[test]
    fn kept_an_hour_and_written_where_the_player_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache dir");
        let asked = std::cell::Cell::new(0);
        let ask = |id: &str| -> Result<Value, String> {
            asked.set(asked.get() + 1);
            assert_eq!(id, "8WP6qnR5NXM");
            let mut info = fixture();
            // addresses good for six hours from now
            let later = (now() + 6 * 60 * 60).to_string();
            let text = info.to_string().replace("1797383774", &later);
            info = serde_json::from_str(&text).unwrap();
            Ok(info)
        };
        let first = stream_with("8WP6qnR5NXM", false, &cache, &ask).unwrap();
        let file = cache.join("youtube/8WP6qnR5NXM.m3u8");
        assert_eq!(
            first.url,
            format!("file://{}", file.display()).replace(' ', "%20")
        );
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .starts_with("#EXTM3U")
        );
        // kept: not asked again, and the playlist comes back when it's gone
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            stream_with("8WP6qnR5NXM", false, &cache, &ask).unwrap(),
            first
        );
        assert_eq!(asked.get(), 1);
        assert!(file.is_file());
        // fresh: asked again
        stream_with("8WP6qnR5NXM", true, &cache, &ask).unwrap();
        assert_eq!(asked.get(), 2);
        // an hour later, or close to expiring: asked again
        let kept = cache.join("youtube/8WP6qnR5NXM.json");
        let mut k: Kept = serde_json::from_str(&std::fs::read_to_string(&kept).unwrap()).unwrap();
        k.saved -= KEEP;
        assert!(!k.usable(now()));
        k.saved += KEEP;
        assert!(k.usable(now()));
        k.stream.expires = Some(now() + MARGIN - 1);
        assert!(!k.usable(now()));
        std::fs::write(&kept, serde_json::to_string(&k).unwrap()).unwrap();
        stream_with("8WP6qnR5NXM", false, &cache, &ask).unwrap();
        assert_eq!(asked.get(), 3);
        // offline and nothing kept: the error
        let offline = |_: &str| -> Result<Value, String> { Err("YouTube didn't answer.".into()) };
        assert_eq!(
            stream_with("aaaaaaaaaaa", false, &cache, &offline).unwrap_err(),
            "YouTube didn't answer."
        );
    }

    #[test]
    fn yt_dlp_errors_in_plain_words() {
        let said = |line: &str| yt_dlp_error(&format!("WARNING: something\n{line}\n"));
        assert_eq!(
            said("ERROR: [youtube] dQw4w9WgXcQ: Video unavailable. This video is private"),
            Some("YouTube: Video unavailable. This video is private.".into())
        );
        assert_eq!(
            said(
                "ERROR: [youtube] dQw4w9WgXcQ: Sign in to confirm you’re not a bot. Use \
                 --cookies-from-browser or --cookies for the authentication. See  \
                 https://github.com/yt-dlp/yt-dlp/wiki/FAQ  for how to manually pass cookies"
            ),
            Some("YouTube: Sign in to confirm you’re not a bot.".into())
        );
        assert_eq!(
            said(
                "ERROR: [youtube] dQw4w9WgXcQ: Unable to download API page: <urlopen error \
                 [Errno -3] Temporary failure in name resolution> (caused by …)"
            ),
            Some("YouTube didn't answer.".into())
        );
        assert_eq!(said("no error here"), None);
    }

    #[test]
    fn expiry_from_addresses() {
        assert_eq!(
            expires("https://m.googlevideo.com/api/manifest/hls_playlist/expire/1797383774/ei/x"),
            Some(1_797_383_774)
        );
        assert_eq!(
            expires("https://rr2.googlevideo.com/videoplayback?expire=1797383774&ei=x"),
            Some(1_797_383_774)
        );
        assert_eq!(expires("https://example.com/a.m3u8"), None);
    }
}
