//! Windows games outside Steam start through umu-launcher (SPEC.md section 10): Proton without
//! Steam, with Steam's runtime around it. Ludrift fetches its own umu (users install only Ludrift). Each game gets its own prefix in `<main folder>/Prefixes`,
//! kept apart from the game so uninstalling keeps its saves.

use ludrift_core::prefs::Prefs;
use ludrift_core::{Context, LaunchCommand};
use std::collections::BTreeMap;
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
    Prefs::load().prefixes().join(folder_name(name))
}

/// umu-launcher, for one Proton build.
pub struct Umu {
    /// Ludrift's own copy (fetched the first time it's needed, by the runtimes module), else the
    /// system's.
    pub program: PathBuf,
    /// Where it keeps its files, and which Linux runtime it uses.
    pub env: BTreeMap<String, String>,
}

pub fn umu(cx: &Context, proton: Option<&str>) -> Result<Umu, String> {
    if let Ok(v) = cx.call("runtimes.umu", serde_json::json!({ "proton": proton }))
        && let Some(p) = v["path"].as_str()
    {
        return Ok(Umu {
            program: PathBuf::from(p),
            env: serde_json::from_value(v["env"].clone()).unwrap_or_default(),
        });
    }
    std::env::var_os("PATH")
        .and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("umu-run"))
                .find(|p| p.is_file())
        })
        .map(|program| Umu {
            program,
            env: BTreeMap::new(),
        })
        .ok_or_else(|| "umu-launcher couldn't be fetched. It starts Windows games.".into())
}

/// umu's environment for a game: its prefix, and its Proton build (`runtime`: the game's choice,
/// else Ludrift's default; none: umu fetches its own).
pub fn env_for(cx: &Context, name: &str, runtime: Option<&str>) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([
        (
            "WINEPREFIX".to_string(),
            prefix_dir(name).display().to_string(),
        ),
        ("GAMEID".to_string(), "umu-default".to_string()),
        ("STORE".to_string(), "none".to_string()),
    ]);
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
        env.insert("PROTONPATH".to_string(), path);
    }
    env
}

/// The first start of a game in a prefix of Ludrift's: it's made from the prepared one (Visual C++
/// and DirectX are there already). Where that can't be, Proton makes an empty one as it starts.
pub fn first_start(cx: &Context, name: &str, env: &BTreeMap<String, String>) -> Result<(), String> {
    let (Some(prefix), Some(proton)) = (env.get("WINEPREFIX"), env.get("PROTONPATH")) else {
        return Ok(());
    };
    let folder = Path::new(prefix);
    if folder.exists() || folder.parent() != Some(Prefs::load().prefixes().as_path()) {
        return Ok(());
    }
    cx.call(
        "prefix.new",
        serde_json::json!({ "proton": proton, "folder": prefix, "name": name }),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// A Windows game's command, started through umu instead.
pub fn wrap(
    cx: &Context,
    name: &str,
    runtime: Option<&str>,
    cmd: LaunchCommand,
) -> Result<LaunchCommand, String> {
    // what the store set stays (a game's own prefix and Proton, from Heroic for example)
    let mut env = cmd.env;
    for (k, v) in env_for(cx, name, runtime) {
        env.entry(k).or_insert(v);
    }
    let umu = umu(cx, env.get("PROTONPATH").map(String::as_str))?;
    for (k, v) in umu.env {
        env.entry(k).or_insert(v);
    }
    let working_dir = cmd
        .working_dir
        .or_else(|| cmd.program.parent().map(Path::to_path_buf));
    let mut args = vec![cmd.program.display().to_string()];
    args.extend(cmd.args);
    Ok(LaunchCommand {
        program: umu.program,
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
