//! Looking after games on disk: installing, updating, checking and repairing, uninstalling. One
//! thing at a time per game, and never while it's being played. Each shows in Downloads while it
//! runs (event `downloads.progress`) and tells how it ended, window open or not.

use crate::launch;
use crate::model::Copy;
use crate::{db, folders, queries};
use ludrift_core::{Context, Event, Notification, Progress, STOPPED, Store, playing};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// What is done to a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Work {
    Install,
    Update,
    Repair,
    Move,
    Uninstall,
}

impl Work {
    /// "Cuphead is being updated."
    fn doing(self) -> &'static str {
        match self {
            Work::Install => "installed",
            Work::Update => "updated",
            Work::Repair => "repaired",
            Work::Move => "moved",
            Work::Uninstall => "uninstalled",
        }
    }
}

/// The games something is done to now, in this Ludrift, and whether the user stopped it.
static BUSY: Mutex<BTreeMap<i64, (Work, bool)>> = Mutex::new(BTreeMap::new());

fn busy_games() -> MutexGuard<'static, BTreeMap<i64, (Work, bool)>> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why a game can't be started or changed now: something is being done to it.
pub fn busy(game: i64, name: &str) -> Result<(), String> {
    match busy_games().get(&game) {
        Some((w, _)) => Err(format!(
            "{name} is being {}. Wait until it's done.",
            w.doing()
        )),
        None => Ok(()),
    }
}

/// Holds a game for one piece of work.
struct Hold(i64);

impl Hold {
    fn on(game: i64, name: &str, work: Work) -> Result<Hold, String> {
        if playing::sessions().iter().any(|s| s.game == Some(game)) {
            return Err(format!("{name} is running: close it first."));
        }
        let mut games = busy_games();
        if let Some((w, _)) = games.get(&game) {
            return Err(format!("{name} is already being {}.", w.doing()));
        }
        games.insert(game, (work, false));
        Ok(Hold(game))
    }

    fn stopped(&self) -> bool {
        busy_games().get(&self.0).is_some_and(|(_, stop)| *stop)
    }
}

/// Stops what is being done to a game. What was downloaded stays, so it can go on later.
pub fn stop(game: i64, name: &str) -> Result<(), String> {
    match busy_games().get_mut(&game) {
        Some((Work::Uninstall, _)) => Err(format!("{name} is being uninstalled.")),
        Some((_, stop)) => {
            *stop = true;
            Ok(())
        }
        None => Err(format!("Nothing is being done to {name}.")),
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        busy_games().remove(&self.0);
    }
}

/// The stores working now: each one's tool does one game at a time, the others wait their turn.
static STORES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static STORE_FREE: Condvar = Condvar::new();

/// A store's turn, until it's dropped.
struct Turn(String);

