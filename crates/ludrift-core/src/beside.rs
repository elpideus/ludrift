//! Another version of a game, built beside the one that's there, then put in its place at once.
//!
//! The game's own folder is never half one version and half another: the new one is made whole in
//! `<the folder it's in>/.ludrift-versions/<game>/next`, and the two folders change places in one
//! step. Until then the game is as it was, whatever goes wrong; and a computer that goes off in the
//! middle leaves a note of what was about to happen ([`Beside::mend`]). The version it replaced is
//! deleted, or kept there under a name of its own.
//!
//! What the player and the game wrote themselves (saves, settings, mods) goes along: a store's tool
//! and the caller here say which files those are ([`Mine`]).

use crate::files;
use crate::store::{Progress, STOPPED};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where versions are kept, in the folder the game's own is in. (A name of its own there: a store
/// that looks through its games' folders finds no second copy of the game.)
const ROOM: &str = ".ludrift-versions";
/// A version's files, in its place.
const FILES: &str = "files";

/// Whether a file of the game's folder is the player's, not the store's: its path there, and when it
/// was written last (nanoseconds since 1970). When a new version doesn't have the file at all, also
/// when it was put there.
pub type Mine<'a> = &'a dyn Fn(&Path, u128) -> bool;

/// A game's folder, and the place beside it for its other versions.
pub struct Beside {
    game: PathBuf,
    room: PathBuf,
}

/// What a folder being built is for, and since when.
#[derive(Serialize, Deserialize)]
struct Note {
    what: String,
    since: u128,
    /// The kept version these files are, moved here: it goes back when nothing comes of it.
    #[serde(default)]
    from: Option<PathBuf>,
}

/// What a change of places is about to do, for when it's cut off.
#[derive(Serialize, Deserialize)]
struct Journal {
    /// The new version's folder, by its number on the drive: it says which of the two is where.
    new: u64,
    /// The name the old version is kept under.
    keep: Option<String>,
    /// What is to be written down once the new one is in place.
    then: Value,
}

fn told(p: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", p.display())
}

/// Now, as a file's times are counted.
pub fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

fn number(folder: &Path) -> Option<u64> {
    fs::symlink_metadata(folder)
        .ok()
        .filter(|m| m.is_dir())
        .map(|m| m.ino())
}

