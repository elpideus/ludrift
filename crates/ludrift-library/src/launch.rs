//! Starting games, and tracking play sessions.
//!
//! Ludrift starts a game through a small tracker, `ludrift game track`, which stays until the game
//! ends: it marks the play session ([`ludrift_core::playing`]: the window's Running and Stop), logs
//! what the game prints, tells a failed start, and records the playtime, unless the store does that
//! itself (Steam). The tracker is its own process, so all of it works whichever front end started
//! the game, even a terminal or a window that has already closed.

use crate::db;
use crate::model::Copy;
use crate::queries;
use crate::runs;
use ludrift_core::{Context, Event, LaunchCommand, Question, playing};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Questions waiting for the user's answer (a license to accept): their id and where the answer
/// goes.
static WAITING: Mutex<Vec<(u64, mpsc::Sender<bool>)>> = Mutex::new(Vec::new());
static NEXT_QUESTION: AtomicU64 = AtomicU64::new(1);

/// Puts a store's question to the user (event `install.question`) and waits for the answer
/// (`install answer`), up to half an hour. No answer is a no, and so is no window to ask in.
pub(crate) fn ask(cx: &Context, q: &Question) -> bool {
    if !cx.engine().heard("install.question") {
        eprintln!(
            "ludrift: {} has a license to accept: open Ludrift, then try again.",
            q.game
        );
        return false;
    }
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

/// The user's answer to a question an install or a start waits on.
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
use std::collections::BTreeMap;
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
pub(crate) fn pick_copy(
    info: &crate::model::GameInfo,
    store: Option<&str>,
) -> Result<Copy, String> {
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

/// The copy Ludrift starts itself (not Steam's): the one a start takes, else any it has. Its
/// settings are the ones that count.
pub(crate) fn own_copy(info: &crate::model::GameInfo) -> Option<&Copy> {
    let ours = || info.copies.iter().filter(|c| c.store != "steam");
    let preferred = info.preferred_store.as_deref();
    ours()
        .find(|c| c.installed && Some(c.store.as_str()) == preferred)
        .or_else(|| ours().find(|c| c.installed))
        .or_else(|| ours().next())
}

fn command_for(
    cx: &Context,
    conn: &rusqlite::Connection,
    copy: &Copy,
    way: &crate::ways::Way,
) -> Result<LaunchCommand, String> {
    let cmd = if copy.store == "custom" {
        queries::custom_command(conn, &copy.store_id)?
    } else {
        let store = cx
            .engine()
            .store(&copy.store)
            .ok_or_else(|| format!("the {} store isn't part of this Ludrift", copy.store))?;
        way.command(store.as_ref(), copy)?
    };
    let cmd = way.apply(cmd, copy)?;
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
        let runtime = runtime_for(cx, copy, &name);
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

/// The build a game's store asks for: its default, before Ludrift's.
pub(crate) fn stores_runtime(cx: &Context, copy: &Copy) -> Option<String> {
    cx.engine().store(&copy.store)?.runtime(&copy.store_id)
}

/// The build a game starts with, fetched when it isn't here: its settings' choice, else the one its
/// store asks for; None: the default.
pub(crate) fn runtime_for(cx: &Context, copy: &Copy, name: &str) -> Option<String> {
    chosen_runtime(cx, copy, name)
        .or_else(|| stores_runtime(cx, copy))
        .map(|r| fetched(cx, name, r))
}

/// The builds installed games' stores ask for, with those games: not where the settings pick another.
pub(crate) fn stores_builds(
    cx: &Context,
    conn: &rusqlite::Connection,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut builds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (copy, name) in queries::installed_outside_steam(conn).map_err(|e| e.to_string())? {
        if let Some(build) = stores_runtime(cx, &copy)
            && chosen_runtime(cx, &copy, &name).is_none()
        {
            builds.entry(build).or_default().push(name);
        }
    }
    Ok(builds)
}

/// Everything in the library that needs a build on this PC: what stores ask for ([`stores_builds`]),
/// and the builds the user's own ways to start a game and own games point to, installed or not. An
/// error: some of it can't be read, so nobody can say what's needed.
pub(crate) fn builds_needed(
    cx: &Context,
    conn: &rusqlite::Connection,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    for (copy, name) in queries::installed_outside_steam(conn).map_err(|e| e.to_string())? {
        let store = cx.engine().store(&copy.store);
        if store.is_some_and(|s| !s.runtime_known(&copy.store_id)) {
            return Err(format!("The Proton build {name} needs can't be read."));
        }
    }
    let mut needed = stores_builds(cx, conn)?;
    for own in queries::own_programs(conn).map_err(|e| e.to_string())? {
        let args: Vec<String> =
            serde_json::from_str(&own.args).map_err(|e| format!("{}: {e}", own.game))?;
        let program = own.program.map(|p| match &own.folder {
            Some(folder) => folder.join(p),
            None => p,
        });
        let paths = args.iter().map(PathBuf::from).filter(|a| a.is_absolute());
        let mut builds: Vec<String> = args
            .iter()
            .flat_map(|a| ludrift_core::text::builds_in(a))
            .collect();
        for path in program.into_iter().chain(paths) {
            let found = ludrift_core::text::builds_in_program(&path);
            builds.extend(found.map_err(|e| format!("{}: {e}", path.display()))?);
        }
        for build in builds {
            let games = needed.entry(build).or_default();
            if !games.contains(&own.game) {
                games.push(own.game.clone());
            }
        }
    }
    Ok(needed)
}

/// The build a game names, fetched first when it isn't on this PC (a preset's), by its id in
/// `runtimes.list`. Where it can't be fetched, the game starts with the default build.
fn fetched(cx: &Context, game: &str, build: String) -> String {
    match cx.call("runtimes.ensure", serde_json::json!({ "name": build })) {
        Ok(v) => v["id"].as_str().map_or(build, str::to_string),
        Err(e) => {
            eprintln!(
                "ludrift: {game} names {build}, which can't be fetched ({e}): the default build"
            );
            build
        }
    }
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

/// A game from outside Steam is here now: what its first start needs is prepared meanwhile, by a
/// process of its own (it goes on when this Ludrift ends).
pub(crate) fn prepare_later(game: i64, copy: &Copy) {
    if let Some(ludrift) = ludrift_program().filter(|_| copy.store != "steam") {
        let mut c = Command::new(ludrift);
        let input = serde_json::json!({ "game": format!("#{game}"), "store": copy.store });
        c.args(["--local", "game", "prepare", &format!("--input={input}")]);
        let _ = spawn_detached(c);
    }
}

/// Makes an installed game ready to start: for a Windows game outside Steam, its prefix
/// ([`crate::umu::ready`]). Gives whether it's that kind of game.
pub fn prepare(cx: &Context, game: i64, store: Option<&str>) -> Result<bool, String> {
    let (name, copy, cmd) = {
        let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
        let info = queries::info(&conn, game)?;
        let copy = pick_copy(&info, store)?;
        let way = crate::ways::pick(cx, &conn, game, &copy, None)?;
        let cmd = command_for(cx, &conn, &copy, &way)?;
        (info.summary.name, copy, cmd)
    };
    if copy.store == "steam" || !cmd.env.contains_key("WINEPREFIX") {
        return Ok(false);
    }
    crate::umu::ready(cx, &copy, &name, &cmd.env, &|| false)?;
    Ok(true)
}

/// Starts a game and returns at once; in one of its ways ([`crate::ways`]), or as Play does.
pub fn launch(
    cx: &Context,
    game: i64,
    store: Option<&str>,
    way: Option<&str>,
) -> Result<Launched, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let copy = pick_copy(&info, store)?;
    let name = info.summary.name.clone();
    crate::care::busy_to_start(game, &name)?;
    for s in playing::sessions() {
        let other = if s.name.is_empty() {
            "A Steam game"
        } else {
            &s.name
        };
        // the same game, or a second Steam game: Ludrift's Steam plays one at a time
        if s.game == Some(game) || (copy.store == "steam" && s.store == "steam") {
            return Err(match s.phase {
                playing::Phase::Ending => {
                    format!("{other} is still closing (its saves sync). Try again in a moment.")
                }
                _ if s.game == Some(game) => format!("{name} is already running."),
                _ => format!("{other} is running: close it first."),
            });
        }
    }
    let way = crate::ways::pick(cx, &conn, game, &copy, way)?;
    let cmd = command_for(cx, &conn, &copy, &way)?;
    if let Some(store) = cx.engine().store(&copy.store) {
        crate::versions::mend(store.as_ref(), &copy.store_id)?;
        store.before_start(&copy.store_id, &|q| ask(cx, q))?;
    }
    let tracked = if let Some(ludrift) = ludrift_program() {
        let input = serde_json::json!({ "game": format!("#{game}"), "store": copy.store,
            "way": way.id });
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

/// Runs a game's command to its end, its output in `log`. A stop asked meanwhile closes the game:
/// its processes are asked to close, and ended when they're still there ten seconds later. (A Steam
/// game is started and stopped by `steam play`, which looks at the session itself.)
fn run(
    cx: &Context,
    game: i64,
    name: &str,
    copy: &Copy,
    cmd: &LaunchCommand,
    mark: &mut playing::Playing,
    log: &std::path::Path,
) -> std::io::Result<std::process::ExitStatus> {
    let mut c = build(cmd);
    c.env(playing::ENV, mark.id()).stdin(Stdio::null());
    match runs::new_log(log).and_then(|f| Some((f.try_clone().ok()?, f))) {
        Some((out, err)) => c.stdout(out).stderr(err),
        None => c.stdout(Stdio::null()).stderr(Stdio::null()),
    };
    let mut child = c.spawn()?;
    let steam = copy.store == "steam";
    if !steam {
        mark.phase(playing::Phase::Running);
        cx.emit(Event::new(
            "game.running",
            serde_json::json!({ "game": game }),
        ));
    }
    let mut asked: Option<std::time::Instant> = None;
    // from when the game runs until it closes (its saves may still sync then)
    let mut gaming: Option<crate::gaming::Gaming> = None;
    let mut window: Option<crate::window::Watch> = None;
    let mut slower: Option<crate::mouse::Slower> = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        match (mark.told() == playing::Phase::Running, &mut gaming) {
            (true, None) => {
                gaming = Some(crate::gaming::Gaming::start(name));
                let steam = steam.then(|| copy.store_id.clone());
                window = Some(crate::window::Watch::start(std::process::id(), steam));
            }
            (true, Some(g)) => {
                if let Some(held) = g.tick(steam.then_some(copy.store_id.as_str())) {
                    runs::note(log, &held);
                }
            }
            (false, g) => {
                *g = None;
                window = None;
                slower = None;
            }
        }
        // told once the game's settings are known, as it starts
        if gaming.is_some()
            && slower.is_none()
            && let Some(dpi) = mark.mouse_dpi()
        {
            let steam = steam.then(|| copy.store_id.clone());
            slower = Some(crate::mouse::Slower::start(dpi, steam, log));
        }
        for news in window.iter().flat_map(|w| w.news()) {
            mark.looks(news.look);
            cx.emit(Event::new(
                "game.window",
                serde_json::json!({ "game": game, "look": news.look }),
            ));
            // one that looks closed: whoever plays may not know it still runs
            if news.unseen && !mark.stop_asked() {
                runs::note(log, news.why());
                cx.emit(
                    ludrift_core::Notification {
                        title: format!("{name} is still running"),
                        body: format!("{} Stop it on its page.", news.why()),
                        game: Some(format!("{}:{}", copy.store, copy.store_id)),
                        group: Some(format!("window:{game}")),
                    }
                    .event(),
                );
            }
        }
        if !steam && mark.stop_asked() {
            match asked {
                None => {
                    runs::end_processes(std::process::id(), false);
                    asked = Some(std::time::Instant::now());
                }
                Some(t) if t.elapsed() > Duration::from_secs(10) => {
                    runs::end_processes(std::process::id(), true);
                }
                Some(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Asks the session that plays a game to stop it.
pub fn stop(game: i64, name: &str) -> Result<(), String> {
    let session = playing::sessions()
        .into_iter()
        .find(|s| s.game == Some(game))
        .ok_or_else(|| format!("{name} isn't running."))?;
    playing::stop(&session).map_err(|e| format!("can't stop {name}: {e}"))
}

/// Starts a game, waits until it quits, and records the session.
pub fn track(
    cx: &Context,
    game: i64,
    store: Option<&str>,
    way: Option<&str>,
) -> Result<Played, String> {
    let (name, copy, cmd, session) = {
        let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
        let info = queries::info(&conn, game)?;
        let copy = pick_copy(&info, store)?;
        let way = crate::ways::pick(cx, &conn, game, &copy, way)?;
        let cmd = command_for(cx, &conn, &copy, &way)?;
        // Steam records its games' playtime itself
        let session = match cmd.is_game_process {
            true => Some(queries::start_session(&conn, game, &copy.store)?),
            false => None,
        };
        (info.summary.name, copy, cmd, session)
    };
    // while it plays, Ludrift's window program stays for its notifications, window closed or not
    let mut session_mark = playing::start(game, &name, &copy.store);
    cx.emit(Event::new(
        "game.started",
        serde_json::json!({ "game": game, "store": copy.store }),
    ));
    let log = runs::log_path(game);
    let stopped = || session_mark.stop_asked();
    let not_ready = crate::umu::ready(cx, &copy, &name, &cmd.env, &stopped).err();
    let started = std::time::Instant::now();
    let ended = if session_mark.stop_asked() {
        // stopped while its first start was being prepared
        Ok(std::process::ExitStatus::default())
    } else {
        run(cx, game, &name, &copy, &cmd, &mut session_mark, &log)
    };
    if let Some(e) = not_ready.filter(|e| e != ludrift_core::STOPPED) {
        runs::note(&log, &format!("its Windows folder wasn't made ready: {e}"));
    }
    let ran = started.elapsed();
    let stopped = session_mark.stop_asked();
    drop(session_mark);
    if let Some(session) = session {
        let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
        queries::end_session(&conn, session)?;
    }
    let failed = match &ended {
        Err(e) => Some(format!("{} can't start: {e}.", cmd.program.display())),
        Ok(_) if stopped => None,
        Ok(status) => runs::failure(status, ran, &runs::tail(&log, 64 * 1024)),
    };
    cx.emit(Event::new(
        "game.stopped",
        serde_json::json!({ "game": game }),
    ));
    if let Some(reason) = failed {
        cx.emit(Event::new(
            "game.failed",
            serde_json::json!({ "game": game, "name": name, "reason": reason }),
        ));
        cx.emit(
            ludrift_core::Notification {
                title: format!("{name} didn't start"),
                body: reason.clone(),
                game: Some(format!("{}:{}", copy.store, copy.store_id)),
                ..Default::default()
            }
            .event(),
        );
        return Err(format!("{name} didn't start: {reason}"));
    }
    Ok(Played {
        game: name,
        minutes: ran.as_secs() / 60,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_settings_are_those_of_the_copy_a_start_takes() {
        let game = |stores: &[(&str, bool)], preferred: Option<&str>| {
            let copies: Vec<_> = stores
                .iter()
                .map(|(s, on)| Copy {
                    store: s.to_string(),
                    installed: *on,
                    ..Default::default()
                })
                .collect();
            serde_json::from_value::<crate::model::GameInfo>(serde_json::json!({
                "id": 1, "name": "Genshin Impact", "stores": [], "installed": true,
                "playtime_minutes": 0, "last_played": null, "status": "not-played",
                "favorite": false, "hidden": false, "rating": null, "added": 0, "art": {},
                "notes": "", "preferred_store": preferred, "copies": copies, "collections": [],
                "sessions": 0, "tracked_minutes": 0,
            }))
            .unwrap()
        };
        let own = |g: &crate::model::GameInfo| own_copy(g).map(|c| c.store.clone());
        let started = |g: &crate::model::GameInfo| pick_copy(g, None).ok().map(|c| c.store);

        // owned on Epic, installed from its maker
        let g = game(&[("epic", false), ("twintail", true)], None);
        assert_eq!(own(&g).as_deref(), Some("twintail"));
        assert_eq!(own(&g), started(&g));
        let g = game(&[("epic", true), ("gog", true)], Some("gog"));
        assert_eq!(own(&g).as_deref(), Some("gog"));
        assert_eq!(own(&g), started(&g));
        // Steam's copy is never Ludrift's own
        let g = game(&[("epic", false), ("steam", true)], Some("steam"));
        assert_eq!(own(&g).as_deref(), Some("epic"));
        assert_eq!(own(&game(&[("steam", true)], None)), None);
    }
}
