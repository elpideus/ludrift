//! Moving a game's folder, also to another drive, without ever risking it: the original stays until
//! the copy is complete and the store knows the new place.

use crate::store::{Progress, STOPPED};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The room on the drive a folder is on, in bytes: free for the user, and in all.
pub fn space(folder: &Path) -> Option<(u64, u64)> {
    let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs only fills the struct it's given
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut s) == 0)
            .then(|| (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize))
    }
}

/// Whether there's plainly nothing at a path. A link to something that isn't there now (a drive that
/// isn't mounted), at the path or on the way to it, says nothing of what it leads to.
pub fn absent(path: &Path) -> bool {
    for at in path.ancestors() {
        match at.symlink_metadata() {
            // the closest thing there is: a folder without the rest of the path
            Ok(_) => return at != path && at.is_dir(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    false
}

/// The file system a folder is on (`btrfs`, `ntfs3`), from the mounts.
pub fn filesystem(folder: &Path) -> Option<String> {
    filesystem_in(&fs::read_to_string("/proc/self/mounts").ok()?, folder)
}

fn filesystem_in(mounts: &str, folder: &Path) -> Option<String> {
    mounts
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ').skip(1);
            let at = w.next()?.replace("\\040", " ");
            Some((PathBuf::from(at), w.next()?.to_string()))
        })
        .filter(|(at, _)| folder.starts_with(at))
        // the innermost mount, the last one made there
        .max_by_key(|(at, _)| at.components().count())
        .map(|(_, kind)| kind)
}

/// A folder in its new place, the old one still there (when it was copied). Call [`Moved::finish`]
/// once the store knows the new place, or [`Moved::undo`].
#[must_use]
pub struct Moved {
    from: PathBuf,
    to: PathBuf,
    copied: bool,
}

impl Moved {
    /// Removes the original.
    pub fn finish(self) -> Result<(), String> {
        if !self.copied {
            return Ok(());
        }
        fs::remove_dir_all(&self.from).map_err(|e| {
            format!(
                "It's in its new place, but the old folder couldn't be removed ({}): {e}",
                self.from.display()
            )
        })
    }

    /// Puts it back where it was.
    pub fn undo(self) -> Result<(), String> {
        let done = if self.copied {
            fs::remove_dir_all(&self.to)
        } else {
            rename(&self.to, &self.from)
        };
        done.map_err(|e| format!("{}: {e}", self.to.display()))
    }
}

/// Renames, also between two places one drive is mounted at: Linux only renames inside one mount.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let e = match fs::rename(from, to) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => e,
        done => return done,
    };
    match fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .and_then(|mounts| in_mount_of(&mounts, from, to))
    {
        Some(to) => fs::rename(from, to),
        None => Err(e),
    }
}

/// `to` as seen through the mount `from` is on, when that mount shows its folder too.
fn in_mount_of(mounts: &str, from: &Path, to: &Path) -> Option<PathBuf> {
    let real = |p: &Path| Some(fs::canonicalize(p.parent()?).ok()?.join(p.file_name()?));
    let seen = same_mount(mounts, &real(from)?, &real(to)?)?;
    let folder = |p: &Path| fs::metadata(p.parent()?).ok().map(|m| (m.dev(), m.ino()));
    (folder(&seen)? == folder(to)?).then_some(seen)
}

/// `to`'s path through `from`'s mount, from `/proc/self/mountinfo`.
fn same_mount(mounts: &str, from: &Path, to: &Path) -> Option<PathBuf> {
    // (the file system, the folder of it that's mounted, where)
    let mounts: Vec<(&str, PathBuf, PathBuf)> = mounts
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ').skip(2);
            let path = |p: &str| {
                PathBuf::from(
                    p.replace("\\040", " ")
                        .replace("\\011", "\t")
                        .replace("\\012", "\n")
                        .replace("\\134", "\\"),
                )
            };
            Some((w.next()?, path(w.next()?), path(w.next()?)))
        })
        .collect();
    // the innermost mount, the last one made there
    let of = |p: &Path| {
        mounts
            .iter()
            .filter(|(_, _, at)| p.starts_with(at))
            .max_by_key(|(_, _, at)| at.components().count())
    };
    let ((a, a_root, a_at), (b, b_root, b_at)) = (of(from)?, of(to)?);
    let inside = b_root.join(to.strip_prefix(b_at).ok()?);
    (a == b).then_some(a_at.join(inside.strip_prefix(a_root).ok()?))
}