/// A plain name for a folder.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "next"
        && name != "old"
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Beside {
    /// The place beside a game's folder. Its links are followed first: the folders that change places
    /// are the real ones.
    pub fn of(game: &Path) -> Result<Beside, String> {
        let real = match fs::canonicalize(game) {
            Ok(p) => p,
            // gone for a moment, when a change of places was cut off
            Err(e) => {
                let (parent, name) = game
                    .parent()
                    .zip(game.file_name())
                    .ok_or_else(|| told(game, e))?;
                fs::canonicalize(parent)
                    .map_err(|e| told(parent, e))?
                    .join(name)
            }
        };
        let (parent, name) = real
            .parent()
            .zip(real.file_name())
            .ok_or("The game has no folder of its own.")?;
        let room = parent.join(ROOM).join(name);
        for p in [&parent.join(ROOM), &room] {
            if fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()) {
                return Err(format!("{} isn't a folder.", p.display()));
            }
        }
        Ok(Beside { game: real, room })
    }

    /// The game's folder itself.
    pub fn game(&self) -> &Path {
        &self.game
    }

    /// Where the new version is built.
    pub fn next(&self) -> PathBuf {
        self.place("next").join(FILES)
    }

    fn place(&self, name: &str) -> PathBuf {
        self.room.join(name)
    }

    fn old(&self) -> PathBuf {
        self.room.join("old")
    }

    /// Whether a new version was begun for this before, and can go on.
    pub fn begun(&self, what: &str) -> bool {
        self.note().is_some_and(|n| n.what == what) && self.next().is_dir()
    }

    fn note(&self) -> Option<Note> {
        serde_json::from_str(&fs::read_to_string(self.place("next").join("note.json")).ok()?).ok()
    }

    /// An empty place for a new version; one begun for something else goes.
    pub fn empty(&self) -> Result<PathBuf, String> {
        let place = self.place("next");
        self.put_back();
        if place.exists() {
            fs::remove_dir_all(&place).map_err(|e| told(&place, e))?;
        }
        fs::create_dir_all(&place).map_err(|e| told(&place, e))?;
        Ok(self.next())
    }

    /// What was put in the empty place is whole: it's for `what`, and as the game was at `since`.
    pub fn mark(&self, what: &str, since: u128) -> Result<(), String> {
        self.mark_from(what, since, None)
    }

    fn mark_from(&self, what: &str, since: u128, from: Option<PathBuf>) -> Result<(), String> {
        let note = Note {
            what: what.into(),
            since,
            from,
        };
        write(&self.place("next").join("note.json"), &note)
    }

    /// A copy of the game to make the new version from, for a store's tool that changes a folder in
    /// place. One begun for the same stays as it is, with what was downloaded.
    pub fn copy(&self, what: &str, progress: &Progress) -> Result<PathBuf, String> {
        if self.begun(what) {
            return Ok(self.next());
        }
        if !files::shares_blocks(&self.game) {
            room_for(&self.game, files::size(&self.game)?)?;
        }
        let since = now();
        let next = self.empty()?;
        let stopped = |_: &Path| progress.stopped();
        files::clone_folder(&self.game, &next, &stopped)?;
        if progress.stopped() {
            self.drop_next();
            return Err(STOPPED.into());
        }
        self.mark(what, since)?;
        Ok(next)
    }

    /// When what is being built was begun: the store's files in the game are older than that.
    pub fn since(&self) -> u128 {
        self.note().map_or_else(now, |n| n.since)
    }

    /// A kept version that was moved here goes back to its place.
    fn put_back(&self) {
        if let Some(from) = self.note().and_then(|n| n.from)
            && ours(&from)
            && !from.join(FILES).exists()
        {
            let _ = fs::rename(self.next(), from.join(FILES));
        }
    }

    /// Gives the new version up. The game is as it was.
    pub fn drop_next(&self) {
        self.put_back();
        let _ = fs::remove_dir_all(self.place("next"));
        self.tidy();
    }

    /// What a version that was begun takes, in bytes. `None`: there's none.
    pub fn left(&self) -> Option<u64> {
        let next = self.next();
        next.is_dir().then(|| own_bytes(&next, &self.game))
    }

    /// Removes the place when nothing is in it.
    fn tidy(&self) {
        let _ = fs::remove_dir(&self.room);
        if let Some(all) = self.room.parent() {
            let _ = fs::remove_dir(all);
        }
    }

    /// Where a version kept under this name is.
    pub fn kept(&self, name: &str) -> PathBuf {
        self.place(name)
    }

    /// A free name for a version put aside now.
    pub fn new_name(&self) -> String {
        let now = format!("v{}", now() / 1_000_000_000);
        (2..)
            .map(|n| format!("{now}-{n}"))
            .find(|n| !self.place(n).exists())
            .filter(|_| self.place(&now).exists())
            .unwrap_or(now)
    }

    /// Makes a kept version the new one. Where copies share what's the same it's copied, so the kept
    /// one is there until the caller lets go of it; else it moves, and goes back when nothing comes
    /// of it. It may be on another drive (the game was moved since): then it's copied too.
    pub fn take_kept(&self, kept: &Path, what: &str) -> Result<(), String> {
        let files = kept.join(FILES);
        if !ours(kept) || !files.is_dir() {
            return Err("That version isn't there any more.".into());
        }
        if self.begun(what) {
            return Ok(());
        }
        let since = now();
        let near = same_drive(&files, &self.game);
        if near && !files::shares_blocks(&self.game) {
            let next = self.empty()?;
            // noted first: cut off here, it's known where it belongs
            self.mark_from(what, since, Some(kept.to_path_buf()))?;
            return fs::rename(&files, &next).map_err(|e| told(&files, e));
        }
        if !near {
            room_for(&self.game, files::size(&files)?)?;
        }
        let next = self.empty()?;
        files::clone_folder(&files, &next, &|_| false)?;
        self.mark(what, since)
    }

    /// The bytes only the version that's there now has: what keeping it takes on a drive where copies
    /// share what's the same (elsewhere it takes all of it).
    pub fn own_bytes(&self) -> u64 {
        own_bytes(&self.game, &self.next())
    }

    /// A store's own program changed the game in place, and [`Beside::copy`] is how it was before:
    /// that one is kept under this name. Gives what it takes, in bytes.
    pub fn keep_copy(&self, name: &str) -> Result<u64, String> {
        let (from, to) = (self.place("next"), self.place(name));
        if !plain(name) || to.exists() {
            return Err("That name is taken.".into());
        }
        let bytes = own_bytes(&self.next(), &self.game);
        only_files(&from);
        fs::rename(&from, &to).map_err(|e| told(&from, e))?;
        Ok(bytes)
    }

    /// Puts the new version in the game's place. The old one is kept under the name `keep`, or
    /// deleted. `mine` says which of the game's files are the player's: they come along.
    ///
    /// `record` writes down what's there now, from `then`. When it can't, the old version goes back.
    pub fn swap(
        &self,
        keep: Option<&str>,
        mine: Mine,
        then: Value,
        record: &dyn Fn(Value) -> Result<(), String>,
    ) -> Result<(), String> {
        if keep.is_some_and(|k| !plain(k) || self.place(k).exists()) {
            return Err("That name is taken.".into());
        }
        let next = self.next();
        bring(&self.game, &next, mine)?;
        files::settle(&next)?;
        let journal = Journal {
            new: number(&next).ok_or("The new version isn't there.")?,
            keep: keep.map(str::to_string),
            then,
        };
        let file = self.journal_file();
        write(&file, &journal)?;
        let trade = || exchange(&self.game, &next, &self.old());
        if let Err(e) = trade() {
            let _ = fs::remove_file(&file);
            return Err(e);
        }
        if let Err(e) = record(journal.then.clone()) {
            trade()?;
            let _ = fs::remove_file(&file);
            return Err(e);
        }
        self.finish(&journal);
        Ok(())
    }

    fn journal_file(&self) -> PathBuf {
        self.room.join("swap.json")
    }

    /// The old version, now where the new one was built, gets its name or goes.
    fn finish(&self, j: &Journal) {
        let place = self.place("next");
        only_files(&place);
        let done = match &j.keep {
            Some(name) => fs::rename(&place, self.place(name)),
            None => fs::remove_dir_all(&place),
        };
        if let Err(e) = done {
            eprintln!("ludrift: {}: {e}", place.display());
        }
        let _ = fs::remove_file(self.journal_file());
        self.tidy();
    }

    /// Ends what a computer that went off cut in two: either the old version is there and nothing
    /// happened, or the new one is, and `record` writes it down.
    pub fn mend(&self, record: &dyn Fn(Value) -> Result<(), String>) -> Result<(), String> {
        let Some(j) = fs::read_to_string(self.journal_file())
            .ok()
            .and_then(|t| serde_json::from_str::<Journal>(&t).ok())
        else {
            return Ok(());
        };
        let old = self.old();
        let put = |from: &Path, to: &Path| fs::rename(from, to).map_err(|e| told(from, e));
        if number(&self.game) == Some(j.new) {
            if old.exists() {
                put(&old, &self.next())?;
            }
            record(j.then.clone())?;
            self.finish(&j);
            return Ok(());
        }
        if !self.game.exists() && old.exists() {
            put(&old, &self.game)?;
        }
        let _ = fs::remove_file(self.journal_file());
        Ok(())
    }

    /// Everything beside the game goes: it was uninstalled.
    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.room);
        self.tidy();
    }
}

