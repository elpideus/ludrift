//! A game's other versions: the builds and branches its store has, the ones seen here before, and
//! what the user wants of the one that's there (to stay on it; not to have its files checked).
//!
//! A store that can put another version in place implements [`Versions`]. What Ludrift knows itself
//! about a game's versions is its [`Record`], one small file each in `<data>/versions`: it's needed by
//! the library, and by the program that starts a Steam game, which has no library at hand.

use crate::store::Progress;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// One build of a game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// As its store names it: a build number, or a version. Empty for one put together from
    /// manifests nobody named.
    pub id: String,
    /// What people call it ("1.63 Hotfix"), when the store says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// When it came out (Unix seconds; 0: not known).
    pub date: u64,
    /// The branch it was on; empty: the one everybody gets.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub branch: String,
    /// On Steam: what each of the game's depots is (depot, manifest).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<u64, String>,
}

impl Build {
    /// What to call it in a sentence: "version 1.63", "build 7415221".
    pub fn called(&self) -> String {
        match (self.name.as_str(), self.id.as_str()) {
            ("", "") => "the version you chose".into(),
            ("", id) if id.bytes().all(|b| b.is_ascii_digit()) => format!("build {id}"),
            ("", id) => format!("version {id}"),
            (name, _) => format!("version {name}"),
        }
    }

    /// The same files: by the store's name for it, else by its parts.
    pub fn same(&self, other: &Build) -> bool {
        match (self.parts.is_empty(), other.parts.is_empty()) {
            (false, false) => {
                self.parts == other.parts
                    // told apart by the depots both have: a DLC may have come since
                    || (!self.id.is_empty()
                        && self.id == other.id
                        && self.parts.iter().all(|(d, m)| {
                            other.parts.get(d).is_none_or(|o| o == m)
                        }))
            }
            _ => !self.id.is_empty() && self.id == other.id,
        }
    }
}

/// A branch of a game: a test version, or an old one its maker keeps on offer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Branch {
    /// Empty: the one everybody gets.
    pub name: String,
    /// In its maker's words.
    pub about: String,
    pub build: String,
    pub date: u64,
    /// It needs a password.
    pub password: bool,
}

/// A part of a game that has manifests of its own (Steam's depots).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Depot {
    pub id: u64,
    /// The one that's there now.
    pub manifest: String,
    pub bytes: u64,
    /// The DLC it belongs to.
    pub dlc: Option<u64>,
    /// Where its old manifests are listed, for people.
    pub page: String,
}

/// What a store can do about versions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Can {
    pub branches: bool,
    /// A branch with a password.
    pub passwords: bool,
    /// Builds the store lists, or that were seen here.
    pub builds: bool,
    /// The store lists its older builds itself.
    pub lists: bool,
    /// Any build, by its manifests' numbers.
    pub manifests: bool,
}

/// What a store knows about a game's versions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    /// The build in the game's folder.
    pub now: Option<Build>,
    /// The newest of the branch it's on.
    pub newest: Option<Build>,
    pub branches: Vec<Branch>,
    /// Other builds, the newest first.
    pub builds: Vec<Build>,
    pub depots: Vec<Depot>,
    /// A page that tells what changed in each build, for people; empty: none.
    pub notes: String,
    pub can: Can,
    /// There are branches the list leaves out: a password shows them.
    pub hidden: bool,
    /// The builds' dates are when they came here: the store doesn't tell when they came out.
    pub since: bool,
    /// When the store's list was brought up to date last (Unix seconds; 0: now).
    pub as_of: u64,
    /// The store's list couldn't be had, and why.
    pub problem: Option<String>,
}

/// An update a game had, as a list of them for people tells it: its number and its day, not its
/// manifests.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Update {
    /// The build's number.
    pub id: String,
    /// When it came out (Unix seconds; 0: not known).
    pub date: u64,
    /// The page that has its manifests, and what changed.
    pub page: String,
}

