//! Ludrift's own updates, as the window program does them: a look a few minutes after the start,
//! then every few hours (actions `update.*`). Automatic updates are downloaded and installed by
//! themselves, never while a game plays; a version that's out (told only) or ready gets one
//! notification. A ready version starts when Ludrift restarts: by itself once Ludrift is in the
//! tray with nothing going on, or with Settings → About → Restart.

use ludrift_core::{Caller, Engine};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

/// The first look, after the start.
pub const FIRST: Duration = Duration::from_secs(3 * 60);
/// The first look's wait: [`FIRST`]; a debug build takes another from LUDRIFT_UPDATE_FIRST_SECS
/// (for trying out an update).
pub fn first() -> Duration {
    std::env::var("LUDRIFT_UPDATE_FIRST_SECS")
        .ok()
        .filter(|_| cfg!(debug_assertions))
        .and_then(|s| s.parse().ok())
        .map_or(FIRST, Duration::from_secs)
}

/// Then every so often.
pub const EVERY: Duration = Duration::from_secs(6 * 3600);
/// While a ready version waits, how often Ludrift sees whether it can restart into it.
pub const RESTART_LOOK: Duration = Duration::from_secs(60);

/// This program was started by an update, in place of the older version: it never restarts by
/// itself again (the user's Restart still does), so a version that isn't what it says can't loop.
pub static RESTARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What one look found.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// A newer version installed, that starts with a restart: its version and window program.
    pub ready: Option<(String, PathBuf)>,
    /// A newer version that's out, not installed (updates are "notify", or installing failed).
    pub out: Option<String>,
}

/// The version that's ready in a status, and its program.
fn ready_in(status: &Value) -> Option<(String, PathBuf)> {
    Some((
        status["ready"].as_str()?.to_string(),
        PathBuf::from(status["restart"].as_str()?),
    ))
}

/// One look (on a background thread): checks for a newer release, and installs it when updates are
/// automatic and no game plays. Only an installed release looks.
pub fn look(engine: &Engine) -> Found {
    let call = |name: &str| engine.call(Caller::Window, name, Value::Null);
    let Ok(status) = call("update.status") else {
        return Found::default();
    };
    if let Some(ready) = ready_in(&status) {
        return Found {
            ready: Some(ready),
            out: None,
        };
    }
    if status["installed"] != true || status["mode"] == "off" {
        return Found::default();
    }
    let status = match call("update.check") {
        Ok(s) => s,
        Err(e) => {
            log::info!("updates: {e}");
            return Found::default();
        }
    };
    if status["newer"] != true {
        return Found::default();
    }
    let out = status["latest"]["version"].as_str().map(String::from);
    if status["mode"] == "automatic" && !ludrift_core::playing::anyone() {
        match call("update.install") {
            Ok(s) if ready_in(&s).is_some() => {
                return Found {
                    ready: ready_in(&s),
                    out: None,
                };
            }
            Ok(_) => {}
            Err(e) => log::warn!("updates: {e}"),
        }
    }
    // a game plays: installed at the next look; told only: the user installs it
    Found {
        ready: None,
        out: (status["mode"] == "notify").then_some(out).flatten(),
    }
}

/// Starts `program` (the ready version's window program) once this one has quit; `tray`: in the
/// tray, without its window. Gives whether it started.
pub fn start_after_this(program: &std::path::Path, tray: bool) -> bool {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new(program);
    command
        .arg("--after")
        .arg(std::process::id().to_string())
        .env_remove("XDG_ACTIVATION_TOKEN")
        .env_remove("DESKTOP_STARTUP_ID")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0);
    if tray {
        command.arg("--tray");
    }
    match command.spawn() {
        Ok(_) => true,
        Err(e) => {
            log::warn!("updates: {} doesn't start: {e}", program.display());
            false
        }
    }
}

/// Waits (at most `limit`) for the program `pid` to end: the older version this one replaces.
pub fn wait_for_end(pid: u32, limit: Duration) {
    let started = std::time::Instant::now();
    while running(pid) && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a program runs: there, and not ended waiting for its parent to see it (a zombie).
fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // "pid (name) S …": the state comes after the name, which may hold spaces
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z" && state != "X")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_version_is_its_program() {
        let s = serde_json::json!({ "ready": "0.2.0", "restart": "/a/current/bin/ludrift-gui" });
        assert_eq!(
            ready_in(&s),
            Some(("0.2.0".into(), PathBuf::from("/a/current/bin/ludrift-gui")))
        );
        assert_eq!(ready_in(&serde_json::json!({ "ready": null })), None);
    }

    #[test]
    fn the_end_of_a_program_is_waited_for() {
        // not waited for until after: it ends as a zombie, which counts as ended
        let mut child = std::process::Command::new("sleep")
            .arg("0.3")
            .spawn()
            .unwrap();
        let pid = child.id();
        let t = std::time::Instant::now();
        assert!(running(pid));
        wait_for_end(pid, Duration::from_secs(5));
        assert!(t.elapsed() < Duration::from_secs(4));
        child.wait().unwrap();
        // one that isn't there: at once
        let t = std::time::Instant::now();
        wait_for_end(u32::MAX - 1, Duration::from_secs(5));
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
