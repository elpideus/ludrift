//! A made-up server and made-up games, for tests here and in the store that uses this crate
//! (feature `fake`).

use crate::web::{Trouble, Web};
use crate::{Part, Sum, sum};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A game's files: by path, what's in them.
pub type Files = BTreeMap<&'static str, Vec<u8>>;

pub const PIECE: usize = 40_000;

/// A patch for the server: the new file, the old one with its size, and what's in it.
pub type ForServer<'a> = (&'a str, Option<(&'a str, usize)>, Vec<u8>);

/// Bytes that look random but are always the same.
pub fn noise(len: usize, mut seed: u32) -> Vec<u8> {
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    };
    (0..len).map(|_| next()).collect()
}

pub fn hex(s: Sum) -> String {
    s.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn number(out: &mut Vec<u8>, mut n: u64) {
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

pub fn say_number(out: &mut Vec<u8>, field: u64, n: u64) {
    number(out, field << 3);
    number(out, n);
}

pub fn say(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    number(out, field << 3 | 2);
    number(out, bytes.len() as u64);
    out.extend(bytes);
}

/// A server with everything it can give, by address, and what it was asked for.
#[derive(Default)]
pub struct Server {
    pub files: Mutex<HashMap<String, Vec<u8>>>,
    pub asked: Mutex<Vec<String>>,
    /// What it does wrong: how many bytes of an answer come before it breaks off, each time.
    pub breaks_off: Option<usize>,
    /// The user stops it after so many bytes in all.
    pub stop_after: Option<u64>,
    pub given: AtomicU64,
}

impl Web for Server {
    fn bytes(
        &self,
        url: &str,
        at: u64,
        len: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble> {
        if at == 0 {
            lock(&self.asked).push(url.into());
        }
        let all = lock(&self.files).get(url).cloned();
        let all = all.ok_or_else(|| Trouble::Gone(format!("{url}: 404")))?;
        let end = all.len().min((at + len) as usize);
        let mut some = &all[at as usize..end];
        let off = self
            .breaks_off
            .filter(|n| *n < some.len() && !url.contains("list"));
        if let Some(n) = off {
            some = &some[..n];
        }
        for block in some.chunks(5_000) {
            self.given.fetch_add(block.len() as u64, Relaxed);
            if !take(block) {
                return Ok(());
            }
        }
        match off {
            Some(_) => Err(Trouble::Now("broke off".into())),
            None => Ok(()),
        }
    }
}

impl Server {
    pub fn put(&self, url: String, bytes: Vec<u8>) {
        lock(&self.files).insert(url, bytes);
    }

    pub fn list(&self, name: &str, folder: &str, open: Vec<u8>) -> Part {
        let list = format!("https://x/list/{name}");
        self.put(list.clone(), zstd::encode_all(&open[..], 1).unwrap());
        Part {
            list,
            sum: hex(sum(&open)),
            folder: format!("https://x/{folder}/"),
        }
    }

    /// Puts a version of a game on the server.
    pub fn version(&self, name: &str, files: &Files) -> Part {
        let mut list = Vec::new();
        for (path, bytes) in files {
            let mut file = Vec::new();
            say(&mut file, 1, path.as_bytes());
            for (i, open) in bytes.chunks(PIECE).enumerate() {
                let packed = zstd::encode_all(open, 1).unwrap();
                let id = format!("piece_{}", hex(sum(open)));
                let mut piece = Vec::new();
                say(&mut piece, 1, id.as_bytes());
                say(&mut piece, 2, hex(sum(open)).as_bytes());
                say_number(&mut piece, 3, (i * PIECE) as u64);
                say_number(&mut piece, 4, packed.len() as u64);
                say_number(&mut piece, 5, open.len() as u64);
                say_number(&mut piece, 6, u64::MAX);
                say(&mut piece, 7, hex(sum(&packed)).as_bytes());
                say(&mut file, 2, &piece);
                self.put(format!("https://x/pieces/{id}"), packed);
            }
            say_number(&mut file, 4, bytes.len() as u64);
            say(&mut file, 5, hex(sum(bytes)).as_bytes());
            say(&mut list, 1, &file);
        }
        self.list(name, "pieces", list)
    }

    /// Puts patches on the server, all in one file: for each new file, the old one and the patch.
    pub fn patches(&self, from: &str, all: &[ForServer]) -> Part {
        let (mut list, mut one) = (Vec::new(), b"something else".to_vec());
        for (name, old, patch) in all {
            let mut p = Vec::new();
            say(&mut p, 1, b"patches_1");
            say_number(&mut p, 6, one.len() as u64);
            say_number(&mut p, 7, patch.len() as u64);
            if let Some((old, size)) = old {
                say(&mut p, 8, old.as_bytes());
                say_number(&mut p, 9, *size as u64);
            }
            one.extend(patch);
            let mut file = Vec::new();
            say(&mut file, 1, name.as_bytes());
            for (version, p) in [("0.9", &b""[..]), (from, &p)] {
                let mut entry = Vec::new();
                say(&mut entry, 1, version.as_bytes());
                say(&mut entry, 2, p);
                // only the wanted version's is looked at
                say(&mut file, 4, &entry);
            }
            say(&mut list, 1, &file);
        }
        self.put("https://x/diffs/patches_1".into(), one);
        self.list("patches", "diffs", list)
    }

    /// The pieces that were asked for since the last time.
    pub fn pieces(&self) -> usize {
        let asked = std::mem::take(&mut *lock(&self.asked));
        asked.iter().filter(|u| u.contains("/pieces/")).count()
    }
}

/// A patch that only adds to the end of the old file, as HDiffPatch writes one.
pub fn appends(old: &[u8], more: &[u8]) -> Vec<u8> {
    fn n(out: &mut Vec<u8>, n: usize) {
        for shift in (1..10).rev() {
            if n >> (7 * shift) != 0 {
                out.push((n >> (7 * shift)) as u8 & 0x7f | 0x80);
            }
        }
        out.push(n as u8 & 0x7f);
    }
    let mut cover = vec![0, 0];
    n(&mut cover, old.len());
    // one run of nothing to add, as long as can be said in five bytes
    let runs = vec![0x3f, 0xff, 0xff, 0xff, 0x7f];
    let mut out = b"HDIFF13&\0".to_vec();
    for size in [old.len() + more.len(), old.len(), 1] {
        n(&mut out, size);
    }
    for part in [cover.len(), runs.len(), 0, more.len()] {
        n(&mut out, part);
        n(&mut out, 0);
    }
    out.extend(cover);
    out.extend(runs);
    out.extend(more);
    out
}

pub fn write(dir: &Path, files: &Files) {
    for (name, bytes) in files {
        fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        fs::write(dir.join(name), bytes).unwrap();
    }
}

/// The folder has these files and nothing else, but for `more`.
pub fn is(dir: &Path, files: &Files, more: &[&str]) {
    fn walk(at: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(at).unwrap().flatten() {
            match e.file_type().unwrap().is_dir() {
                true => walk(&e.path(), dir, out),
                false => {
                    let p = e.path();
                    out.push(p.strip_prefix(dir).unwrap().display().to_string());
                }
            }
        }
    }
    let mut there = Vec::new();
    walk(dir, dir, &mut there);
    there.sort();
    let mut should: Vec<String> = files.keys().map(|k| k.to_string()).collect();
    should.extend(more.iter().map(|m| m.to_string()));
    should.sort();
    assert_eq!(there, should);
    for (name, bytes) in files {
        assert!(fs::read(dir.join(name)).unwrap() == *bytes, "{name}");
    }
}
