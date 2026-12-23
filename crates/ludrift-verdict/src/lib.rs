//! "Will it run here?" (SPEC §7): one verdict per game, Runs great here / Should run / Might
//! struggle / Won't work, with what it rests on.
//!
//! - **This PC:** memory, the best graphics card and its video memory (`system info`).
//! - **The game's requirements:** the store's free text, read for memory, graphics card, video
//!   memory and storage ([`needs`]); cards compare through a rough performance table ([`gpus`]).
//!   This part is an estimate, and says so.
//! - **ProtonDB's tier,** a native Linux version, **anti-cheat** (AreWeAntiCheatYet's list) and the
//!   **Steam Deck** rating.
//!
//! The lists from the web are kept a week; an older copy is used offline.
//!
//! `protondb.reports` gives the players' own reports behind ProtonDB's tier ([`protondb`]).

pub mod gpus;
pub mod needs;
pub mod protondb;

use ludrift_core::{
    ActionError, Context, GameDetails, Module, ModuleInfo, Registrar, Safety, Subject, action,
};
use needs::Needs;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const USER_AGENT: &str = "Ludrift/0.1 (Linux game launcher)";
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const AWACY: &str =
    "https://raw.githubusercontent.com/AreWeAntiCheatYet/AreWeAntiCheatYet/master/games.json";

/// The verdict's levels, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Great,
    Should,
    Struggle,
    Wont,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Great => "Runs great here",
            Level::Should => "Should run",
            Level::Struggle => "Might struggle",
            Level::Wont => "Won't work",
        }
    }
}

/// This PC, as far as games care.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Hardware {
    pub memory_gib: Option<f64>,
    /// The best graphics card, as its driver or the PCI list names it.
    pub gpu: Option<String>,
    #[serde(skip)]
    pub gpu_score: Option<u32>,
    /// Its own video memory.
    pub vram_gib: Option<f64>,
    /// Free space in the library that has the most.
    pub free_gib: Option<f64>,
    /// Each library whose drive is there, and its free space: a game goes to any of them.
    pub libraries: Vec<Room>,
}

/// One of Ludrift's libraries, and how much fits in it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Room {
    pub folder: PathBuf,
    pub free_gib: f64,
}

/// A game's anti-cheat, from AreWeAntiCheatYet.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct AntiCheat {
    /// Supported, Running, Planned, Broken, Denied.
    pub status: String,
    pub names: Vec<String>,
}

impl AntiCheat {
    fn blocks(&self) -> bool {
        matches!(self.status.as_str(), "Broken" | "Denied")
    }
    fn works(&self) -> bool {
        matches!(self.status.as_str(), "Supported" | "Running")
    }
}

/// Everything the verdict rests on, and the verdict.
#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    /// None: not enough to go on.
    pub level: Option<Level>,
    pub label: String,
    /// Why, most important first.
    pub reasons: Vec<String>,
    pub hardware: Hardware,
    pub minimum: Option<Needs>,
    pub recommended: Option<Needs>,
    pub protondb: Option<String>,
    pub native: bool,
    pub anticheat: Option<AntiCheat>,
    /// Verified, Playable, Unsupported.
    pub deck: Option<String>,
    /// This PC against the requirements, part by part (only the parts the store names).
    pub checks: Vec<Check>,
}

/// One part of this PC against the game's requirements.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Check {
    /// memory, graphics, video_memory or storage.
    pub part: &'static str,
    /// What this PC has: "16 GB", "GeForce RTX 3060".
    pub have: String,
    /// recommended (meets it), minimum (meets only that), short (below the minimum), unknown.
    pub meets: &'static str,
    /// What the requirements ask: "8 GB, 16 GB recommended".
    pub need: String,
    /// The one level this PC is held against, for "have / target": the recommended one when it
    /// meets it, else the minimum (the recommended one is out of reach).
    pub target: String,
    /// recommended, minimum, or only (the requirements give one level).
    pub target_level: &'static str,
}

