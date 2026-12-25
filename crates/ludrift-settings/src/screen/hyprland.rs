//! Whether Hyprland varies the refresh rate for a game: its `misc:vrr`. The state Wayland tells is
//! that of the moment, and on the desktop it's off also where a game that fills the screen turns it on.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Hyprland is set to vary it, always or for a game that fills the screen. False also when it isn't
/// known: a rule for one screen can say otherwise.
pub fn vrr() -> bool {
    ask().is_some_and(|reply| set(&reply))
}

fn ask() -> Option<String> {
    let of = |name: &str| std::env::var(name).ok();
    let (run, which) = (of("XDG_RUNTIME_DIR")?, of("HYPRLAND_INSTANCE_SIGNATURE")?);
    let mut socket = UnixStream::connect(format!("{run}/hypr/{which}/.socket.sock")).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .ok()?;
    socket.write_all(b"j/getoption misc:vrr").ok()?;
    let mut reply = String::new();
    socket.read_to_string(&mut reply).ok()?;
    Some(reply)
}

/// `{"option": "misc:vrr", "int": 2, "set": true}`: 0 off, 1 on, 2 for what fills the screen, 3 for
/// games and videos that do.
fn set(reply: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(reply)
        .is_ok_and(|r| r["int"].as_i64().is_some_and(|n| n > 0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_its_setting() {
        assert!(super::set(
            r#"{"option": "misc:vrr", "int": 2, "set": true}"#
        ));
        assert!(!super::set(
            r#"{"option": "misc:vrr", "int": 0, "set": false}"#
        ));
        assert!(!super::set("no such option"));
    }
}
