//! One download of Ludrift's list, and the settings it starts with.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where a download comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind")]
pub enum Source {
    /// A web or FTP address, or a magnet link.
    Link { url: String },
    /// A torrent's file (the user's own, or what a magnet link turned out to be).
    Torrent { file: PathBuf },
    /// A store's file, `gog://1207660973/installer/en1installer0`: the store gives its address, which
    /// doesn't last, each time it's needed.
    Store { link: String },
}

impl Source {
    /// From what the user pasted or picked.
    pub fn parse(text: &str) -> Result<Source, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("No link.".into());
        }
        if text.starts_with('/') {
            let file = PathBuf::from(text);
            return if file.extension().is_some_and(|e| e == "torrent") && file.is_file() {
                Ok(Source::Torrent { file })
            } else {
                Err(format!("{text} isn't a torrent file."))
            };
        }
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("That isn't one link.".into());
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("magnet:?") {
            return if lower.contains("xt=urn:btih:") || lower.contains("xt=urn:btmh:") {
                Ok(Source::Link { url: text.into() })
            } else {
                Err("That magnet link names no torrent.".into())
            };
        }
        let (scheme, rest) = lower
            .split_once("://")
            .ok_or("That isn't a link Ludrift can download.")?;
        if rest.is_empty() || rest.starts_with('/') {
            return Err("That link names no server.".into());
        }
        match scheme {
            "http" | "https" | "ftp" | "sftp" => Ok(Source::Link { url: text.into() }),
            "gog" => Ok(Source::Store { link: text.into() }),
            other => Err(format!("Ludrift can't download {other}:// links.")),
        }
    }

    pub fn is_torrent(&self) -> bool {
        match self {
            Source::Torrent { .. } => true,
            Source::Link { url } => url.to_ascii_lowercase().starts_with("magnet:"),
            Source::Store { .. } => false,
        }
    }

    /// What to call it until its real name is known.
    pub fn name(&self) -> String {
        match self {
            Source::Torrent { file } => file
                .file_stem()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Torrent".into()),
            Source::Link { url } if self.is_torrent() => url
                .split(['?', '&'])
                .find_map(|p| p.strip_prefix("dn="))
                .map(|n| decode(&n.replace('+', " ")))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Torrent".into()),
            Source::Link { url } | Source::Store { link: url } => {
                let path = url.split(['?', '#']).next().unwrap_or(url);
                let after_scheme = path.split_once("://").map_or(path, |(_, r)| r);
                let last = after_scheme
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                decode(last)
            }
        }
    }
}

/// `%20` as a space; what isn't text stays as it is.
fn decode(s: &str) -> String {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .filter(|_| b[i] == b'%')
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(x) => {
                out.push(x);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// A name safe as one file or folder in a folder: no way out of it, not hidden.
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_start_matches('.').trim();
    if clean.is_empty() {
        "download".into()
    } else {
        clean.chars().take(200).collect()
    }
}

/// How far a download is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Its turn comes (a few run at once), or downloads wait as a whole.
    #[default]
    Waiting,
    Running,
    /// By the user.
    Paused,
    /// No connection: tried again by itself.
    Offline,
    /// A torrent that is complete and goes on sending.
    Seeding,
    Done,
    Failed,
}

impl State {
    /// Nothing more happens to it by itself.
    pub fn over(self) -> bool {
        matches!(self, State::Done | State::Failed)
    }

