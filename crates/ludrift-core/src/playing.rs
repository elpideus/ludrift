//! Games being played through Ludrift right now. Each play session (the tracker Ludrift starts with
//! a game, and the session of Ludrift's Steam) marks itself in Ludrift's runtime folder while its
//! game runs. The window program reads the marks: with its window closed, it stays (windowless) for
//! as long as a game plays, so the game's notifications still show.

use std::path::{Path, PathBuf};

/// A game being played; its mark goes when this is dropped.
pub struct Playing {
    file: Option<PathBuf>,
}

impl Drop for Playing {
    fn drop(&mut self) {
        if let Some(f) = &self.file {
            let _ = std::fs::remove_file(f);
        }
    }
}

fn dir() -> PathBuf {
    crate::dirs::runtime().join("playing")
}

/// Marks this process as playing a game, until the returned value is dropped.
pub fn start() -> Playing {
    start_in(&dir())
}

/// Whether a game plays through Ludrift (a live process left its mark).
pub fn anyone() -> bool {
    anyone_in(&dir())
}

fn start_in(dir: &Path) -> Playing {
    let file = dir.join(std::process::id().to_string());
    let made = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&file, b""));
    Playing {
        file: made.ok().map(|_| file),
    }
}

fn anyone_in(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let alive = e
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(alive);
        if !alive {
            // a process that ended without cleaning up (killed)
            let _ = std::fs::remove_file(e.path());
        }
        alive
    })
}

/// A running process that is one of Ludrift's (a pid can be reused by anything else).
fn alive(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| String::from_utf8_lossy(&c).contains("ludrift"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_marks_itself_while_it_lasts() {
        let d = tempfile::tempdir().unwrap();
        assert!(!anyone_in(d.path()));
        let playing = start_in(d.path());
        // this test runs as ludrift_core's test program, whose command line names Ludrift
        assert!(anyone_in(d.path()));
        drop(playing);
        assert!(!anyone_in(d.path()));
    }

    #[test]
    fn marks_of_ended_processes_are_ignored() {
        let d = tempfile::tempdir().unwrap();
        // pid 1 is init: never Ludrift
        std::fs::write(d.path().join("1"), b"").unwrap();
        std::fs::write(d.path().join("not-a-pid"), b"").unwrap();
        assert!(!anyone_in(d.path()));
        assert!(!d.path().join("1").exists());
    }
}
