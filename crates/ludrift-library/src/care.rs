//! Looking after games on disk: installing, updating, checking and repairing, changing the version,
//! uninstalling. One
//! thing at a time per game, and never while it's being played. Each shows in Downloads while it
//! runs (event `downloads.progress`) and tells how it ended, window open or not.
//!
//! Installs, updates and repairs stand in the one line of everything that downloads
//! ([`ludrift_core::line`]): only the first works. While it isn't a game's turn, while the user paused
//! it, while any game runs, and outside the user's download hours, the work waits ([`Pause`]): it is
//! stopped as the user would stop it, and goes on from what it has afterwards.

use crate::launch;
use crate::model::Copy;
use crate::versions::{self, Switch};
use crate::{db, folders, queries};
use ludrift_core::line::{self, Item, Place};
use ludrift_core::waiting::{self, Wait};
use ludrift_core::{
    Context, Event, Notification, Progress, STOPPED, Speeds, Store, Voice, playing,
};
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
    /// Another version is put in its place ([`crate::versions`]).
    Switch,
    /// A version that isn't out yet is downloaded: the game stays as it is.
    Ahead,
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
            Work::Switch => "changed to another version",
            Work::Ahead => "downloaded ahead of a release",
            Work::Move => "moved",
            Work::Uninstall => "uninstalled",
        }
    }

    /// The action that does it again, for work that downloads and so stands in the line.
    fn again(self) -> Option<&'static str> {
        match self {
            Work::Install => Some("game.install"),
            Work::Update => Some("game.update"),
            Work::Repair => Some("game.repair"),
            Work::Switch => Some("versions.switch"),
            Work::Ahead => Some("game.ahead"),
            Work::Move | Work::Uninstall => None,
        }
    }
}

/// Whether the user stopped a piece of work, and what becomes of what it downloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    No,
    /// It stays: doing it again goes on from there.
    Keep,
    /// An install's, or another version's, is deleted.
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

