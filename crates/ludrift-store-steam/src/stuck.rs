//! A download Steam paused by itself: something went wrong, its record says what, and it doesn't go
//! on until it's asked. Damaged or missing pieces are the usual reason, and Steam fetches them again
//! once it's asked. What asking doesn't help is told.
//!
//! What Steam fetches again then is what's missing or of the wrong size. A file of the right size with
//! nothing in it stays, and the game doesn't start: so one that had damaged files is noted
//! ([`note`]), and all its files are checked before it counts as installed.

use crate::Download;
use std::time::{Duration, Instant};

/// What to do about a download.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing: it goes on, or may in a moment.
    Wait,
    /// Ask Steam to go on with it, for the so-manieth time.
    GoOn(u32),
    /// It doesn't, and why.
    Failed(String),
}

/// Follows one download.
#[derive(Default)]
pub struct Stuck {
    since: Option<Instant>,
    asked: u32,
}

impl Stuck {
    /// `moving`: Steam's interface says it downloads (the record can be minutes behind).
    pub fn see(&mut self, d: &Download, moving: bool, now: Instant) -> Step {
        if !d.paused || moving {
            self.since = None;
            return Step::Wait;
        }
        let since = *self.since.get_or_insert(now);
        // asked, Steam takes a while to begin, and to write that it did
        let patience = Duration::from_secs(if self.asked == 0 { 5 } else { 30 });
        if now.duration_since(since) < patience {
            return Step::Wait;
        }
        // the reason may be from the last time: it's asked once at least
        let tries = if no_space(d.error) { 1 } else { 3 };
        if self.asked >= tries {
            return Step::Failed(why(d.error));
        }
        self.asked += 1;
        self.since = Some(now);
        Step::GoOn(self.asked)
    }
}

/// Whether Steam stopped over damaged or missing files (corrupt content, update files, download, or
/// missing ones).
pub fn is_damage(error: u64) -> bool {
    matches!(error, 13 | 31 | 36 | 42)
}

/// Where a game with damaged files is noted: the download may be paused, and Ludrift closed, before
/// they can be checked.
fn place(app: u64) -> std::path::PathBuf {
    ludrift_core::dirs::state()
        .join("steam-damaged")
        .join(app.to_string())
}

pub fn note(app: u64) {
    let place = place(app);
    if let Some(dir) = place.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if !place.exists()
        && let Err(e) = std::fs::write(&place, "")
    {
        eprintln!("ludrift: {}: {e}", place.display());
    }
}

/// Whether a game's files are to be checked once they're all there.
pub fn damaged(app: u64) -> bool {
    place(app).exists()
}

/// They were checked, or are gone.
pub fn mended(app: u64) {
    let _ = std::fs::remove_file(place(app));
}

fn no_space(error: u64) -> bool {
    matches!(error, 12 | 43)
}

/// Steam's reason (`UpdateResult`; its interface's texts name them `Steam_AppUpdateError_…`).
fn why(error: u64) -> String {
    match error {
        e if no_space(e) => "Not enough space on the drive.".into(),
        10 => "Steam couldn't read the drive.".into(),
        11 | 38 => "Steam couldn't write to the drive.".into(),
        6 | 7 | 21 => "Steam's servers can't be reached.".into(),
        e if is_damage(e) => {
            "Steam found damaged files in the download, and couldn't repair them.".into()
        }
        e => format!("Steam paused the download (its error {e})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paused(error: u64) -> Download {
        Download {
            downloaded: 100,
            to_download: 100,
            done: false,
            paused: true,
            error,
        }
    }

    #[test]
    fn only_damage_asks_for_a_check_of_all_files() {
        assert!(is_damage(31) && is_damage(13));
        // a full drive, no connection, nothing wrong
        assert!(!is_damage(12) && !is_damage(6) && !is_damage(0));
    }

    #[test]
    fn a_paused_download_is_asked_to_go_on_then_told() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut stuck = Stuck::default();
        assert_eq!(stuck.see(&paused(31), false, at(0)), Step::Wait);
        assert_eq!(stuck.see(&paused(31), false, at(5)), Step::GoOn(1));
        // it goes on: the record says so later
        assert_eq!(stuck.see(&paused(31), true, at(20)), Step::Wait);
        // and stops again, a while later
        assert_eq!(stuck.see(&paused(31), false, at(100)), Step::Wait);
        assert_eq!(stuck.see(&paused(31), false, at(129)), Step::Wait);
        assert_eq!(stuck.see(&paused(31), false, at(130)), Step::GoOn(2));
        assert_eq!(stuck.see(&paused(31), false, at(160)), Step::GoOn(3));
        assert_eq!(stuck.see(&paused(31), false, at(189)), Step::Wait);
        let Step::Failed(why) = stuck.see(&paused(31), false, at(190)) else {
            panic!("it's told");
        };
        assert!(why.contains("damaged"), "{why}");
    }

    #[test]
    fn a_full_drive_is_asked_once_and_one_that_downloads_never() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut stuck = Stuck::default();
        stuck.see(&paused(12), false, at(0));
        assert_eq!(stuck.see(&paused(12), false, at(6)), Step::GoOn(1));
        assert_eq!(
            stuck.see(&paused(12), false, at(36)),
            Step::Failed("Not enough space on the drive.".into())
        );
        let mut fine = Stuck::default();
        let going = Download {
            paused: false,
            ..paused(0)
        };
        for s in 0..500 {
            assert_eq!(fine.see(&going, false, at(s)), Step::Wait);
        }
    }
}
