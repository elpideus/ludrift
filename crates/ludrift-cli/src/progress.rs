//! How far long work is, in the terminal: one line that's kept up to date while a command runs here,
//! and `ludrift downloads watch`, the list of downloads until they're over.

use serde_json::Value;
use std::io::{IsTerminal as _, Write as _};
use std::sync::Mutex;
use std::time::Duration;

/// `1.4 GB`.
fn size(bytes: u64) -> String {
    let b = bytes as f64 / 1024. / 1024.;
    if b >= 1024. {
        format!("{:.1} GB", b / 1024.)
    } else {
        format!("{b:.0} MB")
    }
}

fn left(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s left"),
        60..3600 => format!("{} min left", secs / 60),
        _ => format!("{} h {} min left", secs / 3600, secs % 3600 / 60),
    }
}

/// One download: `42%  120 of 280 MB  12 MB/s  13 s left  Name`.
pub fn line(i: &Value) -> String {
    let n = |k: &str| i[k].as_u64().unwrap_or(0);
    let (done, total, speed) = (n("done"), n("total"), n("speed"));
    let name = i["name"].as_str().unwrap_or_default();
    let far = match total {
        0 => "  …".into(),
        t => format!("{:>3}%", done * 100 / t),
    };
    let state = i["state"].as_str().unwrap_or_default();
    let more = match state {
        "running" if total == 0 => "looking for it".into(),
        "running" => {
            let eta = total.saturating_sub(done).checked_div(speed);
            format!(
                "{} of {}  {}/s{}",
                size(done),
                size(total),
                size(speed),
                eta.map(|s| format!("  {}", left(s))).unwrap_or_default()
            )
        }
        "offline" => "no connection, trying again".into(),
        "failed" => i["why"].as_str().unwrap_or("failed").to_string(),
        "done" => size(total),
        s => s.to_string(),
    };
    format!("{far}  {name}  {more}")
}

/// While a command runs here, its downloads' progress on one line of a terminal's error stream.
pub fn show(engine: &ludrift_core::Engine) {
    if !std::io::stderr().is_terminal() {
        return;
    }
    static LAST: Mutex<String> = Mutex::new(String::new());
    let put = |text: String| {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if *last != text {
            let mut err = std::io::stderr();
            // back to the line's start, and what was there goes
            let _ = write!(err, "\r\x1b[K{text}");
            let _ = err.flush();
            *last = text;
        }
    };
    engine.subscribe("downloads.changed", move |e| {
        let running = e.data["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|i| matches!(i["state"].as_str(), Some("running" | "offline")));
        put(running.map(line).unwrap_or_default());
    });
    engine.subscribe("", move |e| {
        let n = |k: &str| e.data[k].as_u64().unwrap_or(0);
        if !e.topic.ends_with(".progress") || n("total") == 0 {
            return;
        }
        put(match n("done") < n("total") {
            true => format!(
                "{:>3}%  {}  {}",
                n("done") * 100 / n("total"),
                e.data["name"].as_str().unwrap_or_default(),
                e.data["what"].as_str().unwrap_or_default()
            ),
            false => String::new(),
        });
    });
}

/// `ludrift downloads watch`: the list, again and again, until nothing is left to do.
pub fn watch(list: impl Fn() -> Result<Value, String>) -> Result<(), String> {
    let terminal = std::io::stdout().is_terminal();
    let mut lines = 0;
    loop {
        let v = list()?;
        let items: Vec<&Value> = v["items"].as_array().into_iter().flatten().collect();
        let mut text: Vec<String> = items.iter().map(|i| line(i)).collect();
        text.extend(v["waits"].as_str().map(str::to_string));
        if text.is_empty() {
            text.push("No downloads.".into());
        }
        let mut out = std::io::stdout();
        if terminal && lines > 0 {
            let _ = write!(out, "\x1b[{lines}A\x1b[J");
        }
        lines = text.len();
        let _ = writeln!(out, "{}", text.join("\n"));
        let _ = out.flush();
        let more = items
            .iter()
            .any(|i| matches!(i["state"].as_str(), Some("waiting" | "running" | "offline")));
        // not a terminal: the list once, for a script
        if !more || !terminal {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_download_on_one_line() {
        let i = |state: &str, done: u64, speed: u64| {
            line(
                &json!({ "name": "a.zip", "state": state, "done": done << 20, "total": 200 << 20,
                "speed": speed << 20, "why": "No room on the drive." }),
            )
        };
        assert_eq!(
            i("running", 50, 10),
            " 25%  a.zip  50 MB of 200 MB  10 MB/s  15 s left"
        );
        assert_eq!(i("running", 50, 0), " 25%  a.zip  50 MB of 200 MB  0 MB/s");
        assert_eq!(i("paused", 50, 0), " 25%  a.zip  paused");
        assert_eq!(i("failed", 50, 0), " 25%  a.zip  No room on the drive.");
        assert_eq!(left(3700), "1 h 1 min left");
    }
}
