//! How a game is started.
//!
//! Stores return a [`LaunchCommand`] (see [`crate::store::Store::launch`]). Runners that wrap games
//! of any store (umu-launcher for Windows games, later) will plug in here too.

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
