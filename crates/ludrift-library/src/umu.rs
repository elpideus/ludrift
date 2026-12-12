//! Windows games outside Steam start through umu-launcher (SPEC.md section 10): Proton without
//! Steam, with Steam's runtime around it. Ludrift fetches its own umu (users install only Ludrift). Each game gets its own prefix in `<main folder>/Prefixes`,
//! kept apart from the game so uninstalling keeps its saves.

use ludrift_core::prefs::Prefs;
use ludrift_core::{Context, LaunchCommand};
use std::path::{Path, PathBuf};

/// A Windows program, by its extension.
pub fn is_windows_program(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["exe", "msi", "bat", "lnk"].contains(&e.to_ascii_lowercase().as_str()))
}

/// A game's name as a folder name: letters, digits, - and _, spaces become _ (Wine tools trip on
/// spaces), the rest goes ("Rocket League®" → "Rocket_League").
pub fn folder_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' || c == '.' {
            out.push(c);
        } else if c.is_whitespace() && !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches(['_', '.']).to_string();
    if out.is_empty() { "game".into() } else { out }
}

/// Where a game's prefix is.
pub fn prefix_dir(name: &str) -> PathBuf {
    Prefs::load()
        .folder()
        .join("Prefixes")
        .join(folder_name(name))
}

/// umu-launcher's program: Ludrift's own copy (fetched the first time it's needed, by the runtimes
/// module), else the system's.
pub fn umu_program(cx: &Context) -> Result<PathBuf, String> {
    if let Ok(v) = cx.call("runtimes.umu", serde_json::Value::Null)
        && let Some(p) = v["path"].as_str()
    {
        return Ok(PathBuf::from(p));
    }
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("umu-run"))
                .find(|p| p.is_file())
        })
        .ok_or_else(|| "umu-launcher couldn't be fetched. It starts Windows games.".into())
}

/// The variables umu needs for a game: its prefix, and the default Proton build when there is
/// one (else umu fetches its own).
/// umu's environment for a game: its prefix, and its Proton build (`runtime`: the game's choice,
/// else Ludrift's default).
pub fn env_for(cx: &Context, name: &str, runtime: Option<&str>) -> Vec<(String, String)> {
    let mut env = vec![
        (
            "WINEPREFIX".to_string(),
            prefix_dir(name).display().to_string(),
        ),
        ("GAMEID".to_string(), "umu-default".to_string()),
        ("STORE".to_string(), "none".to_string()),
    ];
    let chosen = runtime.filter(|r| !r.is_empty()).and_then(|wanted| {
        let list = cx.call("runtimes.list", serde_json::Value::Null).ok()?;
        list.as_array()?
            .iter()
            .find(|r| r["name"].as_str() == Some(wanted))
            .and_then(|r| r["path"].as_str().map(str::to_string))
    });
    let path = chosen.or_else(|| {
        cx.call("runtimes.default", serde_json::Value::Null)
            .ok()
            .and_then(|v| v["runtime"]["path"].as_str().map(str::to_string))
    });
    if let Some(path) = path {
        env.push(("PROTONPATH".to_string(), path));
    }
    env
}

/// A Windows game's command, started through umu instead.
pub fn wrap(
    cx: &Context,
    name: &str,
    runtime: Option<&str>,
    cmd: LaunchCommand,
) -> Result<LaunchCommand, String> {
    let umu = umu_program(cx)?;
    let prefix = prefix_dir(name);
    if let Some(parent) = prefix.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // what the store set stays (a game's own prefix and Proton, from Heroic for example)
    let mut env = cmd.env;
    for (k, v) in env_for(cx, name, runtime) {
        env.entry(k).or_insert(v);
    }
    let working_dir = cmd
        .working_dir
        .or_else(|| cmd.program.parent().map(Path::to_path_buf));
    let mut args = vec![cmd.program.display().to_string()];
    args.extend(cmd.args);
    Ok(LaunchCommand {
        program: umu,
        args,
        env,
        working_dir,
        is_game_process: true,
        wrapper: cmd.wrapper,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_programs_and_folder_names() {
        assert!(is_windows_program(Path::new("/g/Game.EXE")));
        assert!(!is_windows_program(Path::new("/g/game.sh")));
        assert_eq!(folder_name("Rocket League®"), "Rocket_League");
        assert_eq!(
            folder_name("  The Elder Scrolls: Arena "),
            "The_Elder_Scrolls_Arena"
        );
        assert_eq!(folder_name("???"), "game");
    }
}