/// Which version is wanted.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The newest of the branch the game is on.
    Newest,
    /// A branch, at its newest; empty: the one everybody gets.
    Branch(String),
    /// A build of the list, by its store's name.
    Build(String),
    /// A build by its manifests: (depot, manifest). Depots not named stay as they are.
    Parts(BTreeMap<u64, String>),
    /// A version kept beside the game, by its name.
    Kept(String),
}

/// A change of version, as the user asks for it.
#[derive(Clone)]
pub struct Wanted {
    pub to: Target,
    /// The branch's password. Never written down.
    pub password: Option<String>,
    /// The version that's there now is kept.
    pub keep: bool,
}

/// What a change of version comes to, before it's begun.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub from: Option<Build>,
    pub to: Option<Build>,
    /// It's there already.
    pub same: bool,
    /// What is downloaded, in bytes, when that's known.
    pub download: Option<u64>,
    /// Else the most it can be.
    pub most: Option<u64>,
    /// How many files change, when that's known.
    pub files: Option<u64>,
    /// What keeping the version that's there takes, in bytes, when that's known.
    pub keeping: Option<u64>,
    /// Free on the game's drive.
    pub free: Option<u64>,
    /// The game stays on it: it isn't the newest.
    pub holds: bool,
}

/// What a store does about its games' versions.
pub trait Versions: Send + Sync {
    /// The build a game has, as its store's own records say it: no network, asked often.
    fn now(&self, id: &str) -> Option<Build>;
    /// What there is. `password`: a branch's, whose builds are wanted too.
    fn list(&self, id: &str, password: Option<&str>) -> Result<Listed, String>;
    /// The updates the game had, the newest first, where the store itself doesn't list its builds
    /// and somebody else does. May use the network.
    fn updates(&self, _id: &str) -> Result<Vec<Update>, String> {
        Ok(Vec::new())
    }
    /// What a change comes to. Nothing is changed.
    fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, String>;
    /// Puts another version in the game's place, telling its progress. Stopped or failed, the game
    /// is as it was; what was downloaded stays for the next try where the store's tool can go on
    /// with it. Blocks until it's done.
    fn switch(&self, id: &str, wanted: &Wanted, progress: &Progress) -> Result<(), String>;
    /// The user wants the game to stay on its version, or not any more ([`Record::stay`] says so
    /// already): the store's own program is told, now or before it runs next.
    fn stays(&self, _id: &str) {}
    /// Ends a change that a crash cut in two ([`crate::beside::Beside::mend`]). Asked before
    /// anything is done with the game.
    fn mend(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
    /// When a build came out, as far as what's on this computer tells (Unix seconds; 0: not known).
    fn date(&self, _id: &str, _build: &Build) -> u64 {
        0
    }
    /// Whether the files of a game that stays on its version can be checked against that version.
    /// (Steam only checks against the newest one, and puts that in place.)
    fn checks_held(&self) -> bool {
        true
    }
    /// What a stopped or failed change left for the next try, in bytes. `None`: nothing.
    fn left(&self, _id: &str) -> Option<u64> {
        None
    }
    /// Deletes that. The game itself isn't touched.
    fn discard(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// A version kept beside a game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Its folder's name.
    pub name: String,
    pub build: Build,
    /// What it takes on the drive.
    pub bytes: u64,
    /// When it was put aside (Unix seconds).
    pub at: u64,
    pub folder: PathBuf,
    /// The store's own record of it, for when it comes back.
    pub record: serde_json::Value,
}

impl Kept {
    /// What was written in the game's folder after this, came after this version (nanoseconds since
    /// 1970). The whole second counts: the other version's own files were written in it too.
    pub fn since(&self) -> u128 {
        u128::from(self.at + 1) * 1_000_000_000
    }
}

/// What Ludrift knows about a game's versions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// It stays on the version it has: nothing updates it.
    pub stay: bool,
    /// Its files aren't checked, nor put right.
    pub unchecked: bool,
    /// What is really in its folder, while its store takes it for another build.
    pub on: Option<Build>,
    /// That other build. When its store has yet another one, it has changed the folder itself.
    pub told: Option<Build>,
    /// The builds seen in its folder, the last one first.
    pub seen: Vec<Build>,
    pub kept: Vec<Kept>,
    /// When a store's program wrote into its folder (from, to; nanoseconds since 1970), while a
    /// version is kept: files of other times are the player's.
    pub written: Vec<(u128, u128)>,
}

/// How many builds are remembered.
const SEEN: usize = 40;

impl Record {
    /// Notes the build that's there. True: it wasn't the last one.
    pub fn saw(&mut self, build: &Build) -> bool {
        if build.id.is_empty() && build.parts.is_empty() {
            return false;
        }
        let mut build = build.clone();
        if let Some(i) = self.seen.iter().position(|b| b.same(&build)) {
            let old = &self.seen[i];
            // what was known of it, where that's more
            if build.name.is_empty() {
                build.name = old.name.clone();
            }
            if build.date == 0 {
                build.date = old.date;
            }
            if build.id.is_empty() {
                build.id = old.id.clone();
            }
            if i == 0 && *old == build {
                return false;
            }
            self.seen.remove(i);
        }
        self.seen.insert(0, build);
        self.seen.truncate(SEEN);
        true
    }