impl Turn {
    /// Waits for it; `waiting` is told once when there's a wait. `None`: `stopped` meanwhile.
    fn of(store: &str, stopped: &dyn Fn() -> bool, waiting: impl FnOnce()) -> Option<Turn> {
        let mut stores = STORES.lock().unwrap_or_else(|e| e.into_inner());
        if stores.contains(store) {
            waiting();
        }
        while stores.contains(store) {
            if stopped() {
                return None;
            }
            stores = STORE_FREE
                .wait_timeout(stores, Duration::from_millis(500))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        stores.insert(store.to_string());
        Some(Turn(store.to_string()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        STORES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
        STORE_FREE.notify_all();
    }
}

/// What was done.
#[derive(Debug, Serialize)]
pub struct Done {
    pub game: String,
    pub store: String,
    pub done: Work,
}

/// Does one piece of work on a game's copy: in `store`, or the one that fits (the installed copy; to
/// install, the preferred store's or the first that isn't there).
/// `to` is the library an install or a move goes to (none: the one offered first).
pub fn work(
    cx: &Context,
    game: i64,
    store: Option<&str>,
    work: Work,
    to: Option<&str>,
) -> Result<Done, String> {
    let (name, copy) = pick(game, store, work)?;
    let library = folders::choose(to)?;
    if work == Work::Move
        && copy
            .install_dir
            .as_ref()
            .is_some_and(|d| d.starts_with(&library))
    {
        return Err(format!("{name} is already in {}.", library.display()));
    }
    let hold = Hold::on(game, &name, work)?;
    let s = cx
        .engine()
        .store(&copy.store)
        .ok_or_else(|| format!("the {} store isn't in this Ludrift", copy.store))?;
    let show = |what: serde_json::Value, done: u64, total: u64| {
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": what, "done": done, "total": total }),
        ));
    };
    let at = |done: u64, total: u64| show(serde_json::json!(work), done, total);
    let stopped = || hold.stopped();
    let result = match Turn::of(&copy.store, &stopped, || show("wait".into(), 0, 0)) {
        Some(_turn) => {
            at(0, 0);
            run(cx, s, &copy, work, &library, &Progress::new(&at, &stopped))
        }
        None => Err(STOPPED.into()),
    };
    if result.is_ok() && work == Work::Install {
        folders::remember(&library);
    }
    // a game can be in its new place and something of the old one be left over
    if result.is_ok() || work == Work::Move {
        let _ = cx.call("library.refresh", serde_json::Value::Null);
    }
    // finished either way, and the library knows: it leaves Downloads
    at(1, 1);
    if !hold.stopped() {
        tell(cx, &name, &copy, work, &result);
    }
    result?;
    Ok(Done {
        game: name,
        store: copy.store,
        done: work,
    })
}

fn run(
    cx: &Context,
    s: &Arc<dyn Store>,
    copy: &Copy,
    work: Work,
    library: &Path,
    progress: &Progress,
) -> Result<(), String> {
    let id = &copy.store_id;
    match work {
        Work::Install => s.install(id, library, progress, &|q| launch::ask(cx, q)),
        Work::Update => s.update(id, progress),
        Work::Repair => s.repair(id, progress),
        Work::Move => s.move_to(id, library, progress),
        Work::Uninstall => s.uninstall(id),
    }
}

fn pick(game: i64, store: Option<&str>, work: Work) -> Result<(String, Copy), String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let name = info.summary.name.clone();
    let wanted = store.or(info.preferred_store.as_deref());
    let fits = |c: &&Copy| c.installed != (work == Work::Install) && c.store != "custom";
    let copy = info
        .copies
        .iter()
        .filter(fits)
        .find(|c| Some(c.store.as_str()) == wanted)
        .or_else(|| info.copies.iter().filter(fits).find(|_| store.is_none()))
        .cloned();
    match copy {
        Some(c) => Ok((name, c)),
        None if work != Work::Install => Err(format!("{name} isn't installed.")),
        None if info.copies.iter().any(|c| c.installed) => {
            Err(format!("{name} is already installed."))
        }
        None => Err(format!("{name}: no store to install it from.")),
    }
}

/// How it ended, as a notification. Steam tells its own finished downloads.
fn tell(cx: &Context, name: &str, copy: &Copy, work: Work, result: &Result<(), String>) {
    let (title, body) = match (result, work) {
        (Err(why), Work::Install) => (format!("{name} isn't installed"), why.clone()),
        (Err(why), Work::Update) => (format!("{name} isn't updated"), why.clone()),
        (Err(why), Work::Repair) => (format!("{name} isn't repaired"), why.clone()),
        (Err(why), Work::Move) => (format!("{name} isn't moved"), why.clone()),
        (Ok(()), Work::Move) => (name.to_string(), "Moved.".into()),
        (Ok(()), Work::Install) if copy.store != "steam" => {
            (name.to_string(), "Download complete.".into())
        }
        (Ok(()), Work::Update) if copy.store != "steam" => (name.to_string(), "Updated.".into()),
        (Ok(()), Work::Repair) => (
            name.to_string(),
            "Its files are checked, and damaged ones replaced.".into(),
        ),
        _ => return,
    };
    cx.emit(
        Notification {
            title,
            body,
            game: Some(format!("{}:{}", copy.store, copy.store_id)),
            ..Default::default()
        }
        .event(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stores_games_take_turns() {
        let first = Turn::of("test-store", &|| false, || panic!("free")).unwrap();
        let _other_store = Turn::of("test-store-2", &|| false, || panic!("free"));
        let (tx, rx) = std::sync::mpsc::channel();
        let second = std::thread::spawn(move || {
            let _turn = Turn::of("test-store", &|| false, || tx.send("waits").unwrap());
            tx.send("its turn").unwrap();
        });
        assert_eq!(rx.recv().unwrap(), "waits");
        assert!(rx.try_recv().is_err());
        // one that's stopped while it waits never gets its turn
        assert!(Turn::of("test-store", &|| true, || ()).is_none());
        drop(first);
        assert_eq!(rx.recv().unwrap(), "its turn");
        second.join().unwrap();
    }

    #[test]
    fn one_thing_at_a_time_per_game() {
        let game = -77;
        let hold = Hold::on(game, "Cuphead", Work::Update).unwrap();
        assert_eq!(
            Hold::on(game, "Cuphead", Work::Repair).err().as_deref(),
            Some("Cuphead is already being updated.")
        );
        assert!(busy(game, "Cuphead").is_err());
        assert!(!hold.stopped());
        stop(game, "Cuphead").unwrap();
        assert!(hold.stopped());
        drop(hold);
        assert!(busy(game, "Cuphead").is_ok());
        assert!(Hold::on(game, "Cuphead", Work::Repair).is_ok());
    }
}
