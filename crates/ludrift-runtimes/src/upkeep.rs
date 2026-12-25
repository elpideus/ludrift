//! Keeping a source's builds up to date: its newest build comes, then the older ones that nothing
//! needs go. By hand (`runtimes.update`), and by itself for the sources the user chose
//! (`runtimes.keep-new`): the window's program asks for it a few times a day
//! (`runtimes.update-kept`), and it gives way to games as downloads do.
//!
//! The new build is whole before an old one goes, and [`Rules::keeps`] alone says which may go. When
//! something can't be told (what games name, whether a process uses a build), nothing goes. What
//! stays is looked at again later, and goes once nothing needs it. A build Ludrift didn't get itself
//! is the user's: it always stays.
//!
//! A release that can't be installed here isn't downloaded over and over: it's left alone for a day,
//! and told once.

use crate::{
    FROM, Missed, OneAtATime, Release, Runtime, SOURCES, Source, age, arrived, available, base,
    builds_by, complete, ended, fetch, folder_of, games_of, install_release, installed,
    installed_folder, kind_of, latest, ludrift_steam_root, noted, one_at_a_time, progress,
    remove_unless, runtimes_dir, share, unpack, whole_archive,
};
use ludrift_core::prefs::Prefs;
use ludrift_core::{Context, Event, STOPPED, beside, dirs, files, playing, waiting};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A build that came less than this ago isn't taken away by itself: the user may have fetched it to
/// set a game to it.
const NEW_FOR: Duration = Duration::from_secs(24 * 3600);
/// A build given to something that's about to start stays this long: its process isn't there yet.
const GIVEN_FOR: Duration = Duration::from_secs(5 * 60);
/// A release that was downloaded and couldn't be installed isn't downloaded again by itself for this
/// long.
const LEFT_ALONE: u64 = 24 * 3600;
/// Room that stays free on the drive when a build comes by itself.
const SPARE: u64 = 1 << 30;

/// What updating a source did.
#[derive(Debug, Serialize)]
pub struct Updated {
    pub source: &'static str,
    /// The newest build, now here, by the name it's listed under.
    pub name: String,
    /// It came just now.
    pub fetched: bool,
    /// The source's older builds that went: nothing needed them.
    pub removed: Vec<String>,
    /// The ones that stay, and why.
    pub kept: Vec<Kept>,
    /// Windows games' default build was one of the older ones: it's the new one now.
    pub default_moved: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Kept {
    pub name: String,
    pub why: Why,
    /// The games that name it.
    pub games: Vec<String>,
}

/// Why an older build stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    /// Games name it.
    Games,
    /// It's Windows games' default, by its name.
    Default,
    /// Something runs from it, or a game plays.
    Running,
    /// A Windows folder is being prepared.
    Preparing,
    /// It came less than a day ago.
    New,
    /// What games name can't be read, or the new build isn't whole.
    Unsure,
}

impl Why {
    /// It's over before long.
    fn passes(self) -> bool {
        matches!(self, Why::Running | Why::Preparing)
    }
}

/// What the user's games and preferences name.
struct Named {
    /// The builds games name, with those games.
    games: BTreeMap<String, Vec<String>>,
    /// Windows games' default, as the preferences name it.
    default: Option<String>,
}

/// What decides which of a source's older builds may go.
struct Rules<'a> {
    /// What's named now. None: it can't be told.
    named: &'a dyn Fn() -> Option<Named>,
    /// Nobody asked for it: a build that's new stays.
    by_itself: bool,
    /// Whether something uses a build now.
    in_use: &'a dyn Fn(&Runtime) -> Option<Why>,
}

impl Rules<'_> {
    /// Why `old` stays, now that `newest` is here. None: it may go. `came`: how long ago it was
    /// installed.
    fn keeps(&self, old: &Runtime, newest: &Runtime, came: Option<Duration>) -> Option<Kept> {
        let kept = |why, games| {
            Some(Kept {
                name: old.name.clone(),
                why,
                games,
            })
        };
        if !whole(newest) {
            return kept(Why::Unsure, Vec::new());
        }
        let Some(named) = (self.named)() else {
            return kept(Why::Unsure, Vec::new());
        };
        let games = games_of(&named.games, |n| old.is(n));
        if !games.is_empty() {
            return kept(Why::Games, games);
        }
        if named.default.is_some_and(|d| old.is(&d)) {
            return kept(Why::Default, Vec::new());
        }
        if self.by_itself && came.is_none_or(|c| c < NEW_FOR) {
            return kept(Why::New, Vec::new());
        }
        (self.in_use)(old).and_then(|why| kept(why, Vec::new()))
    }
}

/// Whether a build is complete: Ludrift notes where a build came from once all of it is unpacked.
fn whole(r: &Runtime) -> bool {
    kind_of(&r.path) == Some(r.kind) && r.path.join(FROM).is_file()
}

/// The builds of `newest`'s source it takes the place of: those that came out before it, and only
/// what Ludrift got from there, as it noted in them. One without that note (the user put it there, or
/// a Ludrift from before the first release did) is the user's.
fn older_than<'a>(all: &'a [Runtime], newest: &Runtime) -> Vec<&'a Runtime> {
    all.iter()
        .filter(|r| r.source == "ludrift" && r.removable)
        .filter(|r| r.from.is_some() && r.from == newest.from && r.path != newest.path)
        .filter(|r| noted(&r.path, 0).as_deref() == r.from && latest::older(r, newest))
        .collect()
}

/// What went, what stays, and what couldn't be removed.
#[derive(Debug, Default)]
struct Cleared {
    removed: Vec<String>,
    kept: Vec<Kept>,
    failed: Option<String>,
}

