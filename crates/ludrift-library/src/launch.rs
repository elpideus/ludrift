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
use ludrift_core::{Context, Event, LaunchCommand, Question};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Questions waiting for the user's answer (a license to accept): their id and where the answer
/// goes.
static WAITING: Mutex<Vec<(u64, mpsc::Sender<bool>)>> = Mutex::new(Vec::new());
static NEXT_QUESTION: AtomicU64 = AtomicU64::new(1);

/// Puts a store's question to the user (event `install.question`) and waits for the answer
/// (`install answer`), up to half an hour. No answer is a no.
fn ask(cx: &Context, q: &Question) -> bool {
    let id = NEXT_QUESTION.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, tx));
    cx.emit(Event::new(
        "install.question",
        serde_json::json!({
            "id": id,
            "game": q.game,
            "title": q.title,
            "text": q.text,
            "url": q.url,
        }),
    ));
    let answer = rx
        .recv_timeout(Duration::from_secs(30 * 60))
        .unwrap_or(false);
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(i, _)| *i != id);
    answer
}

/// The user's answer to a question an install waits on.
pub fn answer(id: u64, accept: bool) -> Result<(), String> {
    let waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let (_, tx) = waiting
        .iter()
        .find(|(i, _)| *i == id)
        .ok_or_else(|| format!("No install is waiting for answer {id}."))?;
    tx.send(accept)
        .map_err(|_| "That install stopped waiting.".to_string())
}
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
    let cmd = if copy.store == "custom" {
        queries::custom_command(conn, &copy.store_id)?
    } else {
        cx.engine()
            .store(&copy.store)
            .ok_or_else(|| format!("the {} store isn't part of this Ludrift", copy.store))?
            .launch(&copy.store_id)?
    };
    // Steam's games get their settings from ludrift-run in Ludrift's Steam's launch options; the
    // games Ludrift starts itself get them here
    if copy.store == "steam" {
        return Ok(cmd);
    }
    let name: String = conn
        .query_row(
            "SELECT g.name FROM games g JOIN entries e ON e.game = g.id \
             WHERE e.store = ?1 AND e.store_id = ?2",
            [&copy.store, &copy.store_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    // a Windows program goes through umu, with the game's Proton build (its settings' choice)
    let cmd = if crate::umu::is_windows_program(&cmd.program) {
        let runtime = chosen_runtime(cx, copy, &name);
        crate::umu::wrap(cx, &name, runtime.as_deref(), cmd)?
    } else {
        cmd
    };
    Ok(with_settings(cx, copy, &name, cmd))
}

/// The Proton or Wine build a game's settings pick ("Proton / Wine"); None: the default.
pub(crate) fn chosen_runtime(cx: &Context, copy: &Copy, name: &str) -> Option<String> {
    let page = cx
        .call(
            "settings.view",
            serde_json::json!({ "store": copy.store, "store_id": copy.store_id, "name": name }),
        )
        .ok()?;
    page["settings"]
        .as_array()?
        .iter()
        .find(|s| s["key"] == "runtime")
        .and_then(|s| s["value"].as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// The command through ludrift-run with the game's settings file (made the first time). Without
/// ludrift-run or the settings module, the game still starts, as it is.
fn with_settings(cx: &Context, copy: &Copy, name: &str, cmd: LaunchCommand) -> LaunchCommand {
    let which = serde_json::json!({
        "store": copy.store,
        "store_id": copy.store_id,
        "name": name,
        "dir": copy.install_dir,
    });
    let key = cx
        .call("settings.key", which)
        .ok()
        .and_then(|v| v["key"].as_str().map(str::to_string));
    match (ludrift_core::runner::ludrift_run(), key) {
        (Some(run), Some(key)) => cmd.with_settings(run, &key),
        _ => cmd,
    }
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

#[derive(Serialize)]
pub struct Installed {
    pub game: String,
    pub store: String,
}

/// Installs a game from one of its stores into Ludrift's folders, announcing progress
/// (`downloads.progress`: name, done, total bytes), then reads the store again.
pub fn install(cx: &Context, game: i64, store: Option<&str>) -> Result<Installed, String> {
    let (name, copy) = {
        let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
        let info = queries::info(&conn, game)?;
        let name = info.summary.name.clone();
        let copy = match store {
            Some(s) => info.copies.iter().find(|c| c.store == s),
            None => info
                .preferred_store
                .as_deref()
                .and_then(|p| info.copies.iter().find(|c| c.store == p))
                .or_else(|| {
                    info.copies
                        .iter()
                        .find(|c| !c.installed && c.store != "custom")
                }),
        }
        .cloned()
        .ok_or_else(|| format!("{name}: no store to install it from"))?;
        (name, copy)
    };
    if copy.installed {
        return Err(format!("{name} is already installed."));
    }
    let s = cx
        .engine()
        .store(&copy.store)
        .ok_or_else(|| format!("the {} store isn't in this Ludrift", copy.store))?;
    let progress = |done: u64, total: u64| {
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "done": done, "total": total }),
        ));
    };
    progress(0, 0);
    let result = s.install(&copy.store_id, &progress, &|q| ask(cx, q));
    // finished either way: the download leaves the list
    progress(1, 1);
    result?;
    let _ = cx.call("library.refresh", serde_json::Value::Null);
    cx.emit(Event::new(
        "library.changed",
        serde_json::json!({ "installed": name }),
    ));
    Ok(Installed {
        game: name,
        store: copy.store,
    })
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
        next: format!("Uninstalling {name}."),
        game: name,
        store: copy.store.clone(),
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

/// The `ludrift` program, which runs the tracker.
fn ludrift_program() -> Option<PathBuf> {
    ludrift_core::runner::ludrift_cli()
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
    // while it plays, Ludrift's window program stays for its notifications, window closed or not
    let playing = ludrift_core::playing::start();
    let status = build(&cmd).status();
    drop(playing);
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
