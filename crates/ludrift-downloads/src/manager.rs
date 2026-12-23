//! The list of downloads and the loop that works on it.
//!
//! The list is a file ([`file`]); one program at a time works on it, holding its lock: Ludrift's
//! window program while it runs ([`host`]), else the terminal command that added a download, until
//! that one is done. Everyone else only changes what is wanted (add, pause, remove): the loop brings
//! aria2 in step with it.
//!
//! A download is made in a hidden folder of its own beside where it will be, and moved there when
//! it's whole: nothing half done is ever taken for the real thing, and a name that's taken gets a
//! number instead of being written over.

use crate::aria2::Aria2;
use crate::item::{Item, Settings, Source, State, file_name};
use ludrift_core::line;
use ludrift_core::waiting::{self, Wait};
use ludrift_core::{Context, Event, Notification};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What is kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    pub items: Vec<Item>,
    last: u64,
}

impl List {
    pub fn add(&mut self, mut item: Item) -> u64 {
        self.last += 1;
        item.id = self.last;
        item.added = now();
        self.items.push(item);
        self.last
    }

    pub fn get(&mut self, id: u64) -> Result<&mut Item, String> {
        self.items
            .iter_mut()
            .find(|i| i.id == id && !i.quiet)
            .ok_or_else(|| format!("There's no download {id} (see: ludrift downloads list)."))
    }
}

struct Shared {
    list: List,
    /// This process works on the list.
    hosting: bool,
    leave: bool,
    /// Downloads to begin again with what they say now.
    again: Vec<u64>,
    /// Downloads taken out of the list: their unfinished files go.
    gone: Vec<Item>,
    /// The settings changed.
    settings: bool,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    list: List {
        items: Vec::new(),
        last: 0,
    },
    hosting: false,
    leave: false,
    again: Vec::new(),
    gone: Vec::new(),
    settings: false,
});
static CHANGED: Condvar = Condvar::new();

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn state_dir() -> PathBuf {
    ludrift_core::dirs::state().join("downloads")
}

/// Where the list is kept.
fn file() -> PathBuf {
    state_dir().join("list.json")
}

fn load() -> List {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Only the user can read it: a link can hold what signs them in.
fn save(list: &List) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let file = file();
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    let text = serde_json::to_string(list).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(state_dir()).map_err(told)?;
    let part = file.with_extension("part");
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&part)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&part, &file))
        .map_err(told)
}

