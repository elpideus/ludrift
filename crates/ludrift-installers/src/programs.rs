//! What to start once an installer is done: the programs it put there, the likeliest first.

use crate::links;
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A program that may start the game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Program {
    pub path: PathBuf,
    /// Its shortcut's name, else its file's.
    pub name: String,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    #[serde(skip)]
    score: i64,
}

/// Where to look.
pub struct Places<'a> {
    /// The game's folder.
    pub folder: &'a Path,
    /// The prefix the installer ran in.
    pub prefix: &'a Path,
    /// What was in the prefix before ([`files`]).
    pub before: &'a BTreeSet<PathBuf>,
    /// What the installer says starts the game ([`crate::Look::starts`]).
    pub starts: &'a [String],
}

/// Whether a program is one an installer's shortcuts start, wherever it went.
pub fn is_one_of(program: &Path, starts: &[String]) -> bool {
    let path = program.to_string_lossy().to_lowercase();
    starts.iter().any(|s| {
        let end = s.to_lowercase().replace('\\', "/");
        path.strip_suffix(&end).is_some_and(|p| p.ends_with('/'))
    })
}

/// A folder of what games bring along: runtimes' setups, tools that check the files.
pub(crate) fn is_for_extras(folder: &str) -> bool {
    [
        "_redist",
        "redist",
        "_commonredist",
        "commonredist",
        "redistributables",
        "__installer",
    ]
    .iter()
    .any(|f| folder.eq_ignore_ascii_case(f))
}

/// Whether a program, by its path from the game's folder, only comes with the game.
pub(crate) fn is_extra(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split(['\\', '/']).collect();
    let name = parts.pop().unwrap_or_default();
    parts.into_iter().any(is_for_extras)
        || is_helper(name.rsplit_once('.').map_or(name, |(stem, _)| stem))
}

/// The programs and shortcuts in a prefix, outside Windows's own folder: taken before an installer
/// runs, to know what it added.
pub fn files(prefix: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    walk(&prefix.join("drive_c"), 9, &mut |p| {
        if ends_with(p, "exe") || ends_with(p, "lnk") {
            found.insert(p.to_path_buf());
        }
    });
    found
}

fn ends_with(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Every file of a folder, without following links or going into a prefix's Windows folder.
fn walk(dir: &Path, deep: usize, each: &mut dyn FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let (p, Ok(kind)) = (e.path(), e.file_type()) else {
            continue;
        };
        if kind.is_file() {
            each(&p);
        } else if kind.is_dir() && deep > 0 && !is_windows_own(&p) {
            walk(&p, deep - 1, each);
        }
    }
}

/// A folder of a prefix that comes with Windows.
fn is_windows_own(dir: &Path) -> bool {
    const FOLDERS: [&str; 4] = [
        "Internet Explorer",
        "Windows Media Player",
        "Windows NT",
        "Common Files",
    ];
    let within = |parent: &str| dir.parent().is_some_and(|p| p.ends_with(parent));
    dir.ends_with("drive_c/windows")
        || (FOLDERS.iter().any(|f| dir.ends_with(f))
            && (within("drive_c/Program Files") || within("drive_c/Program Files (x86)")))
}

/// Programs that come with games and aren't them: uninstallers, runtimes' setups, crash reporters.
fn is_helper(stem: &str) -> bool {
    let s = stem.to_lowercase();
    let starts = [
        "unins",
        "vcredist",
        "vc_redist",
        "vcr_",
        "dxsetup",
        "dxwebsetup",
        "directx",
        "dotnet",
        "ndp",
        "oalinst",
        "physx",
        "xnafx",
        "setup",
        "install",
        "crashpad",
        "crashreport",
        "crashsender",
        "crashhandler",
        "unitycrash",
        "ueprereq",
        "ue4prereq",
        "easyanticheat",
        "eac_",
        "beservice",
        "bsndrpt",
        "bugreport",
        "werfault",
        "wmfadist",
        "7z",
        "touchup",
        "cleanup",
        "python",
        "ffmpeg",
        "ffprobe",
        "quicksfv",
    ];
    let holds = [
        "uninstall",
        "redist",
        "prerequisite",
        "crashreporter",
        "crashhandler",
        "errorreport",
        "helper",
        "webhelper",
        "subprocess",
        "webengineprocess",
        "updater",
        "autoupdate",
    ];
    starts.iter().any(|w| s.starts_with(w)) || holds.iter().any(|w| s.contains(w))
}

