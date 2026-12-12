//! The trait every runner implements: how a game is started (Steam, umu, native, Twintail…).
//!
//! First draft, to be shaped by milestone 1. The settings engine (`ludrift-settings`) already has
//! runners of its own from GSet; this trait will wrap them once the library module exists.

use crate::game::Game;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The command that starts a game.
#[derive(Clone, Debug, Default)]
pub struct LaunchCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub working_dir: Option<PathBuf>,
}

/// A way to start games.
pub trait Runner: Send + Sync {
    /// Lowercase id: `steam`, `umu`, `native`, `twintail`.
    fn id(&self) -> &'static str;
    /// Whether this runner can start the game.
    fn can_run(&self, game: &Game) -> bool;
    /// The command that starts it, before the game's settings are applied.
    fn command(&self, game: &Game) -> Result<LaunchCommand, String>;
}
