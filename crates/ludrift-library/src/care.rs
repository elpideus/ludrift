//! Looking after games on disk: installing, updating, checking and repairing, uninstalling. One
//! thing at a time per game, and never while it's being played. Each shows in Downloads while it
//! runs (event `downloads.progress`) and tells how it ended, window open or not.
//!
//! While any game runs, and outside the user's download hours, the work waits ([`Pause`],
//! [`ludrift_core::waiting`]): a download is stopped as the user would stop it, and goes on from
//! what it has afterwards.

use crate::launch;
use crate::model::Copy;
use crate::{db, folders, queries};
use ludrift_core::waiting::{self, Wait};
use ludrift_core::{Context, Event, Notification, Progress, STOPPED, Store, playing};
use serde::Serialize;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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

/// Whether the user stopped a piece of work, and what becomes of what it downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    No,
    /// It stays: doing it again goes on from there.
    Keep,
    /// An install's is deleted.
    Discard,
}

/// What is done to a game now.
struct Busy {
    work: Work,
    /// Whether the user stopped it.
    stop: Stop,
    /// An installer of the user's own does it: stopped, it leaves nothing to go on from.
    own: bool,
}

/// The games something is done to now, in this Ludrift.
static BUSY: Mutex<BTreeMap<i64, Busy>> = Mutex::new(BTreeMap::new());

fn busy_games() -> MutexGuard<'static, BTreeMap<i64, Busy>> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why a game can't be started or changed now: something is being done to it.
pub fn busy(game: i64, name: &str) -> Result<(), String> {
    match busy_games().get(&game) {
        Some(b) => Err(format!(
            "{name} is being {}. Wait until it's done.",
            b.work.doing()
        )),
        None => Ok(()),
    }
}

/// Holds a game for one piece of work.
pub(crate) struct Hold(i64);

impl Hold {
    pub(crate) fn on(game: i64, name: &str, work: Work) -> Result<Hold, String> {
        if playing::sessions().iter().any(|s| s.game == Some(game)) {
            return Err(format!("{name} is running: close it first."));
        }
        let mut games = busy_games();
        if let Some(b) = games.get(&game) {
            return Err(format!("{name} is already being {}.", b.work.doing()));
        }
        let (stop, own) = (Stop::No, false);
        games.insert(game, Busy { work, stop, own });
        Ok(Hold(game))
    }

    /// An installer of the user's own does it.
    pub(crate) fn by_own_installer(self) -> Hold {
        if let Some(b) = busy_games().get_mut(&self.0) {
            b.own = true;
        }
        self
    }

    pub(crate) fn stopped(&self) -> bool {
        busy_games()
            .get(&self.0)
            .is_some_and(|b| b.stop != Stop::No)
    }

    /// The user stopped an install and wants nothing of it kept.
    fn discarding(&self) -> bool {
        busy_games()
            .get(&self.0)
            .is_some_and(|b| b.stop == Stop::Discard)
    }
}

/// What is being done to a game now, in this Ludrift, and whether an installer of the user's own
/// does it.
pub fn doing(game: i64) -> Option<(Work, bool)> {
    busy_games().get(&game).map(|b| (b.work, b.own))
}

