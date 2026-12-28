//! Steam's app cache: what the Steam client knows about each app (its name and type) in Valve's
//! binary key-value format, and the games a signed-in account owns.
//!
//! Up to v29, one file, `appcache/appinfo.vdf`: a header (magic, universe, and from v29 the offset
//! of a string table), then one entry per app (id, size, a few fields, a hash), each holding a
//! binary key-value tree: `appinfo { appid, common { name, type, … }, … }`. In v29 keys are numbers
//! into the string table; in v28 they're written out.
//!
//! From v42 (Steam of November 2026), 256 files, `appcache/appinfo/appinfo_00.vdf` to `…_ff.vdf`:
//! an app is in the one its id's hash names ([`shard_of`]), and each file has its own index and
//! string table ([`parse_shard`]). Steam turns the one file into these and removes it.

use crate::Vdf;
use crate::linux::lists;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

const V28: u32 = 0x0756_4428;
const V29: u32 = 0x0756_4429;
const V42: u32 = 0x0756_442A;
/// The files of a v42 cache.
const SHARDS: u32 = 256;

/// What appinfo says about one app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppInfo {
    pub name: String,
    /// "game", "application", "tool", "demo", "dlc", "music"… (lower case)
    pub kind: String,
    /// It has a license (EULA) to accept before installing.
    pub has_eula: bool,
    /// Its licenses: what Steam asks to accept before installing it.
    pub eulas: Vec<Eula>,
    /// The ways it can be started, as its maker set them up: for every system, branch and DLC.
    pub launch: Vec<LaunchOption>,
    /// The compatibility tools it lists (Steam Play's manifest app): (name, display name).
    pub compat_tools: Vec<(String, String)>,
    /// Where its library logo sits on its library hero, as its maker placed it.
    pub logo: Option<LogoSpot>,
    /// The game a DLC belongs to (`common/parent`).
    pub parent: Option<u64>,
    /// Its DLC, as Steam lists them (`extended/listofdlc`): sold, free and withdrawn alike.
    pub dlc: Vec<u64>,
    /// Its depots that belong to a DLC (`depots/<depot>/dlcappid`): (depot, DLC). A DLC without
    /// one has no files of its own: it only unlocks what the game has.
    pub dlc_depots: Vec<(u64, u64)>,
    /// The systems it has a version for (`common/oslist`): "windows,macos,linux" (lower case).
    pub systems: String,
    /// The depots that are for some systems only (`depots/<depot>/config/oslist`): (depot, systems).
    pub depot_systems: Vec<(u64, String)>,
    /// The tools Valve picks for single games (Steam Play's manifest app): (game, tool).
    pub picked_tools: Vec<(u64, String)>,
}

impl AppInfo {
    /// Whether it has a version for Linux. `None`: its systems aren't told.
    pub fn for_linux(&self) -> Option<bool> {
        (!self.systems.is_empty()).then(|| lists(&self.systems, "linux"))
    }
}

/// Where a game's logo sits on its wide library art (`common/library_assets/logo_position`): the
/// art leaves room for it there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogoSpot {
    /// `BottomLeft`, `UpperCenter`, `CenterCenter` or `BottomCenter`.
    pub pinned: String,
    /// The logo's size, in percent of the art's width and height.
    pub width_pct: f32,
    pub height_pct: f32,
}

/// One license (EULA) of an app, as appinfo lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Eula {
    pub id: String,
    pub name: String,
    pub url: String,
    pub version: String,
}

/// One way to start an app, as appinfo lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOption {
    /// In the game's folder, with the system's own separators.
    pub executable: String,
    pub arguments: String,
    /// In English; may be empty.
    pub description: String,
    /// "default", "none", "option1", "config", "editor", "vr"… (may be empty)
    pub kind: String,
    /// The systems it's for: "windows", "linux", "macos"; empty: all.
    pub systems: String,
    /// "32" or "64"; empty: any.
    pub arch: String,
    /// The branches (betas) it's for; empty: all.
    pub branches: String,
}

/// The entry of `appinfo/config/launch/<n>/…` a key belongs to, and the key as `<sub>/<key>`.
fn launch_entry<'i>(
    info: &'i mut AppInfo,
    numbers: &mut Vec<String>,
    path: &[String],
    key: &str,
) -> Option<(&'i mut LaunchOption, String)> {
    if path.len() < 4 || path[1] != "config" || path[2] != "launch" {
        return None;
    }
    let i = match numbers.iter().position(|n| *n == path[3]) {
        Some(i) => i,
        None => {
            numbers.push(path[3].clone());
            info.launch.push(LaunchOption::default());
            numbers.len() - 1
        }
    };
    let name = path[4..]
        .iter()
        .map(String::as_str)
        .chain([key])
        .collect::<Vec<_>>()
        .join("/")
        .to_ascii_lowercase();
    Some((info.launch.get_mut(i)?, name))
}

fn set_launch(o: &mut LaunchOption, key: &str, value: &str) {
    let value = value.trim().to_string();
    match key {
        "executable" => o.executable = value,
        "arguments" => o.arguments = value,
        "description_loc/english" => o.description = value,
        "description" if o.description.is_empty() => o.description = value,
        "type" => o.kind = value.to_ascii_lowercase(),
        "config/oslist" => o.systems = value.to_ascii_lowercase(),
        "config/osarch" => o.arch = value,
        "config/betakey" => o.branches = value,
        _ => {}
    }
}

/// A DLC's parent, a game's DLC and its DLC's depots. Steam writes a lone number as a number, a
/// list as text (`"1117850"` or `"370000,370001"`).
fn set_dlc(info: &mut AppInfo, path: &[String], key: &str, value: &str) {
    let ids = || {
        value
            .split(',')
            .filter_map(|n| n.trim().parse::<u64>().ok())
            .filter(|n| *n > 0)
    };
    if path.len() == 2 && path[1] == "common" && key.eq_ignore_ascii_case("parent") {
        info.parent = ids().next();
    } else if path.len() == 2 && path[1] == "extended" && key.eq_ignore_ascii_case("listofdlc") {
        info.dlc = ids().collect();
    } else if path.len() == 3
        && path[1] == "depots"
        && key.eq_ignore_ascii_case("dlcappid")
        && let (Ok(depot), Some(dlc)) = (path[2].parse::<u64>(), ids().next())
    {
        info.dlc_depots.push((depot, dlc));
    }
}