/// The level a part is held against: the recommended one when it's met (or there's only that),
/// else the minimum. (value, "recommended" | "minimum" | "only").
fn target<T: Copy>(meets: &str, min: Option<T>, rec: Option<T>) -> (Option<T>, &'static str) {
    match (meets, min, rec) {
        // one level only (storage): nothing to choose
        (_, Some(m), None) => (Some(m), "only"),
        (_, None, Some(r)) => (Some(r), "only"),
        ("recommended" | "unknown", _, Some(r)) => (Some(r), "recommended"),
        (_, m, _) => (m, "minimum"),
    }
}

/// Each part of this PC against the minimum and recommended requirements.
fn checks(hw: &Hardware, min: Option<&Needs>, rec: Option<&Needs>) -> Vec<Check> {
    // (have, needed) → met; the same allowances as `meets`
    fn part(
        name: &'static str,
        have: Option<f64>,
        min: Option<f64>,
        rec: Option<f64>,
        fits: impl Fn(f64, f64) -> bool,
        shown: impl Fn(f64) -> String,
        have_text: Option<String>,
    ) -> Option<Check> {
        if min.is_none() && rec.is_none() {
            return None;
        }
        let need = match (min, rec) {
            (Some(m), Some(r)) if shown(m) != shown(r) => {
                format!("{}, {} recommended", shown(m), shown(r))
            }
            (Some(m), _) => shown(m),
            (None, Some(r)) => format!("{} recommended", shown(r)),
            (None, None) => String::new(),
        };
        let meets = match have {
            None => "unknown",
            Some(h) if rec.is_some_and(|r| fits(h, r)) => "recommended",
            Some(h) if min.is_some_and(|m| fits(h, m)) => {
                if rec.is_some() {
                    "minimum"
                } else {
                    "recommended"
                }
            }
            Some(_) if min.is_some() => "short",
            // only a recommended level, not met
            Some(_) => "minimum",
        };
        let (target, target_level) = target(meets, min, rec);
        Some(Check {
            part: name,
            have: have_text.unwrap_or_else(|| "–".into()),
            meets,
            need,
            target: target.map(&shown).unwrap_or_default(),
            target_level,
        })
    }
    let gb = |v: f64| format!("{} GB", gib(v));
    let mut out = Vec::new();
    out.extend(part(
        "memory",
        hw.memory_gib,
        min.and_then(|n| n.memory_gib),
        rec.and_then(|n| n.memory_gib),
        |h, n| h + 0.6 >= n,
        gb,
        hw.memory_gib.map(gb),
    ));
    out.extend(
        part(
            "graphics",
            hw.gpu_score.map(f64::from),
            min.and_then(|n| n.gpu_score).map(f64::from),
            rec.and_then(|n| n.gpu_score).map(f64::from),
            |h, n| h >= n * 0.9,
            |_| String::new(),
            hw.gpu.clone(),
        )
        .map(|mut c| {
            let name = |n: Option<&Needs>| n.and_then(|n| n.gpu.as_deref()).map(card_name);
            c.need = match (name(min), name(rec)) {
                (Some(m), Some(r)) if m != r => format!("{m}, {r} recommended"),
                (Some(m), _) => m,
                (None, Some(r)) => format!("{r} recommended"),
                (None, None) => String::new(),
            };
            // the card of the level it's held against
            let (m, r) = (name(min), name(rec));
            c.target = match c.target_level {
                "recommended" => r.or(m),
                _ => m.or(r),
            }
            .unwrap_or_default();
            c
        }),
    );
    out.extend(part(
        "video_memory",
        hw.vram_gib,
        min.and_then(|n| n.vram_gib),
        rec.and_then(|n| n.vram_gib),
        |h, n| h + 0.2 >= n,
        gb,
        hw.vram_gib.map(gb),
    ));
    out.extend(part(
        "storage",
        hw.free_gib,
        min.and_then(|n| n.storage_gib),
        None,
        |h, n| h >= n,
        gb,
        hw.free_gib.map(|f| format!("{} free", gb(f))),
    ));
    out
}

