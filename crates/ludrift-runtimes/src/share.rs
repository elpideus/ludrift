//! Files that are the same in several Windows games' folders ("prefixes") and Proton builds, stored
//! once (SPEC.md section 10): on btrfs, XFS and bcachefs, which keep one copy of the blocks until a
//! file is changed. The file system compares the bytes itself before it joins two files, and holds
//! them meanwhile, so a game can neither lose a file nor see another's change.
//!
//! Only Ludrift's own folders are looked at ([`roots`]), and a game's user folder (its saves) is left
//! alone: there's nothing to gain there.

use ludrift_core::files;
use ludrift_core::prefs::Prefs;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::hash::Hasher;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Smaller files aren't worth it.
const SMALLEST: u64 = 16 << 10;
/// The most one request compares.
const PIECE: u64 = 16 << 20;

/// Where files can be the same: the prefixes of Ludrift's games and of its Steam's, the Proton and
/// Wine builds, and the Linux runtimes they run in.
pub fn roots() -> Vec<PathBuf> {
    let prefs = Prefs::load();
    let mut all = vec![prefs.prefixes(), prefs.folder().join("Runtimes")];
    for lib in ludrift_steam::libraries(&ludrift_steam::steam_root(&prefs.steam_home())) {
        // never another Steam's folder
        if prefs.library_of(&lib).is_none() {
            continue;
        }
        let apps = lib.join("steamapps");
        all.push(apps.join("compatdata"));
        for d in crate::list_dirs(&apps.join("common")) {
            let name = d.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with("Proton") || name.starts_with("SteamLinuxRuntime") {
                all.push(d);
            }
        }
    }
    all.retain(|d| d.is_dir() && files::shares_blocks(d));
    all
}

/// A piece of a file on the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Extent {
    at: u64,
    len: u64,
    /// Compressed: `len` is what it holds, not its room on the drive.
    packed: bool,
}

/// Where a file's bytes are on the drive; pieces kept elsewhere (tiny or unwritten ones) aren't told.
fn extents(file: &File, len: u64) -> std::io::Result<Vec<Extent>> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Raw {
        logical: u64,
        physical: u64,
        length: u64,
        reserved64: [u64; 2],
        flags: u32,
        reserved: [u32; 3],
    }
    #[repr(C)]
    struct Request {
        start: u64,
        length: u64,
        flags: u32,
        mapped: u32,
        count: u32,
        reserved: u32,
        extents: [Raw; 128],
    }
    const FS_IOC_FIEMAP: libc::c_ulong = 0xC020_660B;
    /// Bytes on their way to the drive get there first.
    const SYNC: u32 = 0x1;
    const LAST: u32 = 0x1;
    const ENCODED: u32 = 0x8;
    // unknown place, not written yet, inside the file system's own records
    const NOWHERE: u32 = 0x2 | 0x4 | 0x200;
    let mut out = Vec::new();
    let mut start = 0;
    while start < len {
        let mut r = Request {
            start,
            length: len - start,
            flags: SYNC,
            mapped: 0,
            count: 128,
            reserved: 0,
            extents: [Raw::default(); 128],
        };
        // SAFETY: the request is as large as its count says, and lives through the call
        if unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FIEMAP as _, &mut r) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let got = &r.extents[..r.mapped.min(128) as usize];
        out.extend(
            got.iter()
                .filter(|e| e.flags & NOWHERE == 0)
                .map(|e| Extent {
                    at: e.physical,
                    len: e.length,
                    packed: e.flags & ENCODED != 0,
                }),
        );
        match got.last() {
            Some(e) if e.flags & LAST == 0 => start = e.logical + e.length,
            _ => break,
        }
    }
    Ok(out)
}

struct Found {
    path: PathBuf,
    dev: u64,
    len: u64,
}

/// The files in these folders, each once, without links.
fn walk(roots: &[PathBuf]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                // the games' saves
                if !path.ends_with("drive_c/users") {
                    stack.push(path);
                }
            } else if meta.is_file()
                && meta.len() >= SMALLEST
                && seen.insert((meta.dev(), meta.ino()))
            {
                out.push(Found {
                    path,
                    dev: meta.dev(),
                    len: meta.len(),
                });
            }
        }
    }
    out
}

/// The room the files of these folders would take if none were shared, less what they take.
pub fn saved(roots: &[PathBuf]) -> u64 {
    let (mut all, mut packed, mut plain) = (0u64, HashSet::new(), BTreeMap::<u64, Vec<_>>::new());
    let mut once = 0u64;
    for f in walk(roots) {
        let Ok(list) = File::open(&f.path).and_then(|file| extents(&file, f.len)) else {
            continue;
        };
        for e in list {
            all += e.len;
            if e.packed {
                // a compressed piece is shared whole or not at all
                if packed.insert((f.dev, e.at)) {
                    once += e.len;
                }
            } else {
                plain.entry(f.dev).or_default().push((e.at, e.at + e.len));
            }
        }
    }
    // the plain pieces, overlapping ones counted once
    for list in plain.values_mut() {
        list.sort_unstable();
        let mut end = 0;
        for (a, b) in list.iter().copied() {
            once += b.saturating_sub(a.max(end));
            end = end.max(b);
        }
    }
    all.saturating_sub(once)
}