/// The right to work on the list, until it's dropped.
struct Lock(#[allow(dead_code)] std::fs::File);

fn lock() -> Option<Lock> {
    use std::os::fd::AsRawFd as _;
    std::fs::create_dir_all(state_dir()).ok()?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(state_dir().join("lock"))
        .ok()?;
    // SAFETY: flock only takes an open descriptor; the lock goes with the file
    (unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(Lock(f))
}

/// Reads or changes the list: the one in memory when this process works on it, else the file.
pub fn with<T>(f: impl FnOnce(&mut List) -> Result<T, String>) -> Result<T, String> {
    let mut s = shared();
    if s.hosting {
        let before = s.list.clone();
        let done = f(&mut s.list)?;
        if s.list != before {
            save(&s.list)?;
            CHANGED.notify_all();
        }
        return Ok(done);
    }
    // looking at a list that was never made writes nothing
    let mut held = state_dir().is_dir().then(lock).flatten();
    let mut list = load();
    let before = list.clone();
    let done = f(&mut list)?;
    if list != before {
        if held.is_none() && !file().exists() {
            held = lock();
        }
        if held.is_none() {
            return Err(
                "Another Ludrift works on the downloads: use its window, or leave out --local."
                    .into(),
            );
        }
        save(&list)?;
    }
    Ok(done)
}

/// Whether this process works on the list.
pub fn hosting() -> bool {
    shared().hosting
}

/// The line changed: the one whose turn it is now starts without waiting for the next look.
pub fn wake() {
    let _s = shared();
    CHANGED.notify_all();
}

/// The settings changed, or what one download starts with did: aria2 hears of it.
pub fn changed(again: Option<u64>) {
    let mut s = shared();
    match again {
        Some(id) => s.again.push(id),
        None => s.settings = true,
    }
    CHANGED.notify_all();
}

/// Takes the finished downloads out of the list; their files stay.
pub fn clear() -> Result<usize, String> {
    let gone = with(|l| {
        let (gone, kept) = std::mem::take(&mut l.items)
            .into_iter()
            .partition(|i| i.state == State::Done && !i.quiet);
        l.items = kept;
        Ok::<Vec<Item>, String>(gone)
    })?;
    gone.iter().for_each(clean);
    Ok(gone.len())
}

/// Takes a download out of the list; what there is of an unfinished one goes too.
pub fn remove(id: u64) -> Result<Item, String> {
    let item = with(|l| {
        let item = l.get(id)?.clone();
        l.items.retain(|i| i.id != id);
        Ok(item)
    })?;
    let mut s = shared();
    if s.hosting {
        // aria2 lets go of its files first
        s.gone.push(item.clone());
        CHANGED.notify_all();
    } else {
        clean(&item);
    }
    Ok(item)
}

/// Ends [`host`] (the program quits). What was downloaded stays: it goes on at the next start.
pub fn leave() {
    let mut s = shared();
    s.leave = true;
    CHANGED.notify_all();
    let asked = Instant::now();
    while s.hosting && asked.elapsed() < Duration::from_secs(10) {
        s = CHANGED
            .wait_timeout(s, Duration::from_millis(200))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// Waits until a download is over, and gives it.
pub fn wait_for(id: u64) -> Result<Item, String> {
    let mut s = shared();
    loop {
        match s.list.items.iter().find(|i| i.id == id) {
            Some(i) if i.state.over() => return Ok(i.clone()),
            None => return Err("It was taken out of the list.".into()),
            _ if !s.hosting => return Err("Ludrift is closing.".into()),
            _ => {}
        }
        s = CHANGED
            .wait_timeout(s, Duration::from_millis(500))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// What aria2 calls a download (its file, its torrent) becomes its name in the list. One fetched
/// for another part of Ludrift keeps its own: that part follows its progress by it.
fn take_name(item: &mut Item, name: Option<String>) {
    if let Some(n) = name.filter(|n| !n.is_empty() && !item.quiet) {
        item.name = n;
    }
}

/// The hidden folder a download is made in.
fn workshop(item: &Item) -> PathBuf {
    item.folder.join(format!(".ludrift-download-{}", item.id))
}

/// A torrent's description, as Ludrift keeps it.
pub fn torrents() -> PathBuf {
    state_dir().join("torrents")
}

/// What is left of a download that never finished, and its torrent's description.
fn clean(item: &Item) {
    let _ = std::fs::remove_dir_all(workshop(item));
    if let Source::Torrent { file } = &item.from
        && file.starts_with(torrents())
    {
        let _ = std::fs::remove_file(file);
    }
}

/// A name that isn't taken in `folder`: `game.zip`, `game (2).zip`…
fn free_name(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, rest) = match name.find(".tar.").or_else(|| name.rfind('.')) {
        Some(i) if i > 0 && !first.is_dir() => name.split_at(i),
        _ => (name, ""),
    };
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}){rest}")))
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .expect("a free name")
}

/// Moves what a finished download made from its hidden folder to where it belongs.
fn deliver(item: &Item) -> Result<PathBuf, String> {
    let from = workshop(item);
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let mut delivered = None;
    for e in std::fs::read_dir(&from)
        .map_err(|e| told(&from, e))?
        .flatten()
    {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".aria2") {
            continue;
        }
        let to = free_name(&item.folder, &file_name(&name));
        std::fs::rename(e.path(), &to).map_err(|e| told(&to, e))?;
        delivered.get_or_insert(to);
    }
    let _ = std::fs::remove_dir_all(&from);
    delivered.ok_or_else(|| "Nothing was downloaded.".into())
}

/// The torrent's file a link turned out to be, taken to where Ludrift keeps those.
fn torrent_in(item: &Item) -> Option<PathBuf> {
    if item.from.is_torrent() {
        return None;
    }
    let found = std::fs::read_dir(workshop(item))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "torrent"))?;
    let to = keep_torrent(&found).ok()?;
    let _ = std::fs::remove_file(found);
    Some(to)
}

/// Copies a torrent's file to where Ludrift keeps them: the user's own may go.
pub fn keep_torrent(file: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    // a torrent's file is a dictionary with an "info"
    if bytes.first() != Some(&b'd') || !bytes.windows(6).any(|w| w == b"4:info") {
        return Err(format!("{} isn't a torrent.", file.display()));
    }
    let dir = torrents();
    let told = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(&dir).map_err(told)?;
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    let to = dir.join(format!("{hash:016x}.torrent"));
    std::fs::write(&to, bytes).map_err(told)?;
    Ok(to)
}

