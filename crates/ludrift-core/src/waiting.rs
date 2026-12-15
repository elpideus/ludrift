//! When downloads wait: while a game runs, and outside the hours the user gave them. The same answer
//! for everything that downloads: the stores' installs and the links of `ludrift-downloads`.

use crate::playing;
use crate::prefs::Prefs;
use serde::{Deserialize, Serialize};

/// The hours downloads may run, as minutes after midnight; `to` may be the next morning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    pub from: u16,
    pub to: u16,
}

impl Hours {
    /// From `"01:00-07:30"`.
    pub fn parse(s: &str) -> Option<Hours> {
        let time = |t: &str| {
            let (h, m) = t.trim().split_once(':')?;
            let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
            (h < 24 && m < 60).then_some(h * 60 + m)
        };
        let (a, b) = s.split_once('-')?;
        let (from, to) = (time(a)?, time(b)?);
        (from != to).then_some(Hours { from, to })
    }

    fn open(&self, minute: u16) -> bool {
        if self.from < self.to {
            (self.from..self.to).contains(&minute)
        } else {
            minute >= self.from || minute < self.to
        }
    }
}

/// `01:00`.
pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Why downloads wait now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// A game runs.
    Game,
    /// Until this time of day.
    Until(u16),
}

impl Wait {
    /// Why it waits, for a front end to put in its own words: `{"kind": "game"}` or
    /// `{"kind": "until", "at": "01:00"}`.
    pub fn key(self) -> serde_json::Value {
        match self {
            Wait::Game => serde_json::json!({ "kind": "game" }),
            Wait::Until(t) => serde_json::json!({ "kind": "until", "at": clock(t) }),
        }
    }

    /// When they go on, for people.
    pub fn text(self) -> String {
        match self {
            Wait::Game => "It goes on when the game is closed.".into(),
            Wait::Until(t) => format!("It goes on at {}.", clock(t)),
        }
    }
}

/// Whether downloads wait now, and why.
pub fn now() -> Option<Wait> {
    let prefs = Prefs::load();
    if prefs.while_playing.pause_downloads && playing::anyone() {
        return Some(Wait::Game);
    }
    outside(prefs.download_hours, local_minute())
}

fn outside(hours: Option<Hours>, minute: u16) -> Option<Wait> {
    hours
        .filter(|h| !h.open(minute))
        .map(|h| Wait::Until(h.from))
}

/// The time of day here, in minutes.
fn local_minute() -> u16 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as libc::time_t;
    // SAFETY: localtime_r only fills the struct it's given
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 0;
        }
        (tm.tm_hour * 60 + tm.tm_min) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_night_goes_over_midnight() {
        let night = Hours::parse("23:30 - 07:00").unwrap();
        assert_eq!((night.from, night.to), (1410, 420));
        assert!(night.open(1430) && night.open(0) && night.open(419));
        assert!(!night.open(420) && !night.open(720));
        assert_eq!(outside(Some(night), 720), Some(Wait::Until(1410)));
        assert_eq!(outside(Some(night), 60), None);
        assert_eq!(outside(None, 720), None);
        assert_eq!(Wait::Until(1410).text(), "It goes on at 23:30.");
        for bad in ["", "1-2", "25:00-03:00", "01:00-01:00", "01:60-02:00"] {
            assert_eq!(Hours::parse(bad), None, "{bad}");
        }
        assert!(local_minute() < 24 * 60);
    }
}