/// Stops what is being done to a game. What was downloaded stays, so it can go on later; with
/// `discard`, what an install downloaded is deleted.
pub fn stop(game: i64, name: &str, discard: bool) -> Result<(), String> {
    match busy_games().get_mut(&game) {
        Some(b) if b.work == Work::Uninstall => Err(format!("{name} is being uninstalled.")),
        Some(b) => {
            b.stop = match (discard, b.work) {
                (true, Work::Install) => Stop::Discard,
                _ => Stop::Keep,
            };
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

/// Whether work waits now, and why. It's asked often: looked up once a second.
struct Pause {
    /// This work can wait.
    on: bool,
    looked: Cell<(Option<Instant>, Option<Wait>)>,
    look: fn() -> Option<Wait>,
}

impl Pause {
    fn of(work: Work) -> Pause {
        Pause {
            on: work != Work::Uninstall,
            looked: Cell::new((None, None)),
            look: match work {
                // a move downloads nothing: only games matter to it
                Work::Move => || waiting::now().filter(|w| *w == Wait::Game),
                _ => waiting::now,
            },
        }
    }

    fn now(&self) -> Option<Wait> {
        if !self.on {
            return None;
        }
        let (at, was) = self.looked.get();
        if at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return was;
        }
        let now = (self.look)();
        self.looked.set((Some(Instant::now()), now));
        now
    }

    /// Waits until it may go on; `told` hears why, when that changes. False: `stopped` meanwhile.
    fn wait(&self, stopped: &dyn Fn() -> bool, told: impl Fn(Wait)) -> bool {
        let mut last = None;
        while let Some(why) = self.now() {
            if last != Some(why) {
                told(why);
                last = Some(why);
            }
            if stopped() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        true
    }
}

/// Does a piece of work that can wait: `once` runs it until it's done or told to stop, again after
/// each wait.
fn giving_way(
    pause: &Pause,
    stopped: &dyn Fn() -> bool,
    waits: &dyn Fn(Wait),
    once: impl Fn(&dyn Fn() -> bool) -> Result<(), String>,
) -> Result<(), String> {
    loop {
        if !pause.wait(stopped, waits) {
            return Err(STOPPED.into());
        }
        let result = once(&|| stopped() || pause.now().is_some());
        // stopped, and not by the user: it has to wait
        if stopped() || result.as_ref().err().map(String::as_str) != Some(STOPPED) {
            return result;
        }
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
    if copy.store == "custom" {
        match work {
            Work::Uninstall => crate::own::uninstall(cx, game, &name, &copy)?,
            _ => {
                crate::own::again(cx, game, &name, &copy, &library)?;
            }
        }
        return Ok(Done {
            game: name,
            store: copy.store,
            done: work,
        });
    }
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
    // how far it is, for while it waits
    let far = Cell::new((0, 0));
    let at = |done: u64, total: u64| {
        far.set((done, total));
        show(serde_json::json!(work), done, total);
    };
    let stopped = || hold.stopped();
    let waits = |why: Wait| {
        let (done, total) = far.get();
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": "paused", "done": done, "total": total,
                "why": why.text(), "wait": why.key() }),
        ));
    };
    let pause = Pause::of(work);
    let result = match Turn::of(&copy.store, &stopped, || show("wait".into(), 0, 0)) {
        // a move can't go on from what it has: it waits where it is, between two pieces of a file
        Some(_turn) if work == Work::Move => {
            let stop = || !pause.wait(&stopped, waits) || stopped();
            at(0, 0);
            run(cx, s, &copy, work, &library, &Progress::new(&at, &stop))
        }
        Some(_turn) => giving_way(&pause, &stopped, &waits, |stop| {
            at(far.get().0, far.get().1);
            run(cx, s, &copy, work, &library, &Progress::new(&at, stop))
        }),
        None => Err(STOPPED.into()),
    };
    if result.is_ok() && work == Work::Install {
        folders::remember(&library);
    }
    // a game can be in its new place and something of the old one be left over
    if result.is_ok() || work == Work::Move {
        let _ = cx.call("library.refresh", serde_json::Value::Null);
    }
    // stopped, and the user wants nothing kept: deleted while the game is still held
    let discarded = (hold.discarding() && result.is_err()).then(|| s.discard(&copy.store_id));
    // finished either way, and the library knows: it leaves Downloads, "Done" only when it worked
    cx.emit(Event::new(
        "downloads.progress",
        serde_json::json!({ "name": name, "what": work, "done": 1, "total": 1,
            "ok": result.is_ok() }),
    ));
    if result.is_ok() && work == Work::Install {
        launch::prepare_later(game, &copy);
    }
    if !hold.stopped() {
        tell(cx, &name, &copy, work, &result);
    }
    if let Some(Err(why)) = discarded {
        let kept = Err(format!("Stopped. What was downloaded stays: {why}"));
        tell(cx, &name, &copy, work, &kept);
    }
    result?;
    Ok(Done {
        game: name,
        store: copy.store,
        done: work,
    })
}

/// What a stopped or failed install left of a game that isn't installed, in a store that can
/// tell: the next install goes on from it.
#[derive(Debug, Serialize)]
pub struct Left {
    pub store: String,
    #[serde(flatten)]
    pub left: ludrift_core::Leftover,
}

/// What [`Left`] there is of a game, in the first of its stores that has some.
pub fn leftover(cx: &Context, game: i64) -> Result<Option<Left>, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    // installed in one store: what another left stays until that store's install
    Ok(left_in(&info.copies, |store, id| {
        cx.engine().store(store)?.leftover(id)
    }))
}

