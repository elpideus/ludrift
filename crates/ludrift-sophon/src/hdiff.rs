//! Applying the patches of an update: HDiffPatch's compressed format (`HDIFF13`), plain or packed
//! with zstd, which is what HoYoverse uses.
//!
//! A patch says which stretches of the old file go where in the new one ("covers"), has the bytes
//! that are in none of them, and what to add to each byte of the result (run lengths, as most of it
//! is zero). Whatever is wrong with one is an error: the result is checked against its sum by the
//! caller, who has another way to get the file.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::fs::FileExt;

/// How the patches this can apply begin.
pub const MAGIC: &[u8] = b"HDIFF13&";
/// How much of the new file is made at a time.
const BLOCK: usize = 256 << 10;
/// The most memory unpacking may ask for (as a power of two): 1 GB. HDiffPatch goes up to that.
const WINDOW: u32 = 30;

/// A stretch of a file, read from its beginning to its end.
struct Stretch<'a> {
    file: &'a File,
    at: u64,
    left: u64,
}

impl Read for Stretch<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        let most = most.min(buf.len());
        let n = self.file.read_at(&mut buf[..most], self.at)?;
        self.at += n as u64;
        self.left -= n as u64;
        Ok(n)
    }
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn byte(from: &mut dyn Read) -> io::Result<u8> {
    let mut b = [0];
    from.read_exact(&mut b)?;
    Ok(b[0])
}

/// A number: seven bits a byte, the highest first. The first byte's top `tag` bits say something
/// else, and are given too.
fn number(from: &mut dyn Read, tag: u32) -> io::Result<(u8, u64)> {
    let first = byte(from)?;
    let kind = if tag == 0 { 0 } else { first >> (8 - tag) };
    let more = 1u8 << (7 - tag);
    let mut n = u64::from(first & (more - 1));
    let mut goes_on = first & more != 0;
    while goes_on {
        let b = byte(from)?;
        if n >> 57 != 0 {
            return Err(bad("a number is too big"));
        }
        n = n << 7 | u64::from(b & 0x7f);
        goes_on = b & 0x80 != 0;
    }
    Ok((kind, n))
}

/// What to add to the bytes of the new file, one after another.
struct Adds<'a> {
    /// Kinds and lengths of the runs.
    runs: Box<dyn Read + 'a>,
    /// The bytes of those that aren't all the same known one.
    bytes: Box<dyn Read + 'a>,
    /// Of the run it's in: how long it still is, and the byte, or `None` for one each.
    left: u64,
    add: Option<u8>,
}

impl Adds<'_> {
    fn to(&mut self, mut out: &mut [u8], room: &mut [u8]) -> io::Result<()> {
        while !out.is_empty() {
            if self.left == 0 {
                let (kind, len) = number(&mut *self.runs, 2)?;
                self.left = len + 1;
                self.add = match kind {
                    0 => Some(0),
                    1 => Some(255),
                    2 => Some(byte(&mut *self.bytes)?),
                    _ => None,
                };
            }
            let n = usize::try_from(self.left).unwrap_or(usize::MAX);
            let n = n.min(out.len());
            let (now, rest) = out.split_at_mut(n);
            match self.add {
                Some(0) => {}
                Some(add) => now.iter_mut().for_each(|b| *b = b.wrapping_add(add)),
                None => {
                    let adds = &mut room[..n];
                    self.bytes.read_exact(adds)?;
                    for (b, add) in now.iter_mut().zip(adds) {
                        *b = b.wrapping_add(*add);
                    }
                }
            }
            self.left -= n as u64;
            out = rest;
        }
        Ok(())
    }
}