/// Puts the folder `from` at `to` (which mustn't exist): at once on the same drive, else by copying
/// it, telling the bytes copied. Stopped or failed, nothing has changed.
pub fn move_folder(from: &Path, to: &Path, progress: &Progress) -> Result<Moved, String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} already exists.", to.display()));
    }
    let parent = to.parent().ok_or("no folder to move it into")?;
    fs::create_dir_all(parent).map_err(|e| told(parent, e))?;
    let moved = |copied| Moved {
        from: from.into(),
        to: to.into(),
        copied,
    };
    match rename(from, to) {
        Ok(()) => return Ok(moved(false)),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {}
        Err(e) => return Err(told(from, e)),
    }
    let total = size(from)?;
    // a little more than its files: folders take room too
    if let Some((free, _)) = space(parent)
        && free < total + total / 50 + (64 << 20)
    {
        return Err(format!(
            "Not enough room there: it needs {:.1} GB, {:.1} GB are free.",
            total as f64 / 1e9,
            free as f64 / 1e9
        ));
    }
    // under another name until it's whole
    let part = parent.join(format!(
        ".{}.ludrift-moving",
        to.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = fs::remove_dir_all(&part);
    let mut copied = 0u64;
    let result = copy(from, &part, &mut copied, total, progress)
        .and_then(|()| settle(&part))
        .and_then(|()| match size(&part)? == size(from)? {
            true => Ok(()),
            false => Err("The copy isn't the same size: the game stays where it is.".into()),
        })
        .and_then(|()| fs::rename(&part, to).map_err(|e| told(to, e)));
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&part);
        return Err(e);
    }
    Ok(moved(true))
}

/// The bytes of a folder's files.
pub fn size(folder: &Path) -> Result<u64, String> {
    let mut total = 0;
    for e in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let e = e.map_err(|e| format!("{}: {e}", folder.display()))?;
        let m = e
            .path()
            .symlink_metadata()
            .map_err(|err| format!("{}: {err}", e.path().display()))?;
        total += if m.is_dir() {
            size(&e.path())?
        } else {
            m.len()
        };
    }
    Ok(total)
}

fn copy(
    from: &Path,
    to: &Path,
    copied: &mut u64,
    total: u64,
    progress: &Progress,
) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    fs::create_dir_all(to).map_err(|e| told(to, e))?;
    for e in fs::read_dir(from).map_err(|e| told(from, e))? {
        let (src, dst) = {
            let e = e.map_err(|e| told(from, e))?;
            (e.path(), to.join(e.file_name()))
        };
        let meta = src.symlink_metadata().map_err(|e| told(&src, e))?;
        if meta.is_symlink() {
            let target = fs::read_link(&src).map_err(|e| told(&src, e))?;
            std::os::unix::fs::symlink(target, &dst).map_err(|e| told(&dst, e))?;
            *copied += meta.len();
        } else if meta.is_dir() {
            copy(&src, &dst, copied, total, progress)?;
        } else if meta.is_file() {
            let mut r = File::open(&src).map_err(|e| told(&src, e))?;
            let mut w = File::create(&dst).map_err(|e| told(&dst, e))?;
            let mut buffer = vec![0u8; 4 << 20];
            loop {
                if progress.stopped() {
                    return Err(STOPPED.into());
                }
                let n = r.read(&mut buffer).map_err(|e| told(&src, e))?;
                if n == 0 {
                    break;
                }
                w.write_all(&buffer[..n]).map_err(|e| told(&dst, e))?;
                *copied += n as u64;
                // whole only once it's in place
                progress.at((*copied).min(total.saturating_sub(1)), total);
            }
            if let Ok(time) = meta.modified() {
                let _ = w.set_modified(time);
            }
            fs::set_permissions(&dst, meta.permissions()).map_err(|e| told(&dst, e))?;
        }
        // sockets and pipes (a running program's) aren't part of a game
    }
    fs::set_permissions(
        to,
        fs::metadata(from).map_err(|e| told(from, e))?.permissions(),
    )
    .map_err(|e| told(to, e))
}

