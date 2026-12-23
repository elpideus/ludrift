//! Repacks: installers whose own script unpacks the game from big archives beside them. The script
//! draws on the installer's window, and once the game is there it starts things that wait for
//! someone: it runs with its windows on a screen nobody sees, until its log says the game is there.

use crate::links;
use std::path::Path;

/// What such a script unpacks with, by its file's name.
const UNPACKERS: [&str; 3] = ["isdone.dll", "isarcextract.dll", "unarc.dll"];

/// Whether an installer that carries these files unpacks its game with a script.
pub fn is_one<'a>(mut files: impl Iterator<Item = &'a str>) -> bool {
    files.any(|f| {
        let name = f.rsplit(['\\', '/']).next().unwrap_or_default();
        UNPACKERS.iter().any(|u| name.eq_ignore_ascii_case(u))
    })
}

/// Whether a part only installs what every game of Ludrift's has already (Visual C++, DirectX).
pub fn is_runtime(name: &str) -> bool {
    let name = name.to_lowercase();
    ["directx", "c++", "vcredist", "vc_redist", "vc redist"]
        .iter()
        .any(|r| name.contains(r))
}

/// Whether Setup's log says that all it does by itself is done: what's left are the programs its
/// last page offers (a check of the files that waits for a click, a website).
pub fn is_done(log: &str) -> bool {
    log.contains("Need to restart Windows?")
}

/// What Setup's log says went wrong: the last message it would have shown.
pub fn message(log: &str) -> Option<String> {
    // "2026-12-23 12:44:01.123   Text"; a message's further lines are only indented
    let text = |l: &str| {
        let stamped = l.len() > 23 && l.as_bytes()[4] == b'-' && l.is_char_boundary(23);
        if stamped { &l[23..] } else { l }.trim().to_string()
    };
    let lines: Vec<String> = log.lines().map(text).collect();
    let at = lines.iter().rposition(|l| {
        l.starts_with("Defaulting to ") && l.contains("suppressed message box")
            || l == "Exception message:"
            || l.starts_with("Message box (")
    })?;
    let said = lines[at + 1..].iter().find(|l| !l.is_empty())?;
    Some(said.chars().take(200).collect())
}

/// How many of the game's files aren't there, and how many there should be, as the repack's own
/// lists of checksums say (`_Redist/*.md5`, and `*.addon` until its script joins them). None without
/// a list. Only whether they're there: checking what's in them takes as long as the install.
pub fn missing(folder: &Path) -> Option<(usize, usize)> {
    let lists = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| crate::programs::is_for_extras(&e.file_name().to_string_lossy()))
        .filter_map(|e| std::fs::read_dir(e.path()).ok())
        .flat_map(|d| d.flatten().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md5") || e.eq_ignore_ascii_case("addon"))
        });
    let (mut gone, mut all) = (0, 0);
    for list in lists {
        let (Ok(text), Some(dir)) = (std::fs::read(&list), list.parent()) else {
            continue;
        };
        for line in text.split(|b| *b == b'\n') {
            // a name in letters of another code page can't be looked for
            let Some((sum, name)) = std::str::from_utf8(line)
                .ok()
                .and_then(|l| l.trim().split_once(char::is_whitespace))
            else {
                continue;
            };
            let name = name.trim_start().trim_start_matches('*');
            if sum.len() != 32 || !sum.bytes().all(|b| b.is_ascii_hexdigit()) || name.is_empty() {
                continue;
            }
            all += 1;
            let there = links::unix_path(dir, &format!("Z:{}\\{name}", dir.display()))
                .is_some_and(|p| p.is_file());
            gone += usize::from(!there);
        }
    }
    (all > 0).then_some((gone, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repacks_are_told_by_what_they_unpack_with() {
        assert!(is_one(["{tmp}\\bass.dll", "{tmp}\\ISDone.dll"].into_iter()));
        assert!(is_one(["{tmp}\\UnArc.dll"].into_iter()));
        assert!(!is_one(
            ["{app}\\game.exe", "{tmp}\\isdone.txt"].into_iter()
        ));
        assert!(!is_one([].into_iter()));
    }

    #[test]
    fn runtimes_are_told_from_the_games_parts() {
        for name in ["Update DirectX", "Download and Install C++ Redist 2012 x86"] {
            assert!(is_runtime(name), "{name}");
        }
        for name in [
            "Main game files",
            "Online fix",
            "French voices",
            "Bonus content",
        ] {
            assert!(!is_runtime(name), "{name}");
        }
    }

    #[test]
    fn setups_log_tells_how_it_went() {
        let log = "2026-12-23 12:44:01.123   Installation process succeeded.\r\n";
        assert!(!is_done(log));
        assert_eq!(message(log), None);
        let whole = format!("{log}2026-12-23 12:59:01.123   Need to restart Windows? No\r\n");
        assert!(is_done(&whole));
        let failed = format!(
            "{log}2026-12-23 12:44:02.000   Defaulting to OK for suppressed message box (OK):\r\n\
             \x20                          An error occurred while unpacking.\r\n\
             2026-12-23 12:44:03.000   Deinitializing Setup.\r\n"
        );
        assert_eq!(
            message(&failed).as_deref(),
            Some("An error occurred while unpacking.")
        );
    }

    #[test]
    fn what_a_repack_lists_is_looked_for() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        assert_eq!(missing(d.path()), None);
        for dir in ["_Redist", "Data/Win32"] {
            std::fs::create_dir_all(at(dir)).unwrap();
        }
        std::fs::write(at("_Redist/tool.exe"), "").unwrap();
        assert_eq!(missing(d.path()), None);
        let sum = "411caa8ac82f3255382c06fb5d9cf32e";
        std::fs::write(
            at("_Redist/game.md5"),
            format!(
                "; a remark\r\n{sum} *..\\Game.exe\r\n{sum} *..\\data\\win32\\a b.cas\r\nx y\r\n"
            ),
        )
        .unwrap();
        std::fs::write(at("_Redist/mp.addon"), format!("{sum} *..\\mp.cas\r\n")).unwrap();
        std::fs::write(at("Game.exe"), "").unwrap();
        assert_eq!(missing(d.path()), Some((2, 3)));
        std::fs::write(at("Data/Win32/a b.cas"), "").unwrap();
        std::fs::write(at("mp.cas"), "").unwrap();
        assert_eq!(missing(d.path()), Some((0, 3)));
    }
}
