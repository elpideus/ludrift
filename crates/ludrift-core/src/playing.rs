//! Games being played through Ludrift right now. Each play session (the tracker Ludrift starts with
//! a game) marks itself in Ludrift's runtime folder while it lasts: which game, whether it runs yet,
//! since when. Any Ludrift program reads the marks: the window shows Running and Stop, and stays in
//! the background for the game's notifications. Asking a session to stop is a file beside its mark.
//!
//! A session's id goes to everything it starts in the `LUDRIFT_SESSION` variable, so a helper that
//! starts the game for it (Ludrift's Steam) can tell when the game really runs, and Stop finds the
//! game's processes wherever they are.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The variable a session's processes carry: its id.
pub const ENV: &str = "LUDRIFT_SESSION";

/// How far a play session is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Not running yet: Steam may update the game or fetch Proton first.
    #[default]
    Starting,
    Running,
    /// The game closed; its saves sync, its launcher closes.
    Ending,
}

/// What a running game's window does. A game can go on behind a window nobody sees: one that hung
/// while it closed looks closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// It's on screen, or nothing is known of it (Wayland windows, Gamescope).
    #[default]
    Fine,
    Minimised,
    /// It doesn't answer, for a while now.
    Stuck,
    /// It's gone, and the game still runs.
    Gone,
}

/// One play session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// The session's process (the tracker).
    pub pid: u32,
    /// The library's game; none for a Steam game started by its id alone, from the terminal.
    #[serde(default)]
    pub game: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub store: String,
    #[serde(default)]
    pub phase: Phase,
    /// When its phase began (Unix seconds).
    #[serde(default)]
    pub since: u64,
    /// What the game's window does, while it runs.
    #[serde(default)]
    pub look: Look,
}

impl Session {
    fn now(&self, phase: Phase) -> Session {
        Session {
            phase,
            since: now_secs(),
            ..self.clone()
        }
    }
}

/// A session of this process; its mark goes when this is dropped.
pub struct Playing {
    dir: PathBuf,
    session: Session,
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(mark(&self.dir, self.session.pid));
        let _ = std::fs::remove_file(stop_file(&self.dir, self.session.pid));
        let _ = std::fs::remove_file(mouse_file(&self.dir, self.session.pid));
        self.looks(Look::Fine);
    }
}

impl Playing {
    /// What its processes carry in [`ENV`].
    pub fn id(&self) -> String {
        self.session.pid.to_string()
    }

    /// The session is at this phase now.
    pub fn phase(&mut self, phase: Phase) {
        self.session = self.session.now(phase);
        write(&self.dir, &self.session);
    }

    /// The game's window does this now. Kept beside the mark: whoever plays the game writes that one.
    pub fn looks(&self, look: Look) {
        let file = look_file(&self.dir, self.session.pid);
        let _ = match look {
            Look::Fine => std::fs::remove_file(file),
            _ => std::fs::write(file, serde_json::to_vec(&look).unwrap_or_default()),
        };
    }

    /// The phase it's at now, as whoever plays the game for it told ([`tell`]).
    pub fn told(&self) -> Phase {
        std::fs::read(mark(&self.dir, self.session.pid))
            .ok()
            .and_then(|t| serde_json::from_slice::<Session>(&t).ok())
            .map_or(self.session.phase, |s| s.phase)
    }

    /// Whether someone asked this session to stop its game ([`stop`]).
    pub fn stop_asked(&self) -> bool {
        stop_file(&self.dir, self.session.pid).exists()
    }

    /// The mouse's DPI while the game is focused, once whoever starts the game told ([`slow_mouse`]).
    pub fn mouse_dpi(&self) -> Option<u16> {
        let told = std::fs::read_to_string(mouse_file(&self.dir, self.session.pid)).ok()?;
        told.parse().ok()
    }
}

fn dir() -> PathBuf {
    crate::dirs::runtime().join("playing")
}