/// The systems a game and its depots are for, and the tools Valve picks for single games.
fn set_systems(info: &mut AppInfo, path: &[String], key: &str, value: &str) {
    let at: Vec<&str> = path.iter().skip(1).map(String::as_str).collect();
    match (at.as_slice(), key) {
        (["common"], "oslist") => info.systems = value.to_ascii_lowercase(),
        (["depots", depot, "config"], "oslist") => {
            if let Ok(depot) = depot.parse() {
                info.depot_systems.push((depot, value.to_ascii_lowercase()));
            }
        }
        (["extended", "app_mappings", app], "tool") if !value.is_empty() => {
            if let Ok(app) = app.parse() {
                info.picked_tools.push((app, value.to_string()));
            }
        }
        _ => {}
    }
}

pub(crate) struct Reader<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.data.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    pub(crate) fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub(crate) fn i64(&mut self) -> Option<i64> {
        self.take(8)
            .map(|b| i64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    }
    pub(crate) fn cstr(&mut self) -> Option<&'a str> {
        let rest = self.data.get(self.at..)?;
        let len = rest.iter().position(|&b| b == 0)?;
        let s = std::str::from_utf8(&rest[..len]).ok();
        self.at += len + 1;
        Some(s.unwrap_or(""))
    }
}

/// One app's key-value tree, as the cache holds it: its bytes, whether its keys are numbers, and
/// the strings they stand for.
type Entry<'a> = (&'a [u8], bool, &'a [&'a str]);

/// Reads a whole one-file cache: app id → name and type. Apps without a name are left out.
#[cfg(test)]
fn parse(data: &[u8]) -> Result<BTreeMap<u32, AppInfo>, String> {
    let mut apps = BTreeMap::new();
    parse_some(data, |_| true, &mut |id, e| {
        keep(&mut apps, id, read_entry(e))
    })?;
    Ok(apps)
}

/// Hands `each` the apps `want` picks; the others are skipped unread.
fn parse_some(
    data: &[u8],
    want: impl Fn(u32) -> bool,
    each: &mut dyn FnMut(u32, Entry),
) -> Result<(), String> {
    let mut r = Reader { data, at: 0 };
    let magic = r.u32().ok_or("appinfo.vdf is empty")?;
    if magic != V28 && magic != V29 {
        return Err(format!("appinfo.vdf: unknown format {magic:#x}"));
    }
    let _universe = r.u32();
    let strings: Vec<&str> = if magic == V29 {
        let offset = r.i64().ok_or("appinfo.vdf: no string table")?;
        let mut s = Reader {
            data,
            at: usize::try_from(offset).map_err(|_| "appinfo.vdf: bad string table")?,
        };
        let count = s.u32().ok_or("appinfo.vdf: bad string table")?;
        (0..count).map_while(|_| s.cstr()).collect()
    } else {
        Vec::new()
    };
    while let Some(id) = r.u32() {
        if id == 0 {
            break;
        }
        let size = r.u32().ok_or("appinfo.vdf: cut short")? as usize;
        let start = r.at;
        // infostate, last updated, access token, sha1, change number, binary sha1
        let header = 4 + 4 + 8 + 20 + 4 + 20;
        if size < header {
            return Err("appinfo.vdf: an entry is too small".into());
        }
        if !want(id) {
            r.at = start + size;
            continue;
        }
        let body = data
            .get(start + header..start + size)
            .ok_or("appinfo.vdf: cut short")?;
        each(id, (body, magic == V29, &strings));
        r.at = start + size;
    }
    Ok(())
}

/// Adds an app that has a name, with its licenses that have an id.
fn keep(apps: &mut BTreeMap<u32, AppInfo>, id: u32, mut info: AppInfo) {
    info.eulas.retain(|e| !e.id.is_empty());
    if !info.name.is_empty() {
        apps.insert(id, info);
    }
}

/// The file of a v42 cache that holds an app: the low byte of its id's MurmurHash3 finish.
fn shard_of(id: u32) -> u32 {
    let mut h = id;
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h & 0xFF
}

/// Reads one file of a v42 cache: hands `each` the apps `want` picks; the others are skipped unread.
///
/// A header of eleven numbers (magic, universe, the file's number, how many files there are, its
/// apps, the index's size, the strings' count and size, the data's size, two checksums), the index
/// (per app: id, where its data starts in the data and its size, the size of a summary that
/// follows), the keys' strings, then the data: per app a hash and its key-value tree.
fn parse_shard(
    data: &[u8],
    want: impl Fn(u32) -> bool,
    each: &mut dyn FnMut(u32, Entry),
) -> Result<(), String> {
    const CUT: &str = "appinfo: a file is cut short";
    let mut r = Reader { data, at: 0 };
    let mut number = || r.u32().ok_or(CUT);
    let magic = number()?;
    if magic != V42 {
        return Err(format!("appinfo: unknown format {magic:#x}"));
    }
    let (_universe, _file, _files) = (number()?, number()?, number()?);
    let count = number()?;
    let index_size = number()? as usize;
    let string_count = number()?;
    let string_size = number()? as usize;
    let (_data_size, _checksums) = (number()?, (number()?, number()?));
    let index_at = 44;
    let strings_at = index_at + index_size;
    let data_at = strings_at.checked_add(string_size).ok_or(CUT)?;
    let mut s = Reader {
        data: data.get(..data_at).ok_or(CUT)?,
        at: strings_at,
    };
    let strings: Vec<&str> = (0..string_count).map_while(|_| s.cstr()).collect();
    let mut index = Reader {
        data: data.get(..strings_at).ok_or(CUT)?,
        at: index_at,
    };
    for _ in 0..count {
        let mut field = || index.u32().ok_or(CUT);
        let (id, offset, size, summary) = (field()?, field()?, field()?, field()?);
        index.at = index.at.checked_add(summary as usize).ok_or(CUT)?;
        if !want(id) {
            continue;
        }
        // a hash (SHA-1) of the tree, then the tree
        let start = data_at.checked_add(offset as usize).ok_or(CUT)?;
        let body = data
            .get(start + 20..start.checked_add(size as usize).ok_or(CUT)?)
            .ok_or(CUT)?;
        each(id, (body, true, &strings));
    }
    Ok(())
}

