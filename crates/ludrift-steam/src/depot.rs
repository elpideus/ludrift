//! The files of a Steam depot, from its manifest: Steam keeps those of the builds it has seen in
//! `depotcache/<depot>_<manifest>.manifest`. With two of them, what changes between two builds is
//! known before anything is downloaded.
//!
//! A manifest is a few sections, each a number that says what it is, its length, and a protobuf
//! message: the files, then what the whole depot is.

use std::path::Path;

const FILES: u32 = 0x71F6_17D0;
const ABOUT: u32 = 0x1F48_12BE;
const END: u32 = 0x32C4_15AB;

/// A depot's files at one manifest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepotFiles {
    pub depot: u64,
    pub manifest: String,
    /// When it was made (Unix seconds).
    pub date: u64,
    pub files: Vec<DepotFile>,
}

/// What an entry of a depot is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    File,
    Folder,
    /// A link to this place.
    Link(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepotFile {
    /// In the game's folder, with `/` between folders, as the game's maker writes it.
    pub path: String,
    pub kind: Kind,
    pub size: u64,
    /// The SHA-1 of what's in it.
    pub sha: [u8; 20],
    /// A program (on Linux).
    pub program: bool,
    /// The player's settings: once they're there, Steam leaves them alone.
    pub settings: bool,
}

/// Goes through a protobuf message, field by field.
struct Message<'a>(&'a [u8]);

/// What a field holds.
enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Message<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(a)
    }

    /// The next field: its number and what it holds. `Err`: it isn't a message.
    fn next(&mut self) -> Result<Option<(u64, Field<'a>)>, ()> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let tag = self.varint().ok_or(())?;
        let field = match tag & 7 {
            0 => Field::Number(self.varint().ok_or(())?),
            1 => {
                let b = self.take(8).ok_or(())?;
                Field::Number(u64::from_le_bytes(b.try_into().map_err(|_| ())?))
            }
            2 => {
                let n = usize::try_from(self.varint().ok_or(())?).map_err(|_| ())?;
                Field::Bytes(self.take(n).ok_or(())?)
            }
            5 => {
                let b = self.take(4).ok_or(())?;
                Field::Number(u32::from_le_bytes(b.try_into().map_err(|_| ())?).into())
            }
            _ => return Err(()),
        };
        Ok(Some((tag >> 3, field)))
    }
}

/// A name in a manifest: some end with a zero.
fn name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).replace('\\', "/")
}

fn file(bytes: &[u8]) -> Result<DepotFile, ()> {
    const PROGRAM: u64 = 32;
    const SETTINGS: u64 = 1 | 2;
    const FOLDER: u64 = 64;
    let (mut m, mut f, mut flags) = (Message(bytes), DepotFile::default(), 0);
    let mut target = String::new();
    while let Some((n, field)) = m.next()? {
        match (n, field) {
            (1, Field::Bytes(b)) => f.path = name(b),
            (2, Field::Number(n)) => f.size = n,
            (3, Field::Number(n)) => flags = n,
            (5, Field::Bytes(b)) => f.sha = b.try_into().map_err(|_| ())?,
            (7, Field::Bytes(b)) => target = name(b),
            _ => {}
        }
    }
    f.program = flags & PROGRAM != 0;
    f.settings = flags & SETTINGS != 0;
    if !target.is_empty() {
        f.kind = Kind::Link(target);
    } else if flags & FOLDER != 0 {
        f.kind = Kind::Folder;
    }
    Ok(f)
}

