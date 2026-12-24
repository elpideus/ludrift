//! The lists that say what a version of a game is made of, and what patches there are to it.

use crate::wire::Fields;
use crate::{Sum, sum_from};
use std::path::{Component, Path};

/// Where a part of a version is: a list, and the folder on the server its pieces (or patches) are in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The list's address.
    pub list: String,
    /// The list's MD5 sum, unpacked.
    pub sum: String,
    /// The address of the folder the pieces are in.
    pub folder: String,
}

/// The biggest piece there may be: HoYoverse's are 4 MB. What a worker holds in memory at a time.
const BIGGEST: u64 = 64 << 20;

/// A piece of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its name on the server.
    pub name: Box<str>,
    /// Where in the file it goes.
    pub at: u64,
    /// Its size, unpacked, and its sum.
    pub size: u64,
    pub sum: Sum,
    /// Its size as it's downloaded, and that one's sum, when the list has it.
    pub packed: u64,
    pub packed_sum: Option<Sum>,
}

/// A file of a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Its path in the game's folder. It never leads out of it.
    pub name: String,
    pub size: u64,
    pub sum: Sum,
    /// In their order, without a gap.
    pub pieces: Vec<Piece>,
}

/// What a file of a new version is made from, when it isn't made of pieces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// The file on the server it's in, where, and how long it is.
    pub file: Box<str>,
    pub at: u64,
    pub len: u64,
    /// The file of the old version it's for: its path and size. `None`: it holds the whole new file.
    pub from: Option<(String, u64)>,
}

/// A path in a game's folder that stays in it.
fn inside(name: &str) -> Result<String, String> {
    let plain = !name.is_empty()
        && !name.contains(['\\', '\0'])
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        && !name.starts_with(crate::work::FOLDER);
    plain
        .then(|| name.to_string())
        .ok_or_else(|| format!("The list names a file it may not: “{name}”."))
}

/// A file's name on the server, which goes into an address.
fn on_server(name: &str) -> Result<Box<str>, String> {
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    plain
        .then(|| name.into())
        .ok_or_else(|| format!("The list names a download it may not: “{name}”."))
}

fn needed(sum: &str, of: &str) -> Result<Sum, String> {
    sum_from(sum).ok_or_else(|| format!("The list has no checksum for {of}."))
}

/// The files of an (unpacked) list. Folders it names are left out: they come with their files.
pub fn files(list: &[u8]) -> Result<Vec<Listed>, String> {
    let mut out = Vec::new();
    for field in Fields(list) {
        let (1, file) = field? else { continue };
        let (mut name, mut sum, mut size, mut kind) = ("", "", 0, 0);
        let mut pieces = Vec::new();
        for field in Fields(file.bytes()) {
            match field? {
                (1, v) => name = v.text()?,
                (2, v) => pieces.push(piece(v.bytes())?),
                (3, v) => kind = v.number(),
                (4, v) => size = v.number(),
                (5, v) => sum = v.text()?,
                _ => {}
            }
        }
        // 64: a folder
        if kind == 64 {
            continue;
        }
        let name = inside(name)?;
        pieces.sort_by_key(|p| p.at);
        // where each one ends, the next begins: with every piece right, the file is
        let end = pieces.iter().try_fold(0u64, |end, p| {
            (p.at == end).then(|| end.checked_add(p.size)).flatten()
        });
        if end != Some(size) {
            return Err(format!("The list's pieces of {name} don't make it up."));
        }
        out.push(Listed {
            sum: needed(sum, &name)?,
            name,
            size,
            pieces,
        });
    }
    Ok(out)
}

fn piece(message: &[u8]) -> Result<Piece, String> {
    let (mut name, mut sum, mut packed_sum) = ("", "", "");
    let (mut at, mut packed, mut size) = (0, 0, 0);
    for field in Fields(message) {
        match field? {
            (1, v) => name = v.text()?,
            (2, v) => sum = v.text()?,
            (3, v) => at = v.number(),
            (4, v) => packed = v.number(),
            (5, v) => size = v.number(),
            (7, v) => packed_sum = v.text()?,
            _ => {}
        }
    }
    let name = on_server(name)?;
    if size == 0 || size > BIGGEST || packed == 0 || packed > BIGGEST {
        return Err(format!("The list gives {name} a size it can't have."));
    }
    Ok(Piece {
        sum: needed(sum, &name)?,
        packed_sum: sum_from(packed_sum),
        name,
        at,
        size,
        packed,
    })
}

/// The patches an (unpacked) list of them has from one version: for each new file its path and the
/// patch. Files it has none for didn't change, or have to be made of pieces.
pub fn patches(list: &[u8], from: &str) -> Result<Vec<(String, Patch)>, String> {
    let mut out = Vec::new();
    for field in Fields(list) {
        let (1, file) = field? else { continue };
        let mut name = "";
        let mut patch = None;
        for field in Fields(file.bytes()) {
            match field? {
                (1, v) => name = v.text()?,
                (4, v) => {
                    // an entry of a map: the version, then the patch from it
                    let (mut version, mut message) = ("", &[][..]);
                    for field in Fields(v.bytes()) {
                        match field? {
                            (1, v) => version = v.text()?,
                            (2, v) => message = v.bytes(),
                            _ => {}
                        }
                    }
                    if version == from {
                        patch = Some(one_patch(message)?);
                    }
                }
                _ => {}
            }
        }
        if let Some(patch) = patch {
            out.push((inside(name)?, patch));
        }
    }
    Ok(out)
}

fn one_patch(message: &[u8]) -> Result<Patch, String> {
    let (mut file, mut original) = ("", "");
    let (mut at, mut len, mut size) = (0, 0, 0);
    for field in Fields(message) {
        match field? {
            (1, v) => file = v.text()?,
            (6, v) => at = v.number(),
            (7, v) => len = v.number(),
            (8, v) => original = v.text()?,
            (9, v) => size = v.number(),
            _ => {}
        }
    }
    let file = on_server(file)?;
    if len == 0 || at.checked_add(len).is_none() {
        return Err(format!("The list gives {file} a size it can't have."));
    }
    let from = match original {
        "" => None,
        o => Some((inside(o)?, size)),
    };
    Ok(Patch {
        file,
        at,
        len,
        from,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays_in_the_games_folder() {
        for good in [
            "a.exe",
            "Data/StreamingAssets/x.blk",
            "Audio_English(US)_pkg_version",
            "a b/ü",
        ] {
            assert_eq!(inside(good).as_deref(), Ok(good));
        }
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a\\..\\x",
            "C:\\x",
            "a\0b",
            ".",
            "./x",
            ".ludrift-download/new/x",
        ] {
            assert!(inside(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_download_is_one_name() {
        assert!(on_server("56010f70ab424ad7_84b6913f1952bf11").is_ok());
        for bad in ["", "..", "a/b", "a?b", "a#b", "a%2fb", ".x", "http://x"] {
            assert!(on_server(bad).is_err(), "{bad:?}");
        }
    }
}
