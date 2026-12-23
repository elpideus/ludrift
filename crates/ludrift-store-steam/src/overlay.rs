//! Another build of a game, laid over a copy of the one that's there. Steam downloads only the files
//! that differ between two builds of a depot; everything else is taken from the game's own folder:
//!
//! - a file both builds have alike: the game's;
//! - one the wanted build has otherwise, or only it has: the downloaded one, checked against the
//!   build's own list (its size and SHA-1);
//! - one only the build that's there has: left out;
//! - one neither knows (a save, a mod, a settings file): the player's, it comes along.
//!
//! Windows doesn't tell upper and lower case apart, and builds of a game differ in it: files are
//! matched without it, unless a build itself has two names that differ in nothing else.

use ludrift_core::beside::folder_in;
use ludrift_core::files;
use ludrift_core::{Progress, STOPPED};
use ludrift_steam::{DepotFile, DepotFiles, Kind};
use sha1::{Digest as _, Sha1};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

fn told(p: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", p.display())
}

/// Two builds of a game: the files of the one that's there, and of the one that's wanted.
pub struct Overlay<'a> {
    had: BTreeMap<String, &'a DepotFile>,
    /// With the depot each is from.
    want: BTreeMap<String, (u64, &'a DepotFile)>,
    /// Upper and lower case are told apart.
    exact: bool,
}

/// A file to download.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Get<'a> {
    pub depot: u64,
    pub file: &'a DepotFile,
}

/// A name without its case.
fn key(path: &str, exact: bool) -> String {
    match exact {
        true => path.to_string(),
        false => path.to_lowercase(),
    }
}