/// Of the place a version was built in, only its files stay: the note, and what a store's tool kept
/// beside them, go.
fn only_files(place: &Path) {
    for e in fs::read_dir(place).into_iter().flatten().flatten() {
        if e.file_name() == FILES {
            continue;
        }
        let _ = match e.file_type() {
            Ok(t) if t.is_dir() => fs::remove_dir_all(e.path()),
            _ => fs::remove_file(e.path()),
        };
    }
}

/// Deletes a kept version. Only ever a folder made here.
pub fn delete_kept(kept: &Path) -> Result<(), String> {
    if !kept.exists() {
        return Ok(());
    }
    if !ours(kept) {
        return Err(format!("{} isn't a version Ludrift kept.", kept.display()));
    }
    fs::remove_dir_all(kept).map_err(|e| told(kept, e))?;
    for up in kept.ancestors().skip(1).take(2) {
        let _ = fs::remove_dir(up);
    }
    Ok(())
}

/// Whether this is the place of a kept version: `…/.ludrift-versions/<game>/<name>`, no link.
fn ours(kept: &Path) -> bool {
    let name = |p: Option<&Path>| p.and_then(Path::file_name).map(|n| n.to_owned());
    name(Some(kept)).is_some_and(|n| plain(&n.to_string_lossy()))
        && name(kept.ancestors().nth(2)).is_some_and(|n| n == ROOM)
        && !kept.components().any(|c| c == Component::ParentDir)
        && kept
            .ancestors()
            .take(3)
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
}

