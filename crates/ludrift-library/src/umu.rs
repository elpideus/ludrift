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
        let default = cx.call("runtimes.default", serde_json::Value::Null).ok()?;
        // a source's latest that isn't here yet is fetched, as one a game names is. One that's here
        // stays while something starts with it
        let name = default["missing"]
            .as_str()
            .or(default["runtime"]["name"].as_str());
        let ensured = name.and_then(|name| {
            cx.call("runtimes.ensure", serde_json::json!({ "name": name }))
                .inspect_err(|e| eprintln!("ludrift: {name} can't be fetched ({e})"))
                .ok()
        });
        ensured
            .filter(|_| default["missing"].is_string())
            .as_ref()
            .and_then(|v| v["path"].as_str())
            .or(default["runtime"]["path"].as_str())
            .map(str::to_string)
    });
    if let Some(path) = path {
        env.insert("PROTONPATH".to_string(), path);
    }
    env
}

/// What's noted in a prefix once the store's setup ran there.
const SET_UP: &str = ".ludrift-setup";

/// Makes a game's prefix ready to start in: a new one is made from the prepared one (Visual C++ and
/// DirectX are there already), then what the store wants done once runs in it. Done already: nothing
/// happens. One that isn't Ludrift's (its store set it) only gets what its store wants. Where one of
/// the two can't be, the game still starts: the error says what's missing.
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
    let ours = prefix.parent() == Some(prefixes.as_path());
    let prepared = ours && !prefix.join(UNPREPARED).exists();
    let key = cx
        .engine()
        .store(&copy.store)
        .and_then(|s| s.setup_key(&copy.store_id, prepared));
    if !ours && (key.is_none() || !prefix.exists()) {
        return Ok(());
    }
    let set_up = || {
        key.as_ref().is_none_or(|k| {
            std::fs::read_to_string(prefix.join(SET_UP)).is_ok_and(|done| done == *k)
        })
    };
    // made without (all of) the prepared prefix: made again from it once that has more
    let unprepared = || ours && prefix.join(UNPREPARED).is_file();
    if prefix.exists() && set_up() && !unprepared() {
        return Ok(());
    }
    // what an install started in the background is waited for
    let Some(_turn) = turn(name, stopped)? else {
        return Err(ludrift_core::STOPPED.into());
    };
    let made = match env.get("PROTONPATH") {
        Some(proton) if !prefix.exists() => new_prefix(cx, name, &prefix, proton),
        Some(proton) if unprepared() => remake(cx, copy, name, &prefix, proton).map(|_| ()),
        _ => Ok(()),
    };
    if !prefix.exists() {
        // the game still starts: umu makes a bare prefix, which is made again later
        let _ = std::fs::create_dir_all(&prefix)
            .and_then(|()| std::fs::write(prefix.join(UNPREPARED), "all"));
    }
    let done = match &key {
        Some(key) if !stopped() && !set_up() => {
            let prepared = ours && !unprepared();
            run_setup(cx, copy, name, env, prepared, stopped).and_then(|()| {
                std::fs::write(prefix.join(SET_UP), key)
                    .map_err(|e| format!("{}: {e}", prefix.display()))
            })
        }
        _ => Ok(()),
    };
    made.and(done)
}

/// In a game's prefix: it was made without (all of) the prepared one (`ludrift_runtimes::base`).
const UNPREPARED: &str = ".ludrift-unprepared";

/// The game's turn at its prefix: one Ludrift at a time.
fn turn(name: &str, stopped: &dyn Fn() -> bool) -> Result<Option<std::fs::File>, String> {
    let locks = ludrift_core::dirs::runtime().join("locks");
    std::fs::create_dir_all(&locks).map_err(|e| format!("{}: {e}", locks.display()))?;
    ludrift_core::files::lock(
        &locks.join(format!("prefix-{}", folder_name(name))),
        stopped,
    )
}

/// Makes a prefix from the prepared one of a Proton build.
fn new_prefix(cx: &Context, name: &str, prefix: &Path, proton: &str) -> Result<(), String> {
    cx.call(
        "prefix.new",
        serde_json::json!({ "proton": proton, "folder": prefix, "name": name }),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Makes a game's prefix new from the prepared one of its Proton build (`env`'s), when there is no
/// prefix there (it was put aside).
pub fn make_new(cx: &Context, name: &str, env: &BTreeMap<String, String>) -> Result<(), String> {
    let prefix = env.get("WINEPREFIX").ok_or("it has no prefix")?;
    let proton = env
        .get("PROTONPATH")
        .ok_or("there's no Proton build to make it with")?;
    let Some(_turn) = turn(name, &|| false)? else {
        return Err(ludrift_core::STOPPED.into());
    };
    new_prefix(cx, name, Path::new(prefix), proton)
}

/// How many installers a prefix is missing, as its mark says (`all`: as many as can be).
fn missing_in(mark: &str) -> usize {
    match mark.trim() {
        "all" => usize::MAX,
        list => list.split_whitespace().count(),
    }
}

/// Makes a prefix made without (all of) the prepared one again from it, when that has more now,
/// keeping what's the user's and the game's. Whether it was. Nothing changes when it can't be.
fn remake(
    cx: &Context,
    copy: &Copy,
    name: &str,
    prefix: &Path,
    proton: &str,
) -> Result<bool, String> {
    let ours = missing_in(&std::fs::read_to_string(prefix.join(UNPREPARED)).unwrap_or_default());
    let base = cx
        .call("prefix.prepare", serde_json::json!({ "proton": proton }))
        .map_err(|e| e.to_string())?;
    if base["missing"].as_array().map_or(0, Vec::len) >= ours {
        return Ok(false);
    }
    let fresh = crate::prefix::beside(prefix, "remade");
    let _ = std::fs::remove_dir_all(&fresh);
    new_prefix(cx, name, &fresh, proton)?;
    let brought = crate::prefix::bring_back(prefix, &fresh, copy.store == "custom");
    if brought.is_err() && prefix.join("drive_c/users").exists() {
        // nothing came over: as it was
        let _ = std::fs::remove_dir_all(&fresh);
        return brought.map(|()| false);
    }
    // what didn't come over stays beside it
    let old = crate::prefix::beside(prefix, &format!("old-{}", crate::db::now()));
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::rename(prefix, &old).map_err(|e| told(prefix, e))?;
    std::fs::rename(&fresh, prefix).map_err(|e| told(prefix, e))?;
    match brought {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(&old);
            Ok(true)
        }
        Err(e) => Err(format!(
            "{e} (what's left of the old one is in {})",
            old.display()
        )),
    }
}

/// Runs the store's setup of a game in its prefix.
fn run_setup(
    cx: &Context,
    copy: &Copy,
    name: &str,
    env: &BTreeMap<String, String>,
    prepared: bool,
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
        let steps = store.setup(&copy.store_id, prepared)?;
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