/// Whether a path stays inside the folder it's put in.
fn inside(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// Whether a link's place is inside the game: as seen from the folder the link is in.
fn leads_inside(link: &str, to: &str) -> bool {
    let mut deep = Path::new(link).components().count() as i64 - 1;
    Path::new(to).components().all(|c| {
        deep += match c {
            Component::Normal(_) => 1,
            Component::CurDir => 0,
            Component::ParentDir => -1,
            _ => return false,
        };
        deep >= 0
    })
}

impl<'a> Overlay<'a> {
    /// From the depots as they are and as they're wanted. An error: a list names a file outside the
    /// game's folder.
    pub fn new(had: &'a [DepotFiles], want: &'a [DepotFiles]) -> Result<Overlay<'a>, String> {
        let all = || had.iter().chain(want).flat_map(|d| &d.files);
        if let Some(bad) = all().find(|f| !inside(&f.path)) {
            return Err(format!("“{}” leads out of the game's folder.", bad.path));
        }
        let twins = |d: &DepotFiles| {
            let mut seen: BTreeMap<String, &str> = BTreeMap::new();
            d.files.iter().any(|f| {
                seen.insert(key(&f.path, false), &f.path)
                    .is_some_and(|other| other != f.path)
            })
        };
        let exact = had.iter().chain(want).any(twins);
        let mut o = Overlay {
            had: BTreeMap::new(),
            want: BTreeMap::new(),
            exact,
        };
        for f in had.iter().flat_map(|d| &d.files) {
            o.had.insert(key(&f.path, exact), f);
        }
        // a file two depots have is the later one's
        for d in want {
            for f in &d.files {
                o.want.insert(key(&f.path, exact), (d.depot, f));
            }
        }
        Ok(o)
    }

    fn key(&self, at: &Path) -> String {
        key(&at.to_string_lossy(), self.exact)
    }

    /// Whether a file of the game is the store's, in either build.
    pub fn knows(&self, at: &Path) -> bool {
        let k = self.key(at);
        self.had.contains_key(&k) || self.want.contains_key(&k)
    }

    /// The files that are different in the wanted build, or only there.
    fn changed(&self) -> impl Iterator<Item = (&String, Get<'a>)> {
        self.want.iter().filter_map(|(k, (depot, f))| {
            let same = self
                .had
                .get(k)
                .is_some_and(|h| h.kind == f.kind && h.size == f.size && h.sha == f.sha);
            (f.kind == Kind::File && !same).then_some((
                k,
                Get {
                    depot: *depot,
                    file: *f,
                },
            ))
        })
    }

    /// What changes, whatever is there already: how many files, and their bytes.
    pub fn size(&self) -> (u64, u64) {
        let gone = self
            .had
            .iter()
            .filter(|(k, f)| f.kind == Kind::File && !self.want.contains_key(*k))
            .count() as u64;
        self.changed()
            .fold((gone, 0), |(n, b), (_, g)| (n + 1, b + g.file.size))
    }

    /// The bytes only the build that's there has: what it takes when it's kept, where copies share
    /// what's the same.
    pub fn only_had(&self) -> u64 {
        self.had
            .iter()
            .filter(|(k, h)| {
                h.kind == Kind::File
                    && !self
                        .want
                        .get(*k)
                        .is_some_and(|(_, w)| w.size == h.size && w.sha == h.sha)
            })
            .map(|(_, h)| h.size)
            .sum()
    }

    /// What has to be downloaded for the game in `game`. A changed file that's there as it's wanted
    /// (someone put it there by hand, or an earlier try did) isn't.
    pub fn missing(&self, game: &Path, progress: &Progress) -> Result<Vec<Get<'a>>, String> {
        let mut there: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        walk(game, Path::new(""), &mut |at, m| {
            if m.is_file() {
                there
                    .entry(self.key(at))
                    .or_default()
                    .push(at.to_path_buf());
            }
            Ok(())
        })?;
        let mut out = Vec::new();
        for (k, get) in self.changed() {
            let f = get.file;
            let kept = f.settings && there.contains_key(k);
            let fits = |at: &PathBuf| is(&game.join(at), f, progress);
            if f.size > 0 && !kept && !there.get(k).is_some_and(|all| all.iter().any(fits)) {
                out.push(get);
            }
            if progress.stopped() {
                return Err(STOPPED.into());
            }
        }
        Ok(out)
    }

    /// Makes the wanted build in `next` (an empty place) from the game and the downloaded files
    /// (`got` says where one is). `whole`: the game stays too, so where copies can't share anything
    /// its files are copied; else they're linked, and nothing is read or written.
    pub fn lay(
        &self,
        game: &Path,
        next: &Path,
        missing: &[Get],
        got: &dyn Fn(&Get) -> PathBuf,
        whole: bool,
        progress: &Progress,
    ) -> Result<(), String> {
        fs::create_dir_all(next).map_err(|e| told(next, e))?;
        let new: HashSet<String> = missing
            .iter()
            .map(|g| key(&g.file.path, self.exact))
            .collect();
        let link = !whole && !files::shares_blocks(game);
        let mut there = BTreeSet::new();
        walk(game, Path::new(""), &mut |at, m| {
            if progress.stopped() {
                return Err(STOPPED.into());
            }
            let k = self.key(at);
            if m.is_dir() {
                // an empty folder of the player's; one a build made comes with its files
                if !self.knows(at)
                    && fs::read_dir(game.join(at)).is_ok_and(|mut d| d.next().is_none())
                {
                    folder_in(next, at)?;
                }
                return Ok(());
            }
            if m.is_symlink() {
                // what's behind it isn't in the game's folder: it can't have two versions
                let under = format!("{k}/");
                let mut names = self.want.keys().chain(self.had.keys());
                if names.any(|n| n.starts_with(&under)) {
                    return Err(format!(
                        "{} is a link to another place: Ludrift can't change the version of what is behind it.",
                        at.display()
                    ));
                }
            }
            let stays = match (self.want.get(&k), self.had.get(&k)) {
                (Some(_), _) => !new.contains(&k),
                (None, Some(h)) => h.settings,
                (None, None) => true,
            };
            if !stays {
                return Ok(());
            }
            let to = self.place(next, &at.to_string_lossy())?;
            // two files of the game that differ in case only: the first one stays
            if fs::symlink_metadata(&to).is_ok() {
                return Ok(());
            }
            there.insert(k);
            carry(&game.join(at), &to, m, link)
        })?;
        for get in missing {
            if progress.stopped() {
                return Err(STOPPED.into());
            }
            let to = self.place(next, &get.file.path)?;
            files::clone_file(&got(get), &to).map_err(|e| told(&to, e))?;
            self.finished(get.file, &to)?;
        }
        // what comes without being downloaded: folders, links, empty files
        for (k, (_, f)) in &self.want {
            match &f.kind {
                Kind::Folder => {
                    let to = self.place(next, &f.path)?;
                    if fs::symlink_metadata(&to).is_err() {
                        fs::create_dir(&to).map_err(|e| told(&to, e))?;
                    }
                }
                Kind::Link(target) if !there.contains(k) => {
                    if !leads_inside(&f.path, target) {
                        return Err(format!("“{}” leads out of the game's folder.", f.path));
                    }
                    let to = self.place(next, &f.path)?;
                    std::os::unix::fs::symlink(target, &to).map_err(|e| told(&to, e))?;
                }
                Kind::File if f.size == 0 && !there.contains(k) => {
                    let to = self.place(next, &f.path)?;
                    fs::File::create(&to).map_err(|e| told(&to, e))?;
                    self.finished(f, &to)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// A program can be started.
    fn finished(&self, f: &DepotFile, at: &Path) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if f.program { 0o755 } else { 0o644 };
        fs::set_permissions(at, fs::Permissions::from_mode(mode)).map_err(|e| told(at, e))
    }

    /// Where a file goes in `root`: in the folders that are there, whatever their case, and new ones
    /// where there are none. Never through a link.
    fn place(&self, root: &Path, path: &str) -> Result<PathBuf, String> {
        let mut at = PathBuf::new();
        let parts: Vec<&str> = path.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            let named = match self.exact {
                true => None,
                false => same_name(&root.join(&at), part),
            };
            at.push(named.unwrap_or_else(|| part.into()));
            if i + 1 < parts.len() {
                folder_in(root, &at)?;
            }
        }
        Ok(root.join(at))
    }
}

/// The name of an entry of a folder that is this one but for its case.
fn same_name(folder: &Path, name: &str) -> Option<std::ffi::OsString> {
    if fs::symlink_metadata(folder.join(name)).is_ok() {
        return Some(name.into());
    }
    let low = name.to_lowercase();
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.file_name())
        .find(|n| n.to_string_lossy().to_lowercase() == low)
}