/// The bytes of a folder's files another one doesn't have alike (all, where copies share nothing).
fn own_bytes(of: &Path, other: &Path) -> u64 {
    if !files::shares_blocks(of) {
        return files::size(of).unwrap_or(0);
    }
    let mut own = 0;
    let _ = each(of, Path::new(""), &mut |at, m| {
        let same = fs::symlink_metadata(other.join(at)).is_ok_and(|n| {
            n.len() == m.len() && (n.mtime(), n.mtime_nsec()) == (m.mtime(), m.mtime_nsec())
        });
        own += if same { 0 } else { m.len() };
        Ok(())
    });
    own
}

fn same_drive(a: &Path, b: &Path) -> bool {
    let of = |p: &Path| fs::metadata(p).ok().map(|m| m.dev());
    of(a) == of(b)
}

/// An error when a drive hasn't room for so many bytes more.
pub fn room_for(folder: &Path, bytes: u64) -> Result<(), String> {
    let need = bytes + bytes / 50 + (64 << 20);
    match files::space(folder) {
        Some((free, _)) if free < need => Err(format!(
            "Not enough room: it needs {:.1} GB, {:.1} GB are free.",
            need as f64 / 1e9,
            free as f64 / 1e9
        )),
        _ => Ok(()),
    }
}

/// Writes a small file, whole or not at all, and on the drive before it's counted on.
fn write(file: &Path, what: &impl Serialize) -> Result<(), String> {
    use std::io::Write as _;
    let tmp = file.with_extension("tmp");
    let text = serde_json::to_vec(what).map_err(|e| e.to_string())?;
    fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(&text).and_then(|()| f.sync_all()))
        .and_then(|()| fs::rename(&tmp, file))
        .map_err(|e| told(file, e))
}

/// Goes through a folder's files and links (never into a linked folder).
fn each(
    root: &Path,
    at: &Path,
    f: &mut dyn FnMut(&Path, &fs::Metadata) -> Result<(), String>,
) -> Result<(), String> {
    let dir = root.join(at);
    for e in fs::read_dir(&dir).map_err(|e| told(&dir, e))? {
        let at = at.join(e.map_err(|e| told(&dir, e))?.file_name());
        let path = root.join(&at);
        let m = fs::symlink_metadata(&path).map_err(|e| told(&path, e))?;
        if m.is_dir() {
            each(root, &at, f)?;
        } else if m.is_file() || m.is_symlink() {
            f(&at, &m)?;
        }
    }
    Ok(())
}

fn nanos(seconds: i64, more: i64) -> u128 {
    u128::try_from(seconds).unwrap_or(0) * 1_000_000_000 + u128::try_from(more).unwrap_or(0)
}

