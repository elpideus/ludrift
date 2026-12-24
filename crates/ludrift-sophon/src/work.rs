//! Bringing a game's folder to a version: repair, update, install.
//!
//! New files are put together beside the game, in [`FOLDER`], from the pieces that are on the drive
//! already and those downloaded, each checked against its sum. The game's own files are replaced
//! only when everything is there: stopped at any point, the game is still the old version, and the
//! next time goes on from what there is. On a drive too full for that they're replaced one by one;
//! a mark says so ([`half_changed`]) until the update is through.
//!
//! Only files a list names are ever written, and only files the old version's lists name are
//! deleted: what the game made itself stays.

use crate::lists::{self, Listed, Part, Patch, Piece};
use crate::web::{Trouble, Web};
use crate::{Sum, hdiff, sum, sum_from};
use ludrift_core::files;
use ludrift_core::store::{Progress, STOPPED, Speeds};
use md5::{Digest, Md5};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// In a game's folder: what's being downloaded for it.
pub const FOLDER: &str = ".ludrift-download";
/// In [`FOLDER`]: there while the game's files are being replaced. Holds which version by.
const CHANGING: &str = "changing";
/// Downloads at a time.
pub(crate) const WORKERS: usize = 8;
/// Files read at a time while checking them.
const CHECKERS: usize = 4;
/// How often something is asked for again when nothing came.
const TRIES: u32 = 6;
/// The wait before the second time; it doubles with each.
const AGAIN: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 500 });
/// A list is never bigger than this, packed or not.
const LIST: u64 = 512 << 20;
/// Room left free on the drive.
const SPARE: u64 = 512 << 20;

const HALF: &str = "The game is half updated: finish the update first.";

/// The version that's installed.
#[derive(Clone, Debug, Default)]
pub struct Had {
    pub version: String,
    pub parts: Vec<Part>,
    /// The new version's patches from this one, when there are some.
    pub patches: Vec<Part>,
}

/// What's done to a game's folder.
pub struct Work<'a> {
    pub dir: &'a Path,
    /// The version it's brought to: its lists.
    pub parts: &'a [Part],
    pub web: &'a dyn Web,
    pub progress: &'a Progress<'a>,
}

/// Whether an update that replaces files one by one was stopped halfway: the game can't start until
/// it's finished.
pub fn half_changed(dir: &Path) -> bool {
    dir.join(FOLDER).join(CHANGING).exists()
}

/// Deletes what was downloaded for a game. Not when its files are half changed: what's there is
/// needed to finish.
pub fn discard(dir: &Path) -> Result<(), String> {
    if half_changed(dir) {
        return Err(HALF.into());
    }
    remove(&dir.join(FOLDER))
}

fn remove(folder: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(told(folder, e)),
        _ => Ok(()),
    }
}

