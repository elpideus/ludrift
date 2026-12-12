//! How a game is started.
//!
//! Stores return a [`LaunchCommand`] (see [`crate::store::Store::launch`]). A Windows program is then
//! started through umu-launcher by the library, whatever store it comes from.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The command that starts a game.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Variables added to the environment.
    pub env: BTreeMap<String, String>,
    pub working_dir: Option<PathBuf>,
    /// Whether the started process is the game itself, so its lifetime is the play session. False
    /// when a launcher starts the game and returns (Steam): that store records playtime itself.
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

/// The `ludrift` terminal program, which runs Ludrift's helpers (the play-session tracker, the
/// Steam session): `LUDRIFT_CLI`, else next to the running program, else on the PATH.
pub fn ludrift_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LUDRIFT_CLI").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("ludrift")))
        .filter(|p| p.is_file());
    beside.or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift"))
                .find(|p| p.is_file())
        })
    })
}

/// `ludrift-run`, which applies a game's settings to its command: next to the running program, else
/// on the PATH.
pub fn ludrift_run() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("ludrift-run")))
        .filter(|p| p.is_file())
        .or_else(|| {
            std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths)
                    .map(|d| d.join("ludrift-run"))
                    .find(|p| p.is_file())
            })
        })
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