fn mark(dir: &Path, pid: u32) -> PathBuf {
    dir.join(pid.to_string())
}

fn stop_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("{pid}.stop"))
}

fn look_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("{pid}.look"))
}

fn mouse_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("{pid}.mouse"))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Written whole, then put in place: a reader never sees half a mark.
fn write(dir: &Path, s: &Session) {
    let new = dir.join(format!("{}.new", s.pid));
    let text = serde_json::to_vec(s).unwrap_or_default();
    if std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&new, text))
        .is_ok()
    {
        let _ = std::fs::rename(&new, mark(dir, s.pid));
    }
}

/// This process starts a game of the library.
pub fn start(game: i64, name: &str, store: &str) -> Playing {
    start_in(dir(), Some(game), name, store)
}

/// This process starts a game the library doesn't know of (a Steam id from the terminal). Within a
/// session (its tracker started this process), there's nothing to add: `None`.
pub fn start_alone(store: &str) -> Option<Playing> {
    match of_this_process() {
        Some(_) => None,
        None => Some(start_in(dir(), None, "", store)),
    }
}

fn start_in(dir: PathBuf, game: Option<i64>, name: &str, store: &str) -> Playing {
    let session = Session {
        pid: std::process::id(),
        game,
        name: name.into(),
        store: store.into(),
        phase: Phase::Starting,
        since: now_secs(),
        look: Look::Fine,
    };
    let _ = std::fs::remove_file(stop_file(&dir, session.pid));
    let _ = std::fs::remove_file(look_file(&dir, session.pid));
    let _ = std::fs::remove_file(mouse_file(&dir, session.pid));
    write(&dir, &session);
    Playing { dir, session }
}

/// The sessions there are now, the oldest first.
pub fn sessions() -> Vec<Session> {
    sessions_in(&dir())
}

/// Whether a game plays through Ludrift.
pub fn anyone() -> bool {
    !sessions().is_empty()
}

fn sessions_in(dir: &Path) -> Vec<Session> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut all: Vec<Session> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            let pid: Option<u32> = name.split('.').next().and_then(|p| p.parse().ok());
            if !pid.is_some_and(alive) {
                // a process that ended without cleaning up (killed)
                let _ = std::fs::remove_file(e.path());
                return None;
            }
            let pid = pid?;
            // "123.stop", "123.look", "123.mouse" and "123.new" belong to 123's mark
            if name != pid.to_string() {
                return None;
            }
            let read = std::fs::read(e.path()).ok()?;
            let mut s: Session = serde_json::from_slice(&read).unwrap_or_default();
            s.pid = pid;
            // only what the file beside it says: the mark can be written from an older session
            s.look = std::fs::read(look_file(dir, pid))
                .ok()
                .filter(|_| s.phase == Phase::Running)
                .and_then(|t| serde_json::from_slice(&t).ok())
                .unwrap_or_default();
            Some(s)
        })
        .collect();
    all.sort_by_key(|s| s.since);
    all
}

/// The session this process belongs to: the one whose tracker started it ([`ENV`]).
pub fn of_this_process() -> Option<Session> {
    let pid: u32 = std::env::var(ENV).ok()?.parse().ok()?;
    sessions().into_iter().find(|s| s.pid == pid)
}

/// `session` is at this phase now (told by a helper that plays the game for it).
pub fn tell(session: &Session, phase: Phase) {
    write(&dir(), &session.now(phase));
}

/// Asks a session to stop its game.
pub fn stop(session: &Session) -> std::io::Result<()> {
    std::fs::write(stop_file(&dir(), session.pid), b"")
}

/// The mouse is at this DPI while `session`'s game is focused: whoever starts the game knows its
/// settings, and the session does it.
pub fn slow_mouse(session: &Session, dpi: u16) -> std::io::Result<()> {
    slow_mouse_in(&dir(), session, dpi)
}