/// The same for a start alone: a game can be played while its next version is downloaded, which writes
/// nothing of the game's.
pub fn busy_to_start(game: i64, name: &str) -> Result<(), String> {
    match doing(game) {
        Some((Work::Ahead, _)) => Ok(()),
        _ => busy(game, name),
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

    /// The user stopped it and wants nothing of it kept.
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
/// `discard`, what an install or a change of version downloaded is deleted.
pub fn stop(game: i64, name: &str, discard: bool) -> Result<(), String> {
    match busy_games().get_mut(&game) {
        Some(b) if b.work == Work::Uninstall => Err(format!("{name} is being uninstalled.")),
        Some(b) => {
            b.stop = match (discard, b.work) {
                (true, Work::Install | Work::Switch) => Stop::Discard,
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

/// The stores working now: each one's tool does one game at a time. (A move and an uninstall don't
/// stand in the line, but they need their store's tool too.)
static STORES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static STORE_FREE: Condvar = Condvar::new();

/// The stores an uninstall waits for. It takes seconds, and a download hours: the download gives way,
/// and goes on after it.
static AHEAD: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Asks a store's downloads to give way, until it's dropped.
struct Ahead(String);

impl Ahead {
    fn of(store: &str) -> Ahead {
        let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        ahead.push(store.to_string());
        Ahead(store.to_string())
    }

    fn any(store: &str) -> bool {
        let ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        ahead.iter().any(|s| s == store)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = ahead.iter().position(|s| *s == self.0) {
            ahead.remove(i);
        }
    }
}

/// Does something short with a store's tool, ahead of its downloads.
fn ahead<T>(store: &str, short: impl FnOnce() -> T) -> T {
    let _ahead = Ahead::of(store);
    let from = Instant::now();
    // a move doesn't give way: then the store says it's busy
    let _turn = Turn::of(store, &|| from.elapsed() > Duration::from_secs(120), || ());
    short()
}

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

/// A game's place in the line of downloads, until it's dropped.
struct InLine<'a>(Item, &'a Context<'a>);

impl<'a> InLine<'a> {
    fn new(cx: &'a Context<'a>, place: Place) -> InLine<'a> {
        let item = place.item;
        line::join(place);
        line::tell(cx.engine());
        InLine(item, cx)
    }
}

impl Drop for InLine<'_> {
    fn drop(&mut self) {
        line::leave(self.0);
        line::tell(self.1.engine());
    }
}

/// Why work waits.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    /// The user paused it.
    Asked,
    /// Others are before it.
    Turn,
    Wait(Wait),
}

/// Whether work waits now, and why.
struct Pause {
    /// Its place in the line, when it stands in it.
    item: Option<Item>,
    /// The store whose tool it uses.
    store: String,
    /// It's asked often: looked up once a second.
    looked: Cell<(Option<Instant>, Option<Wait>)>,
    look: fn() -> Option<Wait>,
}

impl Pause {
    fn of(work: Work, item: Option<Item>, store: &str) -> Pause {
        Pause {
            item,
            store: store.into(),
            looked: Cell::new((None, None)),
            look: match work {
                Work::Uninstall => || None,
                // a move downloads nothing: only games matter to it
                Work::Move => || waiting::now().filter(|w| *w == Wait::Game),
                _ => waiting::now,
            },
        }
    }

    fn now(&self) -> Option<Why> {
        if let Some(item) = self.item {
            if line::paused(item) {
                return Some(Why::Asked);
            }
            if !line::turn(item) || Ahead::any(&self.store) {
                return Some(Why::Turn);
            }
        }
        let (at, was) = self.looked.get();
        if at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return was.map(Why::Wait);
        }
        let now = (self.look)();
        self.looked.set((Some(Instant::now()), now));
        now.map(Why::Wait)
    }

    /// Waits until it may go on; `told` hears why, when that changes. False: `stopped` meanwhile.
    fn wait(&self, stopped: &dyn Fn() -> bool, told: impl Fn(Why)) -> bool {
        let mut last = None;
        while let Some(why) = self.now() {
            if last != Some(why) {
                told(why);
                last = Some(why);
            }
            if stopped() {
                return false;
            }
            line::wait(Duration::from_millis(200));
        }
        true
    }
}

/// Does a piece of work that can wait: `once` runs it until it's done or told to stop, again after
/// each wait.
fn giving_way(
    pause: &Pause,
    stopped: &dyn Fn() -> bool,
    waits: &dyn Fn(Why),
    once: impl Fn(&dyn Fn() -> bool) -> Result<(), String>,
) -> Result<(), String> {
    loop {
        if !pause.wait(stopped, waits) {
            return Err(STOPPED.into());
        }
        // what worked before may still be stopping
        let turn = match pause.item.map(line::take) {
            Some(None) => {
                line::wait(Duration::from_millis(200));
                continue;
            }
            t => t.flatten(),
        };
        let result = once(&|| stopped() || pause.now().is_some());
        drop(turn);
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
    /// After a change of version: whether the game stays on the one it has now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stays: Option<bool>,
    /// The store's own program does it ("Twintail"): its window is open, and nothing is done yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<&'static str>,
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
    does(cx, game, store, work, to, None)
}

/// Puts another version of a store's game in its place.
pub(crate) fn switch(
    cx: &Context,
    game: i64,
    store: &str,
    change: &Switch,
) -> Result<Done, String> {
    does(cx, game, Some(store), Work::Switch, None, Some(change))
}

fn does(
    cx: &Context,
    game: i64,
    store: Option<&str>,
    work: Work,
    to: Option<&str>,
    change: Option<&Switch>,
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
            stays: None,
            window: None,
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
    let s = cx
        .engine()
        .store(&copy.store)
        .ok_or_else(|| format!("the {} store isn't in this Ludrift", copy.store))?;
    versions::allows(&name, &copy, s.as_ref(), work)?;
    let hold = Hold::on(game, &name, work)?;
    if work == Work::Update && s.updates_in_window(&copy.store_id) {
        if cx.caller == ludrift_core::Caller::Ai {
            return Err(format!(
                "{name} is updated in {}'s window: only the user can do that.",
                s.name()
            ));
        }
        // it doesn't stand in the line: Ludrift can't tell when its download begins, nor pause it
        s.update(&copy.store_id, &Progress::new(&|_, _| (), &|| false))?;
        return Ok(Done {
            game: name,
            store: copy.store,
            done: work,
            stays: None,
            window: Some(s.name()),
        });
    }
    // how far it is, for while it waits
    let far = Cell::new((0, 0));
    let fast = Cell::new(Speeds::default());
    let at = |done: u64, total: u64| {
        // all of it is there, but it isn't done yet: its end is told below, and only that
        let done = if total > 0 { done.min(total - 1) } else { done };
        far.set((done, total));
        let Speeds { network, disk } = fast.get();
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": work, "done": done, "total": total,
                "speed": network, "disk": disk }),
        ));
    };
    // each may be told on its own
    let speeds = |s: Speeds| {
        let was = fast.get();
        fast.set(Speeds {
            network: s.network.or(was.network),
            disk: s.disk.or(was.disk),
        });
    };
    let stopped = || hold.stopped();
    let waits = |why: Why| {
        let (done, total) = far.get();
        let (what, wait) = match why {
            Why::Turn => ("wait", None),
            Why::Asked => ("paused", None),
            Why::Wait(w) => ("paused", Some(w)),
        };
        cx.emit(Event::new(
            "downloads.progress",
            serde_json::json!({ "name": name, "what": what, "of": work, "done": done, "total": total,
                "why": wait.map(Wait::text), "wait": wait.map(Wait::key) }),
        ));
    };
    let place = work.again().map(|action| {
        // where it was asked to go, not where it goes by itself: that can change until then
        let mut input = serde_json::json!({ "game": format!("#{game}"), "store": copy.store });
        if let Some(to) = to {
            input["to"] = to.into();
        }
        if let Some(change) = change {
            input = change.again.clone();
        }
        InLine::new(
            cx,
            Place {
                item: Item::Game(game),
                name: name.clone(),
                paused: false,
                again: Some((action.into(), input)),
            },
        )
    });
    let pause = Pause::of(work, place.as_ref().map(|p| p.0), &copy.store);
    let first = (work == Work::Uninstall).then(|| Ahead::of(&copy.store));
    let turn = |stop: &dyn Fn() -> bool| Turn::of(&copy.store, stop, || waits(Why::Turn));
    let result = if work == Work::Move {
        // it can't go on from what it has: it waits where it is, between two pieces of a file
        turn(&stopped).map_or(Err(STOPPED.into()), |_turn| {
            let stop = || !pause.wait(&stopped, waits) || stopped();
            at(0, 0);
            let progress = Progress::new(&at, &stop);
            run(cx, s, &copy, work, &library, change, &progress)
        })
    } else {
        giving_way(&pause, &stopped, &waits, |stop| {
            let _turn = turn(stop).ok_or(STOPPED)?;
            fast.set(Speeds::default());
            at(far.get().0, far.get().1);
            let progress = Progress::new(&at, stop).with_speeds(&speeds);
            run(cx, s, &copy, work, &library, change, &progress)
        })
    };
    drop(first);
    drop(place);
    if result.is_ok() && work == Work::Install {
        folders::remember(&library);
    }
    // a game can be in its new place and something of the old one be left over
    if result.is_ok() || work == Work::Move {
        let _ = cx.call("library.refresh", serde_json::Value::Null);
    }
    // stopped, and the user wants nothing kept: deleted while the game is still held
    let discarded = (hold.discarding() && result.is_err()).then(|| {
        ahead(&copy.store, || match (work, s.versions()) {
            (Work::Switch, Some(v)) => v.discard(&copy.store_id),
            _ => s.discard(&copy.store_id),
        })
    });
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
        stays: (work == Work::Switch).then(|| versions::arrived(&copy).1),
        store: copy.store,
        done: work,
        window: None,
    })
}