fn told(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// How far it is, shared by the workers.
#[derive(Default)]
struct Meter {
    done: AtomicU64,
    total: AtomicU64,
    network: AtomicU64,
    disk: AtomicU64,
    /// Stopped by the user, or something failed: everybody ends.
    halt: AtomicBool,
}

impl Meter {
    fn halted(&self) -> bool {
        self.halt.load(Relaxed)
    }

    fn done(&self, bytes: u64) {
        self.done.fetch_add(bytes, Relaxed);
    }

    /// Bytes that turned out to be no good.
    fn undone(&self, bytes: u64) {
        self.done.fetch_sub(bytes, Relaxed);
    }

    fn more(&self, bytes: u64) {
        self.total.fetch_add(bytes, Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A file to make.
struct Build {
    file: Listed,
    /// The folder on the server its pieces are in.
    folder: Arc<str>,
    /// Made with this patch, and the folder that is in.
    patch: Option<(Patch, Arc<str>)>,
    /// While it's made: the file, and how many of its pieces are left.
    open: Mutex<Option<Arc<Half>>>,
    left: AtomicUsize,
}

/// A file that's being put together.
struct Half {
    file: File,
    /// Some of it was there from the last time.
    begun: bool,
}

/// What a worker does next.
enum Task {
    Piece(usize, usize),
    Patch(usize),
    /// A file without anything in it.
    Empty(usize),
}

/// Pieces that are on the drive already, as far as is known: the file, and where in it.
type Nearby = HashMap<Sum, (Arc<str>, u64)>;

/// What a check found of a file.
enum Found {
    Right,
    /// These of its pieces are.
    Only(Vec<usize>),
}

impl Work<'_> {
    /// Checks every file and downloads what's damaged or missing. Gives the files it mended.
    pub fn repair(&self) -> Result<Vec<String>, String> {
        if half_changed(self.dir) {
            return Err(HALF.into());
        }
        let at = self.at();
        let meter = Meter::default();
        let wanted = self.lists(self.parts, &meter)?;
        let (wrong, nearby) = self.wrong(wanted, &meter)?;
        let names = wrong.iter().map(|(f, _)| f.name.clone()).collect();
        let builds = self.builds(wrong, &nearby, None);
        self.make(&at, builds, &[], &nearby, &meter, Some(&|| Ok(())))?;
        remove(&at)?;
        // empty unless something else waits there
        let _ = fs::remove_dir(self.dir.join(FOLDER));
        Ok(names)
    }

    /// Brings the game from the version `had` (`None`: not known, so every file is looked at) to
    /// this one. `record` notes the new version, once its files are in place.
    pub fn update(
        &self,
        had: Option<&Had>,
        record: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let at = self.at();
        // what was downloaded for a version that isn't the one wanted
        for other in fs::read_dir(self.dir.join(FOLDER)).into_iter().flatten() {
            let other = other.map_err(|e| told(self.dir, e))?.path();
            if other != at && other.is_dir() {
                remove(&other)?;
            }
        }
        self.bring(had, Some(record))?;
        remove(&self.dir.join(FOLDER))
    }

    /// Downloads an update without touching the game: [`Work::update`] then only puts it in place.
    pub fn prepare(&self, had: Option<&Had>) -> Result<(), String> {
        self.bring(had, None)
    }

    /// Installs the game into its folder, which has nothing of it but what a stopped install left.
    pub fn install(&self, record: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
        self.update(Some(&Had::default()), record)
    }

    /// Where this version is put together.
    fn at(&self) -> PathBuf {
        self.dir.join(FOLDER).join(self.id())
    }

    /// A name for this version: the same lists give the same.
    fn id(&self) -> String {
        let mut sums: Vec<_> = self.parts.iter().map(|p| p.sum.as_str()).collect();
        sums.sort_unstable();
        let id = sum(sums.join(" ").as_bytes());
        id[..6].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn bring(
        &self,
        had: Option<&Had>,
        record: Option<&dyn Fn() -> Result<(), String>>,
    ) -> Result<(), String> {
        let at = self.at();
        let meter = Meter::default();
        let mut wanted = self.lists(self.parts, &meter)?;
        // the old version's lists may be gone from the server: then every file is looked at
        let (had, old) = match had.map(|h| (h, self.lists(&h.parts, &meter))) {
            Some((h, Ok(old))) => (Some(h), old),
            Some((_, Err(why))) if self.progress.stopped() => return Err(why),
            Some((_, Err(why))) => {
                eprintln!("ludrift: the files it had aren't known: {why}");
                (None, Vec::new())
            }
            None => (None, Vec::new()),
        };
        let patches = match had {
            Some(h) => self.patches(h, &meter)?,
            None => HashMap::new(),
        };
        let new: HashSet<&str> = wanted.iter().map(|(f, _)| f.name.as_str()).collect();
        let gone: Vec<String> = old
            .iter()
            .filter(|(f, _)| !new.contains(f.name.as_str()))
            .map(|(f, _)| f.name.clone())
            .collect();
        let changing = fs::read_to_string(self.dir.join(FOLDER).join(CHANGING)).ok();
        // files are what the old version's lists say, unless some were replaced by yet another's
        let known = had.is_some() && changing.as_ref().is_none_or(|id| *id == self.id());
        if known {
            let was: HashMap<&str, &Listed> =
                old.iter().map(|(f, _)| (f.name.as_str(), f)).collect();
            wanted.retain(|(f, _)| {
                let same = was.get(f.name.as_str()).is_some_and(|o| o.sum == f.sum);
                !(same && self.size_of(&f.name) == Some(f.size))
            });
        }
        let mut nearby = Nearby::new();
        if !known || changing.is_some() {
            (wanted, nearby) = self.wrong(wanted, &meter)?;
        }
        self.look_nearby(&old, &wanted, &mut nearby);
        let builds = self.builds(wanted, &nearby, Some(&patches));
        self.make(&at, builds, &gone, &nearby, &meter, record)
    }

    /// The size of one of the game's files, when it's there.
    fn size_of(&self, name: &str) -> Option<u64> {
        let m = fs::metadata(self.dir.join(name)).ok()?;
        m.is_file().then_some(m.len())
    }

    /// Pieces the new files share with the old version's.
    fn look_nearby(
        &self,
        old: &[(Listed, Arc<str>)],
        wanted: &[(Listed, Arc<str>)],
        nearby: &mut Nearby,
    ) {
        let needed: HashSet<Sum> = wanted
            .iter()
            .flat_map(|(f, _)| f.pieces.iter().map(|p| p.sum))
            .collect();
        for (f, _) in old {
            let mut pieces = f.pieces.iter().filter(|p| needed.contains(&p.sum));
            let Some(first) = pieces.next() else { continue };
            if self.size_of(&f.name) != Some(f.size) {
                continue;
            }
            let name: Arc<str> = f.name.as_str().into();
            for p in std::iter::once(first).chain(pieces) {
                nearby.entry(p.sum).or_insert((name.clone(), p.at));
            }
        }
    }

    fn builds(
        &self,
        wanted: Vec<(Listed, Arc<str>)>,
        nearby: &Nearby,
        patches: Option<&HashMap<String, (Patch, Arc<str>)>>,
    ) -> Vec<Build> {
        let build = |(file, folder): (Listed, Arc<str>)| {
            // whichever is the smaller download
            let patch = patches
                .and_then(|all| all.get(&file.name))
                .filter(|(p, _)| p.len < to_download(&file, nearby))
                .filter(|(p, _)| match &p.from {
                    Some((name, size)) => self.size_of(name) == Some(*size),
                    None => true,
                })
                .cloned();
            Build {
                left: AtomicUsize::new(file.pieces.len()),
                file,
                folder,
                patch,
                open: Mutex::new(None),
            }
        };
        wanted.into_iter().map(build).collect()
    }

    /// Runs `each` for the numbers up to `jobs`, a few at a time, telling the progress and hearing
    /// that the user stopped it meanwhile. The first error ends it.
    fn crew(
        &self,
        workers: usize,
        jobs: usize,
        meter: &Meter,
        each: &(dyn Fn(usize) -> Result<(), String> + Sync),
    ) -> Result<(), String> {
        let next = AtomicUsize::new(0);
        let working = AtomicUsize::new(workers.min(jobs));
        let failed = Mutex::new(None);
        let main = std::thread::current();
        /// Says that a worker ended, however it did.
        struct Ends<'a>(&'a AtomicUsize, &'a std::thread::Thread);
        impl Drop for Ends<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, std::sync::atomic::Ordering::Release);
                self.1.unpark();
            }
        }
        std::thread::scope(|s| {
            for _ in 0..workers.min(jobs) {
                s.spawn(|| {
                    let _ends = Ends(&working, &main);
                    while !meter.halted() {
                        let job = next.fetch_add(1, Relaxed);
                        if job >= jobs {
                            break;
                        }
                        if let Err(why) = each(job) {
                            lock(&failed).get_or_insert(why);
                            meter.halt.store(true, Relaxed);
                        }
                    }
                });
            }
            let speed = Speed::new(meter);
            while working.load(std::sync::atomic::Ordering::Acquire) > 0 {
                std::thread::park_timeout(Duration::from_millis(100));
                self.tell(meter, &speed);
                if self.progress.stopped() {
                    lock(&failed).get_or_insert(STOPPED.into());
                    meter.halt.store(true, Relaxed);
                }
            }
        });
        match lock(&failed).take() {
            Some(why) => Err(why),
            None if self.progress.stopped() => Err(STOPPED.into()),
            None => Ok(()),
        }
    }

    fn tell(&self, meter: &Meter, speed: &Speed) {
        if let Some(s) = speed.now(meter) {
            self.progress.speeds(s);
        }
        let total = meter.total.load(Relaxed);
        self.progress.at(meter.done.load(Relaxed).min(total), total);
    }

    /// Some lists, unpacked; for each that didn't come, why.
    fn open_lists(
        &self,
        parts: &[Part],
        meter: &Meter,
    ) -> Result<Vec<Result<Vec<u8>, String>>, String> {
        let out: Vec<Mutex<_>> = parts.iter().map(|_| Mutex::new(Ok(Vec::new()))).collect();
        let web = self.web;
        self.crew(WORKERS, parts.len(), meter, &|i| {
            *lock(&out[i]) = list(web, &parts[i], meter);
            Ok(())
        })?;
        let open = |m: Mutex<_>| m.into_inner().unwrap_or_else(PoisonError::into_inner);
        Ok(out.into_iter().map(open).collect())
    }

    /// The files the lists name, each with the folder its pieces are in.
    fn lists(&self, parts: &[Part], meter: &Meter) -> Result<Vec<(Listed, Arc<str>)>, String> {
        let mut out: Vec<(Listed, Arc<str>)> = Vec::new();
        let mut places = HashMap::new();
        for (list, part) in self.open_lists(parts, meter)?.into_iter().zip(parts) {
            let folder: Arc<str> = part.folder.trim_end_matches('/').into();
            for f in lists::files(&list?)? {
                // one that's in two lists: the later one's
                match places.get(&f.name) {
                    Some(i) => out[*i] = (f, folder.clone()),
                    None => {
                        places.insert(f.name.clone(), out.len());
                        out.push((f, folder.clone()));
                    }
                }
            }
        }
        Ok(out)
    }

    /// The patches from a version, by the file they make. Without them it's only more to download.
    fn patches(
        &self,
        had: &Had,
        meter: &Meter,
    ) -> Result<HashMap<String, (Patch, Arc<str>)>, String> {
        let mut out = HashMap::new();
        let all = self.open_lists(&had.patches, meter)?;
        for (list, part) in all.into_iter().zip(&had.patches) {
            let folder: Arc<str> = part.folder.trim_end_matches('/').into();
            match list.and_then(|list| lists::patches(&list, &had.version)) {
                Ok(all) => out.extend(all.into_iter().map(|(n, p)| (n, (p, folder.clone())))),
                Err(why) => eprintln!("ludrift: an update without its patches: {why}"),
            }
        }
        Ok(out)
    }

    /// Checks files, and gives those that aren't right, with the pieces of them that are.
    #[allow(clippy::type_complexity)]
    fn wrong(
        &self,
        files: Vec<(Listed, Arc<str>)>,
        meter: &Meter,
    ) -> Result<(Vec<(Listed, Arc<str>)>, Nearby), String> {
        meter.more(files.iter().map(|(f, _)| f.size).sum());
        let found: Vec<Mutex<Option<Found>>> = files.iter().map(|_| Mutex::default()).collect();
        let dir = self.dir;
        self.crew(CHECKERS, files.len(), meter, &|i| {
            let f = &files[i].0;
            *lock(&found[i]) = Some(check(&dir.join(&f.name), f, meter, true)?);
            Ok(())
        })?;
        let mut nearby = Nearby::new();
        let mut wrong = Vec::new();
        for ((f, folder), found) in files.into_iter().zip(found) {
            if let Some(Found::Only(good)) = lock(&found).take() {
                let name: Arc<str> = f.name.as_str().into();
                for p in good.into_iter().map(|i| &f.pieces[i]) {
                    nearby.entry(p.sum).or_insert((name.clone(), p.at));
                }
                wrong.push((f, folder));
            }
        }
        Ok((wrong, nearby))
    }

    /// Makes the files in `at`, then (with `record`) puts them in the game's folder and deletes the
    /// files that are `gone`.
    fn make(
        &self,
        at: &Path,
        mut builds: Vec<Build>,
        gone: &[String],
        nearby: &Nearby,
        meter: &Meter,
        record: Option<&dyn Fn() -> Result<(), String>>,
    ) -> Result<(), String> {
        let shop = Shop {
            dir: self.dir,
            at,
            web: self.web,
            nearby,
            meter,
            id: self.id(),
            one_by_one: false,
        };
        if !builds.is_empty() {
            fs::create_dir_all(at).map_err(|e| told(at, e))?;
        }
        // files that were finished the last time: known to be on the drive if it ended well
        let ended = at.join("ended");
        let sure = fs::remove_file(&ended).is_ok();
        let whole: Vec<AtomicBool> = builds.iter().map(|_| AtomicBool::new(false)).collect();
        self.crew(CHECKERS, builds.len(), meter, &|i| {
            let f = &builds[i].file;
            let path = shop.made(&f.name);
            let right = fs::metadata(&path).is_ok_and(|m| m.len() == f.size)
                && (sure || matches!(check(&path, f, meter, false)?, Found::Right));
            whole[i].store(right, Relaxed);
            Ok(())
        })?;
        let mut tasks = Vec::new();
        for (i, b) in builds.iter().enumerate() {
            if whole[i].load(Relaxed) {
                continue;
            }
            if let Some((p, _)) = &b.patch {
                meter.more(p.len);
                tasks.push(Task::Patch(i));
            } else if b.file.pieces.is_empty() {
                tasks.push(Task::Empty(i));
            } else {
                meter.more(to_download(&b.file, nearby));
                tasks.extend((0..b.file.pieces.len()).map(|p| Task::Piece(i, p)));
            }
        }
        let missing = builds.iter().zip(&whole).filter(|(_, w)| !w.load(Relaxed));
        let missing: Vec<&Build> = missing.map(|(b, _)| b).collect();
        let shop = Shop {
            one_by_one: self.one_by_one(&missing, record.is_some())?,
            ..shop
        };
        if shop.one_by_one {
            shop.mark()?;
            for (b, w) in builds.iter().zip(&whole) {
                if w.load(Relaxed) {
                    shop.put(&b.file.name)?;
                }
            }
        }
        let made = self.crew(WORKERS, tasks.len(), meter, &|i| match tasks[i] {
            Task::Piece(b, p) => shop.piece_of(&builds[b], p),
            Task::Patch(b) => shop.patched(&builds[b]),
            Task::Empty(b) => shop.empty(&builds[b]),
        });
        if at.exists() {
            files::settle(at)?;
            let _ = fs::write(&ended, "");
        }
        made?;
        let Some(record) = record else {
            return Ok(());
        };
        if builds.is_empty() && gone.is_empty() && !half_changed(self.dir) {
            return record();
        }
        shop.mark()?;
        if !shop.one_by_one {
            for b in builds.drain(..) {
                shop.put(&b.file.name)?;
            }
        }
        for name in gone {
            shop.delete(name)?;
        }
        files::settle(self.dir)?;
        record()?;
        let mark = self.dir.join(FOLDER).join(CHANGING);
        fs::remove_file(&mark).map_err(|e| told(&mark, e))
    }

    /// Whether the files have to be replaced one by one, as there isn't room for the new version of
    /// all of them beside the old. An error when there isn't enough for that either.
    fn one_by_one(&self, missing: &[&Build], replaces: bool) -> Result<bool, String> {
        let Some((free, _)) = files::space(self.dir) else {
            return Ok(false);
        };
        // the biggest patches there can be at a time
        let mut patches: Vec<u64> = missing
            .iter()
            .filter_map(|b| b.patch.as_ref().map(|(p, _)| p.len))
            .collect();
        patches.sort_unstable_by(|a, b| b.cmp(a));
        let patches: u64 = patches.iter().take(WORKERS).sum();
        let begun = |b: &&&Build| allocated(&self.at().join("part").join(&b.file.name));
        let all: u64 = missing.iter().map(|b| b.file.size).sum::<u64>() + patches + SPARE;
        let all = all.saturating_sub(missing.iter().map(|b| begun(&b)).sum());
        if all <= free {
            return Ok(false);
        }
        let mut sizes: Vec<u64> = missing.iter().map(|b| b.file.size).collect();
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        let at_a_time: u64 = sizes.iter().take(WORKERS).sum();
        let grows: u64 = missing
            .iter()
            .map(|b| {
                let was = self.size_of(&b.file.name).unwrap_or(0);
                b.file.size.saturating_sub(was)
            })
            .sum();
        let least = grows + at_a_time + patches + SPARE;
        if replaces && least <= free {
            return Ok(true);
        }
        let needs = if replaces { least.min(all) } else { all };
        let gb = |bytes: u64| bytes as f64 / 1e9;
        Err(format!(
            "Not enough room there: it needs {:.1} GB, {:.1} GB are free.",
            gb(needs),
            gb(free)
        ))
    }
}

/// A list, unpacked.
fn list(web: &dyn Web, part: &Part, meter: &Meter) -> Result<Vec<u8>, String> {
    let right = sum_from(&part.sum).ok_or("The game's list of files has no checksum.")?;
    let mut why = String::new();
    for time in 0..TRIES {
        wait(time, meter)?;
        let mut packed = Vec::new();
        let came = web.bytes(&part.list, 0, LIST, &mut |b| {
            packed.extend(b);
            !meter.halted()
        });
        why = match came {
            Err(Trouble::Gone(why)) => return Err(why),
            Err(Trouble::Now(why)) => why,
            Ok(()) => {
                let mut open = Vec::new();
                let read = zstd::stream::read::Decoder::new(&packed[..])
                    .and_then(|z| z.take(LIST).read_to_end(&mut open));
                if read.is_ok() && sum(&open) == right {
                    return Ok(open);
                }
                "The game's list of files came damaged.".into()
            }
        };
    }
    Err(why)
}

/// What a file really takes on the drive (one that's being put together has holes).
fn allocated(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).map_or(0, |m| m.blocks() * 512)
}