/// How a PC compares with one level of requirements: Some(true) meets it, Some(false) falls
/// short, None can't tell. With the shortfalls, in words.
fn meets(hw: &Hardware, n: &Needs) -> (Option<bool>, Vec<String>) {
    let mut known = false;
    let mut short = Vec::new();
    if let (Some(have), Some(need)) = (hw.memory_gib, n.memory_gib) {
        known = true;
        // 16 GB machines report a little under 16
        if have + 0.6 < need {
            short.push(format!("Memory: {} GB, needs {} GB.", gib(have), gib(need)));
        }
    }
    if let (Some(have), Some(need)) = (hw.gpu_score, n.gpu_score) {
        known = true;
        if (have as f64) < need as f64 * 0.9 {
            short.push(format!(
                "Graphics: {}, needs {}.",
                hw.gpu.as_deref().unwrap_or("this card"),
                card_name(n.gpu.as_deref().unwrap_or("?"))
            ));
        }
    }
    if let (Some(have), Some(need)) = (hw.vram_gib, n.vram_gib) {
        known = true;
        if have + 0.2 < need {
            short.push(format!(
                "Video memory: {} GB, needs {} GB.",
                gib(have),
                gib(need)
            ));
        }
    }
    let result = known.then_some(short.is_empty());
    (result, short)
}

