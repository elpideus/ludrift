//! Games that have a version for Linux: which of Steam's games do, whether it is what they start
//! with, and which version is on the drive.
//!
//! Steam fetches the files of one system at a time. With no tool picked for a game, that is the Linux
//! version where there is one, in the runtime it was made for; with a Proton build picked, it's the
//! Windows version, which Steam downloads in the other's place when the game starts next. Valve picks
//! Proton itself for a few games whose Linux version has trouble.

use crate::{AppInfo, Installed, apps_info, installed_build, libraries};
use std::path::Path;

/// What "Proton / Wine" holds for a game's Linux version.
pub const NATIVE: &str = "native";
/// What it holds for Ludrift's default Proton build, where the default is the Linux version.
pub const PROTON: &str = "proton";
/// Steam's tool that starts a game's Linux version where Valve picks Proton.
pub const LINUX_TOOL: &str = "steamlinuxruntime";

/// Steam Play's manifest: its tools, and Valve's picks.
const STEAM_PLAY: u64 = 891390;

/// The build a "Proton / Wine" setting names. `None`: the default one, or the Linux version.
pub fn build_named(setting: &str) -> Option<&str> {
    Some(setting).filter(|s| !matches!(*s, "" | NATIVE | PROTON))
}

/// Whether a tool of Steam's starts Linux games, by its name (or one Valve's picks know it by).
pub fn is_linux_tool(tool: &str) -> bool {
    let tool = tool.to_ascii_lowercase();
    let runtimes = ["steamlinuxruntime", "legacysteamruntime", "steamrt"];
    runtimes.iter().any(|r| tool.starts_with(r))
        || matches!(tool.as_str(), NATIVE | "scout" | "soldier" | "sniper")
}

/// A game's Linux version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxVersion {
    /// It starts unless something else is picked.
    Default,
    /// Valve picks Proton for this game: it only starts when it's picked.
    Offered,
}

impl LinuxVersion {
    /// Whether it is what starts, with this in "Proton / Wine".
    pub fn starts_with(self, setting: &str) -> bool {
        match setting {
            "" => self == LinuxVersion::Default,
            PROTON => false,
            tool => is_linux_tool(tool),
        }
    }
}

/// A system whose version of a game is on the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
}

pub(crate) fn lists(systems: &str, system: &str) -> bool {
    systems.split(',').any(|s| s.trim() == system)
}

/// A Steam game's Linux version. `None`: it has none, or Steam doesn't know the game.
pub fn linux_version(steam_root: &Path, app: u64) -> Option<LinuxVersion> {
    let known = apps_info(steam_root, &[app, STEAM_PLAY]);
    let game = known.get(&app)?;
    (game.for_linux() == Some(true)).then(|| {
        let picked = known.get(&STEAM_PLAY).and_then(|play| {
            let mut picks = play.picked_tools.iter();
            picks.find(|(a, _)| *a == app).map(|(_, tool)| tool)
        });
        match picked {
            Some(tool) if !is_linux_tool(tool) => LinuxVersion::Offered,
            _ => LinuxVersion::Default,
        }
    })
}

/// Which system's version of a game is here. `None`: it isn't installed, or its files are the same on
/// both.
pub fn installed_system(steam_root: &Path, app: u64) -> Option<System> {
    let info = crate::app_info(steam_root, app)?;
    let file = format!("steamapps/appmanifest_{app}.acf");
    let text = libraries(steam_root)
        .into_iter()
        .find_map(|l| std::fs::read_to_string(l.join(&file)).ok())?;
    system_of(&info, &installed_build(&text)?)
}

fn system_of(info: &AppInfo, has: &Installed) -> Option<System> {
    let only = |systems: &str| match (lists(systems, "linux"), lists(systems, "windows")) {
        (true, false) => Some(System::Linux),
        (false, true) => Some(System::Windows),
        _ => None,
    };
    let mut depots = info.depot_systems.iter();
    let here = |depot: u64| has.depots.iter().any(|d| d.depot == depot);
    if let Some(system) = depots.find_map(|(d, systems)| only(systems).filter(|_| here(*d))) {
        return Some(system);
    }
    // files for every system, without those its Linux version adds
    let dlc = |depot: u64| info.dlc_depots.iter().any(|(d, _)| *d == depot);
    let mut depots = info.depot_systems.iter();
    let lacks = depots.any(|(d, systems)| only(systems) == Some(System::Linux) && !dlc(*d));
    (lacks && !has.depots.is_empty()).then_some(System::Windows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InstalledDepot;

    #[test]
    fn what_a_setting_starts() {
        use LinuxVersion::{Default, Offered};
        // nothing picked, the Linux version, one of Steam's runtimes for one
        for setting in ["", "native", "steamlinuxruntime_sniper"] {
            assert!(Default.starts_with(setting), "{setting}");
        }
        for setting in ["proton", "GE-Proton10-29", "proton_experimental", "valve"] {
            assert!(!Default.starts_with(setting), "{setting}");
            assert!(!Offered.starts_with(setting), "{setting}");
        }
        assert!(!Offered.starts_with("") && Offered.starts_with("native"));
        // the words aren't builds
        assert_eq!(
            ["", "native", "proton", "GE-Proton10-29"].map(build_named),
            [None, None, None, Some("GE-Proton10-29")]
        );
        // as Valve's picks name them
        assert!(is_linux_tool("SteamLinuxRuntime_sniper") && is_linux_tool("steamrt4-any"));
        assert!(!is_linux_tool("proton-stable") && !is_linux_tool("proton_11"));
    }

    #[test]
    fn the_version_here_is_told_by_its_depots() {
        let mut info = AppInfo {
            depot_systems: vec![
                (1, "windows".into()),
                (2, "macos".into()),
                (3, "linux".into()),
                (4, "windows,linux".into()),
            ],
            ..AppInfo::default()
        };
        let of = |info: &AppInfo, depots: &[u64]| {
            let depots = depots.iter().map(|d| InstalledDepot {
                depot: *d,
                ..InstalledDepot::default()
            });
            let has = Installed {
                depots: depots.collect(),
                ..Installed::default()
            };
            system_of(info, &has)
        };
        // 9 is in no list: it's for every system
        assert_eq!(of(&info, &[9, 4, 3]), Some(System::Linux));
        assert_eq!(of(&info, &[9, 1]), Some(System::Windows));
        assert_eq!(of(&info, &[]), None);
        // what the Linux version adds isn't here
        assert_eq!(of(&info, &[9, 4]), Some(System::Windows));
        // but for a DLC, that may just not be owned
        info.dlc_depots = vec![(3, 30)];
        assert_eq!(of(&info, &[9, 4]), None);
    }
}