/// Removes those of `older` that the rules let go, now that `newest` is here.
fn clear(
    ludrift: &Path,
    tools: &Path,
    older: &[&Runtime],
    newest: &Runtime,
    rules: &Rules,
) -> Cleared {
    let mut out = Cleared::default();
    let mut on_the_drive = false;
    for old in older {
        let came = age(&old.path.join(FROM));
        if let Some(kept) = rules.keeps(old, newest, came) {
            out.kept.push(kept);
            continue;
        }
        if !on_the_drive {
            // the new build is on the drive before an old one leaves it, should the power go
            if let Err(e) = files::settle(ludrift) {
                out.failed = Some(e);
                break;
            }
            on_the_drive = true;
        }
        // asked once more when nothing new can take it
        let taken = std::cell::RefCell::new(None);
        let wanted = || {
            let kept = rules.keeps(old, newest, came);
            let stays = kept.is_some();
            taken.replace(kept);
            stays
        };
        match remove_unless(ludrift, tools, &folder_of(&old.path), &wanted) {
            Ok(true) => out.removed.push(old.name.clone()),
            Ok(false) => out.kept.extend(taken.take()),
            Err(e) => out.failed = Some(e),
        }
    }
    out
}

/// The builds games name (their settings, their presets, the ways to start them) or their stores ask
/// for. None: some of it couldn't be read.
fn named_by_games(cx: &Context) -> Option<BTreeMap<String, Vec<String>>> {
    let whole = || serde_json::json!({ "whole": true });
    let mut named = builds_by(cx, "settings.builds", whole())?;
    for (build, games) in builds_by(cx, "game.builds", whole())? {
        named.entry(build).or_default().extend(games);
    }
    Some(named)
}

/// What the preferences name as the default build, when they can be read: ones that can't name none,
/// and keep no source up to date.
fn named_default(src: Option<&str>, by_itself: bool) -> Option<Option<String>> {
    let prefs = Prefs::load();
    let read = match by_itself {
        // and it's still wanted
        true => src.is_some_and(|src| prefs.runtimes_kept_new.iter().any(|k| k == src)),
        false => prefs.runtime.is_some() || names_no_default(&ludrift_core::prefs::path()),
    };
    read.then_some(prefs.runtime)
}

/// Whether a preferences file names no default build for certain. A broken one that has a line for
/// it may name one, and so may one that can't be opened.
fn names_no_default(file: &Path) -> bool {
    match std::fs::read_to_string(file) {
        Ok(text) => !text.lines().any(|l| {
            l.split_once('=')
                .is_some_and(|(key, _)| key.trim().trim_matches(['"', '\'']) == "runtime")
        }),
        Err(_) => files::absent(file),
    }
}

/// The folders a build is known by: its own, and as one of Ludrift's Steam's tools.
fn places_of(build: &Runtime) -> Vec<PathBuf> {
    let tool = ludrift_steam_root()
        .join("compatibilitytools.d")
        .join(folder_of(&build.path));
    let real = std::fs::canonicalize(&build.path).ok();
    [build.path.clone(), tool].into_iter().chain(real).collect()
}

/// Removes those of `older` that nothing needs, now that `newest` is here.
fn clear_now(cx: &Context, newest: &Runtime, older: &[&Runtime], by_itself: bool) -> Cleared {
    let (ludrift, tools) = (
        runtimes_dir(),
        ludrift_steam_root().join("compatibilitytools.d"),
    );
    // held meanwhile: no Windows folder is prepared with a build that goes
    let prefixes = Prefs::load().prefixes();
    let preparing = prefixes.join(base::FOLDER);
    let _ = std::fs::create_dir_all(&preparing);
    let turn = files::lock(&preparing.join(".lock"), &|| true)
        .ok()
        .flatten();
    let in_use = |r: &Runtime| {
        if turn.is_none() {
            return Some(Why::Preparing);
        }
        (playing::anyone() || given_lately(&r.path) || running(&places_of(r)))
            .then_some(Why::Running)
    };
    let rules = Rules {
        named: &|| {
            Some(Named {
                default: named_default(newest.from, by_itself)?,
                games: named_by_games(cx)?,
            })
        },
        by_itself,
        in_use: &in_use,
    };
    let out = clear(&ludrift, &tools, older, newest, &rules);
    drop(turn);
    if !out.removed.is_empty() {
        base::tidy(&prefixes);
        cx.emit(Event::new(
            "runtimes.changed",
            serde_json::json!({ "removed": out.removed }),
        ));
    }
    out
}

/// The build in this folder, among those here.
fn at(all: &[Runtime], path: &Path) -> Result<Runtime, String> {
    all.iter()
        .find(|r| r.path == path)
        .cloned()
        .ok_or_else(|| format!("{} isn't a build", path.display()))
}

fn here() -> Vec<Runtime> {
    installed(&Prefs::load().steam_home(), &runtimes_dir())
}

fn newest_release(src: &'static Source) -> Result<Release, String> {
    available(src)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("{} has no releases", src.name))
}

fn folder_here(release: &Release) -> Option<PathBuf> {
    installed_folder(&runtimes_dir(), &release.name, &release.archive)
}