/// Letters and digits only, in lower case.
fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// How much a program's name is the game's: all of it, the start, its first letters ("ck3").
fn alike(stem: &str, game: &str) -> i64 {
    let (s, g) = (plain(stem), plain(game));
    if s.is_empty() || g.is_empty() {
        return 0;
    }
    let letters: String = game
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| {
            // a number counts whole
            match w.chars().all(|c| c.is_ascii_digit()) {
                true => Some(w.to_string()),
                false => w.chars().next().map(|c| c.to_lowercase().collect()),
            }
        })
        .collect();
    if s == g {
        60
    } else if g.starts_with(&s) && s.len() > 2 || s.starts_with(&g) {
        40
    } else if s == letters && s.len() > 1 {
        35
    } else if g.contains(&s) && s.len() > 3 || s.contains(&g) {
        20
    } else {
        0
    }
}

/// The programs an installer put there for a game, the likeliest first. Shortcuts it made count
/// most, then what's named like the game, near the top of its folder, and big.
pub fn find(game: &str, places: &Places) -> Vec<Program> {
    // what a shortcut names through a link in the prefix is in the game's folder all the same
    let real = std::fs::canonicalize(places.folder).ok();
    let at = |windows: &str| {
        let path = links::unix_path(places.prefix, windows)?;
        let inside = std::fs::canonicalize(&path)
            .ok()
            .zip(real.as_ref())
            .and_then(|(p, real)| Some(places.folder.join(p.strip_prefix(real).ok()?)));
        // joining nothing leaves a slash at the end
        Some(inside.map_or(path, |p| p.components().collect()))
    };
    let extra = |p: &Path| {
        let inside = p.strip_prefix(places.folder).unwrap_or(p);
        is_extra(&match inside == p {
            // elsewhere only its name tells
            true => stem(p),
            false => inside.to_string_lossy().into_owned(),
        })
    };
    let mut all: Vec<Program> = gog(places.folder);
    let known = |all: &[Program], p: &Path| all.iter().any(|x| x.path == *p);
    let after = files(places.prefix);
    let new = || after.difference(places.before);
    for link in after.iter().filter(|p| ends_with(p, "lnk")) {
        let Some(l) = std::fs::read(link).ok().and_then(|b| links::read(&b)) else {
            continue;
        };
        let Some(path) = at(&l.target) else {
            continue;
        };
        // one that was there before counts when it leads to this game: installing again over a kept
        // prefix writes it anew
        if places.before.contains(link) && !path.starts_with(places.folder) {
            continue;
        }
        let name = stem(link);
        let is_program = ends_with(&path, "exe") || ends_with(&path, "bat");
        if !is_program
            || !path.is_file()
            || path.starts_with(places.prefix.join("drive_c/windows"))
            || extra(&path)
            || is_helper(&name)
            || known(&all, &path)
        {
            continue;
        }
        let named = alike(&name, game).max(alike(&stem(&path), game));
        all.push(Program {
            args: links::arguments(&l.args),
            working_dir: at(&l.working_dir).filter(|d| d.is_dir()),
            score: 100 + named,
            path,
            name,
        });
    }
    let mut programs: Vec<PathBuf> = new().filter(|p| ends_with(p, "exe")).cloned().collect();
    walk(places.folder, 7, &mut |p| {
        if ends_with(p, "exe") && !programs.contains(&p.to_path_buf()) {
            programs.push(p.to_path_buf());
        }
    });
    for p in programs {
        let name = stem(&p);
        if extra(&p) || known(&all, &p) {
            continue;
        }
        let above = p
            .strip_prefix(places.folder)
            .map_or(3, |r| r.components().count()) as i64;
        let megabytes = std::fs::metadata(&p).map_or(0, |m| m.len() / 1_000_000) as i64;
        // Unity keeps a game's data beside it, under its name
        let unity = p.with_file_name(format!("{name}_Data")).is_dir();
        // Unreal's real program is deep down; the one at the top starts it
        let shipping = name.to_lowercase().contains("-shipping");
        let score = alike(&name, game) - 6 * above + megabytes.min(15) + if unity { 40 } else { 0 }
            - if shipping { 20 } else { 0 };
        all.push(Program {
            score,
            path: p,
            name,
            args: Vec::new(),
            working_dir: None,
        });
    }
    // what the installer's own shortcuts start comes before what's guessed, but not before what a
    // store's file says
    for p in all.iter_mut().filter(|p| is_one_of(&p.path, places.starts)) {
        p.score += 60;
    }
    all.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.path.cmp(&b.path)));
    all
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// GOG's games say what starts them, in `goggame-<id>.info`.
fn gog(folder: &Path) -> Vec<Program> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !(name.starts_with("goggame-") && name.ends_with(".info")) {
            continue;
        }
        let Some(info) = std::fs::read_to_string(e.path())
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            continue;
        };
        for task in info["playTasks"].as_array().into_iter().flatten() {
            let within = |key: &str| {
                let rel = task[key].as_str().filter(|p| !p.is_empty())?;
                links::unix_path(folder, &format!("Z:{}\\{rel}", folder.display()))
            };
            let Some(path) = within("path").filter(|p| ends_with(p, "exe") && p.is_file()) else {
                continue;
            };
            let first = task["isPrimary"] == true;
            if !first && task["category"].as_str().is_some_and(|c| c != "game") {
                continue;
            }
            all.push(Program {
                name: task["name"]
                    .as_str()
                    .map_or_else(|| stem(&path), str::to_string),
                args: links::arguments(task["arguments"].as_str().unwrap_or_default()),
                working_dir: within("workingDir").filter(|d| d.is_dir()),
                score: if first { 300 } else { 150 },
                path,
            });
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(p: PathBuf, bytes: &[u8]) -> PathBuf {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn a_shortcut_comes_before_what_only_lies_there() {
        let d = tempfile::tempdir().unwrap();
        let (prefix, folder) = (d.path().join("pfx"), d.path().join("Custom/Doom"));
        put(prefix.join("drive_c/Program Files/IE/iexplore.exe"), b"MZ");
        put(prefix.join("drive_c/windows/notepad.exe"), b"MZ");
        let player = "drive_c/Program Files (x86)/Windows Media Player/wmplayer.exe";
        put(prefix.join(player), b"MZ");
        let before = files(&prefix);
        assert_eq!(before.len(), 1);
        let game = put(folder.join("bin/launcher.exe"), b"MZ");
        let other = put(folder.join("doom.exe"), b"MZ");
        put(folder.join("unins000.exe"), b"MZ");
        put(folder.join("_Redist/vcredist_x64.exe"), b"MZ");
        let start = "drive_c/users/me/Start Menu/Doom";
        let link = |name: &str, target: &Path, args: &str| {
            let t = crate::windows_path(target);
            put(
                prefix.join(start).join(name),
                &links::tests::shortcut(&t, &crate::windows_path(&folder), args),
            );
        };
        link("Play Doom.lnk", &game, "-fast");
        link("Uninstall Doom.lnk", &folder.join("unins000.exe"), "");
        link("Manual.lnk", &folder.join("manual.pdf"), "");
        let found = find(
            "Doom",
            &Places {
                folder: &folder,
                prefix: &prefix,
                before: &before,
                starts: &[],
            },
        );
        let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Play Doom", "doom"]);
        assert_eq!(found[0].path, game);
        assert_eq!(found[0].args, ["-fast"]);
        assert_eq!(found[0].working_dir.as_deref(), Some(folder.as_path()));
        assert_eq!(found[1].path, other);
        // by way of a link in the prefix: the same programs, once each
        std::fs::create_dir_all(prefix.join("drive_c/Games")).unwrap();
        std::os::unix::fs::symlink(&folder, prefix.join("drive_c/Games/Doom")).unwrap();
        put(
            prefix.join(start).join("Play Doom.lnk"),
            &links::tests::shortcut(r"C:\Games\Doom\bin\launcher.exe", r"C:\Games\Doom", "-fast"),
        );
        let places = Places {
            folder: &folder,
            prefix: &prefix,
            before: &before,
            starts: &[],
        };
        assert_eq!(find("Doom", &places), found);
        // installed again in the same prefix: its shortcut was there before
        let before = files(&prefix);
        let again = Places {
            before: &before,
            ..places
        };
        assert_eq!(find("Doom", &again), found);
    }

    #[test]
    fn the_games_own_program_is_first_without_shortcuts() {
        let d = tempfile::tempdir().unwrap();
        let prefix = d.path().join("pfx");
        let first = |game: &str, files: &[&str]| {
            let folder = d.path().join(plain(game));
            for f in files {
                put(folder.join(f), b"MZ");
            }
            let found = find(
                game,
                &Places {
                    folder: &folder,
                    prefix: &prefix,
                    before: &BTreeSet::new(),
                    starts: &[],
                },
            );
            found
                .first()
                .map(|p| p.path.strip_prefix(&folder).unwrap().display().to_string())
        };
        assert_eq!(
            first("Crusader Kings 3", &["editor.exe", "bin/ck3.exe"]).as_deref(),
            Some("bin/ck3.exe")
        );
        assert_eq!(
            first(
                "Oxenfree",
                &[
                    "aaa.exe",
                    "Night.exe",
                    "Night_Data/x",
                    "UnityCrashHandler64.exe"
                ]
            )
            .as_deref(),
            Some("Night.exe")
        );
        assert_eq!(
            first(
                "Stray",
                &[
                    "Stray.exe",
                    "Hk/Binaries/Win64/Stray-Win64-Shipping.exe",
                    "Engine/Extras/Redist/UEPrereqSetup_x64.exe"
                ]
            )
            .as_deref(),
            Some("Stray.exe")
        );
        assert_eq!(first("Nothing", &["readme.txt", "setup.exe"]), None);
    }

    #[test]
    fn the_installer_says_what_starts_the_game() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("Battlefield_1");
        let starts = ["BF1.exe".to_string()];
        let first = || {
            let places = Places {
                folder: &folder,
                prefix: &d.path().join("pfx"),
                before: &BTreeSet::new(),
                starts: &starts,
            };
            let found = find("Battlefield 1", &places).into_iter();
            found.map(|p| p.name).collect::<Vec<_>>()
        };
        // what an install that was cut short leaves is nothing to start
        put(folder.join("_Redist/QuickSFV.EXE"), b"MZ");
        put(folder.join("_Redist/dxwebsetup.exe"), b"MZ");
        put(folder.join("_Redist/other.exe"), b"MZ");
        assert!(first().is_empty());
        put(folder.join("Battlefield.exe"), b"MZ");
        put(folder.join("bf1.exe"), b"MZ");
        assert_eq!(first(), ["bf1", "Battlefield"]);
        assert!(is_one_of(&folder.join("bf1.exe"), &starts));
        assert!(!is_one_of(&folder.join("xbf1.exe"), &starts));
        assert!(!is_one_of(&folder.join("bf1.exe"), &[]));
    }

    #[test]
    fn gogs_games_say_what_starts_them() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("Game");
        put(folder.join("DOSBOX/dosbox.exe"), b"MZ");
        put(folder.join("Settings.exe"), b"MZ");
        put(
            folder.join("goggame-1.info"),
            br#"{"playTasks":[
            {"category":"tool","name":"Settings","path":"Settings.exe"},
            {"isPrimary":true,"category":"game","name":"Ultima","path":"dosbox\\DOSBox.exe",
             "workingDir":"DOSBOX","arguments":"-conf \"..\\a b.conf\""}]}"#,
        );
        let found = find(
            "Ultima",
            &Places {
                folder: &folder,
                prefix: &d.path().join("pfx"),
                before: &BTreeSet::new(),
                starts: &["Settings.exe".into()],
            },
        );
        assert_eq!(found[0].path, folder.join("DOSBOX/dosbox.exe"));
        assert_eq!(found[0].args, ["-conf", "..\\a b.conf"]);
        assert_eq!(found[0].working_dir, Some(folder.join("DOSBOX")));
        assert_eq!(found[1].name, "Settings");
    }
}