/// A file or folder in a folder by its Windows name: either slash, upper and lower case alike.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut at = dir.to_path_buf();
    let mut any = false;
    for part in name
        .split(['\\', '/'])
        .filter(|p| !p.is_empty() && *p != ".")
    {
        if part == ".." {
            return None;
        }
        any = true;
        let exact = at.join(part);
        at = if exact.exists() {
            exact
        } else {
            fs::read_dir(&at)
                .ok()?
                .flatten()
                .find(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case(part))
                })?
                .path()
        };
    }
    any.then_some(at)
}

/// Holds a lock file until what it gives is dropped, so one Ludrift at a time does something.
/// `None`: `stopped` while another held it.
pub fn lock(file: &Path, stopped: &dyn Fn() -> bool) -> Result<Option<File>, String> {
    use std::os::fd::AsRawFd;
    let f = File::create(file).map_err(|e| format!("{}: {e}", file.display()))?;
    // SAFETY: flock takes the open descriptor of `f`
    while unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if stopped() {
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(Some(f))
}

/// Whether copies on this folder's file system can share the original's blocks until one of the two
/// is changed (so they're made at once and take no room).
pub fn shares_blocks(folder: &Path) -> bool {
    filesystem(folder).is_some_and(|f| ["btrfs", "xfs", "bcachefs"].contains(&f.as_str()))
}

/// Copies a file: sharing the original's blocks where the file system can, else byte by byte.
pub fn clone_file(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    const FICLONE: libc::c_ulong = 0x4004_9409;
    let (r, w) = (File::open(from)?, File::create(to)?);
    // SAFETY: both descriptors are open; the call only reads the number it's given
    if unsafe { libc::ioctl(w.as_raw_fd(), FICLONE as _, r.as_raw_fd()) } != 0 {
        std::io::copy(&mut &r, &mut &w)?;
    }
    let meta = r.metadata()?;
    if let Ok(time) = meta.modified() {
        let _ = w.set_modified(time);
    }
    w.set_permissions(meta.permissions())
}

/// Copies a folder with [`clone_file`], links as they are; `skip` leaves out what it's true for (a
/// path as seen from the folder).
pub fn clone_folder(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<(), String> {
    fn walk(from: &Path, to: &Path, at: &Path, skip: &dyn Fn(&Path) -> bool) -> Result<(), String> {
        let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let (src, dst) = (from.join(at), to.join(at));
        fs::create_dir_all(&dst).map_err(|e| told(&dst, e))?;
        for e in fs::read_dir(&src).map_err(|e| told(&src, e))? {
            let at = at.join(e.map_err(|e| told(&src, e))?.file_name());
            if skip(&at) {
                continue;
            }
            let (src, dst) = (from.join(&at), to.join(&at));
            let kind = src.symlink_metadata().map_err(|e| told(&src, e))?;
            if kind.is_symlink() {
                fs::read_link(&src)
                    .and_then(|t| std::os::unix::fs::symlink(t, &dst))
                    .map_err(|e| told(&dst, e))?;
            } else if kind.is_dir() {
                walk(from, to, &at, skip)?;
            } else if kind.is_file() {
                clone_file(&src, &dst).map_err(|e| told(&dst, e))?;
            }
        }
        fs::metadata(&src)
            .and_then(|m| fs::set_permissions(&dst, m.permissions()))
            .map_err(|e| told(&dst, e))
    }
    walk(from, to, Path::new(""), skip)
}

/// Everything written reaches the drive before the original may go.
pub fn settle(folder: &Path) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let f = File::open(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    // SAFETY: syncfs only takes an open descriptor
    match unsafe { libc::syncfs(f.as_raw_fd()) } {
        0 => Ok(()),
        _ => Err(format!(
            "{}: {}",
            folder.display(),
            std::io::Error::last_os_error()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn game(at: &Path) {
        fs::create_dir_all(at.join("data/deep")).unwrap();
        fs::write(at.join("game.x86_64"), b"#!run").unwrap();
        fs::set_permissions(at.join("game.x86_64"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(at.join("data/deep/a.pak"), vec![7u8; 9 << 20]).unwrap();
        std::os::unix::fs::symlink("data/deep/a.pak", at.join("link")).unwrap();
    }

    fn same(a: &Path, b: &Path) {
        assert_eq!(size(a).unwrap(), size(b).unwrap());
        assert_eq!(
            fs::read(a.join("data/deep/a.pak")).unwrap(),
            fs::read(b.join("data/deep/a.pak")).unwrap()
        );
        let mode = fs::metadata(b.join("game.x86_64")).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o755);
        assert_eq!(
            fs::read_link(b.join("link")).unwrap(),
            Path::new("data/deep/a.pak")
        );
    }

    #[test]
    fn on_the_same_drive_at_once() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("A/Game"), d.path().join("B/PC_Games/Game"));
        game(&a);
        let p = Progress::new(&|_, _| panic!("nothing to copy"), &|| false);
        let m = move_folder(&a, &b, &p).unwrap();
        assert!(!a.exists() && b.exists());
        m.undo().unwrap();
        assert!(a.exists() && !b.exists());
        // never over something that's there
        fs::create_dir_all(&b).unwrap();
        assert!(move_folder(&a, &b, &p).is_err());
        assert!(a.exists());
    }

    #[test]
    fn one_drive_mounted_in_two_places() {
        let mounts = "42 1 0:36 /@ / rw - btrfs /dev/a rw\n\
            67 42 0:36 /@home /home rw - btrfs /dev/a rw\n\
            271 42 0:59 / /mnt/Storage rw - btrfs /dev/b rw\n\
            313 52 0:59 / /run/media/me/Storage\\040Drive rw - btrfs /dev/b rw\n\
            314 42 0:59 /Documents /home/me/Documents rw - btrfs /dev/b rw\n";
        let seen = |from: &str, to: &str| same_mount(mounts, Path::new(from), Path::new(to));
        assert_eq!(
            seen(
                "/mnt/Storage/Games/Steam/steamapps/common/Game",
                "/run/media/me/Storage Drive/Ludrift/PC_Games/Game"
            ),
            Some("/mnt/Storage/Ludrift/PC_Games/Game".into())
        );
        assert_eq!(
            seen("/mnt/Storage/Game", "/home/me/Documents/Game"),
            Some("/mnt/Storage/Documents/Game".into())
        );
        // a mount of one folder doesn't show the rest of its drive
        assert_eq!(
            seen("/home/me/Documents/Game", "/mnt/Storage/Games/Game"),
            None
        );
        assert_eq!(seen("/mnt/Storage/Game", "/home/me/Games/Game"), None);
    }

    #[test]
    fn to_another_drive_by_copying() {
        // /dev/shm is another file system than the temp folder on most systems
        let (Ok(d), Ok(other)) = (tempfile::tempdir_in("/dev/shm"), tempfile::tempdir_in("."))
        else {
            return;
        };
        let (a, b) = (d.path().join("Game"), other.path().join("PC_Games/Game"));
        game(&a);
        let last = std::cell::Cell::new((0, 0));
        let at = |done, total| last.set((done, total));
        let m = move_folder(&a, &b, &Progress::new(&at, &|| false)).unwrap();
        if !m.copied {
            return;
        }
        same(&a, &b);
        assert!(last.get().0 < last.get().1, "not told as done before it is");
        m.undo().unwrap();
        assert!(a.exists() && !b.exists());
        // stopped halfway: nothing has changed, nothing is left
        let stop = || last.get().0 > 5 << 20;
        last.set((0, 0));
        let e = move_folder(&a, &b, &Progress::new(&at, &stop))
            .err()
            .unwrap();
        assert_eq!(e, STOPPED);
        assert_eq!(
            fs::read_dir(other.path().join("PC_Games")).unwrap().count(),
            0
        );
        let m = move_folder(&a, &b, &Progress::new(&at, &|| false)).unwrap();
        m.finish().unwrap();
        assert!(!a.exists() && b.join("game.x86_64").exists());
    }

    #[test]
    fn files_are_found_by_their_windows_name() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("DOSBOX")).unwrap();
        fs::write(d.path().join("DOSBOX/DOSBox.exe"), "").unwrap();
        let there = Some(d.path().join("DOSBOX/DOSBox.exe"));
        assert_eq!(find(d.path(), "DOSBOX\\dosbox.exe"), there);
        assert_eq!(find(d.path(), "./dosbox/DOSBox.exe"), there);
        assert_eq!(find(d.path(), "DosBox"), Some(d.path().join("DOSBOX")));
        assert_eq!(find(d.path(), "..\\x.exe"), None);
        assert_eq!(find(d.path(), ""), None);
        assert_eq!(find(d.path(), "other.exe"), None);
    }

    #[test]
    fn one_at_a_time_holds_a_lock() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("x.lock");
        let held = lock(&file, &|| false).unwrap();
        assert!(held.is_some());
        assert!(lock(&file, &|| true).unwrap().is_none());
        drop(held);
        assert!(lock(&file, &|| true).unwrap().is_some());
    }

    #[test]
    fn folders_are_cloned_without_what_is_left_out() {
        let d = tempfile::tempdir_in(".").unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        game(&a);
        fs::write(a.join("data/lock"), b"").unwrap();
        fs::set_permissions(a.join("data/deep"), fs::Permissions::from_mode(0o500)).unwrap();
        clone_folder(&a, &b, &|p| p == Path::new("data/lock")).unwrap();
        fs::write(a.join("data/lock"), b"").unwrap();
        fs::remove_file(a.join("data/lock")).unwrap();
        same(&a, &b);
        let time = |p: &Path| fs::metadata(p.join("game.x86_64")).unwrap().modified();
        assert_eq!(time(&a).unwrap(), time(&b).unwrap());
        // a change to one isn't the other's
        fs::write(b.join("game.x86_64"), b"#!new").unwrap();
        assert_eq!(fs::read(a.join("game.x86_64")).unwrap(), b"#!run");
        for p in [&a, &b] {
            let deep = fs::Permissions::from_mode(0o700);
            fs::set_permissions(p.join("data/deep"), deep).unwrap();
        }
    }

    #[test]
    fn whats_behind_a_dead_link_isnt_absent() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        assert!(absent(&at("games")) && absent(&at("no/games")));
        fs::create_dir(at("here")).unwrap();
        assert!(!absent(&at("here")));
        assert!(absent(&at("here/games")));
        // a drive that isn't mounted
        std::os::unix::fs::symlink(at("drive/games"), at("games")).unwrap();
        assert!(!absent(&at("games")) && !absent(&at("games/a.toml")));
        // mounted, without the file
        fs::create_dir_all(at("drive/games")).unwrap();
        assert!(absent(&at("games/a.toml")));
        // a file where a folder should be
        fs::write(at("file"), b"").unwrap();
        assert!(!absent(&at("file/a.toml")));
    }

    #[test]
    fn the_innermost_mount_tells_the_file_system() {
        let mounts = "/dev/a / btrfs rw 0 0\n/dev/b /mnt/Win\\040Games ntfs3 rw 0 0\n";
        let fs = |p: &str| filesystem_in(mounts, Path::new(p));
        assert_eq!(fs("/mnt/Win Games/Ludrift").as_deref(), Some("ntfs3"));
        assert_eq!(fs("/mnt/other").as_deref(), Some("btrfs"));
        assert!(space(Path::new("/")).unwrap().1 > 0);
    }
}