/// Where a Steam install keeps its app cache: the one file of v29 and before, or the 256 files of
/// v42. When both are there, the newer is the one Steam uses.
enum Cache {
    One(PathBuf),
    Shards(PathBuf),
}

impl Cache {
    fn of(steam_root: &Path) -> Option<Cache> {
        let one = steam_root.join("appcache/appinfo.vdf");
        let dir = steam_root.join("appcache/appinfo");
        let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let shards = modified(&dir.join("appinfo_00.vdf")).and(modified(&dir));
        match (modified(&one), shards) {
            (Some(a), Some(b)) if a > b => Some(Cache::One(one)),
            (_, Some(_)) => Some(Cache::Shards(dir)),
            (Some(_), None) => Some(Cache::One(one)),
            (None, None) => None,
        }
    }

    /// The file, or the files' folder.
    fn path(&self) -> &Path {
        match self {
            Cache::One(p) | Cache::Shards(p) => p,
        }
    }

    /// The apps it knows; `only`: just these (only the files that can hold them are read).
    fn apps(&self, only: Option<&[u32]>) -> Result<BTreeMap<u32, AppInfo>, String> {
        let mut apps = BTreeMap::new();
        self.each(only, &mut |id, e| keep(&mut apps, id, read_entry(e)))?;
        Ok(apps)
    }

    /// Hands `each` those apps' trees.
    fn each(&self, only: Option<&[u32]>, each: &mut dyn FnMut(u32, Entry)) -> Result<(), String> {
        let want = |id: u32| only.is_none_or(|ids| ids.contains(&id));
        let read =
            |file: &Path| std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()));
        match self {
            Cache::One(file) => parse_some(&read(file)?, want, each),
            Cache::Shards(dir) => {
                let files: BTreeSet<u32> = match only {
                    Some(ids) => ids.iter().map(|&id| shard_of(id)).collect(),
                    None => (0..SHARDS).collect(),
                };
                // a file Steam is writing just now is left out, not the whole cache
                let (mut problem, mut any) = (None, false);
                for n in files {
                    match read(&dir.join(format!("appinfo_{n:02x}.vdf")))
                        .and_then(|data| parse_shard(&data, want, each))
                    {
                        Ok(()) => any = true,
                        Err(e) => problem = Some(e),
                    }
                }
                match problem {
                    Some(e) if !any => Err(e),
                    _ => Ok(()),
                }
            }
        }
    }
}

/// The name and type in one app's key-value tree (`appinfo/common/name`, `…/type`).
fn read_entry((body, numbered_keys, strings): Entry) -> AppInfo {
    let mut r = Reader { data: body, at: 0 };
    let mut path: Vec<String> = Vec::new();
    let mut info = AppInfo::default();
    let mut launches: Vec<String> = Vec::new();
    while let Some(kind) = r.u8() {
        if kind == 0x08 {
            // end of a map
            if path.pop().is_none() {
                break;
            }
            continue;
        }
        let key = if numbered_keys {
            match r.u32() {
                Some(i) => strings.get(i as usize).copied().unwrap_or("").to_string(),
                None => break,
            }
        } else {
            match r.cstr() {
                Some(k) => k.to_string(),
                None => break,
            }
        };
        match kind {
            0x00 => {
                if path.len() == 2 && path[1] == "common" && key.eq_ignore_ascii_case("eulas") {
                    info.has_eula = true;
                }
                path.push(key)
            }
            0x01 => {
                let Some(value) = r.cstr() else { break };
                set_dlc(&mut info, &path, &key, value);
                set_systems(&mut info, &path, &key, value);
                if let Some((o, k)) = launch_entry(&mut info, &mut launches, &path, &key) {
                    set_launch(o, &k, value);
                }
                // appinfo/common/eulas/<n>/{id,name,url,version}
                if path.len() == 4 && path[1] == "common" && path[2].eq_ignore_ascii_case("eulas") {
                    let n: usize = path[3].parse().unwrap_or(usize::MAX);
                    if n < 64 {
                        while info.eulas.len() <= n {
                            info.eulas.push(Eula::default());
                        }
                        let e = &mut info.eulas[n];
                        match key.to_ascii_lowercase().as_str() {
                            "id" => e.id = value.to_string(),
                            "name" => e.name = value.to_string(),
                            "url" => e.url = value.to_string(),
                            "version" => e.version = value.to_string(),
                            _ => {}
                        }
                    }
                }
                // appinfo/extended/compat_tools/<name>/display_name (Steam Play's manifest)
                if path.len() == 4
                    && path[1] == "extended"
                    && path[2] == "compat_tools"
                    && key == "display_name"
                {
                    info.compat_tools.push((path[3].clone(), value.to_string()));
                }
                // appinfo/common/library_assets/logo_position/{pinned_position,width_pct,height_pct}
                if path.len() == 4
                    && path[1] == "common"
                    && path[2] == "library_assets"
                    && path[3] == "logo_position"
                {
                    let spot = info.logo.get_or_insert_with(LogoSpot::default);
                    match key.as_str() {
                        "pinned_position" => spot.pinned = value.to_string(),
                        "width_pct" => spot.width_pct = value.parse().unwrap_or(0.),
                        "height_pct" => spot.height_pct = value.parse().unwrap_or(0.),
                        _ => {}
                    }
                }
                let in_common = path.len() == 2 && path[1] == "common";
                if in_common && key.eq_ignore_ascii_case("name") {
                    info.name = value.to_string();
                } else if in_common && key.eq_ignore_ascii_case("type") {
                    info.kind = value.to_lowercase();
                }
            }
            0x02 | 0x03 | 0x04 | 0x06 => {
                let Some(raw) = r.take(4) else { break };
                // a logo's size may be a whole number (0x02) or a float (0x03)
                if path.len() == 4
                    && path[1] == "common"
                    && path[2] == "library_assets"
                    && path[3] == "logo_position"
                    && (kind == 0x02 || kind == 0x03)
                {
                    let bytes = [raw[0], raw[1], raw[2], raw[3]];
                    let n = if kind == 0x02 {
                        i32::from_le_bytes(bytes) as f32
                    } else {
                        f32::from_le_bytes(bytes)
                    };
                    let spot = info.logo.get_or_insert_with(LogoSpot::default);
                    match key.as_str() {
                        "width_pct" => spot.width_pct = n,
                        "height_pct" => spot.height_pct = n,
                        _ => {}
                    }
                }
                if kind == 0x02 {
                    let n = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    set_dlc(&mut info, &path, &key, &n.to_string());
                    if let Some((o, k)) = launch_entry(&mut info, &mut launches, &path, &key) {
                        set_launch(o, &k, &n.to_string());
                    }
                }
                // a version may be written as a number
                if kind == 0x02
                    && path.len() == 4
                    && path[1] == "common"
                    && path[2].eq_ignore_ascii_case("eulas")
                    && key.eq_ignore_ascii_case("version")
                {
                    let n: usize = path[3].parse().unwrap_or(usize::MAX);
                    if n < 64 {
                        while info.eulas.len() <= n {
                            info.eulas.push(Eula::default());
                        }
                        let v = i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                        info.eulas[n].version = v.to_string();
                    }
                }
            }
            0x07 | 0x0a => {
                if r.take(8).is_none() {
                    break;
                }
            }
            _ => break,
        }
    }
    info
}