/// Brings a source's newest build because the user said so, then removes its older ones that nothing
/// needs (their prepared prefixes go too). The default build follows when it was one of them.
pub fn update(cx: &Context, src: &'static Source) -> Result<Updated, String> {
    let release = newest_release(src)?;
    let _one = one_at_a_time()?;
    let (path, fetched) = match folder_here(&release) {
        Some(path) => (path, false),
        None => (install_release(cx, &release, true)?.path, true),
    };
    let all = here();
    let newest = at(&all, &path)?;
    let older = older_than(&all, &newest);
    let mut prefs = Prefs::load();
    let default_moved = prefs
        .runtime
        .as_ref()
        .is_some_and(|d| older.iter().any(|r| r.is(d)));
    if default_moved {
        prefs.runtime = Some(newest.name.clone());
        prefs
            .save()
            .map_err(|e| format!("preferences not saved: {e}"))?;
    }
    let done = clear_now(cx, &newest, &older, false);
    match done.failed {
        Some(e) => Err(e),
        None => Ok(Updated {
            source: src.id,
            name: newest.name,
            fetched,
            removed: done.removed,
            kept: done.kept,
            default_moved,
        }),
    }
}

/// What a look at the sources kept up to date did.
#[derive(Debug, Default, Serialize)]
pub struct Look {
    /// The sources whose builds changed.
    pub updated: Vec<Updated>,
    /// Something waits (a game plays, a build is in use) or failed: worth another look before long.
    pub again: bool,
    /// What failed.
    pub problems: Vec<String>,
    /// New builds that can't be installed on this PC. Each is told in one look only.
    pub failed: Vec<Failed>,
}

/// A new build that can't be installed.
#[derive(Debug, Serialize)]
pub struct Failed {
    pub name: String,
    /// The cause, as a sentence.
    pub why: String,
}

/// Whether work nobody waits for has to wait: a game plays or starts, or downloads wait.
fn waits() -> bool {
    playing::anyone() || waiting::now().is_some()
}

