//! Windows games outside Steam start through umu-launcher (SPEC.md section 10): Proton without
//! Steam, with Steam's runtime around it. Ludrift fetches its own umu (users install only Ludrift). Each game gets its own prefix in `<main folder>/Prefixes`,
//! kept apart from the game so uninstalling keeps its saves.

use crate::model::Copy;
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

/// What's noted in a prefix once the store's setup ran there.
const SET_UP: &str = ".ludrift-setup";

/// Makes a game's prefix ready to start in: a new one is made from the prepared one (Visual C++ and
/// DirectX are there already), then what the store wants done once runs in it. Done already, or a
/// prefix that isn't Ludrift's: nothing happens. Where one of the two can't be, the game still
/// starts: the error says what's missing.
pub fn ready(
    cx: &Context,
    copy: &Copy,
    name: &str,
    env: &BTreeMap<String, String>,
    stopped: &dyn Fn() -> bool,
) -> Result<(), String> {
    let Some(prefix) = env.get("WINEPREFIX").map(PathBuf::from) else {
        return Ok(());
    };
    let prefixes = Prefs::load().prefixes();
    if prefix.parent() != Some(prefixes.as_path()) {
        return Ok(());
    }
    let key = cx
        .engine()
        .store(&copy.store)
        .and_then(|s| s.setup_key(&copy.store_id));
    let set_up = || {
        key.as_ref().is_none_or(|k| {
            std::fs::read_to_string(prefix.join(SET_UP)).is_ok_and(|done| done == *k)
        })
    };
    if prefix.exists() && set_up() {
        return Ok(());
    }
    // what an install started in the background is waited for
    let locks = ludrift_core::dirs::runtime().join("locks");
    std::fs::create_dir_all(&locks).map_err(|e| format!("{}: {e}", locks.display()))?;
    let lock = locks.join(format!("prefix-{}", folder_name(name)));
    let Some(_turn) = ludrift_core::files::lock(&lock, stopped)? else {
        return Err(ludrift_core::STOPPED.into());
    };
    let made = match env.get("PROTONPATH") {
        Some(proton) if !prefix.exists() => cx
            .call(
                "prefix.new",
                serde_json::json!({ "proton": proton, "folder": prefix, "name": name }),
            )
            .map(|_| ())
            .map_err(|e| e.to_string()),
        _ => Ok(()),
    };
    let done = match &key {
        Some(key) if !stopped() && !set_up() => {
            run_setup(cx, copy, name, env, stopped).and_then(|()| {
                std::fs::write(prefix.join(SET_UP), key)
                    .map_err(|e| format!("{}: {e}", prefix.display()))
            })
        }
        _ => Ok(()),
    };
    made.and(done)
}

/// Runs the store's setup of a game in its prefix.
fn run_setup(
    cx: &Context,
    copy: &Copy,
    name: &str,
    env: &BTreeMap<String, String>,
    stopped: &dyn Fn() -> bool,
) -> Result<(), String> {
    use std::io::Write as _;
    let at = |done: usize, total: usize| {
        cx.emit(ludrift_core::Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": "prepare", "done": done, "total": total }),
        ));
    };
    at(0, 100);
    let run = || {
        let store = cx
            .engine()
            .store(&copy.store)
            .ok_or("its store isn't in this Ludrift")?;
        let steps = store.setup(&copy.store_id)?;
        let umu = umu(cx, env.get("PROTONPATH").map(String::as_str))?;
        let file = ludrift_core::dirs::state().join("logs/windows-setup.log");
        let _ = file.parent().map(std::fs::create_dir_all);
        let mut log = std::fs::File::create(&file).ok();
        let count = steps.len();
        for (i, step) in steps.into_iter().enumerate() {
            at(i, count);
            let mut c = std::process::Command::new(&umu.program);
            c.arg(&step.program)
                .args(&step.args)
                .envs(env)
                .envs(&umu.env)
                .env("PROTON_VERB", "waitforexitandrun")
                // Proton's helper for playing menus with a gamepad: nobody is there
                .env("PROTON_USE_XALIA", "0");
            if let Some(d) = &step.working_dir {
                c.current_dir(d);
            }
            let started = std::time::Instant::now();
            // an installer that waits for a click nobody sees
            let late = || started.elapsed() > std::time::Duration::from_secs(10 * 60);
            let status = ludrift_core::runner::follow(&mut c, &|| stopped() || late(), |line| {
                if let Some(f) = &mut log {
                    let _ = writeln!(f, "{line}");
                }
            })
            .map_err(|e| format!("{}: {e}", umu.program.display()))?;
            if stopped() {
                return Err(ludrift_core::STOPPED.to_string());
            }
            if let Some(f) = &mut log {
                let _ = writeln!(f, "ludrift: {} ended: {status}", step.program.display());
            }
        }
        Ok(())
    };
    let result = run();
    at(100, 100);
    result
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
        match env.get_mut(&k) {
            // overrides of the game's own stand beside Ludrift's
            Some(own) if k == "WINEDLLOVERRIDES" => *own = format!("{own};{v}"),
            Some(_) => {}
            None => {
                env.insert(k, v);
            }
        }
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