/// Copies the player's files of the game into the new version, over what it has there.
fn bring(game: &Path, next: &Path, mine: Mine) -> Result<(), String> {
    each(game, Path::new(""), &mut |at, m| {
        let to = files::find(next, &at.to_string_lossy()).unwrap_or_else(|| next.join(at));
        let there = fs::symlink_metadata(&to).ok();
        let written = nanos(m.mtime(), m.mtime_nsec());
        let when = match there {
            Some(_) => written,
            // moved in from elsewhere, it keeps the time it was written
            None => written.max(nanos(m.ctime(), m.ctime_nsec())),
        };
        if !mine(at, when) {
            return Ok(());
        }
        if there.as_ref().is_some_and(fs::Metadata::is_dir) {
            return Err(format!(
                "{} is a folder in the other version.",
                at.display()
            ));
        }
        if let Some(parent) = to.parent().and_then(|p| p.strip_prefix(next).ok()) {
            folder_in(next, parent)?;
        }
        if there.is_some() {
            fs::remove_file(&to).map_err(|e| told(&to, e))?;
        }
        let from = game.join(at);
        if m.is_symlink() {
            fs::read_link(&from).and_then(|t| std::os::unix::fs::symlink(t, &to))
        } else {
            files::clone_file(&from, &to)
        }
        .map_err(|e| told(&to, e))
    })
}

/// Makes a folder in `root`, and the ones it's in. Nothing is made through a link: it could lead
/// out of the game.
pub fn folder_in(root: &Path, at: &Path) -> Result<PathBuf, String> {
    let mut path = root.to_path_buf();
    for c in at.components() {
        match c {
            Component::Normal(name) => path.push(name),
            Component::CurDir => continue,
            _ => return Err(format!("{} leads out of the game's folder.", at.display())),
        }
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(format!("{} isn't a folder.", path.display())),
            Err(_) => fs::create_dir(&path).map_err(|e| told(&path, e))?,
        }
    }
    Ok(path)
}

/// Two folders change places in one step; `by`: a free name for a drive that can't.
fn exchange(a: &Path, b: &Path, by: &Path) -> Result<(), String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| "a bad path".to_string());
    let (from, to) = (c(a)?, c(b)?);
    // SAFETY: both paths are C strings that outlive the call
    let done = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP) => one_by_one(a, b, by),
        _ => Err(told(a, e)),
    }
}