/// Brings the newest build of every source the user keeps up to date, and removes the older ones that
/// nothing needs. The default build stays as it's named. A source with no build here isn't brought.
pub fn update_kept(cx: &Context) -> Result<Look, String> {
    let mut look = Look::default();
    let kept = Prefs::load().runtimes_kept_new;
    let sources: Vec<&'static Source> = SOURCES
        .iter()
        .filter(|s| kept.iter().any(|k| k == s.id))
        .collect();
    let dir = dirs::cache().join("runtimes");
    if sources.is_empty() {
        let _ = std::fs::remove_dir_all(dir.join(AHEAD));
        return Ok(look);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // another Ludrift is at it
    let Some(_turn) = files::lock(&dir.join(".updating"), &|| true)? else {
        return Ok(look);
    };
    for src in sources {
        if waits() {
            look.again = true;
            break;
        }
        match update_one(cx, src) {
            Ok(one) => {
                look.again |= one.again;
                look.updated.extend(one.done);
                look.failed.extend(one.failed);
            }
            Err(e) => {
                look.again = true;
                if e != STOPPED {
                    look.problems.push(e);
                }
            }
        }
    }
    Ok(look)
}

/// What a look did about one source.
#[derive(Default)]
struct One {
    /// Its builds changed.
    done: Option<Updated>,
    /// An older build stays for a moment only.
    again: bool,
    /// Its new build can't be installed, which wasn't told yet.
    failed: Option<Failed>,
}

fn update_one(cx: &Context, src: &'static Source) -> Result<One, String> {
    let all = here();
    let Some(now) = latest::here(&all, src.id) else {
        return Ok(One::default());
    };
    let release = newest_release(src)?;
    let mut state = Brought::load();
    // brought before: what was left then is looked at again. A build the user fetched or removed by
    // hand since then is theirs to decide
    let left = state
        .0
        .get(src.id)
        .filter(|b| b.release == release.name)
        .map(|b| b.left.clone());
    let there = folder_here(&release);
    let nothing_new = there.is_none() && (left.is_some() || !newer(&release, now));
    if nothing_new || left.as_ref().is_some_and(Vec::is_empty) {
        return Ok(One::default());
    }
    let fetched = there.is_none();
    let (path, _one) = match there {
        Some(path) => (path, one_at_a_time()?),
        None if state.left_alone(src.id, &release.name, now_secs()) => return Ok(One::default()),
        None => {
            // nothing is downloaded where there's no room: that's looked at each time
            let room = room_for(&release, now).map_err(|why| (Missed::Here(why), false));
            match room.and_then(|()| bring(cx, &release).map_err(|e| (e, true))) {
                Ok(brought) => brought,
                Err((Missed::ForNow(e), _)) => return Err(e),
                Err((Missed::Here(why), downloaded)) => {
                    eprintln!("ludrift: {} isn't installed: {why}", release.name);
                    let news = state.failed(src.id, &release.name, downloaded, now_secs());
                    state.save();
                    let name = release.name;
                    return Ok(One {
                        failed: news.then_some(Failed { name, why }),
                        ..One::default()
                    });
                }
            }
        }
    };
    let all = here();
    let newest = at(&all, &path)?;
    let older: Vec<&Runtime> = older_than(&all, &newest)
        .into_iter()
        .filter(|r| left.as_ref().is_none_or(|l| l.contains(&r.name)))
        .collect();
    let cleared = clear_now(cx, &newest, &older, true);
    if let Some(e) = &cleared.failed {
        eprintln!("ludrift: an older {} stays: {e}", src.name);
    }
    let brought = LastRelease {
        release: release.name,
        left: older
            .iter()
            .map(|r| r.name.clone())
            .filter(|n| !cleared.removed.contains(n))
            .collect(),
        failed: None,
    };
    state.0.insert(src.id.into(), brought);
    state.save();
    let changed = fetched || !cleared.removed.is_empty();
    Ok(One {
        again: cleared.kept.iter().any(|k| k.why.passes()),
        done: changed.then_some(Updated {
            source: src.id,
            name: newest.name,
            fetched,
            removed: cleared.removed,
            kept: cleared.kept,
            default_moved: false,
        }),
        failed: None,
    })
}

/// Whether a release came out after a build that's here: a release its project took back leaves an
/// older one as the newest, which isn't an update.
fn newer(release: &Release, here: &Runtime) -> bool {
    let as_build = Runtime {
        path: Path::new("/").join(&release.archive),
        published: Some(release.published.clone()).filter(|p| !p.is_empty()),
        ..here.clone()
    };
    latest::older(here, &as_build)
}

/// Where archives wait that weren't unpacked yet, in the cache.
const AHEAD: &str = "ahead";

/// An error when the drives haven't room for a release: for its archive, and for what that unpacks
/// to, which is about what the build it comes after takes.
fn room_for(release: &Release, after: &Runtime) -> Result<(), String> {
    let cache = dirs::cache().join("runtimes");
    let builds = runtimes_dir();
    let archive = match complete(release, &whole_archive(release, &cache.join(AHEAD))) {
        true => 0,
        false => release.size_bytes,
    };
    // builds are packed to a third or less
    let unpacked = files::size(&after.path)
        .unwrap_or(0)
        .max(release.size_bytes.saturating_mul(3));
    // (folders of one drive tell the same size, also on btrfs, where each part has its own number)
    let drive = |at: &Path| files::space(at).map(|(_, all)| all);
    if drive(&cache) == drive(&builds) {
        return beside::room_for(&builds, archive.saturating_add(unpacked) + SPARE);
    }
    beside::room_for(&cache, archive + SPARE)?;
    beside::room_for(&builds, unpacked + SPARE)
}

/// Downloads a release and unpacks it, giving way to games. While it downloads, a game that needs a
/// build can have it fetched; the turn is given back with the build.
fn bring(cx: &Context, release: &Release) -> Result<(PathBuf, OneAtATime), Missed> {
    // a folder of its own: a game's start may download the same meanwhile
    let folder = dirs::cache().join("runtimes").join(AHEAD);
    let brought = (|| {
        let archive = fetch(cx, release, &folder, &waits)?;
        let one = one_at_a_time()?;
        if playing::anyone() {
            // the archive stays for the next look
            return Err(Missed::ForNow(STOPPED.into()));
        }
        if let Some(path) = folder_here(release) {
            // brought by hand, or by a game's start, meanwhile
            progress(cx, release, release.size_bytes.max(1));
            return Ok((path, one));
        }
        let unpacked = share::quietly(|| unpack(release, &archive, true, &playing::anyone))
            .unwrap_or_else(|| Err("The archive didn't unpack.".into()))?;
        arrived(cx, release, &unpacked);
        Ok((unpacked.path, one))
    })();
    if brought.is_err() {
        ended(cx, release);
    }
    if !matches!(brought, Err(Missed::ForNow(_))) {
        // nor anything an earlier look left there
        let _ = std::fs::remove_dir_all(&folder);
    }
    brought
}

/// Turns updating a source by itself on or off. Gives whether that changed anything.
pub fn keep_new(prefs: &mut Prefs, source: &str, on: bool) -> bool {
    let kept = &mut prefs.runtimes_kept_new;
    if kept.iter().any(|k| k == source) == on {
        return false;
    }
    if on {
        kept.push(source.to_string());
        // the older builds that came while it was off are looked at too
        let mut state = Brought::load();
        if state.0.remove(source).is_some() {
            state.save();
        }
    } else {
        kept.retain(|k| k != source);
    }
    true
}

/// The release a source was last brought to by itself.
#[derive(Default, Serialize, Deserialize)]
struct LastRelease {
    /// Its name (empty: none was brought yet).
    release: String,
    /// The older builds that stayed then, by their listed names.
    left: Vec<String>,
    /// One that couldn't be installed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<FailedRelease>,
}

#[derive(Serialize, Deserialize)]
struct FailedRelease {
    release: String,
    /// When it was downloaded for nothing (Unix seconds). None: there wasn't room to download it.
    downloaded: Option<u64>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What was brought by itself, by source id: kept between runs.
#[derive(Default)]
struct Brought(BTreeMap<String, LastRelease>);

impl Brought {
    fn file() -> PathBuf {
        dirs::state().join("runtimes-kept-new.json")
    }

    fn load() -> Brought {
        let read = std::fs::read(Self::file()).ok();
        Brought(
            read.and_then(|t| serde_json::from_slice(&t).ok())
                .unwrap_or_default(),
        )
    }

    /// Whether a source's release was downloaded for nothing less than a day before `now`.
    fn left_alone(&self, source: &str, release: &str, now: u64) -> bool {
        let failed = self.0.get(source).and_then(|b| b.failed.as_ref());
        failed
            .filter(|f| f.release == release)
            .and_then(|f| now.checked_sub(f.downloaded?))
            .is_some_and(|ago| ago < LEFT_ALONE)
    }

    /// Notes that a source's release can't be installed. Gives whether that's news to the user: not
    /// the same release again, unless it only lacked room before.
    fn failed(&mut self, source: &str, release: &str, downloaded: bool, now: u64) -> bool {
        let last = self.0.entry(source.into()).or_default();
        let before = last.failed.take().filter(|f| f.release == release);
        let news = match &before {
            None => true,
            Some(f) => downloaded && f.downloaded.is_none(),
        };
        last.failed = Some(FailedRelease {
            release: release.into(),
            downloaded: match downloaded {
                true => Some(now),
                false => before.and_then(|f| f.downloaded),
            },
        });
        news
    }

    /// Written whole, then put in place: a full drive leaves what was there.
    fn save(&self) {
        let file = Self::file();
        let _ = file.parent().map(std::fs::create_dir_all);
        let new = file.with_extension("new");
        let text = serde_json::to_vec(&self.0).unwrap_or_default();
        if std::fs::write(&new, text).is_ok() {
            let _ = std::fs::rename(new, file);
        }
    }
}

/// Where it's noted that a build of Ludrift's was given to something about to start.
fn given_file(build: &Path) -> Option<PathBuf> {
    (build.parent() == Some(runtimes_dir().as_path()))
        .then(|| dirs::cache().join("runtimes/given").join(folder_of(build)))
}

/// A build is given to something that's about to start with it.
pub(crate) fn given(build: &Path) {
    if let Some(file) = given_file(build) {
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, b"");
    }
}

fn given_lately(build: &Path) -> bool {
    given_file(build)
        .and_then(|f| age(&f))
        .is_some_and(|a| a < GIVEN_FOR)
}

/// Why the user can't have a build removed now, in words: a game runs with it, or is about to.
pub(crate) fn in_the_way(build: &Runtime) -> Option<String> {
    let name = &build.name;
    let places = places_of(build);
    let sessions = playing::sessions();
    let on_it: Vec<Vec<u8>> = processes()
        .unwrap_or_default()
        .iter()
        .filter(|p| plays(p, &places))
        .map(|p| environ(p))
        .collect();
    let game = on_it.iter().find_map(|env| {
        let id = var(env, playing::ENV)?;
        let of = |s: &&playing::Session| s.pid.to_string().as_bytes() == id && !s.name.is_empty();
        sessions.iter().find(of)
    });
    if let Some(game) = game {
        return Some(format!("{name} is in use by {}.", game.name));
    }
    let prepared = Prefs::load().prefixes().join(base::FOLDER);
    let prepares = |env: &Vec<u8>| prefixes_of(env).any(|p| p.starts_with(&prepared));
    if on_it.iter().any(prepares) {
        return Some(format!("Ludrift is preparing Windows files with {name}."));
    }
    if !on_it.is_empty() {
        return Some(format!("A game is running on {name}."));
    }
    // its processes aren't there yet
    let starting = |s: &&playing::Session| s.phase == playing::Phase::Starting;
    let game = sessions.iter().find(starting)?;
    given_lately(&build.path).then(|| match game.name.as_str() {
        "" => format!("A game is starting, and may need {name}."),
        game => format!("{game} is starting, and may need {name}."),
    })
}

/// Every process there is, by its folder in `/proc`. None: it can't be told.
fn processes() -> Option<Vec<PathBuf>> {
    let all = std::fs::read_dir("/proc").ok()?.flatten();
    let number = |e: &std::fs::DirEntry| {
        let name = e.file_name();
        name.to_string_lossy().bytes().all(|b| b.is_ascii_digit())
    };
    Some(all.filter(number).map(|e| e.path()).collect())
}

/// Whether a process of the user's runs from one of these folders (a build by its different paths),
/// names one, or runs in a Windows folder last used with it.
fn running(places: &[PathBuf]) -> bool {
    processes().is_none_or(|all| all.iter().any(|p| uses(p, places)))
}

/// Whether a process (its folder in `/proc`) uses one of these folders, if only to look at it.
/// Another user's can't be read, and isn't Ludrift's.
fn uses(process: &Path, places: &[PathBuf]) -> bool {
    let at = std::fs::read_link(process.join("cwd"));
    let command = || std::fs::read(process.join("cmdline")).unwrap_or_default();
    at.is_ok_and(|at| places.iter().any(|p| at.starts_with(p)))
        || names(&command(), places)
        || plays(process, places)
}

/// Whether a process runs from one of these folders or was started for it, or runs in a Windows
/// folder last used with it: a game, not a file manager or a terminal that's open there.
fn plays(process: &Path, places: &[PathBuf]) -> bool {
    let program = std::fs::read_link(process.join("exe"));
    if program.is_ok_and(|at| places.iter().any(|p| at.starts_with(p))) {
        return true;
    }
    let env = environ(process);
    let shells = |v: &[u8]| v.starts_with(b"PWD=") || v.starts_with(b"OLDPWD=");
    let mut vars = env.split(|b| *b == 0).filter(|v| !shells(v));
    if vars.any(|v| names(v, places)) {
        return true;
    }
    prefixes_of(&env).any(|prefix| {
        // Proton notes its own folders there; Steam's prefixes are one folder further in
        [Some(prefix), prefix.parent()]
            .into_iter()
            .flatten()
            .filter_map(|d| std::fs::read(d.join("config_info")).ok())
            .any(|info| names(&info, places))
    })
}

fn environ(process: &Path) -> Vec<u8> {
    std::fs::read(process.join("environ")).unwrap_or_default()
}

/// A variable of a process's environment.
fn var<'a>(env: &'a [u8], name: &str) -> Option<&'a [u8]> {
    env.split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(name.as_bytes())?.strip_prefix(b"="))
}

