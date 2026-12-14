//! The ways an installed Steam game can be started: what its maker set up in Steam's app data, less
//! what isn't for this PC, this copy or this branch. Steam narrows the same list down by itself when
//! the game starts, and is told which one by its name there.

use ludrift_core::StoreWay;
use ludrift_steam::LaunchOption;
use std::path::{Path, PathBuf};

/// Steam's numbers for what an option is (its interface's `eType`), for those told apart by it.
fn kind_number(kind: &str) -> u8 {
    match kind {
        "safemode" => 2,
        "multiplayer" => 3,
        "config" => 4,
        "server" => 6,
        "editor" => 7,
        "manual" => 8,
        "benchmark" => 9,
        _ => 0,
    }
}

/// A way, and what Steam knows it by.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub way: StoreWay,
    /// Its description in Steam; empty: the game itself.
    pub said: String,
    pub kind: u8,
}

/// The ways of a game in `dir`, on its branch; the one Steam takes by itself first.
pub fn offered(options: &[LaunchOption], dir: &Path, branch: &str) -> Vec<Way> {
    let fits = |o: &&LaunchOption| {
        let here = o.systems.is_empty()
            || o.systems
                .split(',')
                .any(|s| matches!(s.trim(), "windows" | "linux"));
        let on_branch = o.branches.is_empty()
            || o.branches.split([',', ' ']).any(|b| {
                b.trim().eq_ignore_ascii_case(branch) || (branch == "public" && b == "default")
            });
        // glasses Ludrift doesn't know of
        let flat = !matches!(o.kind.as_str(), "vr" | "openxr" | "othervr" | "osvr");
        // what is on the drive settles which system's copy it is, and which add-ons are there
        here && on_branch && flat && find(dir, &o.executable).is_some()
    };
    let mut all: Vec<&LaunchOption> = options.iter().filter(fits).collect();
    // the 32-bit copy of something Steam doesn't offer on a 64-bit system
    if all.iter().any(|o| o.arch != "32") {
        all.retain(|o| o.arch != "32");
    }
    let mut out: Vec<Way> = Vec::new();
    for o in all {
        let program = o.executable.replace('\\', "/");
        let detail = format!("{} {}", program.trim_start_matches('/'), o.arguments)
            .trim()
            .to_string();
        if out.iter().any(|w| w.way.detail == detail) {
            continue;
        }
        let named = name(o);
        let taken = |n: &str| out.iter().any(|w| w.way.name == n);
        let stem = Path::new(&program)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = [named.clone(), format!("{named} ({stem})"), detail.clone()]
            .into_iter()
            .find(|n| !taken(n))
            .unwrap_or(detail.clone());
        out.push(Way {
            way: StoreWay { name, detail },
            said: o.description.clone(),
            kind: kind_number(&o.kind),
        });
    }
    out
}

/// What to call one that has no words of its own, or only "Launch".
fn name(o: &LaunchOption) -> String {
    let said = o.description.trim();
    let plain =
        said.is_empty() || matches!(said.to_lowercase().as_str(), "launch" | "play" | "default");
    if !plain {
        return said.to_string();
    }
    match o.kind.as_str() {
        "safemode" => "Safe mode",
        "multiplayer" => "Multiplayer",
        "config" => "Settings",
        "server" => "Server",
        "editor" => "Editor",
        "manual" => "Manual",
        "benchmark" => "Benchmark",
        _ => "Play",
    }
    .into()
}

/// A file in a folder by its Windows name: either slash, upper and lower case alike.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut at = dir.to_path_buf();
    let mut any = false;
    for part in name
        .split(['\\', '/'])
        .filter(|p| !p.is_empty() && *p != ".")
    {
        if part == ".." {
            return None;
        }
        any = true;
        let exact = at.join(part);
        at = if exact.exists() {
            exact
        } else {
            std::fs::read_dir(&at)
                .ok()?
                .flatten()
                .find(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case(part))
                })?
                .path()
        };
    }
    (any && at.is_file()).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(executable: &str, arguments: &str, description: &str, systems: &str) -> LaunchOption {
        LaunchOption {
            executable: executable.into(),
            arguments: arguments.into(),
            description: description.into(),
            systems: systems.into(),
            ..LaunchOption::default()
        }
    }

    fn names(ways: &[Way]) -> Vec<&str> {
        ways.iter().map(|w| w.way.name.as_str()).collect()
    }

    #[test]
    fn only_what_is_for_this_copy() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Binaries/win32")).unwrap();
        for f in [
            "Game.exe",
            "Binaries/win32/Editor.exe",
            "Dev.exe",
            "Game32.exe",
        ] {
            std::fs::write(d.path().join(f), "MZ").unwrap();
        }
        let mut all = vec![
            option("game.exe", "-dx12", "Launch", "windows"),
            option("Game.exe", "-dx11", "with DirectX 11", "windows"),
            option("Binaries\\Win32\\Editor.exe", "", "", "windows"),
            option("Game.app", "", "Launch", "macos"),
            option("game.sh", "", "Launch", "linux"),
            option("Artbook.exe", "", "An add-on that isn't there", ""),
            option("Dev.exe", "", "Dev", "windows"),
            option("Game32.exe", "", "32-bit", "windows"),
            option("Game.exe", "-vr", "In VR", "windows"),
            option("game.exe", "-dx12", "The same again", "windows"),
        ];
        all[2].kind = "editor".into();
        all[6].branches = "qatest, staging".into();
        all[7].arch = "32".into();
        all[8].kind = "vr".into();
        let ways = offered(&all, d.path(), "public");
        assert_eq!(names(&ways), ["Play", "with DirectX 11", "Editor"]);
        assert_eq!(ways[1].way.detail, "Game.exe -dx11");
        assert_eq!(
            (ways[1].said.as_str(), ways[2].kind),
            ("with DirectX 11", 7)
        );
        // on that branch
        assert!(names(&offered(&all, d.path(), "staging")).contains(&"Dev"));
        all[6].branches = "public".into();
        assert!(names(&offered(&all, d.path(), "public")).contains(&"Dev"));
    }

    #[test]
    fn two_of_one_name_are_told_apart() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.exe", "b.exe"] {
            std::fs::write(d.path().join(f), "MZ").unwrap();
        }
        let all = [
            option("a.exe", "", "", ""),
            option("b.exe", "", "", ""),
            option("b.exe", "-x", "", ""),
        ];
        assert_eq!(
            names(&offered(&all, d.path(), "public")),
            ["Play", "Play (b)", "b.exe -x"]
        );
        assert_eq!(find(d.path(), "..\\x"), None);
    }
}