/// The first copy with something left over, as `ask` (store, its id) tells; none when a copy is
/// installed.
fn left_in(
    copies: &[Copy],
    ask: impl Fn(&str, &str) -> Option<ludrift_core::Leftover>,
) -> Option<Left> {
    if copies.iter().any(|c| c.installed) {
        return None;
    }
    copies.iter().find_map(|c| {
        Some(Left {
            store: c.store.clone(),
            left: ask(&c.store, &c.store_id)?,
        })
    })
}

/// Deletes what a stopped install left of a game ([`leftover`]): its next install starts from
/// nothing. Not while something else is done to it.
pub fn discard(cx: &Context, game: i64, name: &str) -> Result<Left, String> {
    let left =
        leftover(cx, game)?.ok_or_else(|| format!("Nothing of {name} is left to delete."))?;
    let _hold = Hold::on(game, name, Work::Uninstall)?;
    let s = cx
        .engine()
        .store(&left.store)
        .ok_or_else(|| format!("the {} store isn't in this Ludrift", left.store))?;
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let copy = queries::info(&conn, game)?
        .copies
        .into_iter()
        .find(|c| c.store == left.store)
        .ok_or_else(|| format!("{name} isn't in {} now.", left.store))?;
    s.discard(&copy.store_id)?;
    Ok(left)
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

pub(crate) fn pick(game: i64, store: Option<&str>, work: Work) -> Result<(String, Copy), String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let name = info.summary.name.clone();
    let wanted = store.or(info.preferred_store.as_deref());
    // of your own games, those an installer of theirs put here
    let own = |c: &Copy| {
        info.own.as_ref().is_some_and(|o| {
            o.store_id == c.store_id
                && match work {
                    Work::Install => o.installer.is_some(),
                    Work::Uninstall => o.folder.is_some(),
                    _ => false,
                }
        })
    };
    let fits =
        |c: &&Copy| c.installed != (work == Work::Install) && (c.store != "custom" || own(c));
    let copy = info
        .copies
        .iter()
        .filter(fits)
        .find(|c| Some(c.store.as_str()) == wanted)
        .or_else(|| usual(info.copies.iter().filter(fits), work).filter(|_| store.is_none()))
        .cloned();
    match copy {
        Some(c) => Ok((name, c)),
        None if work != Work::Install && info.own.is_some() && info.summary.installed => Err(
            format!("Ludrift didn't install {name}: only what starts it is known."),
        ),
        None if work != Work::Install => Err(format!("{name} isn't installed.")),
        None if info.copies.iter().any(|c| c.installed) => {
            Err(format!("{name} is already installed."))
        }
        None => Err(format!("{name}: no store to install it from.")),
    }
}

/// The copy meant when no store is named or preferred. An install comes from a store before one's
/// own installer, which the game may have been added by once.
fn usual<'a>(fitting: impl Iterator<Item = &'a Copy>, work: Work) -> Option<&'a Copy> {
    fitting.min_by_key(|c| work == Work::Install && c.store == "custom")
}