/// What joining the same files did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Shared {
    /// The files that were joined to another.
    pub files: u64,
    /// The room that freed.
    pub freed_bytes: u64,
}

/// Joins the files that are the same in these folders; `stopped` ends it between two files.
pub fn share(roots: &[PathBuf], stopped: &dyn Fn() -> bool) -> Shared {
    let mut sizes: HashMap<(u64, u64), Vec<PathBuf>> = HashMap::new();
    for f in walk(roots) {
        sizes.entry((f.dev, f.len)).or_default().push(f.path);
    }
    sizes.retain(|_, files| files.len() > 1);
    // the big ones first: they free the most
    let mut groups: Vec<((u64, u64), Vec<PathBuf>)> = sizes.into_iter().collect();
    groups.sort_unstable_by_key(|((_, len), _)| std::cmp::Reverse(*len));
    let mut out = Shared::default();
    for ((_, len), files) in groups {
        // files that share their blocks already stand together; the largest lot comes first
        let mut lots: BTreeMap<Vec<Extent>, Vec<PathBuf>> = BTreeMap::new();
        for path in files {
            if let Ok(e) = File::open(&path).and_then(|f| extents(&f, len))
                && !e.is_empty()
            {
                lots.entry(e).or_default().push(path);
            }
        }
        if lots.len() > 1 {
            let mut alike: HashMap<u64, Vec<Vec<PathBuf>>> = HashMap::new();
            for lot in lots.into_values() {
                if let Ok(look) = glance(&lot[0], len) {
                    alike.entry(look).or_default().push(lot);
                }
            }
            for mut lots in alike.into_values() {
                lots.sort_by_key(|l| std::cmp::Reverse(l.len()));
                // alike at a glance, not always the same: what differs from the first lot is
                // compared with the next one
                while lots.len() > 1 {
                    let keep = lots.remove(0)[0].clone();
                    let mut others = Vec::new();
                    for lot in lots {
                        let mut joined = 0;
                        for path in &lot {
                            if stopped() {
                                return out;
                            }
                            match join(&keep, path, len) {
                                Ok(true) => joined += 1,
                                _ => break,
                            }
                        }
                        out.files += joined;
                        if joined == lot.len() as u64 {
                            out.freed_bytes += len;
                        } else if joined == 0 {
                            others.push(lot);
                        }
                    }
                    lots = others;
                }
            }
        }
        if stopped() {
            return out;
        }
    }
    out
}

/// A quick look at a file, to tell the ones that can be the same: its first, middle and last bytes.
/// (The file system compares all of it before it joins two.)
fn glance(path: &Path, len: u64) -> std::io::Result<u64> {
    let f = File::open(path)?;
    let mut hash = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; 64 << 10];
    for from in [0, len / 2, len.saturating_sub(buf.len() as u64)] {
        let n = f.read_at(&mut buf, from)?;
        hash.write(&buf[..n]);
    }
    Ok(hash.finish())
}

/// Makes `path` share the blocks of `keep`. False: they aren't the same.
fn join(keep: &Path, path: &Path, len: u64) -> std::io::Result<bool> {
    #[repr(C)]
    struct Request {
        src_offset: u64,
        src_length: u64,
        dest_count: u16,
        reserved1: u16,
        reserved2: u32,
        dest_fd: i64,
        dest_offset: u64,
        bytes_deduped: u64,
        status: i32,
        reserved: u32,
    }
    const FIDEDUPERANGE: libc::c_ulong = 0xC018_9436;
    let (src, dst) = (File::open(keep)?, File::open(path)?);
    let mut at = 0;
    while at < len {
        let mut r = Request {
            src_offset: at,
            src_length: (len - at).min(PIECE),
            dest_count: 1,
            reserved1: 0,
            reserved2: 0,
            dest_fd: dst.as_raw_fd().into(),
            dest_offset: at,
            bytes_deduped: 0,
            status: 0,
            reserved: 0,
        };
        // SAFETY: the request holds the one destination it counts, and lives through the call
        if unsafe { libc::ioctl(src.as_raw_fd(), FIDEDUPERANGE as _, &mut r) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        match r.status {
            0 if r.bytes_deduped > 0 => at += r.bytes_deduped,
            s if s < 0 => return Err(std::io::Error::from_raw_os_error(-s)),
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// When it was done last, kept between runs.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Last {
    /// Unix seconds.
    at: u64,
    /// What there was then ([`picture`]).
    of: u64,
}

fn last_file() -> PathBuf {
    ludrift_core::dirs::state().join("shared-files.json")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What there is, as one number: each prefix and build with the time it was made or updated. Games
/// changing their own files don't matter.
fn picture(roots: &[PathBuf]) -> u64 {
    let mut all: Vec<(PathBuf, i64)> = Vec::new();
    for root in roots {
        let mut dirs = crate::list_dirs(root);
        dirs.push(root.clone());
        dirs.extend(crate::list_dirs(&root.join(crate::base::FOLDER)));
        for d in dirs {
            // Proton notes its version in a prefix it makes or updates
            if let Ok(m) = d.join("version").metadata() {
                all.push((d, m.mtime()));
            }
        }
    }
    all.sort();
    let mut hash = std::hash::DefaultHasher::new();
    for (d, t) in &all {
        hash.write(d.as_os_str().as_encoded_bytes());
        hash.write_i64(*t);
    }
    hash.finish()
}

/// Whether there's something new to share, at most once a day.
pub fn due(roots: &[PathBuf]) -> bool {
    let last: Last = std::fs::read(last_file())
        .ok()
        .and_then(|t| serde_json::from_slice(&t).ok())
        .unwrap_or_default();
    !roots.is_empty() && now().saturating_sub(last.at) > 24 * 3600 && last.of != picture(roots)
}

/// Does work nobody waits for, and what it starts, only when nothing else wants the drive or the
/// processor. `None`: it broke.
pub(crate) fn quietly<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    // a thread of its own: it can't get its priority back
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: both calls take plain numbers; 0 is the calling thread
            unsafe {
                const WHO_PROCESS: libc::c_int = 1;
                const IDLE: libc::c_int = 3 << 13;
                libc::setpriority(libc::PRIO_PROCESS, 0, 19);
                libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0, IDLE);
            }
            work()
        })
        .join()
        .ok()
    })
}