/// Whether Ludrift looks after a copy's files (`Store::cares_for`), for each of a game's.
pub(crate) fn cared_for(cx: &Context, copies: &mut [Copy]) {
    for c in copies.iter_mut().filter(|c| c.store != "custom") {
        let store = cx.engine().store(&c.store);
        c.cared_for = store.is_some_and(|s| s.cares_for(&c.store_id));
    }
}

/// The voice languages a game has to choose from, in one of its stores.
#[derive(Debug, Serialize)]
pub struct Voices {
    pub store: String,
    pub voices: Vec<Voice>,
}

/// The copy a question about a game's files is about, by `ask`: the installed one's answer, else the
/// first there is.
fn answer<T>(
    cx: &Context,
    game: i64,
    ask: impl Fn(&dyn Store, &Copy) -> Result<Option<T>, String>,
) -> Result<Option<(String, Copy, T)>, String> {
    let conn = db::open(&db::path()).map_err(|e| e.to_string())?;
    let info = queries::info(&conn, game)?;
    let any = info.copies.iter().any(|c| c.installed);
    for c in info.copies.iter().filter(|c| c.installed || !any) {
        let Some(s) = cx.engine().store(&c.store) else {
            continue;
        };
        if let Some(t) = ask(s.as_ref(), c)? {
            return Ok(Some((info.summary.name, c.clone(), t)));
        }
    }
    Ok(None)
}

