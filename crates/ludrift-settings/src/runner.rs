//! Games that Ludrift starts itself, instead of wrapping the command Steam (or a launcher) passes: a
//! runner builds the game's command, and decides which of Ludrift's settings reach the game.
//!
//! - `sober`: Roblox through Sober, the Flatpak org.vinegarhq.Sober. MangoHud and the OBS hook
//!   are Vulkan layers inside its sandbox, switched on with flatpak's --env.
//! - `umu`: a Windows game outside Steam, through umu-run with a Proton and a Wine prefix.

use crate::config::GameInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    /// the command Steam or a launcher passes, wrapped (every Steam game)
    Command,
    Sober,
    Umu,
}

pub const SOBER_APP: &str = "org.vinegarhq.Sober";
/// What Sober can't use: Gamescope (not offered by the old roblox-launch), and what only Proton
/// (DXVK, vkd3d-proton) or the game's engine reads.
const SOBER_EXCLUDES: &[&str] = &[
    "gamescope",
    "gamescope_output",
    "render_scale",
    "upscaler",
    "refresh_rate",
    "adaptive_sync",
    "fullscreen",
    "clipboard",
    "gamescope_args",
    "gamescope_render",
    "game_resolution",
    "vsync",
    "frame_cap",
    "graphics_api",
    "dlss_preset",
    "low_latency",
    "nvidia_only",
    "descriptor_heap",
    "vkd3d_config",
    "fsr4_upgrade",
    "gamescope_mouse",
    "strip_wrappers",
];

/// umu-run runs any Windows program: Ludrift can't tell its engine, and there's no launcher's wrapper.
const UMU_EXCLUDES: &[&str] = &["graphics_api", "game_resolution", "strip_wrappers"];

impl Runner {
    pub fn of(info: &GameInfo) -> Runner {
        match info.runner.as_deref() {
            Some("sober") => Runner::Sober,
            Some("umu") => Runner::Umu,
            _ => Runner::Command,
        }
    }

    /// The name in a game file's `runner =`.
    pub fn id(self) -> Option<&'static str> {
        match self {
            Runner::Command => None,
            Runner::Sober => Some("sober"),
            Runner::Umu => Some("umu"),
        }
    }

    pub fn parse(id: &str) -> Option<Runner> {
        [Runner::Sober, Runner::Umu]
            .into_iter()
            .find(|r| r.id() == Some(id))
    }

    /// How the window names it.
    pub fn title(self) -> &'static str {
        match self {
            Runner::Command => "Steam’s command",
            Runner::Sober => "Sober",
            Runner::Umu => "umu-run",
        }
    }

    /// Ludrift's own settings that don't reach a game started this way.
    pub fn excluded(self) -> Vec<String> {
        let list: &[&str] = match self {
            Runner::Command => &[],
            Runner::Sober => SOBER_EXCLUDES,
            Runner::Umu => UMU_EXCLUDES,
        };
        list.iter().map(|k| (*k).to_string()).collect()
    }

    /// Whether MangoHud and the OBS hook can wrap the game from outside (not into a sandbox).
    pub fn host_wrappers(self) -> bool {
        matches!(self, Runner::Command | Runner::Umu)
    }

    /// What Steam passed, for a game whose command Ludrift builds: a leftover command (Steam's own
    /// chain, or a script the shortcut used to start) is dropped, and the rest are arguments for
    /// the game (a roblox:// link).
    pub fn game_args(self, incoming: &[String]) -> Vec<String> {
        if self == Runner::Command {
            return incoming.to_vec();
        }
        let is_command = incoming.first().is_some_and(|a| {
            a.starts_with('/') && std::path::Path::new(a).is_file()
                || a == "steam-launch-wrapper"
                || a.ends_with("/steam-launch-wrapper")
        });
        if is_command {
            Vec::new()
        } else {
            incoming.to_vec()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_leftover_command_is_dropped() {
        let chain: Vec<String> = ["steam-launch-wrapper", "--", "reaper"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(Runner::Sober.game_args(&chain).is_empty());
        let link = vec!["roblox://placeId=1".to_string()];
        assert_eq!(Runner::Sober.game_args(&link), link);
        assert_eq!(Runner::Command.game_args(&chain), chain);
    }
}
