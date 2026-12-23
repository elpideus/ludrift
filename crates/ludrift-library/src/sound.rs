//! The sound of an installer (many play music): muted by itself, with nothing else on the desktop.
//! PulseAudio and PipeWire both tell which process plays what, and `pactl` speaks to both.

use crate::runs;
use ludrift_core::prefs::Prefs;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

/// For an installer's environment: PipeWire doesn't keep that it was muted for the next program of
/// the same name.
pub(crate) const NOT_KEPT: (&str, &str) = ("PULSE_PROP", "state.restore-props=false");

/// Whether installers are muted; none: this PC has nothing to mute one with.
pub(crate) fn muted() -> Option<bool> {
    static PACTL: OnceLock<bool> = OnceLock::new();
    let there = *PACTL.get_or_init(|| pactl(&["--version"]).is_some());
    there.then(|| Prefs::load().mute_installers)
}

/// Installers are muted, or heard: from now on, and those at work too.
pub(crate) fn mute(on: bool) -> Result<(), String> {
    let mut prefs = Prefs::load();
    prefs.mute_installers = on;
    prefs.save().map_err(|e| format!("not saved: {e}"))
}

/// Keeps what an installer plays as the user wants it, until it's dropped.
pub(crate) struct Sound {
    _over: Sender<()>,
}

impl Sound {
    /// `mark`: the variable (`NAME=value`) the installer's processes carry.
    pub fn of(mark: &str, muted: impl Fn() -> bool + Send + 'static) -> Sound {
        let (over, ended) = mpsc::channel();
        let mark = mark.to_string();
        // on its own: a sound server that doesn't answer holds nothing up
        std::thread::spawn(move || {
            let mut told: HashMap<u64, bool> = HashMap::new();
            while ended.recv_timeout(Duration::from_millis(400)) == Err(RecvTimeoutError::Timeout) {
                let on = muted();
                // each starts heard: there's nothing to do until one is to be muted
                if !on && !told.values().any(|m| *m) {
                    continue;
                }
                let Some(all) = pactl(&["-f", "json", "list", "sink-inputs"]) else {
                    continue;
                };
                for (stream, pid) in streams(&all) {
                    // told once: what the user does in their own mixer stays
                    if told.get(&stream).copied().unwrap_or(false) != on
                        && runs::carries(pid, &mark)
                        && set(stream, on)
                    {
                        told.insert(stream, on);
                    }
                }
            }
        });
        Sound { _over: over }
    }
}

fn set(stream: u64, muted: bool) -> bool {
    let to = if muted { "1" } else { "0" };
    pactl(&["set-sink-input-mute", &stream.to_string(), to]).is_some()
}

/// What `pactl` says; none when it isn't there, or it failed.
fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .args(args)
        // its JSON has the language's own decimal commas otherwise
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What is played now, from `pactl`'s list: each stream, with the process it comes from.
fn streams(list: &str) -> Vec<(u64, i32)> {
    let all: Vec<serde_json::Value> = serde_json::from_str(list).unwrap_or_default();
    all.iter()
        .filter_map(|s| {
            let pid = s["properties"]["application.process.id"].as_str()?;
            Some((s["index"].as_u64()?, pid.parse().ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn a_stream_tells_whose_it_is() {
        let list = r#"[
            {"index":5350,"mute":false,"properties":{"application.name":"Spotify"}},
            {"index":7719,"mute":false,"properties":{"application.name":"setup.tmp",
                "application.process.id":"627013"}}]"#;
        assert_eq!(streams(list), [(7719, 627013)]);
        assert_eq!(streams("Connection refused"), []);
    }

    /// By hand: `cargo test -p ludrift-library --lib sound -- --ignored`.
    #[test]
    #[ignore = "needs a sound server (it plays silence)"]
    fn only_the_installers_own_sound_is_muted() {
        let play = |game: &str| {
            Command::new("pacat")
                .args(["--raw", "/dev/zero"])
                .env("LUDRIFT_TEST_SOUND", game)
                .env(NOT_KEPT.0, NOT_KEPT.1)
                .spawn()
                .unwrap()
        };
        let (mut one, mut other) = (play("1"), play("2"));
        let is_muted = |pid: u32| {
            let list = pactl(&["-f", "json", "list", "sink-inputs"]).unwrap();
            let all: Vec<serde_json::Value> = serde_json::from_str(&list).unwrap();
            let pid = pid.to_string();
            all.iter()
                .find(|s| s["properties"]["application.process.id"] == pid.as_str())
                .map(|s| s["mute"] == true)
        };
        let on = Arc::new(AtomicBool::new(false));
        let want = on.clone();
        let sound = Sound::of("LUDRIFT_TEST_SOUND=1", move || want.load(Ordering::Relaxed));
        let mut seen = Vec::new();
        for muted in [false, true, false] {
            on.store(muted, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1500));
            seen.push((is_muted(one.id()), is_muted(other.id())));
        }
        drop(sound);
        for p in [&mut one, &mut other] {
            p.kill().unwrap();
            p.wait().unwrap();
        }
        let heard = Some(false);
        assert_eq!(seen, [(heard, heard), (Some(true), heard), (heard, heard)]);
    }
}