fn asks_voices(s: &dyn Store, c: &Copy) -> Result<Option<Vec<Voice>>, String> {
    Ok(Some(s.voices(&c.store_id)?).filter(|v| !v.is_empty()))
}

/// The voice languages of a game. Empty: they aren't downloads of their own.
pub fn voices(cx: &Context, game: i64) -> Result<Voices, String> {
    let found = answer(cx, game, asks_voices)?;
    Ok(found.map_or(
        Voices {
            store: String::new(),
            voices: Vec::new(),
        },
        |(_, c, voices)| Voices {
            store: c.store,
            voices,
        },
    ))
}

/// Chooses a game's voice languages. One that's installed is brought to have them, and only them.
pub fn choose_voices(cx: &Context, game: i64, voices: &[String]) -> Result<Voices, String> {
    let (name, copy, _) =
        answer(cx, game, asks_voices)?.ok_or("It has no voices to choose from.")?;
    // what's being done to it was begun with the ones it had, and a game that runs can't get others
    drop(Hold::on(game, &name, Work::Update)?);
    if let Some(s) = cx.engine().store(&copy.store) {
        s.choose_voices(&copy.store_id, voices)?;
    }
    if copy.installed {
        work(cx, game, Some(&copy.store), Work::Update, None)?;
    }
    self::voices(cx, game)
}

/// A version of an installed game that isn't out yet and can be downloaded, and whether it is.
#[derive(Debug, Serialize)]
pub struct Next {
    pub store: String,
    pub version: String,
    pub ready: bool,
}

/// [`Next`], when there's one.
pub fn next(cx: &Context, game: i64) -> Result<Option<Next>, String> {
    let found = answer(cx, game, |s, c| match c.installed {
        true => s.ahead(&c.store_id),
        false => Ok(None),
    })?;
    Ok(found.map(|(_, c, (version, ready))| Next {
        store: c.store,
        version,
        ready,
    }))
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
    ahead(&left.store, || s.discard(&copy.store_id))?;
    Ok(left)
}