/// "gtx 970" → "GTX 970".
fn card_name(name: &str) -> String {
    name.split(' ')
        .map(|w| {
            if w.len() <= 4 || w.chars().any(|c| c.is_ascii_digit()) {
                w.to_uppercase()
            } else {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn gib(v: f64) -> String {
    if v >= 10.0 || v.fract() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

/// The verdict from what's known.
#[allow(clippy::too_many_arguments)]
pub fn judge(
    hardware: Hardware,
    minimum: Option<Needs>,
    recommended: Option<Needs>,
    protondb: Option<String>,
    native: bool,
    anticheat: Option<AntiCheat>,
    deck: Option<String>,
) -> Verdict {
    let tier = protondb.as_deref().map(str::to_lowercase);
    let mut reasons = Vec::new();
    let (min_ok, min_short) = minimum
        .as_ref()
        .map_or((None, Vec::new()), |n| meets(&hardware, n));
    let (rec_ok, _) = recommended
        .as_ref()
        .map_or((None, Vec::new()), |n| meets(&hardware, n));
    let runs_well = native
        || matches!(tier.as_deref(), Some("platinum" | "gold" | "native"))
        || deck.as_deref() == Some("Verified");

    let level = if let Some(ac) = anticheat.as_ref().filter(|a| a.blocks()) {
        reasons.push(format!(
            "Anti-cheat: {} blocks Linux.",
            if ac.names.is_empty() {
                "it".to_string()
            } else {
                ac.names.join(", ")
            }
        ));
        Some(Level::Wont)
    } else if !native && tier.as_deref() == Some("borked") {
        reasons.push("ProtonDB: borked. Players report it doesn't start.".into());
        Some(Level::Wont)
    } else if min_ok == Some(false) || (!native && tier.as_deref() == Some("bronze")) {
        reasons.extend(min_short);
        if !native && tier.as_deref() == Some("bronze") {
            reasons.push("ProtonDB: bronze. It runs, with problems.".into());
        }
        Some(Level::Struggle)
    } else if runs_well && (rec_ok == Some(true) || (rec_ok.is_none() && min_ok == Some(true))) {
        Some(Level::Great)
    } else if min_ok.is_some() || tier.is_some() || native || anticheat.is_some() || deck.is_some()
    {
        Some(Level::Should)
    } else {
        None
    };

    // what it rests on, for the good verdicts
    if matches!(level, Some(Level::Great | Level::Should)) {
        match (rec_ok, min_ok) {
            (Some(true), _) => reasons.push("This PC meets the recommended requirements.".into()),
            (_, Some(true)) => reasons.push("This PC meets the minimum requirements.".into()),
            _ => {}
        }
        if native {
            reasons.push("Native Linux version.".into());
        } else if let Some(t) = &tier {
            reasons.push(format!("ProtonDB: {t}."));
        }
        if let Some(ac) = anticheat.as_ref().filter(|a| a.works()) {
            reasons.push(format!(
                "Anti-cheat works on Linux{}.",
                if ac.names.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", ac.names.join(", "))
                }
            ));
        }
        if let Some(d) = &deck {
            reasons.push(format!("Steam Deck: {}.", d.to_lowercase()));
        }
    }
    if let (Some(free), Some(need)) = (
        hardware.free_gib,
        minimum.as_ref().and_then(|n| n.storage_gib),
    ) && free < need
    {
        let (need, free) = (gib(need), gib(free));
        reasons.push(match roomiest(&hardware.libraries) {
            Some(r) if hardware.libraries.len() > 1 => format!(
                "Storage: needs {need} GB. The most free is {free} GB, in {}.",
                r.folder.display()
            ),
            _ => format!("Storage: needs {need} GB, the library's drive has {free} GB free."),
        });
    }
    Verdict {
        checks: checks(&hardware, minimum.as_ref(), recommended.as_ref()),
        label: level.map_or("Not enough information".into(), |l| l.label().into()),
        level,
        reasons,
        hardware,
        minimum,
        recommended,
        protondb: tier,
        native,
        anticheat,
        deck,
    }
}

/// The library with the most free space.
fn roomiest(libraries: &[Room]) -> Option<&Room> {
    // the first of equals: two libraries on one drive
    libraries
        .iter()
        .rev()
        .max_by(|a, b| a.free_gib.total_cmp(&b.free_gib))
}

/// The free space of each library. The main folder is made when it's first needed; another one
/// that isn't there is on a drive that's unplugged.
fn rooms(folders: &[PathBuf]) -> Vec<Room> {
    folders
        .iter()
        .enumerate()
        .filter(|(i, f)| *i == 0 || f.is_dir())
        .filter_map(|(_, f)| {
            Some(Room {
                free_gib: free_gib(f)?,
                folder: f.clone(),
            })
        })
        .collect()
}

/// This PC: memory, the best graphics card, its video memory, free space in the libraries
/// (`folders`, the main one first).
pub fn hardware(folders: &[PathBuf]) -> Hardware {
    let info = ludrift_detect::system_info();
    let best = info
        .gpus
        .iter()
        .filter_map(|g| {
            let found = g.name.as_deref().and_then(gpus::card);
            Some((g, found?))
        })
        .max_by_key(|(_, f)| f.score);
    let (gpu, gpu_score, vram) = match best {
        Some((g, f)) => (g.name.clone(), Some(f.score), g.vram_mib),
        None => (
            info.gpus.iter().find_map(|g| g.name.clone()),
            None,
            info.gpus.iter().filter_map(|g| g.vram_mib).max(),
        ),
    };
    let libraries = rooms(folders);
    Hardware {
        memory_gib: info.memory_gib,
        gpu,
        gpu_score,
        vram_gib: vram.map(|m| m as f64 / 1024.0),
        free_gib: roomiest(&libraries).map(|r| r.free_gib),
        libraries,
    }
}

/// Free space on the drive holding `dir` (or its nearest existing parent).
fn free_gib(dir: &Path) -> Option<f64> {
    use std::os::unix::ffi::OsStrExt as _;
    let existing = dir.ancestors().find(|p| p.exists())?;
    let c = std::ffi::CString::new(existing.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: c is a valid C string, s a zeroed statvfs the call fills
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some(s.f_bavail as f64 * s.f_frsize as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// A name for matching: lower case letters and digits.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The game in AreWeAntiCheatYet's list: by Steam app id, else by name.
pub fn anticheat_in(list: &Value, steam_id: Option<&str>, name: &str) -> Option<AntiCheat> {
    let games = list.as_array()?;
    let by_id = steam_id.and_then(|id| {
        games
            .iter()
            .find(|g| g["storeIds"]["steam"].as_str() == Some(id))
    });
    let wanted = key(name);
    let g = by_id.or_else(|| {
        games
            .iter()
            .find(|g| !wanted.is_empty() && key(g["name"].as_str().unwrap_or("")) == wanted)
    })?;
    Some(AntiCheat {
        status: g["status"].as_str().unwrap_or("").to_string(),
        names: g["anticheats"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_string))
            .collect(),
    })
}

/// Steam's Deck rating from its compatibility report.
pub fn deck_in(report: &Value) -> Option<String> {
    match report["results"]["resolved_category"].as_u64()? {
        3 => Some("Verified".into()),
        2 => Some("Playable".into()),
        1 => Some("Unsupported".into()),
        _ => None,
    }
}

/// A JSON answer kept in `file` for a week; an older copy when the network fails.
fn cached_json(url: &str, file: &Path) -> Option<Value> {
    let old = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < WEEK);
    if fresh && old.is_some() {
        return old;
    }
    let fetched = agent()
        .get(url)
        .call()
        .ok()
        .and_then(|mut r| {
            r.body_mut()
                .with_config()
                .limit(16 * 1024 * 1024)
                .read_to_string()
                .ok()
        })
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    match fetched {
        Some(v) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, v.to_string());
            Some(v)
        }
        None => old,
    }
}

/// The web, as this module asks it: a plain name, a time limit.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("verdict")
}

/// The game a reference names: one in the library, or one in the Store (`steam:46500`).
fn subject(cx: &Context, game: &str) -> Result<Subject, ActionError> {
    serde_json::from_value(cx.call("game.copies", json!({ "game": game }))?)
        .map_err(|e| ActionError::failed(format!("game.copies: {e}")))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VerdictInput {
    /// The game: `#12`, its name, or a store id (`steam:46500`).
    game: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportsInput {
    /// The game: `#12`, its name, or a store id (`steam:46500`). It needs a Steam copy.
    game: String,
    /// Which page of 40, from 0 (the newest).
    page: Option<u32>,
}

pub struct VerdictModule;

impl Module for VerdictModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "verdict",
            name: "Will it run here?",
            summary: "One verdict per game from this PC, its requirements, ProtonDB, anti-cheat and the Steam Deck rating.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "game.verdict",
            "Says whether a game will run on this PC (Runs great here, Should run, Might struggle, Won't work) and why (may use the network).",
            Safety::Reads,
            |cx, i: VerdictInput| {
                let info = subject(cx, &i.game)?;
                let steam_id = info.steam_id();
                let details: GameDetails = cx
                    .call("game.details", json!({ "game": i.game }))
                    .ok()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let cache = cache_dir();
                let anticheat = cached_json(AWACY, &cache.join("anticheat.json"))
                    .and_then(|list| anticheat_in(&list, steam_id, info.title()));
                let deck = steam_id.and_then(|id| {
                    cached_json(
                        &format!("https://store.steampowered.com/saleaction/ajaxgetdeckappcompatibilityreport?nAppID={id}"),
                        &cache.join(format!("deck-{id}.json")),
                    )
                    .and_then(|r| deck_in(&r))
                });
                let folders = ludrift_core::prefs::Prefs::load().library_folders();
                let parse = |t: &Option<String>| {
                    t.as_deref().map(needs::parse).filter(|n| !n.is_empty())
                };
                Ok::<_, ActionError>(judge(
                    hardware(&folders),
                    parse(&details.requirements_minimum),
                    parse(&details.requirements_recommended),
                    details.protondb_tier.clone(),
                    details.native_linux,
                    anticheat,
                    deck,
                ))
            },
        ));
        r.action(action(
            "protondb.reports",
            "Shows what Linux players report on ProtonDB for a Steam game: how it ran, what they changed, newest first, 40 to a page (may use the network).",
            Safety::Reads,
            |cx, i: ReportsInput| {
                let info = subject(cx, &i.game)?;
                let Some(id) = info.steam_id() else {
                    return Err(ActionError::failed(format!(
                        "{} isn't on Steam. ProtonDB lists Steam games only.",
                        info.name
                    )));
                };
                let app: u64 = id.parse().map_err(|_| {
                    ActionError::failed(format!("Steam id {id} is not an app number."))
                })?;
                protondb::reports(app, i.page.unwrap_or(0), &cache_dir())
                    .map_err(ActionError::failed)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc(gpu: &str, memory: f64, vram: f64) -> Hardware {
        let found = gpus::card(gpu);
        Hardware {
            memory_gib: Some(memory),
            gpu: Some(gpu.into()),
            gpu_score: found.map(|f| f.score),
            vram_gib: Some(vram),
            free_gib: Some(500.0),
            libraries: Vec::new(),
        }
    }

    fn needs(text: &str) -> Option<Needs> {
        Some(needs::parse(text))
    }

    #[test]
    fn each_part_is_held_against_the_level_it_reaches() {
        let hw = pc("GeForce RTX 3060", 31.1, 12.0);
        let min = needs("Memory: 8 GB RAM\nGraphics: GTX 970, 4 GB");
        let rec = needs("Memory: 64 GB RAM\nGraphics: GTX 1660 Super, 6 GB");
        let list = checks(&hw, min.as_ref(), rec.as_ref());
        let part = |name: &str| list.iter().find(|c| c.part == name).unwrap();
        // the card meets the recommended one: held against it
        assert_eq!(part("graphics").target_level, "recommended");
        assert!(part("graphics").target.contains("1660"));
        // 64 GB is out of reach: held against the minimum
        assert_eq!(
            (part("memory").target.as_str(), part("memory").target_level),
            ("8 GB", "minimum")
        );
    }

    #[test]
    fn a_strong_pc_and_a_gold_game_run_great() {
        let v = judge(
            pc("GeForce RTX 3060", 31.1, 12.0),
            needs("Memory: 8 GB RAM\nGraphics: GTX 970, 4 GB"),
            needs("Memory: 16 GB RAM\nGraphics: GTX 1660 Super, 6 GB"),
            Some("gold".into()),
            false,
            None,
            None,
        );
        assert_eq!(v.level, Some(Level::Great));
        assert_eq!(v.label, "Runs great here");
        assert!(v.reasons.iter().any(|r| r.contains("recommended")));
        let memory = &v.checks[0];
        assert_eq!(
            (memory.part, memory.meets, memory.need.as_str()),
            ("memory", "recommended", "8 GB, 16 GB recommended")
        );
        assert_eq!(v.checks[1].part, "graphics");
        assert_eq!(v.checks[1].meets, "recommended");
        assert_eq!(v.checks[1].need, "GTX 970, GTX 1660 Super recommended");
    }

    #[test]
    fn each_part_says_how_far_it_reaches() {
        let v = judge(
            pc("GeForce GTX 1050", 8.0, 2.0),
            needs("Memory: 8 GB RAM\nGraphics: GTX 970, 4 GB"),
            needs("Memory: 16 GB RAM\nGraphics: GTX 1660 Super, 6 GB"),
            None,
            false,
            None,
            None,
        );
        let meets: Vec<_> = v.checks.iter().map(|c| (c.part, c.meets)).collect();
        assert_eq!(
            meets,
            [
                ("memory", "minimum"),
                ("graphics", "short"),
                ("video_memory", "short")
            ]
        );
        assert!(
            judge(pc("x", 8.0, 2.0), None, None, None, false, None, None)
                .checks
                .is_empty()
        );
    }

    #[test]
    fn a_weak_card_struggles_and_says_why() {
        let v = judge(
            pc("GeForce GTX 1050", 8.0, 2.0),
            needs("Memory: 8 GB RAM\nGraphics: GTX 970, 4 GB"),
            None,
            Some("platinum".into()),
            false,
            None,
            None,
        );
        assert_eq!(v.level, Some(Level::Struggle));
        assert!(
            v.reasons
                .iter()
                .any(|r| r.starts_with("Graphics:") && r.contains("GTX 970"))
        );
        assert!(
            v.reasons
                .iter()
                .any(|r| r.starts_with("Video memory: 2 GB, needs 4 GB"))
        );
    }

    #[test]
    fn blocking_anti_cheat_wins_over_everything() {
        let v = judge(
            pc("GeForce RTX 4090", 64.0, 24.0),
            None,
            None,
            Some("platinum".into()),
            false,
            Some(AntiCheat {
                status: "Denied".into(),
                names: vec!["BattlEye".into()],
            }),
            None,
        );
        assert_eq!(v.level, Some(Level::Wont));
        assert_eq!(v.reasons[0], "Anti-cheat: BattlEye blocks Linux.");
    }

    #[test]
    fn borked_wont_work_unless_native_and_little_known_is_should_run() {
        let borked = judge(
            Hardware::default(),
            None,
            None,
            Some("borked".into()),
            false,
            None,
            None,
        );
        assert_eq!(borked.level, Some(Level::Wont));
        let native = judge(
            Hardware::default(),
            None,
            None,
            Some("borked".into()),
            true,
            None,
            None,
        );
        assert_eq!(native.level, Some(Level::Should));
        let silver = judge(
            Hardware::default(),
            None,
            None,
            Some("silver".into()),
            false,
            None,
            None,
        );
        assert_eq!(silver.level, Some(Level::Should));
        let nothing = judge(Hardware::default(), None, None, None, false, None, None);
        assert_eq!(nothing.level, None);
        assert_eq!(nothing.label, "Not enough information");
    }

    #[test]
    fn memory_rounding_doesnt_fail_a_16_gb_pc() {
        let v = judge(
            pc("GeForce RTX 3060", 15.5, 12.0),
            needs("Memory: 16 GB RAM"),
            None,
            Some("gold".into()),
            false,
            None,
            None,
        );
        assert_eq!(v.level, Some(Level::Great));
    }

    #[test]
    fn little_storage_is_said() {
        let mut hw = pc("GeForce RTX 3060", 32.0, 12.0);
        hw.free_gib = Some(20.0);
        let v = judge(
            hw,
            needs("Storage: 70 GB available space"),
            None,
            None,
            false,
            None,
            None,
        );
        assert!(
            v.reasons
                .iter()
                .any(|r| r.starts_with("Storage: needs 70 GB"))
        );
    }

    #[test]
    fn storage_is_the_library_with_the_most_room() {
        let room = |folder: &str, free_gib: f64| Room {
            folder: folder.into(),
            free_gib,
        };
        let libraries = vec![room("/a", 20.0), room("/b", 900.0), room("/c", 900.0)];
        assert_eq!(roomiest(&libraries).unwrap().folder, Path::new("/b"));
        let mut hw = pc("GeForce RTX 3060", 32.0, 12.0);
        hw.free_gib = Some(60.0);
        hw.libraries = vec![room("/a", 20.0), room("/b", 60.0)];
        let v = judge(
            hw,
            needs("Storage: 70 GB available space"),
            None,
            None,
            false,
            None,
            None,
        );
        assert!(
            v.reasons
                .contains(&"Storage: needs 70 GB. The most free is 60 GB, in /b.".to_string())
        );
        // an unplugged drive has no room, and isn't mistaken for the drive its folder would be on
        let here = tempfile::tempdir().unwrap();
        let folders = [here.path().to_path_buf(), here.path().join("unplugged")];
        assert_eq!(rooms(&folders).len(), 1);
    }

    #[test]
    fn anti_cheat_is_found_by_steam_id_or_name() {
        let list = json!([
            {"name": "Some Shooter", "status": "Denied", "anticheats": ["BattlEye"], "storeIds": {"steam": "111"}},
            {"name": "Halo: The Master Chief Collection", "status": "Supported", "anticheats": ["Easy Anti-Cheat"], "storeIds": {}}
        ]);
        assert_eq!(
            anticheat_in(&list, Some("111"), "x").unwrap().status,
            "Denied"
        );
        let halo = anticheat_in(&list, None, "Halo The Master Chief Collection").unwrap();
        assert!(halo.works());
        assert_eq!(anticheat_in(&list, Some("222"), "Other"), None);
    }

    #[test]
    fn deck_ratings() {
        assert_eq!(
            deck_in(&json!({"results": {"resolved_category": 3}})).as_deref(),
            Some("Verified")
        );
        assert_eq!(deck_in(&json!({"results": {"resolved_category": 0}})), None);
    }
}