/// The Windows folder a process runs in, as Wine and as Proton are told it.
fn prefixes_of(env: &[u8]) -> impl Iterator<Item = &Path> {
    use std::os::unix::ffi::OsStrExt as _;
    ["WINEPREFIX", "STEAM_COMPAT_DATA_PATH"]
        .into_iter()
        .filter_map(|name| var(env, name))
        .map(|p| Path::new(std::ffi::OsStr::from_bytes(p)))
}

/// Whether a text names one of these folders, or something in them.
fn names(text: &[u8], places: &[PathBuf]) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    places.iter().any(|p| {
        let p = p.as_os_str().as_bytes();
        text.windows(p.len()).enumerate().any(|(i, w)| {
            // GE-Proton10-2 isn't GE-Proton10-29
            w == p
                && text
                    .get(i + p.len())
                    .is_none_or(|b| !b.is_ascii_alphanumeric() && !b"._+-".contains(b))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::SystemTime;

    const DAY: u64 = 24 * 3600;

    /// Ludrift's Runtimes folder and its Steam's tools, with builds in them.
    struct Place {
        _dir: tempfile::TempDir,
        ludrift: PathBuf,
        tools: PathBuf,
    }

    impl Place {
        fn new() -> Place {
            let dir = tempfile::tempdir().unwrap();
            let ludrift = std::fs::canonicalize(dir.path()).unwrap().join("Runtimes");
            let tools = ludrift.with_file_name("compatibilitytools.d");
            std::fs::create_dir_all(&ludrift).unwrap();
            std::fs::create_dir_all(&tools).unwrap();
            Place {
                _dir: dir,
                ludrift,
                tools,
            }
        }

        /// A build Ludrift brought from GE-Proton some days ago, linked into Steam's tools.
        fn ge(&self, name: &str, days: u64) -> PathBuf {
            let path = self.unnoted(name);
            self.note(name, &format!("ge-proton\n{name}\n"), days);
            std::os::unix::fs::symlink(&path, self.tools.join(name)).unwrap();
            path
        }

        fn unnoted(&self, folder: &str) -> PathBuf {
            let path = self.ludrift.join(folder);
            std::fs::create_dir_all(path.join("files/bin")).unwrap();
            std::fs::write(path.join("proton"), "#!/usr/bin/env python3\n").unwrap();
            path
        }

        fn note(&self, folder: &str, text: &str, days: u64) {
            let file = self.ludrift.join(folder).join(FROM);
            std::fs::write(&file, text).unwrap();
            let then = SystemTime::now() - Duration::from_secs(days * DAY);
            let f = std::fs::File::options().write(true).open(file).unwrap();
            f.set_modified(then).unwrap();
        }

        fn all(&self) -> Vec<Runtime> {
            crate::scan(&self.ludrift, "ludrift", true)
        }

        /// What goes when a build is the newest, and why the others stay.
        fn cleared(&self, newest: &str, rules: &Rules) -> Cleared {
            let all = self.all();
            let newest = all.iter().find(|r| r.name == newest).unwrap();
            let older = older_than(&all, newest);
            let out = clear(&self.ludrift, &self.tools, &older, newest, rules);
            assert_eq!(out.failed, None);
            // what went is gone, and what stays is whole and still in Steam's tools
            for name in &out.removed {
                assert!(!self.ludrift.join(name).exists(), "{name}");
                assert!(self.tools.join(name).symlink_metadata().is_err(), "{name}");
            }
            for kept in &out.kept {
                let r = all.iter().find(|r| r.name == kept.name).unwrap();
                assert!(r.path.join("proton").is_file(), "{}", kept.name);
            }
            let left = std::fs::read_dir(&self.ludrift).unwrap().flatten();
            assert!(
                left.into_iter()
                    .all(|e| !e.file_name().to_string_lossy().starts_with('.'))
            );
            out
        }
    }

    fn named(games: &[(&str, &str)], default: Option<&str>) -> Option<Named> {
        let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (build, game) in games {
            by.entry(build.to_string())
                .or_default()
                .push(game.to_string());
        }
        Some(Named {
            games: by,
            default: default.map(String::from),
        })
    }

    const FREE: &dyn Fn(&Runtime) -> Option<Why> = &|_| None;

    fn why(c: &Cleared) -> Vec<(&str, Why)> {
        c.kept.iter().map(|k| (k.name.as_str(), k.why)).collect()
    }

    #[test]
    fn older_builds_go_and_only_those_of_the_source() {
        let p = Place::new();
        for name in ["GE-Proton9-27", "GE-Proton10-28", "GE-Proton10-29"] {
            p.ge(name, 9);
        }
        // one got by hand that's ahead of the newest release, another source's, one of the user's own
        p.ge("GE-Proton11-1", 9);
        p.unnoted("dwproton-11.0-9");
        p.note("dwproton-11.0-9", "dw-proton\ndwproton-11.0-9\n", 9);
        p.unnoted("GE-Proton8-1");
        let rules = |by_itself| Rules {
            named: &|| named(&[], None),
            by_itself,
            in_use: FREE,
        };
        let out = p.cleared("GE-Proton10-29", &rules(true));
        let mut removed = out.removed;
        removed.sort();
        assert_eq!(removed, ["GE-Proton10-28", "GE-Proton9-27"]);
        assert!(out.kept.is_empty());
        let left: Vec<String> = p.all().into_iter().map(|r| r.name).collect();
        let stay = [
            "dwproton-11.0-9",
            "GE-Proton10-29",
            "GE-Proton11-1",
            "GE-Proton8-1",
        ];
        assert_eq!(left, stay);
        // by hand too, the user's own stays, and isn't told
        let out = p.cleared("GE-Proton11-1", &rules(false));
        assert_eq!(out.removed, ["GE-Proton10-29"]);
        assert!(out.kept.is_empty());
        assert!(p.ludrift.join("GE-Proton8-1/proton").is_file());
    }

    #[test]
    fn a_build_a_game_names_stays() {
        let p = Place::new();
        for name in ["GE-Proton10-1", "GE-Proton10-2", "GE-Proton10-9"] {
            p.ge(name, 9);
        }
        // listed, in a folder, and released under three names
        let folder = p.ge("proton-7", 9);
        p.note("proton-7", "ge-proton\nGE-Proton7-55\n2026-01-01\n", 9);
        let newest = "ge-proton\nGE-Proton10-9\n2026-12-01\n";
        p.note("GE-Proton10-9", newest, 9);
        let shown = "\"compat_tools\"\n{\n\"display_name\" \"GE Seven\"\n}\n";
        std::fs::write(folder.join("compatibilitytool.vdf"), shown).unwrap();
        for name in ["GE Seven", "proton-7", "GE-Proton7-55"] {
            let rules = Rules {
                named: &|| {
                    named(
                        &[
                            (name, "Hidden Game"),
                            ("GE-Proton10-2", "Cuphead"),
                            // another build's name inside its own holds nothing
                            ("GE-Proton10-11", "Hades"),
                            // the source's latest is the newest one
                            ("ge-proton", "Celeste"),
                        ],
                        Some("ge-proton"),
                    )
                },
                by_itself: true,
                in_use: FREE,
            };
            let out = p.cleared("GE-Proton10-9", &rules);
            let games = |n: &str| {
                let kept = out.kept.iter().find(|k| k.name == n).unwrap();
                assert_eq!(kept.why, Why::Games);
                kept.games.clone()
            };
            assert_eq!(games("GE Seven"), ["Hidden Game"], "{name}");
            assert_eq!(games("GE-Proton10-2"), ["Cuphead"]);
            assert_eq!(out.kept.len(), 2);
        }
        assert!(!p.ludrift.join("GE-Proton10-1").exists());
    }

    #[test]
    fn nothing_goes_when_what_games_name_cant_be_told() {
        let p = Place::new();
        p.ge("GE-Proton10-28", 9);
        p.ge("GE-Proton10-29", 9);
        for by_itself in [true, false] {
            let rules = Rules {
                named: &|| None,
                by_itself,
                in_use: FREE,
            };
            let out = p.cleared("GE-Proton10-29", &rules);
            assert_eq!(why(&out), [("GE-Proton10-28", Why::Unsure)]);
        }
    }

    #[test]
    fn a_default_named_exactly_stays() {
        let p = Place::new();
        p.ge("GE-Proton10-28", 9);
        p.ge("GE-Proton10-29", 9);
        let rules = Rules {
            named: &|| named(&[], Some("GE-Proton10-28")),
            by_itself: true,
            in_use: FREE,
        };
        let out = p.cleared("GE-Proton10-29", &rules);
        assert_eq!(why(&out), [("GE-Proton10-28", Why::Default)]);
    }

    #[test]
    fn preferences_that_cant_be_read_may_name_a_default() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("ludrift.toml");
        assert!(names_no_default(&file));
        for (text, none) in [
            (
                "theme = \"dark\"\nruntimes_kept_new = [\"ge-proton\"]\n",
                true,
            ),
            ("runtime = \"GE-Proton10-28\"\ntheme = [", false),
            ("  runtime=\"GE-Proton10-28\"\ntheme = [", false),
            ("\"runtime\" = \"GE-Proton10-28\"\ntheme = [", false),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(names_no_default(&file), none, "{text}");
        }
        // there, but not text
        std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
        assert!(!names_no_default(&file));
        // on a drive that isn't mounted
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(d.path().join("drive/ludrift.toml"), &file).unwrap();
        assert!(!names_no_default(&file));
    }

    #[test]
    fn a_release_that_cant_be_installed_is_told_once_and_waits_a_day() {
        let mut state = Brought::default();
        let (ge, name) = ("ge-proton", "GE-Proton10-29");
        // (what it was brought to before stays known)
        let before = r#"{"ge-proton":{"release":"GE-Proton10-28","left":["GE-Proton10-27"]}}"#;
        state.0 = serde_json::from_str(before).unwrap();
        let note = |state: &mut Brought, downloaded| state.failed(ge, name, downloaded, 1_000_000);
        assert!(!state.left_alone(ge, name, 1_000_000));
        // no room: told once, and looked at again each time
        assert!(note(&mut state, false));
        assert!(!note(&mut state, false));
        assert!(!state.left_alone(ge, name, 1_000_000));
        // downloaded for nothing: that's another cause
        assert!(note(&mut state, true));
        assert!(!note(&mut state, true) && !note(&mut state, false));
        let day = 1_000_000 + LEFT_ALONE;
        assert!(state.left_alone(ge, name, day - 1));
        assert!(!state.left_alone(ge, name, day));
        // a clock put back doesn't hold it for longer
        assert!(!state.left_alone(ge, name, 999_999));
        // the next release has its own chance
        assert!(!state.left_alone(ge, "GE-Proton10-30", day - 1));
        assert_eq!(state.0[ge].left, ["GE-Proton10-27"]);
    }

    #[test]
    fn a_build_that_just_came_stays_until_the_user_had_a_day() {
        let p = Place::new();
        p.ge("GE-Proton10-28", 0);
        p.ge("GE-Proton10-29", 0);
        let rules = |by_itself| Rules {
            named: &|| named(&[], None),
            by_itself,
            in_use: FREE,
        };
        let out = p.cleared("GE-Proton10-29", &rules(true));
        assert_eq!(why(&out), [("GE-Proton10-28", Why::New)]);
        // asked for, it goes
        let out = p.cleared("GE-Proton10-29", &rules(false));
        assert_eq!(out.removed, ["GE-Proton10-28"]);
    }

    #[test]
    fn a_build_in_use_stays_also_when_its_taken_at_the_last_moment() {
        let p = Place::new();
        p.ge("GE-Proton10-28", 9);
        p.ge("GE-Proton10-29", 9);
        let used = |at: usize, why: Why| {
            let asked = Cell::new(0);
            let in_use = |_: &Runtime| {
                asked.set(asked.get() + 1);
                (asked.get() >= at).then_some(why)
            };
            let rules = Rules {
                named: &|| named(&[], None),
                by_itself: true,
                in_use: &in_use,
            };
            p.cleared("GE-Proton10-29", &rules)
        };
        for at in [1, 2] {
            for reason in [Why::Running, Why::Preparing] {
                assert_eq!(why(&used(at, reason)), [("GE-Proton10-28", reason)]);
            }
        }
        // a game is set to it while the drive catches up
        let asked = Cell::new(0);
        let named = || {
            asked.set(asked.get() + 1);
            named(&[("GE-Proton10-28", "Hades")][..asked.get() - 1], None)
        };
        let rules = Rules {
            named: &named,
            by_itself: true,
            in_use: FREE,
        };
        let out = p.cleared("GE-Proton10-29", &rules);
        assert_eq!(why(&out), [("GE-Proton10-28", Why::Games)]);
        assert!(p.tools.join("GE-Proton10-28/proton").is_file());
    }

    #[test]
    fn nothing_goes_for_a_new_build_that_isnt_whole() {
        let p = Place::new();
        p.ge("GE-Proton10-28", 9);
        let new = p.ge("GE-Proton10-29", 0);
        let rules = Rules {
            named: &|| named(&[], None),
            by_itself: false,
            in_use: FREE,
        };
        // no note of Ludrift's: nobody can say all of it was unpacked
        std::fs::remove_file(new.join(FROM)).unwrap();
        let out = p.cleared("GE-Proton10-29", &rules);
        assert_eq!(why(&out), [("GE-Proton10-28", Why::Unsure)]);
        // its program went missing since it was listed
        p.note("GE-Proton10-29", "ge-proton\nGE-Proton10-29\n", 0);
        let all = p.all();
        std::fs::remove_file(new.join("proton")).unwrap();
        let out = clear(&p.ludrift, &p.tools, &[&all[0]], &all[1], &rules);
        assert_eq!(why(&out), [("GE-Proton10-28", Why::Unsure)]);
        assert!(p.ludrift.join("GE-Proton10-28").exists());
    }

    #[test]
    fn a_process_that_uses_a_build_is_seen() {
        let p = Place::new();
        let build = p.ge("GE-Proton10-2", 9);
        let other = p.ge("GE-Proton10-29", 9);
        let prefix = p.ludrift.with_file_name("Hades");
        std::fs::create_dir_all(prefix.join("pfx")).unwrap();
        let info = format!("GE-Proton10-2\n{}/files/share/fonts/\n", build.display());
        std::fs::write(prefix.join("config_info"), info).unwrap();
        // whether the last one plays, more than being there
        let played = Cell::new(false);
        let sees = |c: &mut std::process::Command| {
            let mut child = c.spawn().unwrap();
            // what it was started with shows a moment later: until then it has this one's, then none,
            // or can't be read
            let process = PathBuf::from(format!("/proc/{}", child.id()));
            let read = |what: &str| std::fs::read(process.join(what)).unwrap_or_default();
            let own = std::fs::read("/proc/self/cmdline").unwrap();
            while read("cmdline") == own || read("environ").is_empty() {
                std::thread::yield_now();
            }
            let seen = |b: &Path| uses(&process, &[b.into()]);
            let seen = (seen(&build), seen(&other));
            played.set(plays(&process, std::slice::from_ref(&build)));
            child.kill().unwrap();
            child.wait().unwrap();
            seen
        };
        let sleep = || {
            let mut c = std::process::Command::new("sleep");
            c.arg("30");
            c
        };
        assert_eq!(sees(&mut sleep()), (false, false));
        // a terminal open there, a file manager that shows it
        let mut shell = sleep();
        shell.current_dir(build.join("files")).env("PWD", &build);
        assert_eq!(sees(&mut shell), (true, false));
        assert!(!played.get());
        let mut shows = std::process::Command::new("sh");
        shows.args(["-c", "read _"]).arg(&build);
        assert_eq!(
            sees(shows.stdin(std::process::Stdio::piped())),
            (true, false)
        );
        assert!(!played.get());
        assert_eq!(sees(sleep().env("PROTONPATH", &build)), (true, false));
        assert!(played.get());
        assert_eq!(sees(sleep().env("WINEPREFIX", &prefix)), (true, false));
        assert!(played.get());
        let steams = prefix.join("pfx");
        assert_eq!(sees(sleep().env("WINEPREFIX", steams)), (true, false));
        // its own program
        let program = build.join("files/bin/wineserver");
        // copied by another program: one this one wrote can't start while a test beside this holds it
        let mut copy = std::process::Command::new("cp");
        assert!(
            copy.arg("/usr/bin/sleep")
                .arg(&program)
                .status()
                .unwrap()
                .success()
        );
        let mut c = std::process::Command::new(&program);
        assert_eq!(sees(c.arg("30")), (true, false));
        assert!(played.get());
        // GE-Proton10-2 isn't GE-Proton10-29
        assert!(!names(
            other.to_str().unwrap().as_bytes(),
            std::slice::from_ref(&build)
        ));
        assert!(names(b"/x/GE-Proton10-2\0", &["/x/GE-Proton10-2".into()]));
        assert!(!names(b"/x/GE-Proton10-2.1", &["/x/GE-Proton10-2".into()]));
    }

    #[test]
    fn a_release_that_was_taken_back_isnt_an_update() {
        let p = Place::new();
        p.ge("GE-Proton10-29", 9);
        let here = p.all().remove(0);
        let release = |name: &str| Release {
            source: "ge-proton",
            name: name.into(),
            kind: crate::Kind::Proton,
            published: "2026-12-24".into(),
            size_bytes: 1,
            url: String::new(),
            page: String::new(),
            installed: false,
            folder: None,
            archive: format!("{name}-x86_64"),
        };
        assert!(newer(&release("GE-Proton10-30"), &here));
        assert!(!newer(&release("GE-Proton10-28"), &here));
        let dated = Runtime {
            published: Some("2026-12-25".into()),
            ..here
        };
        assert!(!newer(&release("GE-Proton10-30"), &dated));
    }
}
