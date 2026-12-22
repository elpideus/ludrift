//! What starting `ludrift-gui` asks for: the window, a game's page, or a game to play. A second
//! start hands it to the Ludrift that runs (event `window.show`).
//!
//! ```text
//! ludrift-gui                                 the window
//! ludrift-gui --play steam:268910             starts the game, no window (its menu entry)
//! ludrift-gui ludrift://game/steam:268910     its page
//! ludrift-gui ludrift://play/steam:268910     its page, asking to start it
//! ludrift-gui Setup.exe                       the dialog that adds it ("Open with" in a file manager)
//! ```
//!
//! A link can come from any web page, so it only ever opens something: starting a game takes a click
//! in Ludrift. `--play` is for the user's own desktop.

use crate::i18n::tf;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What to open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Open {
    /// Start this game (`steam:268910`), with no window.
    pub play: Option<String>,
    /// Show this game's page.
    pub game: Option<String>,
    /// Ask there to start it.
    pub ask: bool,
    /// It came from a link: say so when there's no such game.
    pub link: bool,
    /// Offer to add this program or installer.
    pub add: Option<PathBuf>,
    /// The desktop's activation token, which brings the window forward.
    pub token: Option<String>,
}

impl Open {
    pub fn game(game: Option<String>) -> Open {
        Open {
            game,
            ..Open::default()
        }
    }

    /// From the command line, and the token the desktop gave this start.
    pub fn from_args(
        args: impl Iterator<Item = String>,
        token: Option<String>,
    ) -> Result<Open, String> {
        let mut open = Open {
            token: token.filter(|t| !t.is_empty()),
            ..Open::default()
        };
        let mut args = args;
        while let Some(a) = args.next() {
            if a == "--play" {
                let game = args.next().unwrap_or_default();
                if !is_reference(&game) {
                    return Err(tf("open-play-needs-game", &[("game", game.into())]));
                }
                open.play = Some(game);
            } else if a == "--after" {
                // the program it waits for
                args.next();
            } else if let Some((game, ask)) = link(&a) {
                open.game = Some(game);
                open.ask = ask;
                open.link = true;
            } else if let Some(file) = file(&a) {
                open.add = Some(file);
            }
        }
        Ok(open)
    }
}

/// The game a `ludrift://` link is about, and whether it asks to start it. `None`: it's no link, or
/// not one Ludrift knows (then just the window opens).
pub fn link(s: &str) -> Option<(String, bool)> {
    let (scheme, rest) = s.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("ludrift") {
        return None;
    }
    let (what, game) = rest.split(['?', '#']).next()?.split_once('/')?;
    let game = decode(game.trim_end_matches('/'))?;
    let ask = match what.to_ascii_lowercase().as_str() {
        "play" => true,
        "game" => false,
        _ => return None,
    };
    is_reference(&game).then_some((game, ask))
}

/// A file on this PC, by its path or as `file:///…` (what a file manager may give).
fn file(s: &str) -> Option<PathBuf> {
    let path = match s.strip_prefix("file://") {
        Some(rest) => decode(rest)?,
        None if s.starts_with('-') || s.contains("://") => return None,
        None => s.to_string(),
    };
    let path = std::path::absolute(Path::new(&path)).ok()?;
    path.is_file().then_some(path)
}

/// `%3A` as `:`; `None` when it isn't plain text.
fn decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// A game as its store names it, `steam:268910`: the only thing taken from a link.
fn is_reference(s: &str) -> bool {
    s.len() <= 128
        && s.split_once(':').is_some_and(|(store, id)| {
            !store.is_empty()
                && store.chars().all(|c| c.is_ascii_lowercase())
                && !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Open, String> {
        Open::from_args(list.iter().map(|s| s.to_string()), None)
    }

    #[test]
    fn a_file_is_offered_to_be_added() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("My Setup.exe");
        std::fs::write(&file, "MZ").unwrap();
        let path = file.display().to_string();
        assert_eq!(args(&[&path]).unwrap().add.as_ref(), Some(&file));
        let address = format!("file://{}", path.replace(' ', "%20"));
        assert_eq!(args(&[&address]).unwrap().add, Some(file));
        // what isn't there, a folder and an option aren't
        let folder = dir.path().display().to_string();
        for other in ["/nowhere/Setup.exe", &folder, "--tray"] {
            assert_eq!(args(&[other]).unwrap(), Open::default(), "{other}");
        }
        assert_eq!(args(&["--after", &path]).unwrap(), Open::default());
    }

    #[test]
    fn links_open_a_games_page() {
        let game = |s| link(s).map(|(g, _)| g);
        assert_eq!(
            link("ludrift://game/steam:268910"),
            Some(("steam:268910".into(), false))
        );
        // a browser may escape the colon, and add a slash
        assert_eq!(
            link("ludrift://play/steam%3A268910/"),
            Some(("steam:268910".into(), true))
        );
        assert_eq!(game("LUDRIFT://Game/gog:1?x=1").as_deref(), Some("gog:1"));
        for bad in [
            "ludrift://",
            "ludrift://delete/steam:1",
            "ludrift://play/Cuphead",
            "ludrift://play/steam:1%20--x",
            "ludrift://play/steam:%",
            "https://play/steam:1",
            "steam://run/1",
        ] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_link_never_starts_a_game_by_itself() {
        let o = args(&["ludrift://play/steam:268910"]).unwrap();
        assert!(o.play.is_none() && o.ask && o.game.as_deref() == Some("steam:268910"));
        let o = args(&["--play", "steam:268910"]).unwrap();
        assert!(o.play.as_deref() == Some("steam:268910") && o.game.is_none());
        assert!(args(&["--play", "Cuphead"]).is_err() && args(&["--play"]).is_err());
        assert_eq!(args(&["--background"]).unwrap(), Open::default());
        // what an older Ludrift sends
        assert_eq!(
            serde_json::from_value::<Option<Open>>(serde_json::Value::Null).unwrap(),
            None
        );
    }
}