fn slow_mouse_in(dir: &Path, session: &Session, dpi: u16) -> std::io::Result<()> {
    // put in place whole: the session looks at any time
    let new = dir.join(format!("{}.mouse.new", session.pid));
    std::fs::write(&new, dpi.to_string())?;
    std::fs::rename(&new, mouse_file(dir, session.pid))
}

/// Whether `session` was asked to stop its game.
pub fn stop_asked(session: &Session) -> bool {
    stop_file(&dir(), session.pid).exists()
}

/// A running process that is one of Ludrift's (a pid can be reused by anything else).
fn alive(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| String::from_utf8_lossy(&c).contains("ludrift"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // these tests run as ludrift_core's test program, whose command line names Ludrift: a live
    // session's process

    #[test]
    fn a_session_marks_itself_while_it_lasts() {
        let d = tempfile::tempdir().unwrap();
        assert!(sessions_in(d.path()).is_empty());
        let mut playing = start_in(d.path().into(), Some(333), "Cuphead", "steam");
        let all = sessions_in(d.path());
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].game, all[0].name.as_str(), all[0].phase),
            (Some(333), "Cuphead", Phase::Starting)
        );
        playing.phase(Phase::Running);
        assert_eq!(sessions_in(d.path())[0].phase, Phase::Running);
        drop(playing);
        assert!(sessions_in(d.path()).is_empty());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_helper_tells_the_phase() {
        let d = tempfile::tempdir().unwrap();
        let playing = start_in(d.path().into(), Some(1), "A", "steam");
        let session = sessions_in(d.path()).remove(0);
        write(d.path(), &session.now(Phase::Ending));
        assert_eq!(playing.told(), Phase::Ending);
        let after = sessions_in(d.path()).remove(0);
        assert_eq!((after.phase, after.game), (Phase::Ending, Some(1)));
    }

    #[test]
    fn stop_is_asked_beside_the_mark() {
        let d = tempfile::tempdir().unwrap();
        let playing = start_in(d.path().into(), Some(1), "A", "gog");
        assert!(!playing.stop_asked());
        std::fs::write(stop_file(d.path(), std::process::id()), b"").unwrap();
        assert!(playing.stop_asked());
        // the request isn't taken for a session
        assert_eq!(sessions_in(d.path()).len(), 1);
    }

    #[test]
    fn the_mouses_dpi_is_told_for_one_session() {
        let d = tempfile::tempdir().unwrap();
        let playing = start_in(d.path().into(), Some(1), "A", "steam");
        assert_eq!(playing.mouse_dpi(), None);
        let session = sessions_in(d.path()).remove(0);
        slow_mouse_in(d.path(), &session, 1800).unwrap();
        assert_eq!(playing.mouse_dpi(), Some(1800));
        assert_eq!(sessions_in(d.path()).len(), 1);
        drop(playing);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_the_window_does_is_told_while_it_runs() {
        let d = tempfile::tempdir().unwrap();
        let mut playing = start_in(d.path().into(), Some(1), "A", "steam");
        playing.phase(Phase::Running);
        assert_eq!(sessions_in(d.path())[0].look, Look::Fine);
        playing.looks(Look::Minimised);
        // someone else writing the mark leaves it
        let session = sessions_in(d.path()).remove(0);
        write(d.path(), &session.now(Phase::Running));
        let all = sessions_in(d.path());
        assert_eq!((all.len(), all[0].look), (1, Look::Minimised));
        write(d.path(), &session.now(Phase::Ending));
        assert_eq!(sessions_in(d.path())[0].look, Look::Fine);
        drop(playing);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn marks_of_ended_processes_are_ignored() {
        let d = tempfile::tempdir().unwrap();
        // pid 1 is init: never Ludrift
        std::fs::write(d.path().join("1"), b"").unwrap();
        std::fs::write(d.path().join("1.stop"), b"").unwrap();
        std::fs::write(d.path().join("not-a-pid"), b"").unwrap();
        assert!(sessions_in(d.path()).is_empty());
        assert!(!d.path().join("1").exists());
    }
}
