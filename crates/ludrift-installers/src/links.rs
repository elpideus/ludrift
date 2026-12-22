//! Windows shortcuts (.lnk), which installers make for what they installed, and Windows's paths in a
//! prefix.

use std::path::{Path, PathBuf};

/// What a shortcut starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// The program, as Windows sees it.
    pub target: String,
    pub args: String,
    pub working_dir: String,
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
    .ok()
}

/// A text that ends with a zero, in the system's letters (Latin ones here) or UTF-16.
fn text_at(b: &[u8], at: usize, wide: bool) -> Option<String> {
    let b = b.get(at..)?;
    Some(if wide {
        let units = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
        String::from_utf16_lossy(&units.take_while(|u| *u != 0).collect::<Vec<_>>())
    } else {
        b.iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as char)
            .collect()
    })
}

/// Reads a shortcut (Microsoft's MS-SHLLINK): the target in its link information or its environment
/// block, then the arguments and the folder among its texts.
pub fn read(b: &[u8]) -> Option<Link> {
    (u32_at(b, 0)? == 0x4c).then_some(())?;
    let flags = u32_at(b, 20)?;
    let has = |bit: u32| flags & (1 << bit) != 0;
    let mut at = 0x4c;
    if has(0) {
        at += 2 + u16_at(b, at)?;
    }
    let mut link = Link::default();
    if has(1) {
        let info = b.get(at..at.checked_add(u32_at(b, at)?)?)?;
        let (header, what) = (u32_at(info, 4)?, u32_at(info, 8)?);
        if what & 1 != 0 {
            // from 0x24 bytes on the header also has the paths in UTF-16
            let wide = header >= 0x24;
            let (base, rest) = match wide {
                true => (u32_at(info, 28)?, u32_at(info, 32)?),
                false => (u32_at(info, 16)?, u32_at(info, 24)?),
            };
            link.target = text_at(info, base, wide)?;
            link.target
                .push_str(&text_at(info, rest, wide).unwrap_or_default());
        }
        at += info.len();
    }
    // name, relative path, folder, arguments, icon: each with its length in front
    for bit in 2..=6 {
        if !has(bit) {
            continue;
        }
        let units = u16_at(b, at)?;
        let size = if has(7) { units * 2 } else { units };
        let raw = b.get(at + 2..at + 2 + size)?;
        let text = text_at(raw, 0, has(7))?;
        match bit {
            4 => link.working_dir = text,
            5 => link.args = text,
            _ => {}
        }
        at += 2 + size;
    }
    // blocks after it; one keeps the target with variables in it
    while link.target.is_empty() {
        let size = u32_at(b, at).filter(|s| *s >= 8)?;
        if u32_at(b, at + 4)? == 0xA000_0001 {
            link.target = text_at(b, at + 8 + 260, true)?;
        }
        at += size;
    }
    (!link.target.is_empty()).then_some(link)
}

/// Where a Windows path is on this system, for a prefix: `C:` is its `drive_c`, `Z:` everything,
/// other letters as the prefix has them. Windows's paths don't mind capitals: what's there is found
/// whatever they are.
pub fn unix_path(prefix: &Path, windows: &str) -> Option<PathBuf> {
    let (letter, rest) = windows.trim().split_once(':')?;
    let letter = letter.to_ascii_lowercase();
    (letter.len() == 1).then_some(())?;
    let mut at = match letter.as_str() {
        "c" => prefix.join("drive_c"),
        "z" => PathBuf::from("/"),
        l => std::fs::canonicalize(prefix.join("dosdevices").join(format!("{l}:"))).ok()?,
    };
    for part in rest.split(['\\', '/']).filter(|p| !p.is_empty()) {
        let exact = at.join(part);
        at = if exact.symlink_metadata().is_ok() {
            exact
        } else {
            let found = std::fs::read_dir(&at).ok().and_then(|d| {
                d.flatten()
                    .find(|e| e.file_name().to_string_lossy().to_lowercase() == part.to_lowercase())
            });
            found.map_or(exact, |e| e.path())
        };
    }
    Some(at)
}

/// Arguments written as Windows does: spaces between them, quotes around one with spaces.
pub fn arguments(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let (mut now, mut open, mut any) = (String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' => {
                open = !open;
                any = true;
            }
            c if c.is_whitespace() && !open => {
                if any || !now.is_empty() {
                    all.push(std::mem::take(&mut now));
                }
                any = false;
            }
            c => now.push(c),
        }
    }
    if any || !now.is_empty() {
        all.push(now);
    }
    all
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A shortcut as Wine writes it.
    pub(crate) fn shortcut(target: &str, dir: &str, args: &str) -> Vec<u8> {
        let mut b = vec![0u8; 0x4c];
        b[0] = 0x4c;
        // an id list, link information, a folder, arguments, UTF-16
        let flags: u32 = 1 | 1 << 1 | 1 << 4 | 1 << 5 | 1 << 7;
        b[20..24].copy_from_slice(&flags.to_le_bytes());
        b.extend([4, 0, 2, 0, 0, 0]);
        let base = 0x1c;
        let end = base + target.len() + 1;
        let size = end + 1;
        for n in [size, 0x1c, 1, 0, base, 0, end] {
            b.extend((n as u32).to_le_bytes());
        }
        b.extend(target.bytes());
        b.extend([0, 0]);
        for t in [dir, args] {
            b.extend((t.encode_utf16().count() as u16).to_le_bytes());
            b.extend(t.encode_utf16().flat_map(u16::to_le_bytes));
        }
        b.extend([0, 0, 0, 0]);
        b
    }

    #[test]
    fn a_shortcut_tells_what_it_starts() {
        let b = shortcut(r"C:\Games\Doom\doom.exe", r"C:\Games\Doom", "-iwad \"a b\"");
        let l = read(&b).unwrap();
        assert_eq!(l.target, r"C:\Games\Doom\doom.exe");
        assert_eq!(l.working_dir, r"C:\Games\Doom");
        assert_eq!(arguments(&l.args), ["-iwad", "a b"]);
        for cut in 0..b.len() {
            let _ = read(&b[..cut]);
        }
        assert_eq!(read(b"[Desktop Entry]"), None);
    }

    #[test]
    fn windows_paths_are_found_whatever_their_capitals() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("drive_c/Program Files/Doom");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(d.path().join("dosdevices")).unwrap();
        std::os::unix::fs::symlink(&game, d.path().join("dosdevices/g:")).unwrap();
        std::fs::write(game.join("Doom.exe"), b"MZ").unwrap();
        let at = |w: &str| unix_path(d.path(), w);
        let exe = game.join("Doom.exe");
        assert_eq!(at(r"C:\PROGRAM FILES\doom\DOOM.EXE"), Some(exe.clone()));
        assert_eq!(
            at(r"C:\Program Files\Doom\gone.exe"),
            Some(game.join("gone.exe"))
        );
        assert_eq!(
            at(r"g:\doom.exe"),
            Some(std::fs::canonicalize(&exe).unwrap())
        );
        assert_eq!(at(r"Z:\tmp"), Some(PathBuf::from("/tmp")));
        assert_eq!(at(r"Y:\x"), None);
        assert_eq!(at("doom.exe"), None);
    }
}