/// The same in three steps; one that fails is taken back.
fn one_by_one(a: &Path, b: &Path, by: &Path) -> Result<(), String> {
    let put = |from: &Path, to: &Path| fs::rename(from, to).map_err(|e| told(from, e));
    if by.exists() {
        return Err(format!("{} is in the way.", by.display()));
    }
    put(a, by)?;
    if let Err(e) = put(b, a) {
        put(by, a)?;
        return Err(e);
    }
    if let Err(e) = put(by, b) {
        put(a, b)?;
        put(by, a)?;
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A game with a save, and the place beside it.
    fn game() -> (tempfile::TempDir, Beside) {
        let d = tempfile::tempdir().unwrap();
        let g = d.path().join("common/A Game");
        fs::create_dir_all(g.join("data")).unwrap();
        fs::write(g.join("game.exe"), "new").unwrap();
        fs::write(g.join("data/only-new.pak"), "new").unwrap();
        fs::write(g.join("data/same.pak"), "same").unwrap();
        fs::write(g.join("save.dat"), "save 1").unwrap();
        let b = Beside::of(&g).unwrap();
        (d, b)
    }

    fn quiet() -> Progress<'static> {
        Progress::new(&|_, _| {}, &|| false)
    }

    /// Makes the older version, as a store's tool would.
    fn older(b: &Beside) {
        let next = b.copy("build 1", &quiet()).unwrap();
        fs::write(next.join("game.exe"), "old").unwrap();
        fs::remove_file(next.join("data/only-new.pak")).unwrap();
    }

    fn read(b: &Beside, at: &str) -> Option<String> {
        fs::read_to_string(b.game().join(at)).ok()
    }

    const NOTHING: Mine = &|_, _| false;

    #[test]
    fn the_new_version_takes_the_games_place() {
        let (d, b) = game();
        older(&b);
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
        let told = RefCell::new(Vec::new());
        let record = |v: Value| {
            told.borrow_mut().push(v);
            Ok(())
        };
        b.swap(None, NOTHING, "one".into(), &record).unwrap();
        assert_eq!(read(&b, "game.exe").unwrap(), "old");
        assert_eq!(read(&b, "data/only-new.pak"), None);
        assert_eq!(read(&b, "data/same.pak").unwrap(), "same");
        assert_eq!(*told.borrow(), [Value::from("one")]);
        // nothing stays beside it
        assert!(!d.path().join("common").join(ROOM).exists());
    }

    #[test]
    fn a_kept_version_comes_back_with_todays_saves() {
        let (_d, b) = game();
        older(&b);
        // the two files that differ, or all four where copies share nothing
        let own = if files::shares_blocks(b.game()) {
            6
        } else {
            16
        };
        assert_eq!(b.own_bytes(), own);
        b.swap(Some("v1"), NOTHING, Value::Null, &|_| Ok(()))
            .unwrap();
        let at = now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(b.game().join("save.dat"), "save 2").unwrap();
        fs::create_dir_all(b.game().join("saves/deep")).unwrap();
        fs::write(b.game().join("saves/deep/slot"), "slot").unwrap();
        // back to it: what the player wrote since comes along
        b.take_kept(&b.kept("v1"), "v1").unwrap();
        b.swap(None, &|_, when| when > at, Value::Null, &|_| Ok(()))
            .unwrap();
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
        assert_eq!(read(&b, "data/only-new.pak").unwrap(), "new");
        assert_eq!(read(&b, "save.dat").unwrap(), "save 2");
        assert_eq!(read(&b, "saves/deep/slot").unwrap(), "slot");
        delete_kept(&b.kept("v1")).unwrap();
        assert!(!b.room.exists());
        assert!(b.take_kept(&b.kept("v1"), "v1").is_err());
    }

    #[test]
    fn a_failure_leaves_the_game_as_it_was() {
        let (_d, b) = game();
        older(&b);
        let no = |_: Value| Err("no room for the record".to_string());
        assert!(b.swap(Some("v1"), NOTHING, Value::Null, &no).is_err());
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
        assert_eq!(read(&b, "data/only-new.pak").unwrap(), "new");
        // what was built is still there, to try again
        assert!(b.begun("build 1") && !b.begun("build 2"));
        assert!(!b.journal_file().exists());
        // a file where the new version has a folder: refused before anything moves
        fs::create_dir(b.next().join("mods")).unwrap();
        fs::write(b.game().join("mods"), "a list").unwrap();
        let mods = |at: &Path, _| at == Path::new("mods");
        assert!(b.swap(None, &mods, Value::Null, &|_| Ok(())).is_err());
        assert_eq!(read(&b, "mods").unwrap(), "a list");
        b.drop_next();
        assert!(!b.room.exists());
    }

    #[test]
    fn a_change_cut_off_is_ended_or_undone() {
        // after the two changed places, before it was written down
        let (_d, b) = game();
        older(&b);
        let journal = |b: &Beside, keep: Option<&str>| Journal {
            new: number(&b.next()).unwrap(),
            keep: keep.map(str::to_string),
            then: "build 1".into(),
        };
        write(&b.journal_file(), &journal(&b, Some("v1"))).unwrap();
        exchange(b.game(), &b.next(), &b.old()).unwrap();
        let told = RefCell::new(None);
        let record = |v: Value| {
            *told.borrow_mut() = Some(v);
            Ok(())
        };
        b.mend(&record).unwrap();
        assert_eq!(told.take(), Some("build 1".into()));
        assert_eq!(read(&b, "game.exe").unwrap(), "old");
        assert_eq!(
            fs::read_to_string(b.kept("v1").join("files/game.exe")).unwrap(),
            "new"
        );
        // before they did: nothing happened
        let (_d, b) = game();
        older(&b);
        write(&b.journal_file(), &journal(&b, None)).unwrap();
        b.mend(&record).unwrap();
        assert_eq!(told.take(), None);
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
        // halfway, on a drive that can't do it in one step: the game's folder is missing
        write(&b.journal_file(), &journal(&b, None)).unwrap();
        fs::rename(b.game(), b.old()).unwrap();
        let again = Beside::of(b.game()).unwrap();
        again.mend(&record).unwrap();
        assert_eq!(told.take(), None);
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
        assert!(!b.old().exists());
    }

    #[test]
    fn a_copy_from_before_is_kept_or_put_back() {
        // the store's program changed the game in place
        let (_d, b) = game();
        b.copy("before", &quiet()).unwrap();
        fs::write(b.game().join("game.exe"), "newer").unwrap();
        assert!(b.keep_copy("next").is_err());
        let own = if files::shares_blocks(b.game()) {
            3
        } else {
            16
        };
        assert_eq!(b.keep_copy("v1").unwrap(), own);
        assert_eq!(read(&b, "game.exe").unwrap(), "newer");
        b.take_kept(&b.kept("v1"), "v1").unwrap();
        b.swap(None, NOTHING, Value::Null, &|_| Ok(())).unwrap();
        assert_eq!(read(&b, "game.exe").unwrap(), "new");
    }

    #[test]
    fn a_kept_version_given_up_on_is_still_kept() {
        let (_d, b) = game();
        older(&b);
        b.swap(Some("v1"), NOTHING, Value::Null, &|_| Ok(()))
            .unwrap();
        let there = || b.kept("v1").join("files/game.exe").exists();
        b.take_kept(&b.kept("v1"), "v1").unwrap();
        b.drop_next();
        assert!(there());
        // or something else is begun
        b.take_kept(&b.kept("v1"), "v1").unwrap();
        b.copy("build 3", &quiet()).unwrap();
        assert!(there());
    }

    #[test]
    fn folders_change_places_step_by_step_too() {
        let (d, b) = game();
        older(&b);
        let by = d.path().join("by");
        one_by_one(b.game(), &b.next(), &by).unwrap();
        assert_eq!(read(&b, "game.exe").unwrap(), "old");
        assert!(b.next().join("data/only-new.pak").exists() && !by.exists());
        // the second one isn't there: all as it was
        assert!(one_by_one(b.game(), &d.path().join("none"), &by).is_err());
        assert_eq!(read(&b, "game.exe").unwrap(), "old");
    }

    #[test]
    fn links_are_never_followed() {
        let (d, b) = game();
        let outside = d.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("theirs"), "theirs").unwrap();
        std::os::unix::fs::symlink(&outside, b.game().join("linked")).unwrap();
        older(&b);
        // the link goes along as a link
        assert_eq!(fs::read_link(b.next().join("linked")).unwrap(), outside);
        // where the new version has a link, nothing is written through it
        fs::create_dir(b.game().join("plain")).unwrap();
        fs::write(b.game().join("plain/save"), "mine").unwrap();
        std::os::unix::fs::symlink(&outside, b.next().join("plain")).unwrap();
        let mine = |at: &Path, _| at.starts_with("plain");
        assert!(b.swap(None, &mine, Value::Null, &|_| Ok(())).is_err());
        assert!(!outside.join("save").exists());
        assert!(folder_in(b.game(), Path::new("../out")).is_err());
        assert!(folder_in(b.game(), Path::new("/etc")).is_err());
        // and only what was made here is ever deleted
        assert!(delete_kept(&outside).is_err());
        assert!(delete_kept(b.game()).is_err());
        let room = d.path().join("common").join(ROOM).join("A Game");
        std::os::unix::fs::symlink(&outside, room.join("v9")).unwrap();
        assert!(delete_kept(&room.join("v9")).is_err());
        assert!(outside.join("theirs").exists());
    }
}