/// Applies the patch that's in `patch`, whole, to the file `old` (`None`: an empty one) and writes the
/// new file to `out`. Gives its size.
pub fn apply(
    patch: &File,
    old: Option<&File>,
    out: &mut dyn Write,
    stopped: &dyn Fn() -> bool,
) -> io::Result<u64> {
    let size = patch.metadata()?.len();
    // the header: never longer than this
    let mut head = Vec::new();
    Stretch {
        file: patch,
        at: 0,
        left: size.min(512),
    }
    .read_to_end(&mut head)?;
    let mut rest = head
        .strip_prefix(MAGIC)
        .ok_or_else(|| bad("it isn't a patch of a known kind"))?;
    let end = rest
        .iter()
        .take(32)
        .position(|b| *b == 0)
        .ok_or_else(|| bad("its header has no end"))?;
    let packing = &rest[..end];
    rest = &rest[end + 1..];
    let mut next = || number(&mut rest, 0).map(|(_, n)| n);
    let (new_size, old_size, covers) = (next()?, next()?, next()?);
    // the sizes of its four parts, unpacked and packed (0: not packed)
    let mut parts = [(0, 0); 4];
    for p in &mut parts {
        *p = (next()?, next()?);
    }
    let old_there = old.map_or(Ok(0), |f| f.metadata().map(|m| m.len()))?;
    if old_there != old_size {
        return Err(bad("the old file isn't the one it's for"));
    }
    let mut at = (head.len() - rest.len()) as u64;
    let mut open = Vec::new();
    for (size_open, packed) in parts {
        let left = if packed > 0 { packed } else { size_open };
        let raw = Stretch {
            file: patch,
            at,
            left,
        };
        at = at
            .checked_add(left)
            .filter(|end| *end <= size)
            .ok_or_else(|| bad("it's cut short"))?;
        let reader: Box<dyn Read> = match (packed, packing) {
            (0, _) => Box::new(raw),
            (_, b"zstd") => {
                let mut z = zstd::stream::read::Decoder::new(raw)?;
                z.window_log_max(WINDOW)?;
                Box::new(z)
            }
            _ => return Err(bad("it's packed in a way Ludrift doesn't know")),
        };
        open.push(Box::new(BufReader::new(reader.take(size_open))) as Box<dyn Read>);
    }
    let mut open = open.into_iter();
    let mut next = || open.next().ok_or_else(|| bad("it's cut short"));
    let mut cover = next()?;
    let mut adds = Adds {
        runs: next()?,
        bytes: next()?,
        left: 0,
        add: None,
    };
    let mut fresh = next()?;

    let (mut block, mut room) = (vec![0; BLOCK], vec![0; BLOCK]);
    let mut made = 0u64;
    // where the last cover ended in the old file
    let mut old_end = 0u64;
    let outside = || bad("it goes outside its files");
    let mut left = covers;
    loop {
        // what's between the covers comes with the patch; behind the last one too
        let (from, gap, len) = if left > 0 {
            left -= 1;
            let (back, by) = number(&mut *cover, 1)?;
            let from = match back {
                0 => old_end.checked_add(by),
                _ => old_end.checked_sub(by),
            };
            let from = from.ok_or_else(outside)?;
            let (_, gap) = number(&mut *cover, 0)?;
            let (_, len) = number(&mut *cover, 0)?;
            old_end = from
                .checked_add(len)
                .filter(|end| *end <= old_size)
                .ok_or_else(outside)?;
            (from, gap, len)
        } else {
            (0, new_size - made, 0)
        };
        made.checked_add(gap)
            .and_then(|n| n.checked_add(len))
            .filter(|n| *n <= new_size)
            .ok_or_else(outside)?;
        let mut covered = old.map(|file| Stretch {
            file,
            at: from,
            left: len,
        });
        let sources: [(Option<&mut dyn Read>, u64); 2] = [
            (Some(&mut *fresh), gap),
            (covered.as_mut().map(|c| c as &mut dyn Read), len),
        ];
        for (source, mut len) in sources {
            let Some(source) = source else { continue };
            while len > 0 {
                if stopped() {
                    return Err(io::Error::other(ludrift_core::STOPPED));
                }
                let n = usize::try_from(len).unwrap_or(BLOCK).min(BLOCK);
                source.read_exact(&mut block[..n])?;
                adds.to(&mut block[..n], &mut room)?;
                out.write_all(&block[..n])?;
                len -= n as u64;
                made += n as u64;
            }
        }
        if left == 0 && made == new_size {
            return Ok(made);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A number as the format writes it, behind `tag` bits of something else.
    fn put(out: &mut Vec<u8>, tag: u32, kind: u8, n: u64) {
        let mut low = Vec::new();
        let mut n = n;
        let first_holds = 1u64 << (7 - tag);
        while n >= first_holds {
            low.push((n & 0x7f) as u8);
            n >>= 7;
        }
        let kind = if tag == 0 { 0 } else { kind << (8 - tag) };
        let more = if low.is_empty() { 0 } else { 1 << (7 - tag) };
        out.push(kind | more | n as u8);
        while let Some(b) = low.pop() {
            out.push(b | if low.is_empty() { 0 } else { 0x80 });
        }
    }

    /// A patch that takes stretches of `old` (where from, where to, how long), and what it gives.
    fn patch(old: &[u8], new: &[u8], covers: &[(usize, usize, usize)], zstd: bool) -> Vec<u8> {
        let (mut cover, mut fresh, mut adds) = (Vec::new(), Vec::new(), Vec::new());
        let (mut old_end, mut new_end) = (0usize, 0usize);
        for (from, to, len) in covers {
            let back = *from < old_end;
            put(&mut cover, 1, back.into(), from.abs_diff(old_end) as u64);
            put(&mut cover, 0, 0, (to - new_end) as u64);
            put(&mut cover, 0, 0, *len as u64);
            fresh.extend(&new[new_end..*to]);
            adds.extend(vec![0; to - new_end]);
            for i in 0..*len {
                adds.push(new[to + i].wrapping_sub(old[from + i]));
            }
            (old_end, new_end) = (from + len, to + len);
        }
        fresh.extend(&new[new_end..]);
        adds.extend(vec![0; new.len() - new_end]);
        // the adds as runs: of one byte, or of bytes that differ
        let (mut runs, mut bytes) = (Vec::new(), Vec::new());
        let mut i = 0;
        while i < adds.len() {
            let same = adds[i..].iter().take_while(|b| **b == adds[i]).count();
            if same > 3 || i + same == adds.len() {
                match adds[i] {
                    0 => put(&mut runs, 2, 0, same as u64 - 1),
                    255 => put(&mut runs, 2, 1, same as u64 - 1),
                    b => {
                        put(&mut runs, 2, 2, same as u64 - 1);
                        bytes.push(b);
                    }
                }
                i += same;
            } else {
                let n = 5.min(adds.len() - i);
                put(&mut runs, 2, 3, n as u64 - 1);
                bytes.extend(&adds[i..i + n]);
                i += n;
            }
        }
        let mut out = MAGIC.to_vec();
        out.extend(if zstd { &b"zstd\0"[..] } else { b"\0" });
        for n in [new.len(), old.len(), covers.len()] {
            put(&mut out, 0, 0, n as u64);
        }
        let mut body = Vec::new();
        for part in [cover, runs, bytes, fresh] {
            put(&mut out, 0, 0, part.len() as u64);
            if zstd && !part.is_empty() {
                let packed = zstd::encode_all(&part[..], 3).unwrap();
                put(&mut out, 0, 0, packed.len() as u64);
                body.extend(packed);
            } else {
                put(&mut out, 0, 0, 0);
                body.extend(part);
            }
        }
        out.extend(body);
        out
    }

    fn file(bytes: &[u8]) -> File {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(bytes).unwrap();
        f
    }

    fn applied(patch: &[u8], old: Option<&[u8]>) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let old = old.map(file);
        let n = apply(&file(patch), old.as_ref(), &mut out, &|| false)?;
        assert_eq!(n, out.len() as u64);
        Ok(out)
    }

    /// Bytes that look random but are always the same.
    fn noise(len: usize, mut seed: u32) -> Vec<u8> {
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect()
    }

    /// An old file and a new one with a stretch moved, one changed and something new in it, and the
    /// covers between them.
    #[allow(clippy::type_complexity)]
    fn versions() -> (Vec<u8>, Vec<u8>, Vec<(usize, usize, usize)>) {
        let old = noise(900_000, 1);
        let mut new = noise(1_000, 2);
        new.extend(&old[400_000..800_000]);
        new.extend(noise(300, 3));
        let mut changed = old[..300_000].to_vec();
        changed[10] = changed[10].wrapping_add(255);
        changed[1000..1400].iter_mut().for_each(|b| *b ^= 0x5a);
        changed[5000..9000]
            .iter_mut()
            .for_each(|b| *b = b.wrapping_add(7));
        new.extend(changed);
        new.extend(noise(70_000, 4));
        let covers = vec![(400_000, 1_000, 400_000), (0, 401_300, 300_000)];
        (old, new, covers)
    }

    #[test]
    fn a_patch_gives_the_new_file() {
        let (old, new, covers) = versions();
        for zstd in [false, true] {
            let p = patch(&old, &new, &covers, zstd);
            assert!(applied(&p, Some(&old)).unwrap() == new, "zstd: {zstd}");
            // one that takes nothing of the old file
            let p = patch(&old, &new, &[], zstd);
            assert!(applied(&p, Some(&old)).unwrap() == new);
            // from nothing, and to nothing
            let p = patch(&[], &new, &[], zstd);
            assert!(applied(&p, None).unwrap() == new);
            let p = patch(&old, &[], &[], zstd);
            assert!(applied(&p, Some(&old)).unwrap().is_empty());
        }
    }

    #[test]
    fn a_patch_for_another_file_or_of_another_kind_isnt_applied() {
        let (old, new, covers) = versions();
        let p = patch(&old, &new, &covers, true);
        assert!(applied(&p, Some(&old[1..])).is_err());
        assert!(applied(&p, None).is_err());
        assert!(applied(b"HDIFFSF20&zstd\0", Some(&old)).is_err());
        assert!(applied(b"", Some(&old)).is_err());
        let mut lzma = p.clone();
        lzma[8..12].copy_from_slice(b"lzma");
        assert!(applied(&lzma, Some(&old)).is_err());
    }

    /// Whatever is wrong with a patch, it ends with an error or a file of the size it says: never in
    /// a crash or without an end.
    #[test]
    fn a_damaged_patch_is_an_error() {
        let (old, new, covers) = versions();
        let (old, new) = (&old[..], &new[..]);
        for zstd in [false, true] {
            let p = patch(old, new, &covers, zstd);
            for cut in [9, 14, 20, 30, 60, p.len() / 2, p.len() - 1] {
                assert!(applied(&p[..cut], Some(old)).is_err(), "cut at {cut}");
            }
            for i in 0..60 {
                let mut p = p.clone();
                p[8 + i] ^= 0xff;
                if let Ok(out) = applied(&p, Some(old)) {
                    assert!(out.len() < 1 << 32);
                }
            }
        }
    }

    #[test]
    fn it_stops_when_told_to() {
        let (old, new, covers) = versions();
        let p = file(&patch(&old, &new, &covers, true));
        let why = apply(&p, Some(&file(&old)), &mut io::sink(), &|| true).unwrap_err();
        assert_eq!(why.to_string(), ludrift_core::STOPPED);
    }
}