    /// Whether there's nothing to know.
    fn is_empty(&self) -> bool {
        *self == Record::default()
    }

    /// Whether a file written then is the player's, not a store's.
    pub fn is_players(&self, when: u128, since: u128) -> bool {
        when > since
            && !self
                .written
                .iter()
                .any(|(from, to)| (from..=to).contains(&&when))
    }
}

/// What a finished change of version writes down ([`Record`]), once the new one is in place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct After {
    pub stay: bool,
    /// See [`Record::on`] and [`Record::told`].
    pub on: Option<Build>,
    pub told: Option<Build>,
    /// The build that's there now.
    pub now: Build,
    /// The store's own record of it, where its tool keeps one ([`crate::trade`]).
    pub record: serde_json::Value,
    pub kept: Option<Kept>,
    /// The kept version that was brought back.
    pub taken: Option<String>,
}

impl After {
    /// Twice is as good as once: a change cut off is written down again.
    pub fn apply(self, r: &mut Record) {
        r.stay = self.stay;
        r.on = self.on;
        r.told = self.told;
        r.saw(&self.now);
        if let Some(k) = self.kept
            && !r.kept.iter().any(|x| x.folder == k.folder)
        {
            r.kept.insert(0, k);
        }
        if let Some(name) = self.taken {
            r.kept.retain(|k| k.name != name);
        }
        if r.kept.is_empty() {
            r.written.clear();
        }
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The records' folder.
fn folder() -> PathBuf {
    crate::dirs::data().join("versions")
}

/// A game's file: an id is a store's own, and may be anything.
fn file(dir: &Path, store: &str, id: &str) -> PathBuf {
    let plain: String = id
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() || c == '-' {
            true => c.to_string(),
            false => format!("_{:x}", u32::from(c)),
        })
        .collect();
    dir.join(format!("{store}-{plain}.json"))
}

/// What is known about a game's versions.
pub fn record(store: &str, id: &str) -> Record {
    read(&file(&folder(), store, id))
}

fn read(file: &Path) -> Record {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The games of a store something is known of. (As their files are named: an id of plain letters
/// and digits is itself.)
pub fn known(store: &str) -> Vec<String> {
    let prefix = format!("{store}-");
    let names = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    names
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some(
                name.strip_prefix(&prefix)?
                    .strip_suffix(".json")?
                    .to_string(),
            )
        })
        .collect()
}

/// Changes what is known about a game's versions, one at a time over every program of Ludrift's.
pub fn change<T>(store: &str, id: &str, f: impl FnOnce(&mut Record) -> T) -> Result<T, String> {
    change_in(&folder(), store, id, f)
}

fn change_in<T>(
    dir: &Path,
    store: &str,
    id: &str,
    f: impl FnOnce(&mut Record) -> T,
) -> Result<T, String> {
    let file = file(dir, store, id);
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    std::fs::create_dir_all(dir).map_err(told)?;
    let _one = crate::files::lock(&dir.join(".lock"), &|| false)?;
    let was = read(&file);
    let mut now = was.clone();
    let out = f(&mut now);
    if now == was {
        return Ok(out);
    }
    if now.is_empty() {
        let _ = std::fs::remove_file(&file);
        return Ok(out);
    }
    let tmp = file.with_extension("tmp");
    let text = serde_json::to_string_pretty(&now).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &file))
        .map_err(told)?;
    Ok(out)
}