/// Takes a file of the game along.
fn carry(from: &Path, to: &Path, m: &fs::Metadata, link: bool) -> Result<(), String> {
    if m.is_symlink() {
        return fs::read_link(from)
            .and_then(|t| std::os::unix::fs::symlink(t, to))
            .map_err(|e| told(to, e));
    }
    if link && fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    files::clone_file(from, to).map_err(|e| told(to, e))
}

/// Goes through a folder: files, links (never into them) and folders, a folder before what's in it.
fn walk(
    root: &Path,
    at: &Path,
    f: &mut dyn FnMut(&Path, &fs::Metadata) -> Result<(), String>,
) -> Result<(), String> {
    let dir = root.join(at);
    let mut names: Vec<_> = fs::read_dir(&dir)
        .and_then(|d| d.map(|e| e.map(|e| e.file_name())).collect())
        .map_err(|e| told(&dir, e))?;
    names.sort();
    for name in names {
        let at = at.join(name);
        let path = root.join(&at);
        let m = fs::symlink_metadata(&path).map_err(|e| told(&path, e))?;
        // sockets and pipes (a running program's) aren't part of a game
        if m.is_dir() || m.is_file() || m.is_symlink() {
            f(&at, &m)?;
        }
        if m.is_dir() {
            walk(root, &at, f)?;
        }
    }
    Ok(())
}