fn run(
    cx: &Context,
    s: &Arc<dyn Store>,
    copy: &Copy,
    work: Work,
    library: &Path,
    change: Option<&Switch>,
    progress: &Progress,
) -> Result<(), String> {
    let id = &copy.store_id;
    if work != Work::Install {
        versions::mend(s.as_ref(), id)?;
    }
    let done = versions::noting_writes(copy, work, || match work {
        Work::Install => s.install(id, library, progress, &|q| launch::ask(cx, q)),
        Work::Update => s.update(id, progress),
        Work::Repair => s.repair(id, progress),
        Work::Switch => match (s.versions(), change) {
            (Some(v), Some(change)) => v.switch(id, &change.wanted, progress),
            _ => Err("It has no other versions to choose from.".into()),
        },
        Work::Ahead => s.prepare(id, progress),
        Work::Move => s.move_to(id, library, progress),
        Work::Uninstall => s.uninstall(id),
    });
    if done.is_ok() && s.versions().is_some() {
        match work {
            Work::Uninstall => versions::forget(copy),
            Work::Move => versions::moved(copy),
            _ => {}
        }
    }
    done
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
        (Err(why), Work::Switch) => (format!("{name} is still on its version"), why.clone()),
        (Err(why), Work::Ahead) => (
            format!("The next version of {name} isn't downloaded"),
            why.clone(),
        ),
        (Err(why), Work::Move) => (format!("{name} isn't moved"), why.clone()),
        (Ok(()), Work::Move) => (name.to_string(), "Moved.".into()),
        (Ok(()), Work::Install) if copy.store == "custom" => {
            (name.to_string(), "Installed.".into())
        }
        (Ok(()), Work::Install) => (name.to_string(), "Download complete.".into()),
        (Ok(()), Work::Update) => (name.to_string(), "Updated.".into()),
        (Ok(()), Work::Switch) => (name.to_string(), versions::arrived(copy).0),
        (Ok(()), Work::Ahead) => (
            name.to_string(),
            "Its next version is downloaded, for when it's released.".into(),
        ),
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
            cared_for: false,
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
            cared_for: false,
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
            item: None,
            store: "pretend".into(),
            looked: Cell::new((None, None)),
            look: || PLAYS.load(Ordering::Relaxed).then_some(Wait::Game),
        };
        let (runs, waited) = (Cell::new(0), Cell::new(0));
        let waits = |why: Why| {
            assert_eq!(why, Why::Wait(Wait::Game));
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
            look: || None,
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
    fn one_download_at_a_time_and_the_user_says_which() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static WORKING: AtomicBool = AtomicBool::new(false);
        static END: AtomicBool = AtomicBool::new(false);
        let (said, hears) = std::sync::mpsc::channel::<String>();
        let work = |id: i64| {
            let item = Item::Game(id);
            line::join(Place {
                item,
                name: format!("Game {id}"),
                paused: false,
                again: None,
            });
            let said = said.clone();
            std::thread::spawn(move || {
                let pause = Pause {
                    item: Some(item),
                    store: "pretend".into(),
                    looked: Cell::new((None, None)),
                    look: || None,
                };
                let waits = |why: Why| said.send(format!("{id} {why:?}")).unwrap();
                let result = giving_way(&pause, &|| false, &waits, |stop| {
                    assert!(!WORKING.swap(true, Ordering::SeqCst), "two at once");
                    said.send(format!("{id} works")).unwrap();
                    while !stop() && !END.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    // stopping takes a moment
                    std::thread::sleep(Duration::from_millis(50));
                    WORKING.store(false, Ordering::SeqCst);
                    if stop() { Err(STOPPED.into()) } else { Ok(()) }
                });
                line::leave(item);
                assert_eq!(result, Ok(()));
                said.send(format!("{id} done")).unwrap();
            })
        };
        let next = || hears.recv_timeout(Duration::from_secs(10)).unwrap();
        let (a, b) = (Item::Game(-1), Item::Game(-2));
        let first = work(-1);
        assert_eq!(next(), "-1 works");
        let second = work(-2);
        assert_eq!(next(), "-2 Turn");
        // paused: the other one doesn't begin
        line::pause(a);
        assert_eq!(next(), "-1 Asked");
        std::thread::sleep(Duration::from_millis(300));
        assert!(hears.try_recv().is_err() && !WORKING.load(Ordering::SeqCst));
        // unless it's asked for
        line::first(b);
        assert_eq!(next(), "-2 works");
        // and back
        line::first(a);
        let mut said = [next(), next()];
        said.sort();
        assert_eq!(said, ["-1 works", "-2 Turn"]);
        END.store(true, Ordering::SeqCst);
        first.join().unwrap();
        second.join().unwrap();
        assert!(line::places().is_empty());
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