/// Reads a manifest. `None`: it isn't one, it's cut short, or its names are encrypted (Steam writes
/// them readable once it has the depot's key).
pub fn read_depot(data: &[u8]) -> Option<DepotFiles> {
    let mut out = DepotFiles::default();
    let (mut rest, mut any) = (Message(data), false);
    let number = |m: &mut Message| Some(u32::from_le_bytes(m.take(4)?.try_into().ok()?));
    loop {
        let what = number(&mut rest)?;
        if what == END {
            break;
        }
        let long = number(&mut rest)? as usize;
        let mut m = Message(rest.take(long)?);
        match what {
            FILES => {
                any = true;
                while let Some((n, field)) = m.next().ok()? {
                    if let (1, Field::Bytes(b)) = (n, field) {
                        out.files.push(file(b).ok()?);
                    }
                }
            }
            ABOUT => {
                while let Some((n, field)) = m.next().ok()? {
                    match (n, field) {
                        (1, Field::Number(n)) => out.depot = n,
                        (2, Field::Number(n)) => out.manifest = n.to_string(),
                        (3, Field::Number(n)) => out.date = n,
                        (4, Field::Number(n)) if n != 0 => return None,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    any.then_some(out)
}

/// A depot's files at a manifest, when this Steam has seen that one.
pub fn depot_files(steam_root: &Path, depot: u64, manifest: &str) -> Option<DepotFiles> {
    if manifest.is_empty() || !manifest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let file = steam_root
        .join("depotcache")
        .join(format!("{depot}_{manifest}.manifest"));
    read_depot(&std::fs::read(file).ok()?).filter(|d| d.depot == depot && d.manifest == manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            out.push(if n > 0 { b | 0x80 } else { b });
            if n == 0 {
                return out;
            }
        }
    }

    fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
        [varint(field << 3 | 2), varint(b.len() as u64), b.to_vec()].concat()
    }

    fn number(field: u64, n: u64) -> Vec<u8> {
        [varint(field << 3), varint(n)].concat()
    }

    fn section(what: u32, b: &[u8]) -> Vec<u8> {
        [
            &what.to_le_bytes()[..],
            &(b.len() as u32).to_le_bytes()[..],
            b,
        ]
        .concat()
    }

    fn manifest(encrypted: u64) -> Vec<u8> {
        let entry = |name: &str, size: u64, flags: u64, more: &[u8]| {
            let sha = bytes(5, &[7; 20]);
            let chunk = bytes(6, &number(3, 0));
            let all = [
                bytes(1, name.as_bytes()),
                number(2, size),
                number(3, flags),
                sha,
                chunk,
                more.to_vec(),
            ];
            bytes(1, &all.concat())
        };
        let files = [
            entry("Data", 0, 64, &[]),
            entry("Data\\world.pak", 1 << 40, 0, &[]),
            entry("run.sh\0", 12, 32, &[]),
            entry("user.ini", 3, 1, &[]),
            entry("lib.so", 0, 512, &bytes(7, b"lib.so.1")),
        ]
        .concat();
        let about = [
            number(1, 1002),
            number(2, 9_024_089_880_317_800_404),
            number(3, 1_700_000_000),
            number(4, encrypted),
        ]
        .concat();
        [
            section(FILES, &files),
            section(ABOUT, &about),
            section(0x1B81_B817, b"signature"),
            END.to_le_bytes().to_vec(),
        ]
        .concat()
    }

    #[test]
    fn a_depots_files_are_read() {
        let d = read_depot(&manifest(0)).unwrap();
        assert_eq!((d.depot, d.date), (1002, 1_700_000_000));
        assert_eq!(d.manifest, "9024089880317800404");
        let paths: Vec<_> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["Data", "Data/world.pak", "run.sh", "user.ini", "lib.so"]
        );
        assert_eq!(d.files[0].kind, Kind::Folder);
        assert_eq!((d.files[1].size, d.files[1].sha), (1 << 40, [7; 20]));
        assert!(d.files[2].program && !d.files[1].program);
        assert!(d.files[3].settings);
        assert_eq!(d.files[4].kind, Kind::Link("lib.so.1".into()));
    }

    #[test]
    fn what_isnt_a_readable_manifest_isnt_read() {
        let whole = manifest(0);
        assert_eq!(read_depot(&whole[..whole.len() - 9]), None);
        assert_eq!(read_depot(b"nothing"), None);
        assert_eq!(read_depot(&manifest(1)), None);
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("depotcache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("1002_9024089880317800404.manifest"), &whole).unwrap();
        // one manifest under another's name
        std::fs::write(cache.join("1002_5.manifest"), &whole).unwrap();
        let read = |m: &str| depot_files(d.path(), 1002, m).is_some();
        assert!(read("9024089880317800404"));
        assert!(!read("5") && !read("6") && !read("../5") && !read(""));
    }

    /// Reads a real Steam's manifests of a depot, read-only:
    /// LUDRIFT_STEAM_ROOT=… LUDRIFT_DEPOT=1238841 LUDRIFT_MANIFEST=… LUDRIFT_APP=… \
    ///   cargo test -p ludrift-steam real_depot -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_depot() {
        let var = |v: &str| std::env::var(v).unwrap();
        let root = std::path::PathBuf::from(var("LUDRIFT_STEAM_ROOT"));
        let depot = var("LUDRIFT_DEPOT").parse().unwrap();
        let d = depot_files(&root, depot, &var("LUDRIFT_MANIFEST")).unwrap();
        let size: u64 = d.files.iter().map(|f| f.size).sum();
        println!("{} files, {size} bytes, made {}", d.files.len(), d.date);
        let b = crate::app_builds(&root, var("LUDRIFT_APP").parse().unwrap()).unwrap();
        for i in &b.branches {
            println!("{i:?}");
        }
        println!("{:?}", b.depot(depot, "public"));
    }
}
