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
/// the same name. Some Proton builds play through PulseAudio, others straight through PipeWire.
pub(crate) const NOT_KEPT: [(&str, &str); 2] = [
    ("PULSE_PROP", "state.restore-props=false"),
    ("PIPEWIRE_PROPS", "{ state.restore-props = false }"),
];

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
                let list = |what| pactl(&["-f", "json", "list", what]);
                let (Some(all), Some(clients)) = (list("sink-inputs"), list("clients")) else {
                    continue;
                };
                for (stream, pid) in streams(&all, &clients) {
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

/// What is played now, from `pactl`'s lists: each stream, with the process it comes from. One that
/// plays straight through PipeWire tells it only as a client, not on its stream.
fn streams(list: &str, clients: &str) -> Vec<(u64, i32)> {
    let read =
        |json: &str| -> Vec<serde_json::Value> { serde_json::from_str(json).unwrap_or_default() };
    let process = |of: &serde_json::Value| -> Option<i32> {
        let pid = of["properties"]["application.process.id"].as_str()?;
        pid.parse().ok()
    };
    let clients: HashMap<String, i32> = read(clients)
        .iter()
        .filter_map(|c| Some((c["index"].as_u64()?.to_string(), process(c)?)))
        .collect();
    read(list)
        .iter()
        .filter_map(|s| {
            let client = || clients.get(s["client"].as_str()?).copied();
            Some((s["index"].as_u64()?, process(s).or_else(client)?))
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
            {"index":7719,"client":"7718","mute":false,"properties":{
                "application.name":"setup.tmp","application.process.id":"627013"}},
            {"index":26067,"client":"26066","mute":false,"properties":{
                "application.name":"setup.tmp"}}]"#;
        let clients = r#"[
            {"index":46,"properties":{"application.name":"WirePlumber"}},
            {"index":26066,"properties":{"application.process.id":"833931"}}]"#;
        assert_eq!(streams(list, clients), [(7719, 627013), (26067, 833931)]);
        assert_eq!(streams(list, "Connection refused"), [(7719, 627013)]);
        assert_eq!(streams("Connection refused", clients), []);
    }

    /// By hand: `cargo test -p ludrift-library --lib sound -- --ignored`.
    #[test]
    #[ignore = "needs a sound server (it plays silence)"]
    fn only_the_installers_own_sound_is_muted() {
        let play = |with: &[&str], game: &str| {
            Command::new(with[0])
                .args(&with[1..])
                .stdin(std::fs::File::open("/dev/zero").unwrap())
                .env("LUDRIFT_TEST_SOUND", game)
                .envs(NOT_KEPT)
                .spawn()
                .unwrap()
        };
        // through PulseAudio, and straight through PipeWire
        let (pulse, pipewire) = (["pacat", "--raw"], ["pw-cat", "-p", "--raw", "-"]);
        let mut all = [
            play(&pulse, "1"),
            play(&pipewire, "1"),
            play(&pulse, "2"),
            play(&pipewire, "2"),
        ];
        let pids = all.each_ref().map(|p| p.id() as i32);
        let are_muted = || {
            let list = |what| pactl(&["-f", "json", "list", what]).unwrap();
            let (list, clients) = (list("sink-inputs"), list("clients"));
            let read: Vec<serde_json::Value> = serde_json::from_str(&list).unwrap();
            let streams = streams(&list, &clients);
            pids.map(|pid| {
                let (stream, _) = streams.iter().find(|(_, p)| *p == pid)?;
                let found = read.iter().find(|s| s["index"] == *stream)?;
                found["mute"].as_bool()
            })
        };
        let on = Arc::new(AtomicBool::new(false));
        let want = on.clone();
        let sound = Sound::of("LUDRIFT_TEST_SOUND=1", move || want.load(Ordering::Relaxed));
        let mut seen = Vec::new();
        for muted in [false, true, false] {
            on.store(muted, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1500));
            seen.push(are_muted());
        }
        drop(sound);
        for p in &mut all {
            p.kill().unwrap();
            p.wait().unwrap();
        }
        let (heard, muted) = (Some(false), Some(true));
        let all_heard = [heard; 4];
        assert_eq!(seen, [all_heard, [muted, muted, heard, heard], all_heard]);
    }
}