/// [`share`], at the lowest priority, remembered for [`due`].
pub fn share_quietly(roots: &[PathBuf], stopped: &(dyn Fn() -> bool + Sync)) -> Shared {
    let of = picture(roots);
    let out = quietly(|| share(roots, stopped)).unwrap_or_default();
    if !stopped() {
        let text = serde_json::to_vec(&Last { at: now(), of }).unwrap_or_default();
        let file = last_file();
        let _ = file.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(file, text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder on a file system that can share blocks, when the workspace is on one.
    fn place() -> Option<tempfile::TempDir> {
        let d = tempfile::tempdir_in(".").ok()?;
        let d_path = std::fs::canonicalize(d.path()).ok()?;
        files::shares_blocks(&d_path).then_some(d)
    }

    fn bytes(seed: u8, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| (i as u8).wrapping_mul(31) ^ (i >> 8) as u8 ^ seed)
            .collect()
    }

    #[test]
    fn the_same_files_are_stored_once() {
        let Some(d) = place() else { return };
        let dir = |n: &str| {
            let p = d.path().join(n).join("drive_c/windows/system32");
            std::fs::create_dir_all(&p).unwrap();
            p
        };
        let (a, b, c) = (dir("A"), dir("B"), dir("C"));
        let dll = bytes(1, 300_001);
        for p in [&a, &b, &c] {
            std::fs::write(p.join("d3dx9_43.dll"), &dll).unwrap();
        }
        // as long, another content, in a place nobody glances at; two of them
        let mut other = dll.clone();
        other[100_000] ^= 1;
        std::fs::write(c.join("other.dll"), &other).unwrap();
        std::fs::write(a.join("other.dll"), &other).unwrap();
        // a save is left alone
        let users = d.path().join("A/drive_c/users/steamuser");
        std::fs::create_dir_all(&users).unwrap();
        std::fs::write(users.join("save.dat"), &dll).unwrap();
        let roots = [d.path().to_path_buf()];
        assert_eq!(saved(&roots), 0);
        let done = share(&roots, &|| false);
        assert_eq!((done.files, done.freed_bytes), (3, 3 * dll.len() as u64));
        assert!(saved(&roots) >= 3 * dll.len() as u64);
        for p in [&a, &b, &c] {
            assert_eq!(std::fs::read(p.join("d3dx9_43.dll")).unwrap(), dll);
        }
        for p in [&a, &c] {
            assert_eq!(std::fs::read(p.join("other.dll")).unwrap(), other);
        }
        // once is enough
        assert_eq!(share(&roots, &|| false), Shared::default());
        // a game changes its own file only
        let mut mine = dll.clone();
        mine[5] = !mine[5];
        let f = File::options()
            .write(true)
            .open(b.join("d3dx9_43.dll"))
            .unwrap();
        f.write_at(&mine[5..6], 5).unwrap();
        assert_eq!(std::fs::read(b.join("d3dx9_43.dll")).unwrap(), mine);
        assert_eq!(std::fs::read(a.join("d3dx9_43.dll")).unwrap(), dll);
    }

    #[test]
    fn stopping_ends_it() {
        let Some(d) = place() else { return };
        for n in ["a", "b"] {
            std::fs::write(d.path().join(n), bytes(3, 100_000)).unwrap();
        }
        let roots = [d.path().to_path_buf()];
        assert_eq!(share(&roots, &|| true), Shared::default());
        assert_eq!(saved(&roots), 0);
    }
}