/// How much of a file has to be downloaded as pieces.
fn to_download(f: &Listed, nearby: &Nearby) -> u64 {
    f.pieces
        .iter()
        .filter(|p| !nearby.contains_key(&p.sum))
        .map(|p| p.packed)
        .sum()
}

/// Waits before something is tried once more (`time` 0: the first time, no wait).
fn wait(time: u32, meter: &Meter) -> Result<(), String> {
    let until = Instant::now() + AGAIN * (1 << time.min(5)) / 2;
    while time > 0 && Instant::now() < until && !meter.halted() {
        std::thread::sleep(Duration::from_millis(100).min(until - Instant::now()));
    }
    match meter.halted() {
        true => Err(STOPPED.into()),
        false => Ok(()),
    }
}

/// Reads a file and compares its pieces with what they should be. `told`: what's read counts as
/// progress.
fn check(path: &Path, f: &Listed, meter: &Meter, tells: bool) -> Result<Found, String> {
    let far = |bytes| {
        if tells {
            meter.done(bytes)
        }
    };
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            far(f.size);
            return Ok(Found::Only(Vec::new()));
        }
        Err(e) => return Err(told(path, e)),
    };
    let right_size = file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == f.size);
    let mut good = Vec::new();
    let mut room = Vec::new();
    for (i, p) in f.pieces.iter().enumerate() {
        if meter.halted() {
            return Err(STOPPED.into());
        }
        // what can't be read is damaged too
        if holds(&file, p.at, p, &mut room) {
            good.push(i);
        }
        far(p.size);
    }
    Ok(match right_size && good.len() == f.pieces.len() {
        true => Found::Right,
        false => Found::Only(good),
    })
}

