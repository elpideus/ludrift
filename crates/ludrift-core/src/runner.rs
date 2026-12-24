//! How a game is started.
//!
//! Stores return a [`LaunchCommand`] (see [`crate::store::Store::launch`]). A Windows program is then
//! started through umu-launcher by the library, whatever store it comes from.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Tells ludrift-run which version of a Twintail game waits to be put in: the command opens Twintail's
/// window for it, and ludrift-run sees it through as it does a game Twintail starts.
pub const TWINTAIL_UPDATE: &str = "LUDRIFT_TWINTAIL_UPDATE";

/// Tells ludrift-run where Twintail keeps the manifest of the game it's to start: it names the game's
/// program, so ludrift-run knows when the game has closed.
pub const TWINTAIL_MANIFEST: &str = "LUDRIFT_TWINTAIL_MANIFEST";

/// The command that starts a game.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Variables added to the environment.
    pub env: BTreeMap<String, String>,
    pub working_dir: Option<PathBuf>,
    /// Whether the started process is the game itself, whose lifetime Ludrift records as playtime.
    /// False when the store records playtime itself (Steam); its command stays until the game ends
    /// all the same.
    pub is_game_process: bool,
    /// A command the whole launch runs inside (a wrapper script you set for the game): its program
    /// and arguments, put in front of everything else.
    #[serde(default)]
    pub wrapper: Vec<String>,
}

impl LaunchCommand {
    pub fn new(program: impl Into<PathBuf>) -> LaunchCommand {
        LaunchCommand {
            program: program.into(),
            ..Default::default()
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> LaunchCommand {
        self.args.push(arg.into());
        self
    }
}

/// Runs a tool to its end and gives each line it prints, on either stream, as it comes (a progress
/// line it keeps rewriting counts too). Gives how it ended. Once `stopped` says so, the tool and
/// what it started are asked to end, and ended when they don't within five seconds.
pub fn follow(
    command: &mut std::process::Command,
    stopped: &dyn Fn() -> bool,
    mut line: impl FnMut(&str),
) -> std::io::Result<std::process::ExitStatus> {
    use std::io::Read;
    use std::os::unix::process::CommandExt as _;
    use std::process::Stdio;
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, Instant};
    // a group of its own, so its workers end with it
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (tx, lines) = std::sync::mpsc::channel::<String>();
    let streams: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|s| Box::new(s) as _),
        child.stderr.take().map(|s| Box::new(s) as _),
    ];
    for mut stream in streams.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let (mut read, mut open) = ([0u8; 4096], Vec::new());
            while let Ok(n) = stream.read(&mut read) {
                if n == 0 {
                    break;
                }
                for b in &read[..n] {
                    if matches!(b, b'\n' | b'\r') {
                        if !open.is_empty() {
                            let _ = tx.send(String::from_utf8_lossy(&open).into_owned());
                            open.clear();
                        }
                    } else {
                        open.push(*b);
                    }
                }
            }
            if !open.is_empty() {
                let _ = tx.send(String::from_utf8_lossy(&open).into_owned());
            }
        });
    }
    drop(tx);
    let group = format!("-{}", child.id());
    let signal = |name: &str| {
        let _ = std::process::Command::new("kill")
            .args([name, "--", &group])
            .stderr(Stdio::null())
            .status();
    };
    let mut asked: Option<Instant> = None;
    loop {
        match lines.recv_timeout(Duration::from_millis(250)) {
            Ok(l) => line(&l),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        match asked {
            None if stopped() => {
                signal("-TERM");
                asked = Some(Instant::now());
            }
            Some(t) if t.elapsed() > Duration::from_secs(5) => signal("-KILL"),
            _ => {}
        }
    }
    child.wait()
}

/// One of Ludrift's programs beside the running one, as other programs should find it (Steam's
/// launch options, menu entries): through `current` for an installed release, so it outlives updates.
fn beside(name: &str) -> Option<PathBuf> {
    crate::dirs::programs()
        .map(|d| d.join(name))
        .filter(|p| p.is_file())
}