    /// It's aria2's to work on.
    pub fn active(self) -> bool {
        matches!(
            self,
            State::Waiting | State::Running | State::Offline | State::Seeding
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub name: String,
    pub from: Source,
    pub folder: PathBuf,
    #[serde(default)]
    pub state: State,
    /// Bytes.
    #[serde(default)]
    pub done: u64,
    /// 0: not known yet.
    #[serde(default)]
    pub total: u64,
    /// Bytes a second, now.
    #[serde(default)]
    pub speed: u64,
    /// What it downloaded: the file, or a torrent's top folder or file.
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// Why it failed, or what it waits for.
    #[serde(default)]
    pub why: Option<String>,
    /// When it was added and finished (Unix seconds).
    #[serde(default)]
    pub added: u64,
    #[serde(default)]
    pub finished: Option<u64>,
    /// Connections to its server, when the user chose them for it.
    #[serde(default)]
    pub connections: Option<u8>,
    /// Fewer connections than that, because its server wouldn't have more.
    #[serde(default)]
    pub fewer: Option<u8>,
    /// At most this many KiB a second; 0: as fast as it goes.
    #[serde(default)]
    pub limit: Option<u64>,
    /// A torrent goes on sending once it's complete.
    #[serde(default)]
    pub seed: Option<bool>,
    /// The game it's for (`gog:1207660973`).
    #[serde(default)]
    pub game: Option<String>,
    /// Fetched for another part of Ludrift, which tells of it: never in the list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}

/// The settings (`~/.config/ludrift/downloads.toml`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where links go when nothing else is said. Unset: the user's Downloads folder.
    pub folder: Option<String>,
    /// Connections to one server.
    pub connections: u8,
    /// All downloads together, in KiB a second; 0: as fast as it goes.
    pub limit: u64,
    /// How many run at the same time.
    pub at_once: u8,
    /// Torrents go on sending once they're complete, until they've sent as much as they got.
    pub seed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            folder: None,
            connections: 16,
            limit: 0,
            at_once: 3,
            seed: false,
        }
    }
}

impl Settings {
    fn file() -> PathBuf {
        ludrift_core::dirs::config().join("downloads.toml")
    }

    pub fn load() -> Settings {
        std::fs::read_to_string(Settings::file())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let file = Settings::file();
        let told = |e: std::io::Error| format!("{}: {e}", file.display());
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(told)?;
        }
        std::fs::write(&file, text).map_err(told)
    }

    pub fn folder(&self) -> PathBuf {
        match self.folder.as_deref().filter(|f| !f.is_empty()) {
            Some(f) => PathBuf::from(f),
            None => downloads_folder(),
        }
    }
}

/// The user's Downloads folder, whatever it's called here (`~/Scaricati`).
fn downloads_folder() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    std::fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|t| user_dir(&t, &home))
        .unwrap_or_else(|| home.join("Downloads"))
}

fn user_dir(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // turned off: it's the home itself
    (path.is_absolute() && path != home).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_pasted() {
        let link = |s: &str| Source::parse(s);
        for ok in [
            "https://example.com/game%20one.zip",
            "  http://example.com/x  ",
            "ftp://example.com/x",
            "magnet:?xt=urn:btih:abc&dn=Big+Buck%20Bunny",
            "gog://1207660973/installer/en1installer0",
        ] {
            assert!(link(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "hello",
            "file:///etc/passwd",
            "https://",
            "https:///x",
            "javascript:alert(1)",
            "https://a.com/x https://b.com/y",
            "magnet:?dn=x",
            "/etc/passwd",
        ] {
            assert!(link(bad).is_err(), "{bad}");
        }
        let name = |s| link(s).unwrap().name();
        assert_eq!(
            name("https://example.com/a/game%20one.zip?x=1"),
            "game one.zip"
        );
        assert_eq!(name("https://example.com/"), "example.com");
        assert_eq!(
            name("magnet:?xt=urn:btih:abc&dn=Big+Buck%20Bunny"),
            "Big Buck Bunny"
        );
        assert!(link("magnet:?xt=urn:btih:abc").unwrap().is_torrent());
    }

    #[test]
    fn names_stay_in_their_folder() {
        assert_eq!(file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(file_name(".bashrc"), "bashrc");
        assert_eq!(file_name("setup_(64bit).exe"), "setup_(64bit).exe");
        assert_eq!(file_name(" .. "), "download");
    }

    #[test]
    fn the_downloads_folder_has_its_own_name_here() {
        let home = Path::new("/home/x");
        let dirs = "XDG_DESKTOP_DIR=\"$HOME/Scrivania\"\nXDG_DOWNLOAD_DIR=\"$HOME/Scaricati\"\n";
        assert_eq!(user_dir(dirs, home), Some("/home/x/Scaricati".into()));
        assert_eq!(user_dir("XDG_DOWNLOAD_DIR=\"$HOME/\"\n", home), None);
        assert_eq!(user_dir("", home), None);
    }
}
