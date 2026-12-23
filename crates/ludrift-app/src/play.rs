//! What a game is doing, for its Play button: starting, running, stopping, closing, installing.
//! The engine knows the play sessions (`game.playing`); the window adds what it just asked for and
//! hasn't seen happen yet.

use ludrift_core::playing::{Look, Phase, Session};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Mutex, MutexGuard};

/// What a game is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    /// Something is done to its files (a key of [`crate::jobs::label`]: install, update…): how far
    /// (0 to 1), once known.
    Working(&'static str, Option<f32>),
    /// Asked to start, not running yet.
    Starting,
    /// Running since (Unix seconds), and what its window does.
    Running(u64, Look),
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
    /// What was asked for here, until its progress shows.
    working: BTreeMap<i64, &'static str>,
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

/// What's being downloaded or worked on now, by name: Ludrift doesn't quit under it.
static WORK: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// What's being downloaded or worked on now.
pub fn work() -> Vec<String> {
    let work = WORK.lock().unwrap_or_else(|e| e.into_inner());
    work.iter().cloned().collect()
}

/// Whether something is worked on that Ludrift doesn't quit under. What the user paused waits for
/// the next start just as well.
pub fn busy() -> bool {
    let work = work();
    if work.is_empty() || !ludrift_core::line::held() {
        return !work.is_empty();
    }
    let line = ludrift_core::line::places();
    work.iter().any(|w| line.iter().all(|p| p.name != *w))
}

/// Keeps the engine's failed starts (event `game.failed`) and what it works on
/// (`downloads.progress`).
pub fn listen(engine: &ludrift_core::Engine) {
    engine.subscribe("downloads.progress", |e| {
        let n = |k: &str| e.data[k].as_u64().unwrap_or(0);
        let Some(name) = e.data["name"].as_str() else {
            return;
        };
        // a process of its own does that: it goes on without this one
        if e.data["what"] == "prepare" {
            return;
        }
        let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
        if n("total") > 0 && n("done") >= n("total") {
            work.remove(name);
        } else {
            work.insert(name.to_string());
        }
    });
    engine.subscribe("game.failed", |e| {
        if let (Some(game), Some(why)) = (e.data["game"].as_i64(), e.data["reason"].as_str()) {
            fail(game, why.to_string());
        }
    });
}

impl Play {
    /// A game's state; `job` is what its job does and how far it is, when there is one.
    pub fn of(&self, game: i64, job: Option<(&'static str, Option<f32>)>) -> State {
        if let Some(s) = self.sessions.iter().find(|s| s.game == Some(game)) {
            return match s.phase {
                Phase::Ending => State::Closing,
                _ if self.stopping.contains(&game) => State::Stopping,
                // Steam fetching an update first
                Phase::Starting => match job {
                    Some((what, far)) => State::Working(what, far),
                    None => State::Starting,
                },
                Phase::Running => State::Running(s.since, s.look),
            };
        }
        if self.starting.contains(&game) {
            State::Starting
        } else if let Some((what, far)) = job {
            State::Working(what, far)
        } else if let Some(what) = self.working.get(&game) {
            State::Working(what, None)
        } else {
            State::Idle
        }
    }

    /// Whether this game has a play session.
    pub fn has_session(&self, game: i64) -> bool {
        self.sessions.iter().any(|s| s.game == Some(game))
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

    /// Work on its files was asked for here ("update"), or (`None`) is over.
    pub fn working(&mut self, game: i64, what: Option<&'static str>) {
        match what {
            Some(w) => self.working.insert(game, w),
            None => self.working.remove(&game),
        };
    }
}

/// "Running", "Running · 12 min", "Running · 2 h 05 min"; or what its window does, when the game
/// looks closed.
pub fn running_for(since: u64, look: Look, now: u64) -> String {
    use crate::i18n::{t, tf};
    match look {
        Look::Fine => {}
        Look::Minimised => return t("play-minimised").into(),
        Look::Stuck => return t("play-stuck").into(),
        Look::Gone => return t("play-gone").into(),
    }
    match now.saturating_sub(since) / 60 {
        0 => t("play-running").into(),
        m if m < 60 => tf("play-running-minutes", &[("minutes", m.into())]),
        m => tf(
            "play-running-hours",
            &[
                ("hours", (m / 60).into()),
                ("minutes", format!("{:02}", m % 60).into()),
            ],
        ),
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
        assert_eq!(p.of(1, None), State::Running(100, Look::Fine));
        let stuck = Session {
            look: Look::Stuck,
            ..session(1, Phase::Running)
        };
        assert!(p.told(vec![stuck]));
        assert_eq!(p.of(1, None), State::Running(100, Look::Stuck));
        p.stopped(1);
        assert_eq!(p.of(1, None), State::Stopping);
        p.told(vec![session(1, Phase::Ending)]);
        assert_eq!(p.of(1, None), State::Closing);
        p.told(Vec::new());
        assert_eq!(p.of(1, None), State::Idle);
        // Stop was for that session: the next one runs
        p.told(vec![session(1, Phase::Running)]);
        assert_eq!(p.of(1, None), State::Running(100, Look::Fine));
        p.working(2, Some("update"));
        assert_eq!(p.of(2, None), State::Working("update", None));
        assert_eq!(
            p.of(2, Some(("update", Some(0.4)))),
            State::Working("update", Some(0.4))
        );
        p.working(2, None);
        assert_eq!(p.of(2, None), State::Idle);
    }

    #[test]
    fn times_running() {
        let fine = |since, now| running_for(since, Look::Fine, now);
        assert_eq!(fine(100, 130), "Running");
        assert_eq!(fine(0, 12 * 60), "Running · 12 min");
        assert_eq!(fine(0, 125 * 60), "Running · 2 h 05 min");
        let minimised = running_for(0, Look::Minimised, 12 * 60);
        assert_eq!(minimised, "Running · minimised");
    }
}