/// What aria2 does for one download now.
struct Run {
    gid: String,
    tuner: Tuner,
    /// Its turn in the line, given back when it stops. (None: it doesn't stand there.)
    _turn: Option<line::Turn>,
}

/// Its place in the line of everything that downloads.
fn place(i: &Item) -> line::Item {
    line::Item::Link(i.id)
}

/// Whether it stands in the line. What another part of Ludrift fetches doesn't: a game's start or an
/// install waits for it. A torrent that only sends doesn't either.
fn in_line(i: &Item) -> bool {
    !i.quiet
        && matches!(
            i.state,
            State::Paused | State::Running | State::Waiting | State::Offline
        )
}

/// Brings the line in step with the list: a new download goes to its end, one that's over leaves.
pub fn stand(items: &[Item]) {
    for i in items.iter().filter(|i| in_line(i)) {
        line::join(line::Place {
            item: place(i),
            name: i.name.clone(),
            paused: i.state == State::Paused,
            again: None,
        });
    }
    for p in line::places() {
        if matches!(p.item, line::Item::Link(_))
            && !items.iter().any(|i| place(i) == p.item && in_line(i))
        {
            line::leave(p.item);
        }
    }
}

/// Finds out whether many connections help. Where the line itself is slow they don't, and get in
/// the way of everything else on it: fifteen seconds in, a slow download tries a few, and keeps them
/// unless it got slower.
#[derive(Debug, PartialEq)]
struct Tuner {
    many: u8,
    since: Instant,
    /// Bytes there were at the start of this step.
    from: Option<u64>,
    step: Step,
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Step {
    Many,
    /// A few, and how fast it went with many (bytes a second).
    Few(u64),
    Settled,
}

const FEW: u8 = 4;
/// Slower than this, a line is slow (bytes a second).
const SLOW: u64 = 1_500_000;

impl Tuner {
    /// `chosen`: the user gave the number, nothing is tried.
    fn new(many: u8, chosen: bool, at: Instant) -> Tuner {
        Tuner {
            many,
            since: at,
            from: None,
            step: if chosen || many <= FEW {
                Step::Settled
            } else {
                Step::Many
            },
        }
    }

