//! The settings engine as a Ludrift module: its actions, for the window, the terminal and AI.
//!
//! The rest of this crate is GSet's engine, moved in; this file is the only place that knows about
//! Ludrift's module system.

use crate::Paths;
use crate::config;
use crate::value::Value;
use ludrift_core::{ActionError, Module, ModuleInfo, NoInput, Registrar, Safety, action};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The per-game settings module.
pub struct SettingsModule;

#[derive(Serialize)]
struct GameSummary {
    /// the game file's name, without .toml: how commands refer to it
    key: String,
    name: String,
    steam: Option<u64>,
    via: Option<String>,
    runner: Option<String>,
    script: Option<String>,
    file: PathBuf,
}

#[derive(Serialize)]
struct GameList {
    games: Vec<GameSummary>,
    /// game files that couldn't be read
    problems: Vec<String>,
}

#[derive(Serialize)]
struct Where {
    /// your settings: settings.toml and games/
    config: PathBuf,
    /// downloaded community profiles
    data: PathBuf,
    /// the launch log
    state: PathBuf,
    games: PathBuf,
    launch_log: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
struct GameRef {
    /// The game: its key (as `settings games` shows it) or its name.
    game: String,
}

#[derive(Serialize)]
struct GameValues {
    key: String,
    name: String,
    file: PathBuf,
    /// the values set for this game (not the defaults it inherits)
    values: BTreeMap<String, Value>,
    pinned_preset: Option<String>,
}

impl Module for SettingsModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "settings",
            name: "Game settings",
            summary: "Per-game launch settings: Gamescope, MangoHud, Proton options and more (GSet's engine).",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "settings.games",
            "Lists the games that have settings, with how each one starts.",
            Safety::Reads,
            |_, _: NoInput| {
                let (games, problems) = config::all_games(&Paths::new());
                Ok(GameList {
                    games: games
                        .into_iter()
                        .map(|g| GameSummary {
                            key: g.key,
                            name: g.info.name,
                            steam: g.info.steam,
                            via: g.info.via,
                            runner: g.info.runner,
                            script: g.info.script,
                            file: g.path,
                        })
                        .collect(),
                    problems,
                })
            },
        ));
        r.action(action(
            "settings.show",
            "Shows the values set for one game (only its own, not the defaults it inherits).",
            Safety::Reads,
            |_, input: GameRef| {
                let (games, _) = config::all_games(&Paths::new());
                let wanted = input.game.to_lowercase();
                let game = games
                    .into_iter()
                    .find(|g| {
                        g.key.to_lowercase() == wanted || g.info.name.to_lowercase() == wanted
                    })
                    .ok_or_else(|| {
                        ActionError::failed(format!(
                            "no game called “{}” has settings (see: ludrift settings games)",
                            input.game
                        ))
                    })?;
                Ok(GameValues {
                    key: game.key,
                    name: game.info.name,
                    file: game.path,
                    values: game.values,
                    pinned_preset: game.pinned,
                })
            },
        ));
        r.action(action(
            "settings.paths",
            "Shows where the settings, the community profiles and the launch log are kept.",
            Safety::Reads,
            |_, _: NoInput| {
                let p = Paths::new();
                Ok(Where {
                    games: p.games(),
                    launch_log: p.log_file(),
                    config: p.config,
                    data: p.data,
                    state: p.state,
                })
            },
        ));
    }
}