/// One app's key-value tree, whole: numbers as text.
fn read_tree((body, numbered_keys, strings): Entry) -> Vdf {
    fn map(
        r: &mut Reader,
        numbered_keys: bool,
        strings: &[&str],
        deep: usize,
    ) -> Vec<(String, Vdf)> {
        let mut out = Vec::new();
        while let Some(kind) = r.u8().filter(|k| *k != 0x08) {
            let key = match numbered_keys {
                true => r
                    .u32()
                    .map(|i| strings.get(i as usize).copied().unwrap_or("")),
                false => r.cstr(),
            };
            let Some(key) = key.map(str::to_string) else {
                break;
            };
            let four = |r: &mut Reader| r.u32().map(|n| n as i32);
            let value = match kind {
                0x00 if deep < 64 => Some(Vdf::Map(map(r, numbered_keys, strings, deep + 1))),
                0x01 => r.cstr().map(|s| Vdf::Str(s.to_string())),
                0x02 => four(r).map(|n| Vdf::Str(n.to_string())),
                0x03 => four(r).map(|n| Vdf::Str(f32::from_bits(n as u32).to_string())),
                0x04 | 0x06 => four(r).map(|_| Vdf::Str(String::new())),
                0x07 | 0x0a => r.i64().map(|n| Vdf::Str((n as u64).to_string())),
                _ => None,
            };
            match value {
                Some(v) => out.push((key, v)),
                None => break,
            }
        }
        out
    }
    let mut r = Reader { data: body, at: 0 };
    Vdf::Map(map(&mut r, numbered_keys, strings, 0))
}

/// The builds Steam has of an app, by branch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppBuilds {
    /// "public" first, then the test ones and the old versions its maker offers.
    pub branches: Vec<BranchBuild>,
    /// What each of its depots is on each branch.
    pub depots: BTreeMap<u64, Vec<DepotBuild>>,
}

/// A branch, and the build it's at (`depots/branches/<name>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BranchBuild {
    pub name: String,
    pub build: String,
    /// When it got that build (Unix seconds; 0: not told).
    pub date: u64,
    /// In its maker's words; may be empty.
    pub about: String,
    pub password: bool,
}

/// A depot's files on one branch (`depots/<depot>/manifests/<branch>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepotBuild {
    pub branch: String,
    pub manifest: String,
    /// On the drive, and to download, in bytes (0: not told).
    pub size: u64,
    pub download: u64,
}

