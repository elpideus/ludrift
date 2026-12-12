//! Starting games, and tracking play sessions.
//!
//! When the started process is the game itself (your own games), Ludrift starts it through a small
//! tracker, `ludrift game track`, which stays with the game and records the session in the library
//! when it quits. The tracker is its own process, so the session is recorded whichever front end
//! started the game, even a terminal that has already closed. When a launcher starts the game and
//! returns (Steam), that store records playtime itself and the command just runs.

use crate::db;
use crate::model::Copy;
use crate::queries;
use ludrift_core::{Context, Event, LaunchCommand};
use serde::Serialize;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Serialize)]
pub struct Launched {
    pub game: String,
    pub store: String,
    /// Whether Ludrift tracks the session (else the store records playtime itself).
    pub tracked: bool,
}

#[derive(Serialize)]
pub struct Played {
    pub game: String,
    pub minutes: u64,
}

/// The copy to start: the store asked for, else the preferred one, else an installed one.
fn pick_copy(info: &crate::model::GameInfo, store: Option<&str>) -> Result<Copy, String> {
    let name = &info.summary.name;
    if let Some(s) = store {
        return info
            .copies
            .iter()
            .find(|c| c.store == s)
            .cloned()
            .ok_or_else(|| format!("{name} isn't in your {s} library"));
    }
    let preferred = info
        .preferred_store
        .as_deref()
        .and_then(|p| info.copies.iter().find(|c| c.store == p && c.installed));
    preferred
        .or_else(|| info.copies.iter().find(|c| c.installed))
        .cloned()
        .ok_or_else(|| format!("{name} isn't installed"))
}

fn command_for(
    cx: &Context,
    conn: &rusqlite::Connection,
    copy: &Copy,
) -> Result<LaunchCommand, String> {
    if copy.store == "custom" {
        let cmd = queries::custom_command(conn, &copy.store_id)?;
        // a Windows program goes through umu, with its own prefix
        if crate::umu::is_windows_program(&cmd.program) {
            let name: String = conn
                .query_row(
                    "SELECT g.name FROM games g JOIN entries e ON e.game = g.id \
                     WHERE e.store = 'custom' AND e.store_id = ?1",
                    [&copy.store_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            return crate::umu::wrap(cx, &name, cmd);
        }
        return Ok(cmd);
    }
    let cmd = cx
        .engine()
        .store(&copy.store)
        .ok_or_else(|| format!("the {} store isn't part of this Ludrift", copy.store))?
        .launch(&copy.store_id)?;
    // a store's Windows program (an Epic or GOG game started directly) goes through umu too
    if crate::umu::is_windows_program(&cmd.program) {
        let name: String = conn
            .query_row(
                "SELECT g.name FROM games g JOIN entries e ON e.game = g.id \
                 WHERE e.store = ?1 AND e.store_id = ?2",
                [&copy.store, &copy.store_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        return crate::umu::wrap(cx, &name, cmd);
    }
    Ok(cmd)
}

pub(crate) fn build(cmd: &LaunchCommand) -> Command {
    let mut c = match cmd.wrapper.split_first() {
        // a wrapper runs everything else: wrapper [its args] program [args]
        Some((first, rest)) => {
            let mut c = Command::new(first);
            c.args(rest).arg(&cmd.program);
            c
        }
        None => Command::new(&cmd.program),
    };
    c.args(&cmd.args).envs(&cmd.env);
    if let Some(dir) = &cmd.working_dir {
        c.current_dir(dir);
    }
    c
}

#[derive(Serialize)]
pub struct Uninstalling {
    pub game: String,
    pub store: String,
    /// What happens next, in a few words.
    pub next: String,
}

/// Asks the game's store to uninstall it. The store may ask the user to confirm; the library
/// notices the change at its next refresh.
pub fn uninstall(cx: &Context, game: i64, store: Option<&str>) -> Result<Uninstalling, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let name = info.summary.name.clone();
    let copy = pick_copy(&info, store)?;
    let s = cx
        .engine()
        .store(&copy.store)
        .ok_or_else(|| format!("{name}: the {} store isn't in this Ludrift", copy.store))?;
    let cmd = s
        .uninstall(&copy.store_id)?
        .ok_or_else(|| format!("{} games can't be uninstalled from Ludrift yet.", s.name()))?;
    spawn_detached(build(&cmd)).map_err(|e| format!("can't ask {}: {e}", s.name()))?;
    Ok(Uninstalling {
        game: name,
        store: copy.store.clone(),
        next: format!("{} asks to confirm.", s.name()),
    })
}

/// Starts a command in its own process group, with no terminal attached, so it outlives whoever
/// started it and Ctrl+C in a terminal doesn't stop it.
pub(crate) fn spawn_detached(mut c: Command) -> std::io::Result<()> {
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = c.spawn()?;
    // reap it when it ends (in a long-running front end); a short one exits first, and the child
    // is then adopted by init
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The `ludrift` program, which runs the tracker: `LUDRIFT_CLI`, else next to this program, else on
/// the PATH.
fn ludrift_program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LUDRIFT_CLI").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("ludrift")))
        .filter(|p| p.is_file());
    beside.or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|d| d.join("ludrift"))
                .find(|p| p.is_file())
        })
    })
}

/// Starts a game and returns at once.
pub fn launch(cx: &Context, game: i64, store: Option<&str>) -> Result<Launched, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let copy = pick_copy(&info, store)?;
    let cmd = command_for(cx, &conn, &copy)?;
    let name = info.summary.name.clone();
    let tracked = if cmd.is_game_process
        && let Some(ludrift) = ludrift_program()
    {
        let input = serde_json::json!({ "game": format!("#{game}"), "store": copy.store });
        let mut tracker = Command::new(ludrift);
        // --local: the session is recorded by this tracker's own engine, so it survives the window
        tracker.args(["--local", "game", "track", &format!("--input={input}")]);
        spawn_detached(tracker).map_err(|e| format!("can't start {name}: {e}"))?;
        true
    } else {
        spawn_detached(build(&cmd))
            .map_err(|e| format!("can't start {name} ({}): {e}", cmd.program.display()))?;
        false
    };
    cx.emit(Event::new(
        "game.started",
        serde_json::json!({ "game": game, "store": copy.store, "tracked": tracked }),
    ));
    Ok(Launched {
        game: name,
        store: copy.store,
        tracked,
    })
}

/// Starts a game, waits until it quits, and records the session.
pub fn track(cx: &Context, game: i64, store: Option<&str>) -> Result<Played, String> {
    let (name, copy, cmd, session) = {
        let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
        let info = queries::info(&conn, game)?;
        let copy = pick_copy(&info, store)?;
        let cmd = command_for(cx, &conn, &copy)?;
        if !cmd.is_game_process {
            return Err(format!(
                "{} starts through {}, which records its playtime itself: use `ludrift game launch`",
                info.summary.name, copy.store
            ));
        }
        let session = queries::start_session(&conn, game, &copy.store)?;
        (info.summary.name, copy, cmd, session)
    };
    cx.emit(Event::new(
        "game.started",
        serde_json::json!({ "game": game, "store": copy.store }),
    ));
    let started = std::time::Instant::now();
    let status = build(&cmd).status();
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    queries::end_session(&conn, session)?;
    cx.emit(Event::new(
        "game.stopped",
        serde_json::json!({ "game": game }),
    ));
    status.map_err(|e| format!("can't start {name} ({}): {e}", cmd.program.display()))?;
    Ok(Played {
        game: name,
        minutes: started.elapsed().as_secs() / 60,
    })
}