/// The numbers in what someone pasted, for a depot: a manifest's number, SteamDB's address of one, or
/// a line for Steam's console.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pasted {
    /// When it says so.
    pub app: Option<u64>,
    pub depot: Option<u64>,
    pub manifest: String,
}

/// Reads what someone pasted: a manifest's number, `https://steamdb.info/depot/<depot>/history/?changeid=M:<manifest>`
/// (or `…/manifests/`), or `download_depot <app> <depot> <manifest>`. `None`: there's no manifest in it.
pub fn pasted(text: &str) -> Option<Pasted> {
    // a manifest is a 64-bit number; short ones are apps, depots, dates
    let manifest = |s: &str| {
        (s.len() >= 12 && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok())
            .then(|| s.to_string())
    };
    let number = |s: &str| s.parse::<u64>().ok();
    let text = text.trim();
    if let Some((_, rest)) = text.split_once("download_depot") {
        let mut words = rest.split_whitespace();
        let (app, depot, m) = (words.next()?, words.next()?, words.next()?);
        return Some(Pasted {
            app: Some(number(app)?),
            depot: Some(number(depot)?),
            manifest: manifest(m)?,
        });
    }
    let words: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let after = |name: &str| {
        let i = words.iter().position(|w| w.eq_ignore_ascii_case(name))?;
        number(words.get(i + 1)?)
    };
    Some(Pasted {
        app: after("app"),
        depot: after("depot"),
        // the last one: an address can have a date or a change's number before it
        manifest: words.iter().rev().find_map(|w| manifest(w))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(id: &str, parts: &[(u64, &str)]) -> Build {
        Build {
            id: id.into(),
            parts: parts.iter().map(|(d, m)| (*d, m.to_string())).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn what_people_paste() {
        let of = |t: &str| pasted(t).map(|p| (p.app, p.depot, p.manifest));
        let m = "9024089880317800404";
        assert_eq!(of(&format!(" {m}\n")), Some((None, None, m.into())));
        for link in [
            format!("https://steamdb.info/depot/1238841/history/?changeid=M:{m}"),
            format!("steamdb.info/depot/1238841/manifests/#{m}"),
            format!("https://steamdb.info/depot/1238841/?manifest={m}"),
        ] {
            assert_eq!(of(&link), Some((None, Some(1238841), m.into())), "{link}");
        }
        let console = format!("download_depot 1238840 1238841 {m} 6522350665639726079");
        let all = Some((Some(1238840), Some(1238841), m.to_string()));
        assert_eq!(of(&console), all);
        assert_eq!(of(&format!("> {console}")), all);
        // no manifest in it
        for no in [
            "",
            "1238841",
            "https://steamdb.info/app/1238840/patchnotes/",
            "https://steamdb.info/depot/1238841/manifests/",
            "download_depot 1238840 1238841",
            "download_depot 1238840 1238841 latest",
            "99999999999999999999999",
        ] {
            assert_eq!(of(no), None, "{no}");
        }
    }

    #[test]
    fn builds_are_remembered_the_last_first() {
        let mut r = Record::default();
        assert!(!r.saw(&Build::default()));
        let one = Build {
            date: 5,
            ..build("1", &[(10, "a")])
        };
        assert!(r.saw(&one));
        assert!(!r.saw(&one));
        assert!(r.saw(&build("2", &[(10, "b")])));
        // back on the first: it's the last seen again, with its date
        assert!(r.saw(&build("1", &[(10, "a")])));
        let ids: Vec<_> = r.seen.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["1", "2"]);
        assert_eq!(r.seen[0].date, 5);
        // more is known of it now
        let dated = Build {
            date: 7,
            ..r.seen[1].clone()
        };
        r.saw(&dated);
        assert_eq!((r.seen.len(), r.seen[0].date), (2, 7));
        r.saw(&build("1", &[(10, "a")]));
        // a DLC came to the same build
        assert!(r.saw(&build("1", &[(10, "a"), (11, "x")])));
        assert_eq!((r.seen.len(), r.seen[0].parts.len()), (2, 2));
        for n in 0..100 {
            r.saw(&build(&format!("n{n}"), &[]));
        }
        assert_eq!(r.seen.len(), SEEN);
    }

    #[test]
    fn the_same_build_or_another() {
        let a = build("1", &[(10, "a"), (11, "x")]);
        assert!(a.same(&build("1", &[(10, "a")])));
        assert!(a.same(&build("", &[(10, "a"), (11, "x")])));
        assert!(!a.same(&build("1", &[(10, "b")])));
        assert!(!a.same(&build("", &[(10, "a")])));
        assert!(build("v2", &[]).same(&build("v2", &[])));
        assert!(!build("", &[]).same(&build("", &[])));
    }

    #[test]
    fn what_a_build_is_called() {
        assert_eq!(build("7415221", &[]).called(), "build 7415221");
        assert_eq!(build("++Prime-CL-5", &[]).called(), "version ++Prime-CL-5");
        assert_eq!(build("", &[(1, "a")]).called(), "the version you chose");
        let named = Build {
            name: "1.63".into(),
            ..build("7", &[])
        };
        assert_eq!(named.called(), "version 1.63");
    }

    #[test]
    fn a_record_is_kept_while_theres_something_in_it() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("versions");
        let is = |id: &str| file(&dir, "epic", id);
        change_in(&dir, "epic", "a/../b", |r| r.stay = true).unwrap();
        assert!(read(&is("a/../b")).stay);
        assert_eq!(is("a/../b").parent(), Some(dir.as_path()));
        assert_ne!(is("a_b"), is("a-b"));
        change_in(&dir, "epic", "a/../b", |r| r.stay = false).unwrap();
        assert!(!is("a/../b").exists());
        // one that can't be read is as none
        std::fs::write(is("x"), "{ half").unwrap();
        assert_eq!(read(&is("x")), Record::default());
    }

    #[test]
    fn a_change_is_written_down_once() {
        let mut r = Record {
            stay: true,
            written: vec![(5, 9)],
            ..Default::default()
        };
        let kept = Kept {
            name: "v1".into(),
            folder: "/g/.ludrift-versions/G/v1".into(),
            ..Default::default()
        };
        let after = After {
            stay: true,
            on: Some(build("1", &[])),
            told: Some(build("3", &[])),
            now: build("1", &[]),
            kept: Some(kept),
            ..Default::default()
        };
        after.clone().apply(&mut r);
        after.apply(&mut r);
        assert_eq!((r.kept.len(), r.seen.len()), (1, 1));
        // what a store wrote isn't the player's, nor what was there before
        let mine: Vec<_> = (1..12).filter(|t| r.is_players(*t, 3)).collect();
        assert_eq!(mine, [4, 10, 11]);
        let back = After {
            now: build("2", &[]),
            taken: Some("v1".into()),
            ..Default::default()
        };
        back.apply(&mut r);
        assert!(r.kept.is_empty() && r.written.is_empty() && !r.stay && r.on.is_none());
    }
}