impl AppBuilds {
    pub fn branch(&self, name: &str) -> Option<&BranchBuild> {
        self.branches
            .iter()
            .find(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// A depot on a branch; a branch that doesn't name it has the public one.
    pub fn depot(&self, depot: u64, branch: &str) -> Option<&DepotBuild> {
        let on = self.depots.get(&depot)?;
        let of = |name: &str| on.iter().find(|d| d.branch.eq_ignore_ascii_case(name));
        of(branch).or_else(|| of("public"))
    }
}

fn builds_from(tree: &Vdf) -> AppBuilds {
    let mut out = AppBuilds::default();
    let Some(depots) = tree.path(&["appinfo", "depots"]) else {
        return out;
    };
    let text = |v: &Vdf, k: &str| v.get(k).and_then(Vdf::str).unwrap_or("").trim().to_string();
    let number = |v: &Vdf, k: &str| text(v, k).parse::<u64>().unwrap_or(0);
    for (key, v) in depots.entries() {
        if key.eq_ignore_ascii_case("branches") {
            out.branches = v
                .entries()
                .iter()
                .map(|(name, b)| BranchBuild {
                    name: name.clone(),
                    build: text(b, "buildid"),
                    date: number(b, "timeupdated"),
                    about: text(b, "description"),
                    password: number(b, "pwdrequired") != 0,
                })
                .filter(|b| !b.build.is_empty() || b.password)
                .collect();
            // the public one first, then the ones changed last
            out.branches
                .sort_by_key(|b| (b.name != "public", std::cmp::Reverse(b.date)));
            continue;
        }
        let Ok(depot) = key.parse::<u64>() else {
            continue;
        };
        let on: Vec<DepotBuild> = v
            .get("manifests")
            .into_iter()
            .flat_map(Vdf::entries)
            .map(|(branch, m)| DepotBuild {
                branch: branch.clone(),
                // before 2022, the number alone
                manifest: m.str().map_or_else(|| text(m, "gid"), str::to_string),
                size: number(m, "size"),
                download: number(m, "download"),
            })
            .filter(|d| !d.manifest.is_empty())
            .collect();
        if !on.is_empty() {
            out.depots.insert(depot, on);
        }
    }
    out
}

/// When Steam last wrote its app cache: how old what it says may be.
pub fn app_cache_at(steam_root: &Path) -> Option<std::time::SystemTime> {
    let cache = Cache::of(steam_root)?;
    std::fs::metadata(cache.path()).ok()?.modified().ok()
}

/// The builds of an app, as the app cache has them: Steam brings it up to date each time it runs.
pub fn app_builds(steam_root: &Path, id: u64) -> Option<AppBuilds> {
    let id = u32::try_from(id).ok()?;
    let mut found = None;
    Cache::of(steam_root)?
        .each(Some(&[id]), &mut |_, e| {
            found = Some(builds_from(&read_tree(e)))
        })
        .ok()?;
    found
}

/// What the app cache says about one app (only its entry is read).
pub fn app_info(steam_root: &Path, id: u64) -> Option<AppInfo> {
    let id = u32::try_from(id).ok()?;
    Cache::of(steam_root)?.apps(Some(&[id])).ok()?.remove(&id)
}

/// What the app cache says about some apps (only their entries are read). Apps it doesn't know are
/// left out.
pub fn apps_info(steam_root: &Path, ids: &[u64]) -> BTreeMap<u64, AppInfo> {
    let ids: Vec<u32> = ids
        .iter()
        .filter_map(|&id| u32::try_from(id).ok())
        .collect();
    Cache::of(steam_root)
        .and_then(|c| c.apps(Some(&ids)).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|(id, info)| (u64::from(id), info))
        .collect()
}

/// Where a game's logo sits on its wide art, as the app cache says. The cache is read once and
/// again when it changes.
pub fn logo_spot(steam_root: &Path, id: u64) -> Option<LogoSpot> {
    use std::sync::Mutex;
    type Spots = (
        std::path::PathBuf,
        Option<std::time::SystemTime>,
        HashMap<u32, LogoSpot>,
    );
    static KEPT: Mutex<Option<Spots>> = Mutex::new(None);
    let file = Cache::of(steam_root)?.path().to_path_buf();
    let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let fresh = kept
        .as_ref()
        .is_some_and(|(f, at, _)| *f == file && *at == changed);
    if !fresh {
        let spots = read(steam_root)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(id, info)| info.logo.map(|l| (id, l)))
            .collect();
        *kept = Some((file, changed, spots));
    }
    kept.as_ref()?.2.get(&u32::try_from(id).ok()?).cloned()
}

/// Reads the whole app cache of a Steam install.
pub fn read(steam_root: &Path) -> Result<BTreeMap<u32, AppInfo>, String> {
    Cache::of(steam_root)
        .ok_or_else(|| format!("{}: no app cache", steam_root.join("appcache").display()))?
        .apps(None)
}

/// The games the signed-in account has in its library, installed or not: the apps Steam keeps
/// library pictures for, and the apps the account has played, that appinfo ([`read`]) calls games.
pub fn owned_games(steam_root: &Path, info: &BTreeMap<u32, AppInfo>) -> Vec<(u64, String)> {
    let mut ids: Vec<u64> = std::fs::read_dir(steam_root.join("appcache/librarycache"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u64>().ok())
        .collect();
    let played: HashMap<u64, crate::UserApp> = crate::user_apps(steam_root);
    ids.extend(played.keys());
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter()
        .filter_map(|id| {
            let app = info.get(&u32::try_from(id).ok()?)?;
            (app.kind == "game").then(|| (id, app.name.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One appinfo entry's key-value tree, with numbered keys into `strings`.
    fn tree(strings: &mut Vec<String>, name: &str, kind: &str, id: u32) -> Vec<u8> {
        let key = |k: &str, strings: &mut Vec<String>| -> [u8; 4] {
            let i = match strings.iter().position(|s| s == k) {
                Some(i) => i,
                None => {
                    strings.push(k.to_string());
                    strings.len() - 1
                }
            };
            (i as u32).to_le_bytes()
        };
        let mut b = Vec::new();
        b.push(0x00);
        b.extend(key("appinfo", strings));
        b.push(0x02);
        b.extend(key("appid", strings));
        b.extend(id.to_le_bytes());
        b.push(0x00);
        b.extend(key("common", strings));
        b.push(0x01);
        b.extend(key("name", strings));
        b.extend(name.as_bytes());
        b.push(0);
        b.push(0x01);
        b.extend(key("type", strings));
        b.extend(kind.as_bytes());
        b.push(0);
        b.push(0x08); // end common
        b.push(0x00);
        b.extend(key("extended", strings));
        b.push(0x07);
        b.extend(key("big", strings));
        b.extend(7u64.to_le_bytes());
        b.push(0x08); // end extended
        b.push(0x08); // end appinfo
        b.push(0x08); // end root
        b
    }

    fn file(apps: &[(u32, &str, &str)]) -> Vec<u8> {
        let mut strings = Vec::new();
        let mut entries = Vec::new();
        for (id, name, kind) in apps {
            let body = tree(&mut strings, name, kind, *id);
            entries.extend(id.to_le_bytes());
            entries.extend(((60 + body.len()) as u32).to_le_bytes());
            entries.extend([0u8; 60]);
            entries.extend(body);
        }
        entries.extend(0u32.to_le_bytes());
        let mut out = Vec::new();
        out.extend(V29.to_le_bytes());
        out.extend(1u32.to_le_bytes());
        let table_at = 4 + 4 + 8 + entries.len();
        out.extend((table_at as i64).to_le_bytes());
        out.extend(entries);
        out.extend((strings.len() as u32).to_le_bytes());
        for s in &strings {
            out.extend(s.as_bytes());
            out.push(0);
        }
        out
    }

    #[test]
    fn names_and_types_are_read() {
        let data = file(&[
            (620, "Portal 2", "Game"),
            (228980, "Steamworks Common Redistributables", "Tool"),
        ]);
        let apps = parse(&data).unwrap();
        assert_eq!(
            apps.get(&620),
            Some(&AppInfo {
                name: "Portal 2".into(),
                kind: "game".into(),
                has_eula: false,
                eulas: Vec::new(),
                launch: Vec::new(),
                compat_tools: Vec::new(),
                logo: None,
                parent: None,
                dlc: Vec::new(),
                dlc_depots: Vec::new(),
                systems: String::new(),
                depot_systems: Vec::new(),
                picked_tools: Vec::new(),
            })
        );
        assert_eq!(apps[&228980].kind, "tool");
        assert!(parse(b"nope").is_err());
    }

    #[test]
    fn ways_to_start_are_read() {
        // appinfo/config/launch/{0,3}, keys written out (v28)
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let number = |k: &str, v: i32| [&[2u8][..], k.as_bytes(), &[0], &v.to_le_bytes()].concat();
        let body = [
            map(
                "appinfo",
                vec![
                    map("common", vec![text("name", "Game"), text("type", "game")]),
                    map(
                        "config",
                        vec![map(
                            "launch",
                            vec![
                                map(
                                    "0",
                                    vec![
                                        text("executable", "bin\\game.exe"),
                                        map(
                                            "description_loc",
                                            vec![
                                                text("english", "Play it"),
                                                text("italian", "Gioca"),
                                            ],
                                        ),
                                        text("description", "Other words"),
                                        map(
                                            "config",
                                            vec![text("oslist", "windows"), number("osarch", 64)],
                                        ),
                                    ],
                                ),
                                map(
                                    "3",
                                    vec![
                                        text("executable", "editor.exe"),
                                        text("type", "Editor"),
                                        map("config", vec![text("BetaKey", "staging")]),
                                    ],
                                ),
                            ],
                        )],
                    ),
                ],
            ),
            vec![8],
        ]
        .concat();
        let info = read_entry((&body, false, &[]));
        assert_eq!(info.name, "Game");
        assert_eq!(info.launch.len(), 2);
        let first = &info.launch[0];
        assert_eq!(first.executable, "bin\\game.exe");
        assert_eq!(
            (first.description.as_str(), first.arch.as_str()),
            ("Play it", "64")
        );
        assert_eq!(first.systems, "windows");
        assert_eq!(info.launch[1].kind, "editor");
        assert_eq!(info.launch[1].branches, "staging");
    }

    #[test]
    fn branches_and_their_depots_are_read() {
        // as Steam writes them: a list in text, numbers as text
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let number = |k: &str, v: i32| [&[2u8][..], k.as_bytes(), &[0], &v.to_le_bytes()].concat();
        let manifest = |branch: &str, gid: &str, size: &str| {
            map(
                branch,
                vec![text("gid", gid), text("size", size), text("download", "40")],
            )
        };
        let depots = vec![
            text("baselanguages", "english,italian"),
            map(
                "1001",
                vec![
                    map("config", vec![text("oslist", "windows")]),
                    map(
                        "manifests",
                        vec![
                            manifest("public", "111", "100"),
                            manifest("beta", "112", "120"),
                        ],
                    ),
                ],
            ),
            // not on the branch: it has the public one
            map("1002", vec![map("manifests", vec![text("public", "222")])]),
            // another app's
            map("228980", vec![text("depotfromapp", "228980")]),
            map(
                "branches",
                vec![
                    map(
                        "old",
                        vec![text("buildid", "5"), text("timeupdated", "1500000000")],
                    ),
                    map(
                        "beta",
                        vec![
                            text("buildid", "9"),
                            text("description", "Next patch"),
                            number("pwdrequired", 1),
                            text("timeupdated", "1700000000"),
                        ],
                    ),
                    map(
                        "public",
                        vec![text("buildid", "8"), text("timeupdated", "1600000000")],
                    ),
                ],
            ),
        ];
        let body = [
            map(
                "appinfo",
                vec![
                    map("common", vec![text("name", "Game")]),
                    map("depots", depots),
                ],
            ),
            vec![8],
        ]
        .concat();
        let b = builds_from(&read_tree((&body, false, &[])));
        let names: Vec<_> = b.branches.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["public", "beta", "old"]);
        let beta = b.branch("beta").unwrap();
        assert_eq!((beta.build.as_str(), beta.password), ("9", true));
        assert_eq!(
            (beta.about.as_str(), beta.date),
            ("Next patch", 1_700_000_000)
        );
        assert_eq!(b.depot(1001, "beta").unwrap().manifest, "112");
        assert_eq!(b.depot(1001, "beta").unwrap().size, 120);
        assert_eq!(b.depot(1002, "beta").unwrap().manifest, "222");
        assert_eq!(b.depot(228980, "public"), None);
        // cut short: what came before
        let cut = builds_from(&read_tree((&body[..body.len() / 2], false, &[])));
        assert!(cut.branches.is_empty());
    }

    #[test]
    fn the_logo_spot_is_read() {
        // appinfo/common/library_assets/logo_position (v28)
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let position = map(
            "logo_position",
            vec![
                text("pinned_position", "CenterCenter"),
                [&[2u8][..], b"width_pct", &[0], &41i32.to_le_bytes()].concat(),
                text("height_pct", "60"),
            ],
        );
        let common = map(
            "common",
            vec![
                text("name", "Game"),
                map("library_assets", vec![text("library_logo", "en"), position]),
            ],
        );
        let body = [map("appinfo", vec![common]), vec![8]].concat();
        let info = read_entry((&body, false, &[]));
        assert_eq!(
            info.logo,
            Some(LogoSpot {
                pinned: "CenterCenter".into(),
                width_pct: 41.,
                height_pct: 60.,
            })
        );
    }

    #[test]
    fn dlc_lists_parents_and_depots_are_read() {
        // v28: keys written out; one DLC as a number, several as text
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let number = |k: &str, v: i32| [&[2u8][..], k.as_bytes(), &[0], &v.to_le_bytes()].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let game = |listofdlc: Vec<u8>| {
            let depots = map(
                "depots",
                vec![
                    map(
                        "268911",
                        vec![map("config", vec![text("oslist", "windows")])],
                    ),
                    map("1117850", vec![text("dlcappid", "1117850")]),
                    map("1117851", vec![number("dlcappid", 1117850)]),
                    map("branches", vec![map("public", vec![text("buildid", "1")])]),
                ],
            );
            let body = map(
                "appinfo",
                vec![
                    map(
                        "common",
                        vec![text("name", "Cuphead"), text("type", "Game")],
                    ),
                    map("extended", vec![listofdlc]),
                    depots,
                ],
            );
            read_entry((&[body, vec![8]].concat(), false, &[]))
        };
        let one = game(number("listofdlc", 1117850));
        assert_eq!(one.dlc, [1117850]);
        assert_eq!(one.dlc_depots, [(1117850, 1117850), (1117851, 1117850)]);
        assert_eq!(one.parent, None);
        assert_eq!(
            game(text("listofdlc", "370000, 370001,x")).dlc,
            [370000, 370001]
        );
        let dlc = map(
            "appinfo",
            vec![map(
                "common",
                vec![
                    text("name", "The Delicious Last Course"),
                    text("type", "DLC"),
                    number("parent", 268910),
                ],
            )],
        );
        let dlc = read_entry((&[dlc, vec![8]].concat(), false, &[]));
        assert_eq!((dlc.kind.as_str(), dlc.parent), ("dlc", Some(268910)));
    }

    #[test]
    fn systems_and_valves_picks_are_read() {
        let text = |k: &str, v: &str| [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat();
        let map = |k: &str, inside: Vec<Vec<u8>>| {
            [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
        };
        let read = |inside: Vec<Vec<u8>>| {
            read_entry((&[map("appinfo", inside), vec![8]].concat(), false, &[]))
        };
        let depot = |id: &str, on: &str| map(id, vec![map("config", vec![text("oslist", on)])]);
        let game = read(vec![
            map(
                "common",
                vec![text("name", "Game"), text("oslist", "windows,macos,Linux")],
            ),
            map(
                "depots",
                vec![
                    depot("11", "windows"),
                    depot("13", "linux"),
                    map("14", vec![map("config", vec![text("language", "english")])]),
                ],
            ),
        ]);
        assert_eq!(game.systems, "windows,macos,linux");
        assert_eq!(game.for_linux(), Some(true));
        // "linux" is a whole word of the list; no list says nothing
        let on = |systems: &str| AppInfo {
            systems: systems.into(),
            ..AppInfo::default()
        };
        assert_eq!(on("windows,macos").for_linux(), Some(false));
        assert_eq!(on("").for_linux(), None);
        assert_eq!(
            game.depot_systems,
            [(11, "windows".to_string()), (13, "linux".to_string())]
        );
        let pick = |app: &str, tool: &str| map(app, vec![text("tool", tool)]);
        let picks = vec![pick("367520", "proton-stable"), pick("227000", "")];
        let play = read(vec![map("extended", vec![map("app_mappings", picks)])]);
        assert_eq!(play.picked_tools, [(367520, "proton-stable".to_string())]);
    }

    #[test]
    fn one_app_is_read_alone() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("appcache")).unwrap();
        std::fs::write(
            d.path().join("appcache/appinfo.vdf"),
            file(&[(620, "Portal 2", "Game"), (440, "Team Fortress 2", "Game")]),
        )
        .unwrap();
        assert_eq!(app_info(d.path(), 440).unwrap().name, "Team Fortress 2");
        assert_eq!(app_info(d.path(), 7), None);
        let some = apps_info(d.path(), &[620, 7]);
        assert_eq!(some.keys().collect::<Vec<_>>(), [&620]);
    }

    /// One file of a v42 cache, as Steam writes it: header, index (with a summary after each
    /// entry's four numbers), strings, then per app a hash and its tree.
    fn shard(number: u32, apps: &[(u32, &str, &str)]) -> Vec<u8> {
        let mut strings = Vec::new();
        let (mut index, mut data) = (Vec::new(), Vec::new());
        for (id, name, kind) in apps {
            let tree = tree(&mut strings, name, kind, *id);
            let summary = [7u8; 64];
            for n in [
                *id,
                data.len() as u32,
                (20 + tree.len()) as u32,
                summary.len() as u32,
            ] {
                index.extend(n.to_le_bytes());
            }
            index.extend(summary);
            data.extend([0u8; 20]);
            data.extend(tree);
        }
        let table: Vec<u8> = strings
            .iter()
            .flat_map(|s| [s.as_bytes(), &[0]].concat())
            .collect();
        let mut out = Vec::new();
        for n in [
            V42,
            1,
            number,
            SHARDS,
            apps.len() as u32,
            index.len() as u32,
            strings.len() as u32,
            table.len() as u32,
            data.len() as u32,
            0,
            0,
        ] {
            out.extend(n.to_le_bytes());
        }
        [out, index, table, data].concat()
    }

    /// The apps of one file of the split cache.
    fn shard_apps(
        data: &[u8],
        want: impl Fn(u32) -> bool,
    ) -> Result<BTreeMap<u32, AppInfo>, String> {
        let mut apps = BTreeMap::new();
        parse_shard(data, want, &mut |id, e| keep(&mut apps, id, read_entry(e)))?;
        Ok(apps)
    }

    #[test]
    fn apps_go_in_the_file_their_id_names() {
        // Steam's own: app 292000 is in appinfo_4a.vdf
        assert_eq!(shard_of(292000), 0x4a);
        assert_eq!(shard_of(4732690), 0x25);
    }

    #[test]
    fn the_split_cache_is_read() {
        let data = shard(0x4a, &[(292000, "Game A", "Game"), (7, "Tool B", "Tool")]);
        let apps = shard_apps(&data, |_| true).unwrap();
        assert_eq!(apps[&292000].name, "Game A");
        assert_eq!(apps[&7].kind, "tool");
        let one = shard_apps(&data, |id| id == 7).unwrap();
        assert_eq!(one.keys().collect::<Vec<_>>(), [&7]);
        // an empty file, as Steam writes one
        assert!(shard_apps(&shard(0xa7, &[]), |_| true).unwrap().is_empty());
        assert!(shard_apps(&data[..data.len() - 3], |_| true).is_err());
        assert!(shard_apps(&file(&[(620, "Portal 2", "Game")]), |_| true).is_err());
    }

    #[test]
    fn apps_are_found_in_the_split_cache() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("appcache/appinfo");
        std::fs::create_dir_all(&dir).unwrap();
        let ids = [620u32, 440, 292000];
        for n in 0..SHARDS {
            let apps: Vec<(u32, &str, &str)> = ids
                .iter()
                .filter(|&&id| shard_of(id) == n)
                .map(|&id| {
                    (
                        id,
                        ["Portal 2", "Team Fortress 2", "Game A"]
                            [ids.iter().position(|&i| i == id).unwrap()],
                        "Game",
                    )
                })
                .collect();
            std::fs::write(dir.join(format!("appinfo_{n:02x}.vdf")), shard(n, &apps)).unwrap();
        }
        assert_eq!(app_info(d.path(), 440).unwrap().name, "Team Fortress 2");
        assert_eq!(app_info(d.path(), 7), None);
        assert_eq!(apps_info(d.path(), &[620, 292000, 7]).len(), 2);
        assert_eq!(read(d.path()).unwrap().len(), 3);
        // a file Steam is writing just now leaves out only its own apps
        std::fs::write(
            dir.join(format!("appinfo_{:02x}.vdf", shard_of(620))),
            b"*DV",
        )
        .unwrap();
        assert_eq!(read(d.path()).unwrap().len(), 2);
        // the old file, left over from before: the newer cache is Steam's
        std::thread::sleep(std::time::Duration::from_millis(20));
        let old = d.path().join("appcache/appinfo.vdf");
        std::fs::write(&old, file(&[(440, "Old name", "Game")])).unwrap();
        assert_eq!(app_info(d.path(), 440).unwrap().name, "Old name");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::open(&dir)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(app_info(d.path(), 440).unwrap().name, "Team Fortress 2");
        assert_eq!(app_cache_at(d.path()), Some(later));
    }

    #[test]
    fn owned_games_are_library_games_only() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::create_dir_all(root.join("appcache/librarycache/620")).unwrap();
        std::fs::create_dir_all(root.join("appcache/librarycache/228980")).unwrap();
        std::fs::create_dir_all(root.join("appcache/librarycache/999")).unwrap();
        std::fs::write(
            root.join("appcache/appinfo.vdf"),
            file(&[
                (620, "Portal 2", "Game"),
                (228980, "Redist", "Tool"),
                (440, "Not owned", "Game"),
            ]),
        )
        .unwrap();
        // 999 has pictures but no appinfo; 440 has appinfo but isn't in the library
        let info = read(root).unwrap();
        assert_eq!(owned_games(root, &info), [(620, "Portal 2".to_string())]);
    }
}

#[cfg(test)]
mod real {
    /// LUDRIFT_STEAM_ROOT=… cargo test -p ludrift-steam real_cache -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_cache() {
        let root = std::path::PathBuf::from(std::env::var("LUDRIFT_STEAM_ROOT").unwrap());
        let all = super::read(&root).unwrap();
        let games = super::owned_games(&root, &all);
        println!("appinfo apps: {}, owned games: {}", all.len(), games.len());
        for (id, name) in games.iter().take(3) {
            println!("  {id} {name}");
        }
        let with: Vec<_> = games
            .iter()
            .filter_map(|(id, _)| all.get(&(*id as u32)).map(|a| (id, a)))
            .filter(|(_, a)| !a.eulas.is_empty())
            .collect();
        println!("owned games with licenses: {}", with.len());
        if let Some(a) = all.get(&268910) {
            println!("Cuphead: kind {}, licenses {:?}", a.kind, a.eulas);
        }
        println!("compat tools: {:?}", crate::compat_tools(&root));
        let linux = |id: &u64| crate::linux_version(&root, *id).map(|v| (*id, v));
        let linux: Vec<_> = games.iter().filter_map(|(id, _)| linux(id)).collect();
        println!("with a Linux version: {} {:?}", linux.len(), linux);
        let untold = |id: &u64| {
            all.get(&(*id as u32))
                .is_none_or(|a| a.for_linux().is_none())
        };
        let untold: Vec<_> = games.iter().filter(|(id, _)| untold(id)).collect();
        println!("systems not told: {untold:?}");
        // the ids of a list, to see which of them the cache doesn't know: LUDRIFT_IDS=620,440
        let ids = std::env::var("LUDRIFT_IDS").unwrap_or_default();
        let ids = ids.split(',').filter_map(|i| i.parse::<u32>().ok());
        let unknown: Vec<_> = ids.filter(|id| !all.contains_key(id)).collect();
        println!("not in the cache: {unknown:?}");
        for app in crate::installed_apps(&root) {
            let here = crate::installed_system(&root, app.id);
            println!("  {} is here for {here:?}", app.name);
        }
        for (id, a) in with.iter().take(4) {
            println!("  {id} {}: {:?}", a.name, a.eulas);
        }
    }
}