/// How it ended, as a notification.
pub(crate) fn tell(cx: &Context, name: &str, copy: &Copy, work: Work, result: &Result<(), String>) {
    let (title, body) = match (result, work) {
        (Err(why), Work::Install) => (format!("{name} isn't installed"), why.clone()),
        (Err(why), Work::Update) => (format!("{name} isn't updated"), why.clone()),
        (Err(why), Work::Repair) => (format!("{name} isn't repaired"), why.clone()),
        (Err(why), Work::Move) => (format!("{name} isn't moved"), why.clone()),
        (Ok(()), Work::Move) => (name.to_string(), "Moved.".into()),
        (Ok(()), Work::Install) if copy.store == "custom" => {
            (name.to_string(), "Installed.".into())
        }
        (Ok(()), Work::Install) => (name.to_string(), "Download complete.".into()),
        (Ok(()), Work::Update) => (name.to_string(), "Updated.".into()),
        (Ok(()), Work::Repair) => (
            name.to_string(),
            "Its files are checked, and damaged ones replaced.".into(),
        ),
        (Ok(()), Work::Uninstall) => return,
        (Err(why), Work::Uninstall) => (format!("{name} isn't uninstalled"), why.clone()),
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
    fn an_install_comes_from_a_store_before_an_installer_of_ones_own() {
        let copy = |store: &str| Copy {
            store: store.into(),
            store_id: format!("{store}-id"),
            installed: false,
            install_dir: None,
            size_bytes: None,
            update: None,
            playtime_minutes: 0,
            last_played: None,
        };
        // as the library lists them: by store's name
        let both = [copy("custom"), copy("steam")];
        let picked = |all: &[Copy], work| usual(all.iter(), work).map(|c| c.store.clone());
        assert_eq!(picked(&both, Work::Install).as_deref(), Some("steam"));
        assert_eq!(picked(&both[..1], Work::Install).as_deref(), Some("custom"));
        assert_eq!(picked(&both, Work::Uninstall).as_deref(), Some("custom"));
    }

    #[test]
    fn what_was_left_is_the_first_stores_that_has_some() {
        let copy = |store: &str, installed: bool| Copy {
            store: store.into(),
            store_id: format!("{store}-id"),
            installed,
            install_dir: None,
            size_bytes: None,
            update: None,
            playtime_minutes: 0,
            last_played: None,
        };
        let ask = |store: &str, id: &str| {
            assert_eq!(id, format!("{store}-id"));
            (store != "gog").then(|| ludrift_core::Leftover {
                folder: format!("/games/{store}").into(),
                bytes: 7,
            })
        };
        let left = left_in(&[copy("gog", false), copy("epic", false)], ask).unwrap();
        assert_eq!(left.store, "epic");
        assert_eq!(left.left.folder, std::path::Path::new("/games/epic"));
        assert!(left_in(&[copy("gog", false)], ask).is_none());
        // installed somewhere: nothing shows as left over
        assert!(left_in(&[copy("steam", true), copy("epic", false)], ask).is_none());
    }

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
    fn work_gives_way_to_a_game_and_goes_on_after_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static PLAYS: AtomicBool = AtomicBool::new(false);
        let pause = || Pause {
            on: true,
            looked: Cell::new((None, None)),
            look: || PLAYS.load(Ordering::Relaxed).then_some(Wait::Game),
        };
        let (runs, waited) = (Cell::new(0), Cell::new(0));
        let waits = |why: Wait| {
            assert_eq!(why, Wait::Game);
            waited.set(waited.get() + 1);
            // the game is closed a moment later
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                PLAYS.store(false, Ordering::Relaxed);
            });
        };
        let result = giving_way(&pause(), &|| false, &waits, |stop| {
            runs.set(runs.get() + 1);
            if runs.get() == 1 {
                // a game starts halfway
                PLAYS.store(true, Ordering::Relaxed);
                while !stop() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(STOPPED.into());
            }
            Ok(())
        });
        assert_eq!((result, runs.get(), waited.get()), (Ok(()), 2, 1));
        // the user's own stop ends it, also while it waits; a failure isn't tried again
        PLAYS.store(true, Ordering::Relaxed);
        let stop = giving_way(&pause(), &|| true, &|_| (), |_| panic!("it waits"));
        assert_eq!(stop, Err(STOPPED.into()));
        PLAYS.store(false, Ordering::Relaxed);
        let fails = giving_way(&pause(), &|| false, &|_| (), |_| Err("No room.".into()));
        assert_eq!(fails, Err("No room.".into()));
        // turned off, games don't matter
        PLAYS.store(true, Ordering::Relaxed);
        let off = Pause {
            on: false,
            ..pause()
        };
        assert!(
            giving_way(&off, &|| false, &|_| panic!("no wait"), |s| {
                assert!(!s());
                Ok(())
            })
            .is_ok()
        );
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
        // only an install's download is deleted
        stop(game, "Cuphead", true).unwrap();
        assert!(hold.stopped() && !hold.discarding());
        drop(hold);
        let hold = Hold::on(game, "Cuphead", Work::Install).unwrap();
        assert_eq!(doing(game), Some((Work::Install, false)));
        let hold = hold.by_own_installer();
        assert_eq!(doing(game), Some((Work::Install, true)));
        stop(game, "Cuphead", true).unwrap();
        assert!(hold.stopped() && hold.discarding());
        drop(hold);
        assert_eq!(doing(game), None);
        assert!(busy(game, "Cuphead").is_ok());
        assert!(Hold::on(game, "Cuphead", Work::Repair).is_ok());
    }
}