/// Whether a file on the drive is this one of a build: its size, then what's in it.
pub fn is(path: &Path, f: &DepotFile, progress: &Progress) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == f.size)
        && digest(path, progress).is_some_and(|d| d == f.sha)
}

/// A file's SHA-1. `None`: it can't be read, or it was stopped.
fn digest(path: &Path, progress: &Progress) -> Option<[u8; 20]> {
    let mut file = fs::File::open(path).ok()?;
    let mut sha = Sha1::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if progress.stopped() {
            return None;
        }
        match file.read(&mut buffer).ok()? {
            0 => return Some(sha.finalize().into()),
            n => sha.update(&buffer[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet() -> Progress<'static> {
        Progress::new(&|_, _| {}, &|| false)
    }

    fn file(path: &str, inside: &str) -> DepotFile {
        DepotFile {
            path: path.into(),
            size: inside.len() as u64,
            sha: Sha1::digest(inside.as_bytes()).into(),
            ..Default::default()
        }
    }

    fn depot(id: u64, files: Vec<DepotFile>) -> DepotFiles {
        DepotFiles {
            depot: id,
            manifest: "1".into(),
            date: 0,
            files,
        }
    }

    fn put(root: &Path, at: &str, inside: &str) {
        let p = root.join(at);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, inside).unwrap();
    }

    fn read(root: &Path, at: &str) -> Option<String> {
        fs::read_to_string(root.join(at)).ok()
    }

    /// A game at its newest build, and what its older one has.
    struct Case {
        dir: tempfile::TempDir,
        had: Vec<DepotFiles>,
        want: Vec<DepotFiles>,
    }

    impl Case {
        fn new() -> Case {
            let dir = tempfile::tempdir().unwrap();
            let game = dir.path().join("game");
            put(&game, "Game.exe", "new exe");
            put(&game, "Data/same.pak", "same");
            put(&game, "Data/only-new.pak", "only new");
            put(&game, "Data/changed.pak", "changed: new");
            put(&game, "user.ini", "mine");
            put(&game, "Data/save.sav", "a save");
            fs::create_dir_all(game.join("Screenshots")).unwrap();
            let settings = |inside: &str| DepotFile {
                settings: true,
                ..file("user.ini", inside)
            };
            let had = vec![
                depot(
                    1,
                    vec![
                        file("Game.exe", "new exe"),
                        file("Data/same.pak", "same"),
                        file("Data/only-new.pak", "only new"),
                        settings("theirs, new"),
                    ],
                ),
                depot(2, vec![file("Data/changed.pak", "changed: new")]),
            ];
            // the older build writes some names otherwise
            let want = vec![
                depot(
                    1,
                    vec![
                        DepotFile {
                            program: true,
                            ..file("game.exe", "old exe")
                        },
                        DepotFile {
                            path: "data".into(),
                            kind: Kind::Folder,
                            ..Default::default()
                        },
                        file("data/same.pak", "same"),
                        file("data/Deep/only-old.pak", "only old"),
                        file("data/empty", ""),
                        settings("theirs, old"),
                    ],
                ),
                depot(2, vec![file("Data/changed.pak", "changed: old")]),
            ];
            Case { dir, had, want }
        }

        fn at(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn lay(&self, whole: bool) -> Result<(), String> {
            let o = Overlay::new(&self.had, &self.want)?;
            let missing = o.missing(&self.at("game"), &quiet())?;
            let got = |g: &Get| self.at("got").join(g.depot.to_string()).join(&g.file.path);
            for g in &missing {
                let text = match g.file.path.as_str() {
                    "game.exe" => "old exe",
                    "data/Deep/only-old.pak" => "only old",
                    "Data/changed.pak" => "changed: old",
                    other => panic!("{other} isn't needed"),
                };
                put(
                    &self.at("got").join(g.depot.to_string()),
                    &g.file.path,
                    text,
                );
                assert!(is(&got(g), g.file, &quiet()));
            }
            o.lay(
                &self.at("game"),
                &self.at("next"),
                &missing,
                &got,
                whole,
                &quiet(),
            )
        }
    }

    #[test]
    fn an_older_build_over_the_newest() {
        use std::os::unix::fs::PermissionsExt as _;
        for whole in [true, false] {
            let c = Case::new();
            c.lay(whole).unwrap();
            let next = c.at("next");
            // changed and added files are the older build's, in the folders as the game has them
            let of = |at: &str| read(&next, at);
            assert_eq!(of("game.exe").as_deref(), Some("old exe"));
            assert_eq!(of("Data/changed.pak").as_deref(), Some("changed: old"));
            assert_eq!(of("Data/Deep/only-old.pak").as_deref(), Some("only old"));
            assert_eq!(of("Data/empty").as_deref(), Some(""));
            assert!(!next.join("data").exists() && !next.join("Game.exe").exists());
            let mode = fs::metadata(next.join("game.exe")).unwrap().permissions();
            assert_eq!(mode.mode() & 0o111, 0o111);
            // the same ones, and the player's
            assert_eq!(of("Data/same.pak").as_deref(), Some("same"));
            assert_eq!(of("Data/save.sav").as_deref(), Some("a save"));
            assert_eq!(of("user.ini").as_deref(), Some("mine"));
            assert!(next.join("Screenshots").is_dir());
            // not what only the newer one has
            assert_eq!(of("Data/only-new.pak"), None);
            // and the game is as it was
            let game = c.at("game");
            assert_eq!(read(&game, "Game.exe").as_deref(), Some("new exe"));
            assert_eq!(
                read(&game, "Data/only-new.pak").as_deref(),
                Some("only new")
            );
        }
    }

    #[test]
    fn what_changes_is_known_before() {
        let c = Case::new();
        let o = Overlay::new(&c.had, &c.want).unwrap();
        // two changed and two added (one empty), the settings file, and one that goes
        let bytes = "old exe".len() + "only old".len() + "changed: old".len() + "theirs, old".len();
        assert_eq!(o.size(), (6, bytes as u64));
        let old = "new exe".len() + "only new".len() + "changed: new".len() + "theirs, new".len();
        assert_eq!(o.only_had(), old as u64);
        assert!(o.knows(Path::new("DATA/Only-New.pak")));
        assert!(!o.knows(Path::new("Data/save.sav")));
        // a file that is already the older one isn't downloaded
        fs::write(c.at("game/Data/changed.pak"), "changed: old").unwrap();
        let missing = o.missing(&c.at("game"), &quiet()).unwrap();
        let paths: Vec<_> = missing.iter().map(|g| g.file.path.as_str()).collect();
        assert_eq!(paths, ["data/Deep/only-old.pak", "game.exe"]);
        // the same build: nothing
        let same = Overlay::new(&c.had, &c.had).unwrap();
        assert_eq!((same.size(), same.only_had()), ((0, 0), 0));
    }

    #[test]
    fn damaged_downloads_are_seen() {
        let d = tempfile::tempdir().unwrap();
        let f = file("a", "whole");
        put(d.path(), "a", "wHole");
        assert!(!is(&d.path().join("a"), &f, &quiet()));
        put(d.path(), "a", "whol");
        assert!(!is(&d.path().join("a"), &f, &quiet()));
        put(d.path(), "a", "whole");
        assert!(is(&d.path().join("a"), &f, &quiet()));
        // a link to the right file isn't the file
        std::os::unix::fs::symlink(d.path().join("a"), d.path().join("b")).unwrap();
        assert!(!is(&d.path().join("b"), &f, &quiet()));
    }

    #[test]
    fn nothing_leaves_the_games_folder() {
        for bad in ["../out", "/etc/passwd", "a/../../out", "", "a/./../.."] {
            let list = [depot(1, vec![file(bad, "x")])];
            assert!(Overlay::new(&list, &[]).is_err(), "{bad}");
            assert!(Overlay::new(&[], &list).is_err(), "{bad}");
        }
        assert!(leads_inside("lib/a.so", "../lib2/a.so.1"));
        assert!(leads_inside("a.so", "a.so.1"));
        assert!(!leads_inside("a.so", "../a"));
        assert!(!leads_inside("lib/a.so", "/usr/lib/a.so"));
        assert!(!leads_inside("lib/a.so", "../../a.so"));
        // a link a build brings
        let mut c = Case::new();
        c.want[0].files.push(DepotFile {
            path: "lib.so".into(),
            kind: Kind::Link("../../outside".into()),
            ..Default::default()
        });
        assert!(c.lay(true).is_err());
    }

    #[test]
    fn links_in_the_game() {
        let c = Case::new();
        let (game, away) = (c.at("game"), c.at("away"));
        put(&away, "x", "elsewhere");
        // the player's own link comes along as it is
        std::os::unix::fs::symlink(&away, game.join("Mods")).unwrap();
        c.lay(true).unwrap();
        assert_eq!(fs::read_link(c.at("next/Mods")).unwrap(), away);
        // one that stands for a folder of the game: nothing is done
        let c = Case::new();
        let (game, away) = (c.at("game"), c.at("away"));
        fs::rename(game.join("Data"), &away).unwrap();
        std::os::unix::fs::symlink(&away, game.join("Data")).unwrap();
        let why = c.lay(true).unwrap_err();
        assert!(why.contains("Data is a link"), "{why}");
        assert_eq!(read(&away, "changed.pak").as_deref(), Some("changed: new"));
    }

    #[test]
    fn hard_links_dont_reach_the_kept_game() {
        // the game's own file has a second name elsewhere: that one is never written to
        let c = Case::new();
        fs::hard_link(c.at("game/Data/changed.pak"), c.at("second")).unwrap();
        c.lay(false).unwrap();
        assert_eq!(
            read(c.dir.path(), "second").as_deref(),
            Some("changed: new")
        );
        assert_eq!(
            read(&c.at("next"), "Data/changed.pak").as_deref(),
            Some("changed: old")
        );
        // kept whole, the two don't share a file
        use std::os::unix::fs::MetadataExt as _;
        let c = Case::new();
        c.lay(true).unwrap();
        let ino = |at: &str| fs::metadata(c.at(at)).unwrap().ino();
        assert_ne!(ino("game/Data/same.pak"), ino("next/Data/same.pak"));
    }

    #[test]
    fn names_that_differ_only_in_case() {
        // a Linux game with both: told apart
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        put(&game, "lib/A", "1");
        put(&game, "lib/a", "2");
        let had = [depot(1, vec![file("lib/A", "1"), file("lib/a", "2")])];
        let want = [depot(1, vec![file("lib/A", "1")])];
        let o = Overlay::new(&had, &want).unwrap();
        let next = dir.path().join("next");
        let nothing = |_: &Get| PathBuf::new();
        o.lay(&game, &next, &[], &nothing, true, &quiet()).unwrap();
        assert_eq!(read(&next, "lib/A").as_deref(), Some("1"));
        assert_eq!(read(&next, "lib/a"), None);
    }

    #[test]
    fn stopped_it_stops() {
        let c = Case::new();
        let o = Overlay::new(&c.had, &c.want).unwrap();
        let stopped = Progress::new(&|_, _| {}, &|| true);
        assert_eq!(o.missing(&c.at("game"), &stopped), Err(STOPPED.into()));
        let nothing = |_: &Get| PathBuf::new();
        let laid = o.lay(&c.at("game"), &c.at("next"), &[], &nothing, true, &stopped);
        assert_eq!(laid, Err(STOPPED.into()));
    }
}