/// The `ludrift` terminal program, which runs Ludrift's helpers (the play-session tracker, the
/// Steam session): `LUDRIFT_CLI`, else next to the running program, else on the PATH.
pub fn ludrift_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LUDRIFT_CLI").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let beside = beside("ludrift");
    beside.or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift"))
                .find(|p| p.is_file())
        })
    })
}

/// `ludrift-gui`, Ludrift's window program: `LUDRIFT_GUI`, else next to the running program, else on
/// the PATH.
pub fn ludrift_gui() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LUDRIFT_GUI").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let beside = beside("ludrift-gui");
    beside.or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift-gui"))
                .find(|p| p.is_file())
        })
    })
}

/// `ludrift-run`, which applies a game's settings to its command: next to the running program, else
/// on the PATH.
pub fn ludrift_run() -> Option<PathBuf> {
    beside("ludrift-run").or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift-run"))
                .find(|p| p.is_file())
        })
    })
}

/// Ludrift's sign-in window (`ludrift-signin`): beside this program, or on the PATH.
pub fn ludrift_signin() -> Option<PathBuf> {
    beside("ludrift-signin").or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift-signin"))
                .find(|p| p.is_file())
        })
    })
}

/// Opens Ludrift's sign-in window on a store's login page and waits until the login reaches an
/// address containing `until`. Gives that address, and with `read_page` the page's text. Blocks
/// while the user signs in.
pub fn sign_in_window(
    title: &str,
    url: &str,
    until: &str,
    read_page: bool,
) -> Result<(String, String), String> {
    let program =
        ludrift_signin().ok_or("Ludrift's sign-in window (ludrift-signin) is missing.")?;
    let out = std::process::Command::new(&program)
        .args(["--title", title, "--url", url, "--until", until])
        .args(["--read", if read_page { "page" } else { "url" }])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("The sign-in window didn't open: {e}"))?;
    match out.status.code() {
        Some(0) => {
            let v: serde_json::Value = serde_json::from_slice(&out.stdout)
                .map_err(|_| "The sign-in window gave no answer.".to_string())?;
            Ok((
                v["url"].as_str().unwrap_or("").to_string(),
                v["text"].as_str().unwrap_or("").to_string(),
            ))
        }
        Some(1) => Err("Sign-in window closed. Not signed in.".into()),
        _ => {
            let why = String::from_utf8_lossy(&out.stderr);
            let why = why.trim().trim_start_matches("ludrift-signin: ");
            Err(if why.is_empty() {
                "The sign-in window failed.".into()
            } else {
                format!("The sign-in window failed: {why}")
            })
        }
    }
}

impl LaunchCommand {
    /// The same command run through `ludrift-run --game=<key>`, so the game's settings apply
    /// (Gamescope, variables, arguments, what runs before…).
    pub fn with_settings(self, ludrift_run: PathBuf, key: &str) -> LaunchCommand {
        let mut args = vec![
            format!("--game={key}"),
            "--".to_string(),
            self.program.display().to_string(),
        ];
        args.extend(self.args);
        LaunchCommand {
            program: ludrift_run,
            args,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tools_lines_come_from_both_streams() {
        let mut got = Vec::new();
        let status = follow(
            std::process::Command::new("sh").args([
                "-c",
                "printf '10%%\\r20%%\\r'; echo done; echo bad >&2; exit 3",
            ]),
            &|| false,
            |l| got.push(l.to_string()),
        )
        .unwrap();
        got.sort();
        assert_eq!(got, ["10%", "20%", "bad", "done"]);
        assert_eq!(status.code(), Some(3));
    }

    #[test]
    fn a_stopped_tool_ends_with_its_workers() {
        let started = std::time::Instant::now();
        let status = follow(
            std::process::Command::new("sh").args(["-c", "sleep 60 & sleep 60; echo no"]),
            &|| true,
            |_| panic!("it printed nothing"),
        )
        .unwrap();
        assert!(!status.success());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}