/// Whether a file has a piece at `at`; it's in `room` then.
fn holds(file: &File, at: u64, p: &Piece, room: &mut Vec<u8>) -> bool {
    room.resize(p.size as usize, 0);
    file.read_exact_at(room, at).is_ok() && sum(room) == p.sum
}

/// Where the files are made.
struct Shop<'a> {
    dir: &'a Path,
    at: &'a Path,
    web: &'a dyn Web,
    nearby: &'a Nearby,
    meter: &'a Meter,
    id: String,
    /// Each file goes into the game as soon as it's whole.
    one_by_one: bool,
}

impl Shop<'_> {
    /// Where a file is while it's made, and once it's whole.
    fn part(&self, name: &str) -> PathBuf {
        self.at.join("part").join(name)
    }

    fn made(&self, name: &str) -> PathBuf {
        self.at.join("new").join(name)
    }

    /// Downloads a stretch of a file on the server, going on where it broke off.
    fn fetch(
        &self,
        url: &str,
        at: u64,
        len: u64,
        take: &mut dyn FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let (mut got, mut time) = (0, 0);
        while got < len {
            wait(time, self.meter)?;
            let before = got;
            let mut failed = None;
            let came = self.web.bytes(url, at + got, len - got, &mut |b| {
                self.meter.network.fetch_add(b.len() as u64, Relaxed);
                got += b.len() as u64;
                match take(b) {
                    Ok(()) => !self.meter.halted(),
                    Err(why) => {
                        failed = Some(why);
                        false
                    }
                }
            });
            if let Some(why) = failed {
                return Err(why);
            }
            time = if got > before { 1 } else { time + 1 };
            match came {
                Err(Trouble::Gone(why)) => return Err(why),
                Err(Trouble::Now(why)) if time == TRIES => return Err(why),
                Ok(()) if time == TRIES => return Err("The server sends nothing.".into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Makes one piece of a file, and with its last one the file.
    fn piece_of(&self, b: &Build, piece: usize) -> Result<(), String> {
        let half = self.open(b)?;
        self.piece(b, &half, &b.file.pieces[piece])?;
        drop(half);
        if b.left.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) == 1 {
            self.whole(b)?;
        }
        Ok(())
    }

    fn open(&self, b: &Build) -> Result<Arc<Half>, String> {
        let mut open = lock(&b.open);
        if let Some(half) = &*open {
            return Ok(half.clone());
        }
        let path = self.part(&b.file.name);
        folder_for(&path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| told(&path, e))?;
        let begun = file.metadata().is_ok_and(|m| m.len() > 0);
        file.set_len(b.file.size).map_err(|e| told(&path, e))?;
        let half = Arc::new(Half { file, begun });
        *open = Some(half.clone());
        Ok(half)
    }

    fn piece(&self, b: &Build, half: &Half, p: &Piece) -> Result<(), String> {
        if self.meter.halted() {
            return Err(STOPPED.into());
        }
        let near = self.nearby.get(&p.sum);
        let mut room = Vec::new();
        if half.begun && holds(&half.file, p.at, p, &mut room) {
            if near.is_none() {
                self.meter.done(p.packed);
            }
            return Ok(());
        }
        if let Some((name, at)) = near {
            if File::open(self.dir.join(&**name)).is_ok_and(|f| holds(&f, *at, p, &mut room)) {
                return self.write(b, half, p, &room);
            }
            // it isn't there after all
            self.meter.more(p.packed);
        }
        let open = self.download(b, p)?;
        self.write(b, half, p, &open)
    }

    fn write(&self, b: &Build, half: &Half, p: &Piece, open: &[u8]) -> Result<(), String> {
        half.file
            .write_all_at(open, p.at)
            .map_err(|e| told(&self.dir.join(&b.file.name), e))?;
        self.meter.disk.fetch_add(p.size, Relaxed);
        Ok(())
    }

    /// A piece from the server, unpacked and checked.
    fn download(&self, b: &Build, p: &Piece) -> Result<Vec<u8>, String> {
        let url = format!("{}/{}", b.folder, p.name);
        for time in 0..3 {
            wait(time, self.meter)?;
            let mut packed = Vec::with_capacity(p.packed as usize);
            self.fetch(&url, 0, p.packed, &mut |bytes| {
                packed.extend(bytes);
                self.meter.done(bytes.len() as u64);
                Ok(())
            })?;
            if p.packed_sum.is_none_or(|s| s == sum(&packed))
                && let Ok(open) = zstd::bulk::decompress(&packed, p.size as usize)
                && open.len() as u64 == p.size
                && sum(&open) == p.sum
            {
                return Ok(open);
            }
            self.meter.undone(packed.len() as u64);
        }
        Err(format!(
            "{}: a piece of it keeps coming damaged.",
            b.file.name
        ))
    }

    fn empty(&self, b: &Build) -> Result<(), String> {
        let path = self.part(&b.file.name);
        folder_for(&path)?;
        File::create(&path).map_err(|e| told(&path, e))?;
        self.whole(b)
    }

    /// Makes a file with its patch, or of its pieces when that doesn't work.
    fn patched(&self, b: &Build) -> Result<(), String> {
        let Some((patch, folder)) = &b.patch else {
            return Ok(());
        };
        let kept = self.at.join("patch").join(&b.file.name);
        let made = self.patch(b, patch, folder, &kept);
        if made.is_err() && self.meter.halted() {
            // what came of it stays for the next time
            return Err(STOPPED.into());
        }
        let _ = fs::remove_file(&kept);
        match made {
            Ok(()) => return self.whole(b),
            Err(why) => eprintln!("ludrift: {}: made without its patch: {why}", b.file.name),
        }
        let _ = fs::remove_file(self.part(&b.file.name));
        self.meter.more(to_download(&b.file, self.nearby));
        if b.file.pieces.is_empty() {
            return self.empty(b);
        }
        let half = self.open(b)?;
        for p in &b.file.pieces {
            self.piece(b, &half, p)?;
        }
        drop(half);
        self.whole(b)
    }

    fn patch(&self, b: &Build, patch: &Patch, folder: &str, kept: &Path) -> Result<(), String> {
        folder_for(kept)?;
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(kept)
            .map_err(|e| told(kept, e))?;
        let mut there = file.metadata().map_err(|e| told(kept, e))?.len();
        if there > patch.len {
            file.set_len(0).map_err(|e| told(kept, e))?;
            there = 0;
        }
        self.meter.done(there);
        let url = format!("{folder}/{}", patch.file);
        let left = patch.len - there;
        self.fetch(&url, patch.at + there, left, &mut |bytes| {
            (&file).write_all(bytes).map_err(|e| told(kept, e))?;
            self.meter.done(bytes.len() as u64);
            self.meter.disk.fetch_add(bytes.len() as u64, Relaxed);
            Ok(())
        })?;
        let path = self.part(&b.file.name);
        folder_for(&path)?;
        let mut out = Summed {
            file: File::create(&path).map_err(|e| told(&path, e))?,
            sum: Md5::new(),
            size: 0,
            meter: self.meter,
        };
        let mut start = [0; hdiff::MAGIC.len()];
        let is_patch = file.read_exact_at(&mut start, 0).is_ok() && start == hdiff::MAGIC;
        let made = if is_patch {
            let old = match &patch.from {
                Some((name, _)) => {
                    let old = self.dir.join(name);
                    Some(File::open(&old).map_err(|e| told(&old, e))?)
                }
                None => None,
            };
            let halted = || self.meter.halted();
            hdiff::apply(&file, old.as_ref(), &mut out, &halted).map(|_| ())
        } else if patch.from.is_none() {
            // the new file itself
            let mut whole = File::open(kept).map_err(|e| told(kept, e))?;
            std::io::copy(&mut whole, &mut out).map(|_| ())
        } else {
            Err(std::io::Error::other("it isn't a patch"))
        };
        made.map_err(|e| e.to_string())?;
        if out.size != b.file.size || <Sum>::from(out.sum.finalize()) != b.file.sum {
            return Err("it gives another file than it should".into());
        }
        Ok(())
    }

    /// A file is made: it goes where the whole ones are, or straight into the game.
    fn whole(&self, b: &Build) -> Result<(), String> {
        lock(&b.open).take();
        let (from, to) = (self.part(&b.file.name), self.made(&b.file.name));
        folder_for(&to)?;
        fs::rename(&from, &to).map_err(|e| told(&to, e))?;
        if self.one_by_one {
            // on the drive before the old one goes
            File::open(&to)
                .and_then(|f| f.sync_all())
                .map_err(|e| told(&to, e))?;
            self.put(&b.file.name)?;
        }
        Ok(())
    }

    /// From here on the game's files are neither the old version nor the new one.
    fn mark(&self) -> Result<(), String> {
        let mark = self.dir.join(FOLDER).join(CHANGING);
        folder_for(&mark)?;
        let mut f = File::create(&mark).map_err(|e| told(&mark, e))?;
        f.write_all(self.id.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(|e| told(&mark, e))
    }

    /// Puts a whole file into the game.
    fn put(&self, name: &str) -> Result<(), String> {
        let (from, to) = (self.made(name), self.dir.join(name));
        folder_for(&to)?;
        match fs::rename(&from, &to) {
            // a folder of the game that's really on another drive
            Err(e) if e.kind() == ErrorKind::CrossesDevices => {
                let beside = to.with_file_name(format!(".ludrift-{}", self.id));
                fs::copy(&from, &beside)
                    .and_then(|_| fs::rename(&beside, &to))
                    .and_then(|()| fs::remove_file(&from))
            }
            other => other,
        }
        .map_err(|e| told(&to, e))
    }

    /// Deletes a file the new version doesn't have, and the folders that are empty then.
    fn delete(&self, name: &str) -> Result<(), String> {
        let path = self.dir.join(name);
        match fs::remove_file(&path) {
            Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Err(told(&path, e));
            }
            _ => {}
        }
        let above = path.ancestors().skip(1).take_while(|d| *d != self.dir);
        for folder in above {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// The folder a file goes in.
fn folder_for(path: &Path) -> Result<(), String> {
    let folder = path.parent().unwrap_or(path);
    fs::create_dir_all(folder).map_err(|e| told(folder, e))
}

/// A file that's written from its beginning to its end, and the sum of it.
struct Summed<'a> {
    file: File,
    sum: Md5,
    size: u64,
    meter: &'a Meter,
}

impl Write for Summed<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        self.sum.update(&buf[..n]);
        self.size += n as u64;
        self.meter.disk.fetch_add(n as u64, Relaxed);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// How fast it goes, over the last seconds.
struct Speed {
    since: Cell<Instant>,
    network: Cell<(u64, f64)>,
    disk: Cell<(u64, f64)>,
}

impl Speed {
    fn new(meter: &Meter) -> Speed {
        Speed {
            since: Cell::new(Instant::now()),
            network: Cell::new((meter.network.load(Relaxed), 0.)),
            disk: Cell::new((meter.disk.load(Relaxed), 0.)),
        }
    }

    /// `None`: too soon to say something new.
    fn now(&self, meter: &Meter) -> Option<Speeds> {
        let seconds = self.since.get().elapsed().as_secs_f64();
        if seconds < 0.5 {
            return None;
        }
        self.since.set(Instant::now());
        let of = |was: &Cell<(u64, f64)>, now: u64| {
            let (before, speed) = was.get();
            let fresh = now.saturating_sub(before) as f64 / seconds;
            // the first is taken as it is
            let speed = if speed == 0. {
                fresh
            } else {
                speed * 0.7 + fresh * 0.3
            };
            was.set((now, speed));
            Some(speed as u64)
        };
        Some(Speeds {
            network: of(&self.network, meter.network.load(Relaxed)),
            disk: of(&self.disk, meter.disk.load(Relaxed)),
        })
    }
}

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
