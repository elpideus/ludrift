//! Moving a game's folder, also to another drive, without ever risking it: the original stays until
//! the copy is complete and the store knows the new place.

use crate::store::{Progress, STOPPED};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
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
            fs::rename(&self.to, &self.from)
        };
        done.map_err(|e| format!("{}: {e}", self.to.display()))
    }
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
    match fs::rename(from, to) {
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

/// Everything written reaches the drive before the original may go.
fn settle(folder: &Path) -> Result<(), String> {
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
    fn the_innermost_mount_tells_the_file_system() {
        let mounts = "/dev/a / btrfs rw 0 0\n/dev/b /mnt/Win\\040Games ntfs3 rw 0 0\n";
        let fs = |p: &str| filesystem_in(mounts, Path::new(p));
        assert_eq!(fs("/mnt/Win Games/Ludrift").as_deref(), Some("ntfs3"));
        assert_eq!(fs("/mnt/other").as_deref(), Some("btrfs"));
        assert!(space(Path::new("/")).unwrap().1 > 0);
    }
}
