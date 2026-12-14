//! What a game is doing, for its Play button: starting, running, stopping, closing, installing.
//! The engine knows the play sessions (`game.playing`); the window adds what it just asked for and
//! hasn't seen happen yet.

use ludrift_core::playing::{Phase, Session};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, MutexGuard};

/// What a game is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// Downloading into Ludrift: how far (0 to 1), once known.
    Installing(Option<f32>),
    /// Asked to start, not running yet.
    Starting,
    /// Running since (Unix seconds).
    Running(u64),
    /// Asked to stop, still running.
    Stopping,
    /// Closed; its saves sync and its launcher closes.
    Closing,
}

/// The games' states, as the window knows them.
#[derive(Default)]
pub struct Play {
    /// The play sessions the engine told last.
    sessions: Vec<Session>,
    /// Asked to start here, no session seen yet.
    starting: HashSet<i64>,
    /// Asked to stop here.
    stopping: HashSet<i64>,
    installing: HashSet<i64>,
}

/// Why each game's last start failed, until it's started again or the line is closed. The program's,
/// not a window's: a "didn't start" toast can be what opens the window.
static FAILED: Mutex<BTreeMap<i64, String>> = Mutex::new(BTreeMap::new());

fn failed() -> MutexGuard<'static, BTreeMap<i64, String>> {
    FAILED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why a game's last start failed.
pub fn failure(game: i64) -> Option<String> {
    failed().get(&game).cloned()
}

pub fn fail(game: i64, why: String) {
    failed().insert(game, why);
}

pub fn forget_failure(game: i64) {
    failed().remove(&game);
}

/// Keeps the engine's failed starts (event `game.failed`).
pub fn listen(engine: &ludrift_core::Engine) {
    engine.subscribe("game.failed", |e| {
        if let (Some(game), Some(why)) = (e.data["game"].as_i64(), e.data["reason"].as_str()) {
            fail(game, why.to_string());
        }
    });
}

impl Play {
    /// A game's state; `download` is its download's progress, when there is one.
    pub fn of(&self, game: i64, download: Option<f32>) -> State {
        if let Some(s) = self.sessions.iter().find(|s| s.game == Some(game)) {
            return match s.phase {
                Phase::Ending => State::Closing,
                _ if self.stopping.contains(&game) => State::Stopping,
                Phase::Starting => State::Starting,
                Phase::Running => State::Running(s.since),
            };
        }
        if self.starting.contains(&game) {
            State::Starting
        } else if download.is_some() || self.installing.contains(&game) {
            State::Installing(download)
        } else {
            State::Idle
        }
    }

    /// Whether any game is being played (its time on screen moves on).
    pub fn anything(&self) -> bool {
        !self.sessions.is_empty()
    }

    /// The sessions there are now. Gives whether that changed anything.
    pub fn told(&mut self, sessions: Vec<Session>) -> bool {
        let playing: HashSet<i64> = sessions.iter().filter_map(|s| s.game).collect();
        self.starting.retain(|g| !playing.contains(g));
        self.stopping.retain(|g| playing.contains(g));
        let changed = self.sessions != sessions;
        self.sessions = sessions;
        changed
    }

    pub fn started(&mut self, game: i64) {
        forget_failure(game);
        self.starting.insert(game);
    }

    /// It won't start after all.
    pub fn not_started(&mut self, game: i64) {
        self.starting.remove(&game);
    }

    pub fn stopped(&mut self, game: i64) {
        self.stopping.insert(game);
    }

    pub fn installing(&mut self, game: i64, yes: bool) {
        if yes {
            self.installing.insert(game);
        } else {
            self.installing.remove(&game);
        }
    }
}

/// "Running", "Running · 12 min", "Running · 2 h 05 min".
pub fn running_for(since: u64, now: u64) -> String {
    match now.saturating_sub(since) / 60 {
        0 => "Running".into(),
        m if m < 60 => format!("Running · {m} min"),
        m => format!("Running · {} h {:02} min", m / 60, m % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(game: i64, phase: Phase) -> Session {
        Session {
            pid: 1,
            game: Some(game),
            phase,
            since: 100,
            ..Default::default()
        }
    }

    #[test]
    fn a_game_from_play_to_closed() {
        let mut p = Play::default();
        assert_eq!(p.of(1, None), State::Idle);
        fail(1, "Steam is busy.".into());
        assert_eq!(failure(1).as_deref(), Some("Steam is busy."));
        p.started(1);
        assert_eq!((p.of(1, None), failure(1)), (State::Starting, None));
        assert!(p.told(vec![session(1, Phase::Starting)]));
        assert_eq!(p.of(1, None), State::Starting);
        p.told(vec![session(1, Phase::Running)]);
        assert_eq!(p.of(1, None), State::Running(100));
        p.stopped(1);
        assert_eq!(p.of(1, None), State::Stopping);
        p.told(vec![session(1, Phase::Ending)]);
        assert_eq!(p.of(1, None), State::Closing);
        p.told(Vec::new());
        assert_eq!(p.of(1, None), State::Idle);
        // Stop was for that session: the next one runs
        p.told(vec![session(1, Phase::Running)]);
        assert_eq!(p.of(1, None), State::Running(100));
        assert_eq!(p.of(2, Some(0.4)), State::Installing(Some(0.4)));
    }

    #[test]
    fn times_running() {
        assert_eq!(running_for(100, 130), "Running");
        assert_eq!(running_for(0, 12 * 60), "Running · 12 min");
        assert_eq!(running_for(0, 125 * 60), "Running · 2 h 05 min");
    }
}