    /// The connections to use from now on, when they change.
    fn look(&mut self, done: u64, total: u64, at: Instant) -> Option<u8> {
        if self.step == Step::Settled || done == 0 {
            return None;
        }
        let from = *self.from.get_or_insert_with(|| {
            self.since = at;
            done
        });
        let secs = at.duration_since(self.since).as_secs();
        if secs < 15 {
            return None;
        }
        let speed = done.saturating_sub(from) / secs;
        self.from = None;
        match self.step {
            Step::Many if speed < SLOW && total.saturating_sub(done) > 64 << 20 => {
                self.step = Step::Few(speed);
                Some(FEW)
            }
            // the server gives each connection a little: many do help
            Step::Few(before) if speed * 100 < before * 85 => {
                self.step = Step::Settled;
                Some(self.many)
            }
            _ => {
                self.step = Step::Settled;
                None
            }
        }
    }
}

/// What to do about an error of aria2's (its exit status numbers).
#[derive(Debug, PartialEq)]
enum Then {
    /// The server wouldn't have so many connections: again with these.
    Fewer(u8),
    /// No connection now: again later.
    Later,
    /// It's settled already.
    Nothing,
    Fail(String),
}

/// aria2's number for a checksum that doesn't fit.
const DAMAGED: u32 = 32;

fn after_error(code: u32, message: &str, connections: u8) -> Then {
    let refused = matches!(code, 5 | 22 | 29)
        || ["status=403", "status=429", "status=503"]
            .iter()
            .any(|s| message.contains(s));
    if refused && connections > 1 {
        return Then::Fewer(connections / 2);
    }
    match code {
        2 | 6 | 19 | 29 => Then::Later,
        3 | 4 => Then::Fail("The server doesn't have this file.".into()),
        9 => Then::Fail("No room on the drive.".into()),
        15..=18 => Then::Fail("Ludrift can't write in that folder.".into()),
        24 => Then::Fail("The server wants a sign-in.".into()),
        DAMAGED => Then::Fail("The file arrived damaged: its checksum is wrong.".into()),
        26 | 27 => Then::Fail("The torrent can't be read.".into()),
        _ => {
            let said = message.trim().trim_end_matches('.');
            Then::Fail(match message.split("status=").nth(1) {
                Some(s) => format!(
                    "The server refused it ({}).",
                    s.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("?")
                ),
                None if said.is_empty() => "It failed.".into(),
                None => format!("{said}."),
            })
        }
    }
}

/// The loop's own side of the downloads.
#[derive(Default)]
struct Work {
    aria: Option<Aria2>,
    runs: HashMap<u64, Run>,
    /// When one without a connection is tried again, and how often it was.
    later: HashMap<u64, (Instant, u32)>,
    idle: Option<Instant>,
    told: Value,
    saved: Option<Instant>,
}

/// Works on the downloads: all of them until [`leave`], or only `only`, until it's over or paused.
/// Gives false when another process does.
pub fn host(cx: &Context, only: Option<u64>) -> bool {
    let Some(_lock) = lock() else {
        return false;
    };
    crate::aria2::end_orphans();
    {
        let mut s = shared();
        s.list = load();
        // fetched for a program that's gone
        for i in s
            .list
            .items
            .iter()
            .filter(|i| i.quiet && Some(i.id) != only)
        {
            clean(i);
        }
        s.list.items.retain(|i| !i.quiet || Some(i.id) == only);
        s.hosting = true;
        s.leave = false;
        CHANGED.notify_all();
    }
    let mut work = Work {
        told: Value::Null,
        ..Work::default()
    };
    let (mut looked, mut wait) = (None::<Instant>, None::<Wait>);
    loop {
        if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            (looked, wait) = (Some(Instant::now()), waiting::now());
        }
        work.step(cx, only, wait);
        work.tell(cx, wait);
        let s = shared();
        let over = only.is_some_and(|id| {
            s.list
                .items
                .iter()
                .find(|i| i.id == id)
                .is_none_or(|i| !i.state.active() || i.state == State::Seeding)
        });
        if s.leave || over {
            break;
        }
        let pause = if !work.runs.is_empty() {
            500
        } else if s.list.items.iter().any(|i| i.state.active()) {
            1000
        } else {
            5000
        };
        drop(
            CHANGED
                .wait_timeout(s, Duration::from_millis(pause))
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
    work.runs.clear();
    work.aria = None;
    let mut s = shared();
    for i in &mut s.list.items {
        i.speed = 0;
        if matches!(i.state, State::Running | State::Offline) {
            i.state = State::Waiting;
        }
    }
    let _ = save(&s.list);
    s.hosting = false;
    CHANGED.notify_all();
    true
}

impl Work {
    /// Brings aria2 in step with the list, and the list with what aria2 did.
    fn step(&mut self, cx: &Context, only: Option<u64>, wait: Option<Wait>) {
        let (items, again, gone, settings) = {
            let mut s = shared();
            (
                s.list.items.clone(),
                std::mem::take(&mut s.again),
                std::mem::take(&mut s.gone),
                std::mem::take(&mut s.settings),
            )
        };
        if self.aria.as_mut().is_some_and(|a| !a.alive()) {
            // it died: what it had is begun again
            self.aria = None;
            self.runs.clear();
        }
        if settings && let Some(a) = &self.aria {
            let _ = a.call(
                "aria2.changeGlobalOption",
                vec![json!(
                    global(&Settings::load())
                        .into_iter()
                        .collect::<HashMap<_, _>>()
                )],
            );
        }
        // a command that follows one download has no line
        if only.is_none() {
            stand(&items);
            line::tell(cx.engine());
        }
        let wanted = |i: &Item| {
            wait.is_none()
                && i.state.active()
                && match only {
                    Some(id) => id == i.id,
                    None => !in_line(i) || line::turn(place(i)),
                }
        };
        let unwanted: Vec<u64> = self
            .runs
            .keys()
            .copied()
            .filter(|id| again.contains(id) || !items.iter().any(|i| i.id == *id && wanted(i)))
            .collect();
        for id in unwanted {
            self.let_go(id);
            edit(id, |i| {
                i.speed = 0;
                if i.state.active() && i.state != State::Seeding {
                    i.state = State::Waiting;
                }
            });
        }
        for item in &gone {
            clean(item);
        }
        for item in items.iter().filter(|i| wanted(i)) {
            if self.runs.contains_key(&item.id)
                || self
                    .later
                    .get(&item.id)
                    .is_some_and(|(t, _)| *t > Instant::now())
            {
                continue;
            }
            let turn = (only.is_none() && in_line(item)).then(|| line::take(place(item)));
            // what worked before is still stopping
            if turn.as_ref().is_some_and(Option::is_none) {
                continue;
            }
            match self.start(cx, item) {
                Ok(run) => {
                    let run = Run {
                        _turn: turn.flatten(),
                        ..run
                    };
                    self.runs.insert(item.id, run);
                    edit(item.id, |i| {
                        if i.state != State::Seeding {
                            i.state = State::Running;
                        }
                        i.why = None;
                    });
                }
                Err(then) => self.apply(cx, item, then),
            }
        }
        for item in &items {
            if self.runs.contains_key(&item.id) {
                self.follow(cx, item);
            }
        }
        // nothing to do for a while: aria2 isn't kept
        if self.runs.is_empty() {
            if self.aria.is_some()
                && self.idle.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(20)
            {
                self.aria = None;
            }
        } else {
            self.idle = None;
        }
    }

    /// aria2 stops working on a download; what there is of it stays on the drive.
    fn let_go(&mut self, id: u64) {
        let (Some(run), Some(aria)) = (self.runs.remove(&id), &self.aria) else {
            return;
        };
        let _ = aria.call("aria2.forceRemove", vec![json!(run.gid)]);
        // its file is closed once it says so
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(5) {
            let status = aria
                .call("aria2.tellStatus", vec![json!(run.gid), json!(["status"])])
                .ok()
                .and_then(|v| v["status"].as_str().map(str::to_string));
            if !matches!(status.as_deref(), Some("active" | "waiting" | "paused")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = aria.call("aria2.removeDownloadResult", vec![json!(run.gid)]);
    }

    fn start(&mut self, cx: &Context, item: &Item) -> Result<Run, Then> {
        let settings = Settings::load();
        if self.aria.is_none() {
            self.aria = Some(Aria2::start(&global(&settings)).map_err(Then::Fail)?);
        }
        let aria = self.aria.as_ref().expect("started above");
        let seeding = item.state == State::Seeding;
        if seeding && !item.file.as_ref().is_some_and(|f| f.exists()) {
            edit(item.id, |i| i.state = State::Done);
            return Err(Then::Nothing);
        }
        let dir = if seeding {
            item.folder.clone()
        } else {
            workshop(item)
        };
        std::fs::create_dir_all(&dir).map_err(|e| Then::Fail(format!("{}: {e}", dir.display())))?;
        let connections = connections(item, &settings);
        let mut options = serde_json::Map::new();
        let mut set = |k: &str, v: String| options.insert(k.into(), Value::String(v));
        set("dir", dir.display().to_string());
        set("max-connection-per-server", connections.to_string());
        set("split", connections.to_string());
        set("file-allocation", allocation(&item.folder).into());
        set(
            "max-download-limit",
            format!("{}K", item.limit.unwrap_or(0)),
        );
        if seeding {
            // the files are whole: no checking them all again
            set("bt-seed-unverified", "true".into());
            set("seed-ratio", "1.0".into());
        } else {
            set("seed-time", "0".into());
        }
        // one mirror of a torrent without the file isn't the end of it
        let mirrors = if item.from.is_torrent() { "0" } else { "1" };
        options.insert("max-file-not-found".into(), json!(mirrors));
        let refused = |e: crate::aria2::RpcError| Then::Fail(e.0);
        let gid = match &item.from {
            Source::Torrent { file } => {
                let bytes = std::fs::read(file)
                    .map_err(|_| Then::Fail("The torrent's file is gone.".into()))?;
                aria.call(
                    "aria2.addTorrent",
                    vec![json!(base64(&bytes)), json!([]), json!(options)],
                )
                .map_err(refused)?
            }
            // a magnet link says little: first the torrent's description, then the torrent
            Source::Link { url } if item.from.is_torrent() => {
                let _ = std::fs::create_dir_all(torrents());
                options.insert("dir".into(), json!(torrents().display().to_string()));
                aria.call("aria2.addUri", vec![json!([url]), json!(options)])
                    .map_err(refused)?
            }
            Source::Link { url } => aria
                .call("aria2.addUri", vec![json!([url]), json!(options)])
                .map_err(refused)?,
            Source::Store { link } => {
                let store = link.split("://").next().unwrap_or_default();
                let found = cx
                    .call(&format!("{store}.link"), json!({ "link": link }))
                    .map_err(|e| Then::Fail(e.to_string()))?;
                let url = found["url"]
                    .as_str()
                    .ok_or_else(|| Then::Fail("The store gave no address for it.".into()))?;
                if let Some(name) = found["name"].as_str() {
                    let name = file_name(name);
                    options.insert("out".into(), json!(name));
                    edit(item.id, |i| i.name = name.clone());
                }
                if let Some(md5) = found["md5"].as_str() {
                    options.insert("checksum".into(), json!(format!("md5={md5}")));
                }
                aria.call("aria2.addUri", vec![json!([url]), json!(options)])
                    .map_err(refused)?
            }
        };
        let chosen = item.connections.is_some() || item.fewer.is_some();
        Ok(Run {
            gid: gid.as_str().unwrap_or_default().to_string(),
            tuner: Tuner::new(
                connections,
                chosen || item.from.is_torrent(),
                Instant::now(),
            ),
            _turn: None,
        })
    }

    /// Takes over what aria2 says about a download.
    fn follow(&mut self, cx: &Context, item: &Item) {
        let (Some(aria), Some(run)) = (&self.aria, self.runs.get_mut(&item.id)) else {
            return;
        };
        let keys = json!([
            "status",
            "totalLength",
            "completedLength",
            "downloadSpeed",
            "errorCode",
            "errorMessage",
            "files",
            "followedBy",
            "bittorrent",
            "infoHash",
            "seeder"
        ]);
        let Ok(s) = aria.call("aria2.tellStatus", vec![json!(run.gid), keys]) else {
            return;
        };
        let num = |k: &str| {
            s[k].as_str()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let (done, total) = (num("completedLength"), num("totalLength"));
        // a magnet link's description isn't the download
        let describes = item.from.is_torrent() && matches!(item.from, Source::Link { .. });
        let name = s["bittorrent"]["info"]["name"]
            .as_str()
            .map(str::to_string)
            .or_else(|| {
                let path = Path::new(s["files"][0]["path"].as_str()?);
                (!describes && path.is_absolute())
                    .then(|| path.file_name().map(|n| n.to_string_lossy().to_string()))
                    .flatten()
            });
        edit(item.id, |i| {
            take_name(i, name.clone());
            if i.state == State::Seeding {
                i.speed = 0;
            } else if !describes {
                (i.done, i.total) = (done, total);
                i.speed = num("downloadSpeed");
            }
        });
        // a whole torrent stays "active" while its trackers are told, a minute or more
        let whole = item.state != State::Seeding
            && !describes
            && s["seeder"] == "true"
            && total > 0
            && done == total;
        if whole {
            self.let_go(item.id);
            self.later.remove(&item.id);
            match deliver(item) {
                Ok(file) => self.finished(cx, item, file, total),
                Err(e) => self.apply(cx, item, Then::Fail(e)),
            }
            return;
        }
        match s["status"].as_str().unwrap_or_default() {
            "complete" if describes => {
                // the download it describes was added paused: Ludrift adds it itself, from the
                // description aria2 saved
                for next in s["followedBy"].as_array().into_iter().flatten() {
                    let _ = aria.call("aria2.forceRemove", vec![next.clone()]);
                }
                let hash = s["infoHash"].as_str().unwrap_or_default();
                let file = torrents().join(format!("{hash}.torrent"));
                self.runs.remove(&item.id);
                if file.is_file() {
                    edit(item.id, |i| i.from = Source::Torrent { file: file.clone() });
                } else {
                    self.apply(cx, item, Then::Fail("The torrent can't be read.".into()));
                }
            }
            "complete" if item.state == State::Seeding => {
                self.runs.remove(&item.id);
                edit(item.id, |i| i.state = State::Done);
            }
            "complete" => {
                let _ = aria.call("aria2.removeDownloadResult", vec![json!(run.gid)]);
                self.runs.remove(&item.id);
                self.later.remove(&item.id);
                // the link was a torrent's file: the torrent is what's wanted
                if let Some(file) = torrent_in(item) {
                    edit(item.id, |i| {
                        i.from = Source::Torrent { file: file.clone() };
                        (i.done, i.total, i.speed) = (0, 0, 0);
                    });
                    return;
                }
                match deliver(item) {
                    Ok(file) => self.finished(cx, item, file, total.max(done)),
                    Err(e) => self.apply(cx, item, Then::Fail(e)),
                }
            }
            "error" => {
                let _ = aria.call("aria2.removeDownloadResult", vec![json!(run.gid)]);
                self.runs.remove(&item.id);
                let code = num("errorCode") as u32;
                let said = s["errorMessage"].as_str().unwrap_or_default();
                if code == DAMAGED {
                    // nothing of it is any good
                    let _ = std::fs::remove_dir_all(workshop(item));
                }
                let connections = connections(item, &Settings::load());
                self.apply(cx, item, after_error(code, said, connections));
            }
            _ => {
                // it has a connection again
                if num("downloadSpeed") > 0 {
                    self.later.remove(&item.id);
                }
                if let Some(n) = run.tuner.look(done, total, Instant::now()) {
                    let options = json!({
                        "max-connection-per-server": n.to_string(), "split": n.to_string() });
                    let _ = aria.call("aria2.changeOption", vec![json!(run.gid), options]);
                }
            }
        }
    }

    fn finished(&mut self, cx: &Context, item: &Item, file: PathBuf, size: u64) {
        // sending needs the files under the torrent's own name
        let named = file.file_name().map(|n| n.to_string_lossy().to_string());
        let seeds = item.from.is_torrent()
            && named.as_deref() == Some(item.name.as_str())
            && item.seed.unwrap_or_else(|| Settings::load().seed);
        edit(item.id, |i| {
            i.name = file
                .file_name()
                .map_or_else(|| i.name.clone(), |n| n.to_string_lossy().to_string());
            i.file = Some(file.clone());
            i.state = if seeds { State::Seeding } else { State::Done };
            (i.done, i.total, i.speed) = (size, size, 0);
            i.finished = Some(now());
            i.why = None;
        });
        if !item.quiet {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            tell(cx, item, &name, "Download complete.");
        }
    }

    fn apply(&mut self, cx: &Context, item: &Item, then: Then) {
        match then {
            Then::Nothing => {}
            Then::Fewer(n) => edit(item.id, |i| {
                i.fewer = Some(n);
                i.state = State::Waiting;
            }),
            Then::Later => {
                let (_, tries) = self
                    .later
                    .get(&item.id)
                    .copied()
                    .unwrap_or((Instant::now(), 0));
                let secs = (5u64 << tries.min(4)).min(60);
                self.later.insert(
                    item.id,
                    (Instant::now() + Duration::from_secs(secs), tries + 1),
                );
                edit(item.id, |i| {
                    i.state = State::Offline;
                    i.speed = 0;
                });
                // its server may be the only one that doesn't answer: the others don't wait for it
                line::place(place(item), None);
            }
            Then::Fail(why) => {
                // with something in it, it can be gone on with
                let _ = std::fs::remove_dir(workshop(item));
                edit(item.id, |i| {
                    i.state = State::Failed;
                    i.speed = 0;
                    i.why = Some(why.clone());
                });
                if !item.quiet {
                    tell(cx, item, &format!("{} isn't downloaded", item.name), &why);
                }
            }
        }
    }

    /// Tells the window (event `downloads.changed`) when something changed, and keeps the list now
    /// and then.
    fn tell(&mut self, cx: &Context, wait: Option<Wait>) {
        let (view, quiet, list) = {
            let s = shared();
            let quiet: Vec<(String, u64, u64)> = s
                .list
                .items
                .iter()
                .filter(|i| i.quiet && i.state.active())
                .map(|i| (i.name.clone(), i.done, i.total))
                .collect();
            (view(&s.list, wait), quiet, s.list.clone())
        };
        // what other parts of Ludrift fetch shows as their own work
        for (name, done, total) in quiet {
            cx.emit(Event::new(
                "downloads.progress",
                json!({ "name": name, "done": done.min(total.saturating_sub(1)), "total": total }),
            ));
        }
        if view != self.told {
            cx.emit(Event::new("downloads.changed", view.clone()));
            self.told = view;
        }
        if self
            .saved
            .is_none_or(|t| t.elapsed() > Duration::from_secs(10))
        {
            self.saved = Some(Instant::now());
            let _ = save(&list);
        }
    }
}

/// The list as front ends get it: the newest first, and why it all waits.
pub fn view(list: &List, wait: Option<Wait>) -> Value {
    let items: Vec<&Item> = list.items.iter().rev().filter(|i| !i.quiet).collect();
    let wait = wait.filter(|_| items.iter().any(|i| i.state.active()));
    json!({ "items": items, "waits": wait.map(Wait::text), "wait": wait.map(Wait::key) })
}

/// Changes one download in the list, if it's still there and not the user's to decide meanwhile.
fn edit(id: u64, f: impl FnOnce(&mut Item)) {
    let mut s = shared();
    if let Some(i) = s.list.items.iter_mut().find(|i| i.id == id)
        && i.state != State::Paused
    {
        let before = i.state;
        f(i);
        if i.state != before {
            let _ = save(&s.list);
        }
        CHANGED.notify_all();
    }
}

fn tell(cx: &Context, item: &Item, title: &str, body: &str) {
    cx.emit(
        Notification {
            title: title.into(),
            body: body.into(),
            game: item.game.clone(),
            ..Default::default()
        }
        .event(),
    );
}

fn connections(item: &Item, settings: &Settings) -> u8 {
    let wanted = item.connections.unwrap_or(settings.connections);
    // aria2 takes at most 16 to one server
    item.fewer.map_or(wanted, |f| f.min(wanted)).clamp(1, 16)
}

/// The options for all downloads together.
fn global(s: &Settings) -> [(&'static str, String); 2] {
    [
        // which ones run is the line's to say: what aria2 is given runs
        ("max-concurrent-downloads", "64".into()),
        ("max-overall-download-limit", format!("{}K", s.limit)),
    ]
}

/// How the room for a file is kept: at once where the file system can, else as it grows.
fn allocation(folder: &Path) -> &'static str {
    let near = folder.ancestors().find(|a| a.is_dir());
    match near.and_then(ludrift_core::files::filesystem).as_deref() {
        Some("btrfs" | "ext4" | "xfs" | "bcachefs" | "f2fs") => "falloc",
        _ => "none",
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() {
                DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fetched_file_keeps_the_name_its_progress_is_told_by() {
        let link = || Source::Link {
            url: "https://example.invalid/dwproton-11.0-19-x86_64.tar.xz".into(),
        };
        let mut listed = crate::new_item(link(), "/tmp".into());
        take_name(&mut listed, Some("dwproton-11.0-19-x86_64.tar.xz".into()));
        assert_eq!(listed.name, "dwproton-11.0-19-x86_64.tar.xz");
        let mut fetched = Item {
            name: "dwproton-11.0-19".into(),
            quiet: true,
            ..crate::new_item(link(), "/tmp".into())
        };
        take_name(&mut fetched, Some("dwproton-11.0-19-x86_64.tar.xz".into()));
        assert_eq!(fetched.name, "dwproton-11.0-19");
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let d = tempfile::tempdir().unwrap();
        let free = |n| {
            free_name(d.path(), n)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        };
        assert_eq!(free("game.zip"), "game.zip");
        for n in ["game.zip", "game (2).zip", "x.tar.gz", "noext"] {
            std::fs::write(d.path().join(n), "x").unwrap();
        }
        std::fs::create_dir(d.path().join("Game v1.2")).unwrap();
        assert_eq!(free("game.zip"), "game (3).zip");
        assert_eq!(free("x.tar.gz"), "x (2).tar.gz");
        assert_eq!(free("noext"), "noext (2)");
        assert_eq!(free("Game v1.2"), "Game v1.2 (2)");
    }

    #[test]
    fn base64_as_everyone_writes_it() {
        for (s, b) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64(s.as_bytes()), b);
        }
    }

    #[test]
    fn errors_say_what_to_do() {
        // a server that won't have so many connections
        assert_eq!(
            after_error(22, "The response status is not successful. status=503", 16),
            Then::Fewer(8)
        );
        assert_eq!(after_error(29, "", 2), Then::Fewer(1));
        assert_eq!(after_error(29, "", 1), Then::Later);
        assert_eq!(after_error(6, "Network problem", 16), Then::Later);
        assert_eq!(
            after_error(22, "status=403", 1),
            Then::Fail("The server refused it (403).".into())
        );
        assert!(matches!(after_error(3, "", 16), Then::Fail(_)));
    }

    #[test]
    fn many_connections_stay_only_where_they_help() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        const GB: u64 = 1 << 30;
        // a slow line: a few do as well, and stay
        let mut t = Tuner::new(16, false, t0);
        assert_eq!(t.look(1_000_000, GB, at(1)), None);
        assert_eq!(t.look(10_000_000, GB, at(10)), None);
        assert_eq!(t.look(16_000_000, GB, at(16)), Some(FEW));
        assert_eq!(t.look(17_000_000, GB, at(17)), None);
        assert_eq!(t.look(32_000_000, GB, at(32)), None);
        assert_eq!(t.step, Step::Settled);
        // a server that gives each connection a little: many again
        let mut t = Tuner::new(16, false, t0);
        t.look(1_000_000, GB, at(1));
        assert_eq!(t.look(16_000_000, GB, at(16)), Some(FEW));
        t.look(16_300_000, GB, at(17));
        assert_eq!(t.look(20_000_000, GB, at(32)), Some(16));
        // a fast line, and the user's own number: nothing is tried
        let mut t = Tuner::new(16, false, t0);
        t.look(1, GB, at(1));
        assert_eq!(t.look(300_000_000, GB, at(16)), None);
        assert_eq!(Tuner::new(16, true, t0).step, Step::Settled);
    }
}
