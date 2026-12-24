//! HoYoverse's games, which Ludrift looks after itself ([`ludrift_sophon`]): those its Twintail
//! installed, and those it installed. What each version is made of comes from Twintail's manifests, as
//! they are on GitHub now.
//!
//! A game Twintail installed stays in Twintail's database, and what's done to it is written there: or
//! Twintail would do it again. One Ludrift installed has a [`Record`] of Ludrift's own, and Twintail
//! doesn't know it. The voice languages Ludrift put there are in the record either way.

use crate::newest::Source;
use crate::{Install, about, latest_of, newer, row};
use ludrift_core::{Art, Leftover, Progress, StoreGame, Voice, files};
use ludrift_sophon::web::Web;
use ludrift_sophon::work::{FOLDER, half_changed};
use ludrift_sophon::{Had, Part, Work};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The games there are to install, by the names of their manifests.
pub const GAMES: [(&str, &str); 5] = [
    ("hk4e_global", "Genshin Impact"),
    ("hkrpg_global", "Honkai: Star Rail"),
    ("nap_global", "Zenless Zone Zero"),
    ("bh3_global", "Honkai Impact 3rd"),
    ("hyg_global", "Petit Planet"),
];

/// Where their manifests are.
const MANIFESTS: &str = "TwintailTeam/game-manifests";
/// The edition of Honkai Impact 3rd that's installed (Twintail's own default). The other games have
/// one a manifest.
const REGION: &str = "glb_official";

/// The voice languages, as HoYoverse names them: in its lists, in the file that tells a game which it
/// has, and in Zenless Zone Zero's second one.
const VOICES: [(&str, &str, &str); 4] = [
    ("en-us", "English(US)", "En"),
    ("ja-jp", "Japanese", "Jp"),
    ("ko-kr", "Korean", "Kr"),
    ("zh-cn", "Chinese", "Cn"),
];

/// The file that tells a game which voices it has, as HoYoverse's launcher writes it.
fn voice_file(source: &Source) -> Option<&'static str> {
    Some(match game_of(source) {
        "hk4e" => "GenshinImpact_Data/Persistent/audio_lang_14",
        "hkrpg" => "StarRail_Data/Persistent/AudioLaucherRecord.txt",
        "nap" => "ZenlessZoneZero_Data/Persistent/audio_lang_launcher",
        "hyg" => "PetitPlanet_Data/Persistent/audio_lang",
        _ => return None,
    })
}

/// Zenless Zone Zero's second one, with the short names.
const ZENLESS_SHORT: &str = "ZenlessZoneZero_Data/Persistent/audio_lang";

/// `hk4e` of `hk4e_global.json`.
fn game_of(source: &Source) -> &str {
    source.file.split('_').next().unwrap_or_default()
}

/// Where the manifest of one of [`GAMES`] is.
pub fn source(game: &str) -> Source {
    Source {
        repo: MANIFESTS.into(),
        file: format!("{game}.json"),
    }
}

/// Whether a game is one of HoYoverse's, which Ludrift can look after.
pub fn is_ours(source: &Source) -> bool {
    GAMES
        .iter()
        .any(|(id, _)| id.split('_').next() == Some(game_of(source)))
}

/// What Ludrift knows of a game itself: `<data>/twintail/<id>.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// The voice languages Ludrift installed.
    voices: Vec<String>,
    /// Those it's to have, when they're others.
    #[serde(skip_serializing_if = "Option::is_none")]
    wanted: Option<Vec<String>>,
    /// The version that's downloaded ahead of its release.
    #[serde(skip_serializing_if = "String::is_empty")]
    ready: String,
    /// A game that isn't Twintail's.
    #[serde(skip_serializing_if = "Option::is_none")]
    own: Option<Own>,
}

/// A game Ludrift installs itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Own {
    #[serde(rename = "manifest")]
    source: Source,
    name: String,
    /// Empty: not installed.
    version: String,
    /// Where it is; not installed, where a stopped install left something.
    directory: PathBuf,
    region: String,
    icon: Option<String>,
    hero: Option<String>,
    /// What Twintail told of it, when it was Twintail's.
    playtime_minutes: u64,
    last_played: Option<u64>,
    /// Its manifest without the versions: what it needs to start.
    about: Value,
}

/// A game, whoever installed it.
struct Game {
    id: String,
    record: Record,
    twintails: bool,
    name: String,
    source: Source,
    version: String,
    dir: PathBuf,
    region: String,
}

impl Game {
    /// The voices it's to have.
    fn wanted(&self) -> &[String] {
        self.record.wanted.as_ref().unwrap_or(&self.record.voices)
    }
}

/// What the work on a game is done with. The tests have others.
pub struct Desk<'a> {
    /// Twintail's database.
    pub db: &'a Path,
    pub records: &'a Path,
    pub libraries: &'a [PathBuf],
    pub web: &'a dyn Web,
    /// A game's manifest, as it is now.
    pub manifest: &'a dyn Fn(&Source) -> Result<Value, String>,
    /// Whether Ludrift's Twintail runs.
    pub twintail_runs: &'a dyn Fn() -> bool,
}

/// `<library>/PC_Games/Twintail`.
fn games_dir(library: &Path) -> PathBuf {
    library.join("PC_Games/Twintail")
}

fn told(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// An id of the library's: Twintail's own (`01a2-…`), or a manifest's name (`hk4e_global`).
pub fn is_id(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    !id.is_empty() && id.chars().all(plain)
}

/// A version in a manifest, by its number.
fn version_of<'a>(manifest: &'a Value, version: &str) -> Option<&'a Value> {
    let all = manifest["game_versions"].as_array()?;
    all.iter()
        .find(|v| v["metadata"]["version"].as_str() == Some(version))
}

/// The newest version: its number, and what it's made of.
fn newest_of(manifest: &Value) -> Result<(String, &Value), String> {
    let number = latest_of(manifest).ok_or("the manifest names no version")?;
    let version = version_of(manifest, &number)
        .ok_or_else(|| format!("the manifest doesn't tell what {number} is made of"))?;
    Ok((number, version))
}

/// The version there is ahead of its release, when there's one.
pub fn ahead_of(manifest: &Value) -> Option<(String, &Value)> {
    let ahead = &manifest["extra"]["preload"];
    let number = ahead["metadata"]["version"].as_str()?;
    let there = ahead["game"]["full"].as_array()?;
    let new = newer(number, &latest_of(manifest)?);
    (new && !there.is_empty()).then(|| (number.to_string(), ahead))
}

fn part(list: &Value) -> Option<Part> {
    let text = |k: &str| Some(list[k].as_str()?.to_string()).filter(|t| !t.is_empty());
    Some(Part {
        list: text("file_url")?,
        sum: text("file_hash")?,
        folder: text("file_path")?,
    })
}

fn all(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

/// It's in this voice language, or in none.
fn in_voice(list: &Value, voices: &[String]) -> bool {
    let language = list["language"].as_str().unwrap_or_default();
    voices.iter().any(|v| v == language)
}

fn in_region(list: &Value, region: &str) -> bool {
    let of = list["region_code"].as_str().unwrap_or_default();
    of.is_empty() || of == region
}

/// The lists a version is made of, with these voices.
fn parts_of(version: &Value, region: &str, voices: &[String]) -> Result<Vec<Part>, String> {
    let game = all(&version["game"]["full"]);
    let voiced = all(&version["audio"]["full"]).filter(|l| in_voice(l, voices));
    let mut out = Vec::new();
    for list in game.filter(|l| in_region(l, region)) {
        out.push(part(list).ok_or("the manifest doesn't tell where the game's files are")?);
    }
    if out.is_empty() {
        return Err("the manifest names none of the game's files".into());
    }
    for list in voiced.filter(|l| in_region(l, region)) {
        out.push(part(list).ok_or("the manifest doesn't tell where the voices are")?);
    }
    Ok(out)
}

/// The patches to a version from another.
fn patches_of(version: &Value, from: &str, region: &str, voices: &[String]) -> Vec<Part> {
    let voiced = all(&version["audio"]["diff"]).filter(|l| in_voice(l, voices));
    all(&version["game"]["diff"])
        .chain(voiced)
        .filter(|l| l["original_version"].as_str() == Some(from) && in_region(l, region))
        // only a game's download is smaller with them: one that can't be used is left out
        .filter_map(part)
        .collect()
}

/// The pictures a manifest has of its game: the icon, and the wide one.
fn pictures(manifest: &Value) -> (Option<String>, Option<String>) {
    let of = |v: &Value, k: &str| {
        let url = v[k].as_str()?;
        url.starts_with("https://").then(|| url.to_string())
    };
    let newest = newest_of(manifest).map(|(_, v)| v["assets"].clone());
    let newest = newest.unwrap_or_default();
    let pick = |k: &str| of(&newest, k).or_else(|| of(&manifest["assets"], k));
    (pick("game_icon"), pick("game_background"))
}

/// Where a game's screenshots are, in its folder: they're the player's.
fn screenshots(manifest: &Value) -> PathBuf {
    let named = manifest["paths"]["screenshot_dir"].as_str().unwrap_or("");
    let named = Path::new(named);
    let inside = |c: std::path::Component| matches!(c, std::path::Component::Normal(_));
    match named.components().next().is_some() && named.components().all(inside) {
        true => named.into(),
        false => "ScreenShot".into(),
    }
}

/// Deletes a folder but for `keep` in it. Gives whether anything of it is left.
fn remove_but(dir: &Path, keep: &Path) -> std::io::Result<bool> {
    let mut left = false;
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let mut rest = keep.components();
        let kept = rest.next().is_some_and(|c| c.as_os_str() == e.file_name());
        // a link is taken away, not what it leads to
        let folder = e.file_type()?.is_dir();
        match (kept, rest.as_path().as_os_str().is_empty(), folder) {
            (true, true, _) => left = true,
            (true, false, true) => left |= remove_but(&e.path(), rest.as_path())?,
            (_, _, true) => std::fs::remove_dir_all(e.path())?,
            (_, _, false) => std::fs::remove_file(e.path())?,
        }
    }
    if !left {
        std::fs::remove_dir(dir)?;
    }
    Ok(left)
}

/// Whether a folder has nothing but `keep` in it.
fn only(dir: &Path, keep: &Path) -> bool {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return e.kind() == ErrorKind::NotFound,
    };
    let mut rest = keep.components();
    let first = rest.next();
    entries.flatten().all(|e| {
        first.is_some_and(|c| c.as_os_str() == e.file_name())
            && (rest.as_path().as_os_str().is_empty() || only(&e.path(), rest.as_path()))
    })
}

/// A game's name as a folder's, on any file system.
fn folder_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
        .collect();
    plain.trim().trim_end_matches('.').to_string()
}

/// The version of a game whose update stopped halfway: it's put forward again, as the game can't
/// start until it's finished.
pub fn unfinished(dir: &Path, version: &str) -> Option<String> {
    half_changed(dir).then(|| version.to_string())
}

/// The voices of a player's own language, else English.
fn voice_for(language: &str) -> &'static str {
    let short = language.get(..2).unwrap_or_default();
    VOICES
        .iter()
        .find(|(id, ..)| id.starts_with(short) && !short.is_empty())
        .map_or("en-us", |(id, ..)| id)
}

fn usual_voice() -> &'static str {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|l| !l.is_empty()));
    voice_for(&set.unwrap_or_default())
}

/// The voices the game says it has.
fn told_voices(dir: &Path, source: &Source) -> Vec<&'static str> {
    let text = voice_file(source).and_then(|f| std::fs::read_to_string(dir.join(f)).ok());
    let text = text.unwrap_or_default();
    let named = |name: &str| text.lines().any(|l| l.trim().eq_ignore_ascii_case(name));
    VOICES
        .iter()
        .filter(|(_, name, _)| named(name))
        .map(|(id, ..)| *id)
        .collect()
}

/// Tells the game which voices it has now: those that came, not those that went, and the ones it
/// downloaded itself as before.
fn tell_voices(dir: &Path, source: &Source, had: &[String], has: &[String]) -> Result<(), String> {
    let Some(file) = voice_file(source).filter(|_| had != has) else {
        return Ok(());
    };
    let short = (game_of(source) == "nap").then_some(ZENLESS_SHORT);
    for (file, short) in [(Some(file), false), (short, true)] {
        let Some(file) = file else { continue };
        let file = dir.join(file);
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut lines: Vec<&str> = text.lines().map(str::trim).collect();
        lines.retain(|l| !l.is_empty());
        for (id, name, brief) in VOICES {
            let name = if short { brief } else { name };
            let there = lines.iter().any(|l| l.eq_ignore_ascii_case(name));
            let has = has.iter().any(|v| v == id);
            if has && !there {
                lines.push(name);
            } else if !has && had.iter().any(|v| v == id) {
                lines.retain(|l| !l.eq_ignore_ascii_case(name));
            }
        }
        let folder = file.parent().unwrap_or(dir);
        std::fs::create_dir_all(folder).map_err(|e| told(folder, e))?;
        std::fs::write(&file, lines.join("\n")).map_err(|e| told(&file, e))?;
    }
    Ok(())
}

impl Desk<'_> {
    fn file(&self, id: &str) -> PathBuf {
        self.records.join(format!("{id}.json"))
    }

    fn record(&self, id: &str) -> Record {
        let text = std::fs::read_to_string(self.file(id)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Whole or not at all. One that says nothing isn't kept.
    fn write(&self, id: &str, record: &Record) -> Result<(), String> {
        let file = self.file(id);
        if *record == Record::default() {
            return match std::fs::remove_file(&file) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(told(&file, e)),
                _ => Ok(()),
            };
        }
        let part = file.with_extension("part");
        let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(self.records).map_err(|e| told(self.records, e))?;
        std::fs::write(&part, text)
            .and_then(|()| std::fs::File::open(&part)?.sync_all())
            .and_then(|()| std::fs::rename(&part, &file))
            .map_err(|e| told(&file, e))
    }

    /// The games with a record of Ludrift's own that Twintail doesn't have.
    fn own(&self, twintails: &BTreeSet<String>) -> Vec<(String, Record)> {
        let files = std::fs::read_dir(self.records).into_iter().flatten();
        let mut all: Vec<_> = files
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json").filter(|id| is_id(id))?;
                let record = self.record(id);
                (record.own.is_some() && !twintails.contains(id)).then(|| (id.to_string(), record))
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    fn game(&self, id: &str) -> Result<Game, String> {
        if !is_id(id) {
            return Err(format!("“{id}” isn't the id of a game"));
        }
        let record = self.record(id);
        if let Some(i) = row(self.db, id)? {
            return Ok(Game {
                id: id.into(),
                record,
                twintails: true,
                name: i.name,
                source: i.source,
                version: i.version,
                dir: i.directory,
                region: i.region,
            });
        }
        let own = record.own.clone().ok_or("It isn't in the library.")?;
        Ok(Game {
            id: id.into(),
            twintails: false,
            name: own.name,
            source: own.source,
            version: own.version,
            dir: own.directory,
            region: own.region,
            record,
        })
    }

    /// Whether Ludrift looks after its files.
    pub fn keeps(&self, id: &str) -> bool {
        self.game(id).is_ok_and(|g| is_ours(&g.source))
    }

    /// An installed game something is about to be done to.
    fn here(&self, id: &str) -> Result<Game, String> {
        let g = self.game(id)?;
        if g.version.is_empty() {
            return Err("It isn't installed.".into());
        }
        if g.twintails && (self.twintail_runs)() {
            return Err("Twintail is open. Close it first: only one of the two can change the game at a time.".into());
        }
        // an empty folder may be where a drive that isn't there belongs
        if std::fs::read_dir(&g.dir).is_ok_and(|mut d| d.next().is_some()) {
            return Ok(g);
        }
        Err(format!(
            "{} isn't there. Is its drive connected?",
            g.dir.display()
        ))
    }

    /// Adds Ludrift's own games to Twintail's. `newest`: the newest version known of a game.
    pub fn add_to(&self, games: &mut Vec<StoreGame>, newest: &dyn Fn(&Source) -> Option<String>) {
        let twintails = games.iter().map(|g| g.id.clone()).collect();
        for (id, record) in self.own(&twintails) {
            let Some(own) = record.own else { continue };
            let installed = !own.version.is_empty();
            let update = newest(&own.source)
                .filter(|n| installed && newer(n, &own.version))
                .or_else(|| installed.then(|| unfinished(&own.directory, &own.version))?);
            games.push(StoreGame {
                id,
                name: own.name,
                installed,
                install_dir: installed.then_some(own.directory),
                update,
                playtime_minutes: own.playtime_minutes,
                last_played: own.last_played,
                art: Art {
                    hero: own.hero,
                    icon: own.icon,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
    }

    /// One of Ludrift's own games as it starts: like one of Twintail's, with its manifest.
    pub fn install_of(&self, id: &str) -> Option<(Install, Value)> {
        let own = self.record(id).own?;
        let graphics = &own.about["extra"]["graphics_api_options"]["default"];
        let install = Install {
            name: own.name,
            version: own.version,
            directory: own.directory,
            graphics: graphics.as_str().unwrap_or_default().into(),
            region: own.region,
            source: own.source,
            ..Default::default()
        };
        Some((install, own.about))
    }

    /// Puts one of [`GAMES`] in the library, to be installed. Gives its id: that of the one that's
    /// there already, when it is.
    pub fn add(&self, game: &str) -> Result<String, String> {
        let (_, name) = GAMES
            .iter()
            .find(|(id, _)| *id == game)
            .ok_or_else(|| format!("“{game}” isn't a game Ludrift can install."))?;
        let source = source(game);
        if let Some(id) = self.added(&source)? {
            return Ok(id);
        }
        let manifest = (self.manifest)(&source)?;
        newest_of(&manifest)?;
        let (icon, hero) = pictures(&manifest);
        let voiced = !languages(&manifest, REGION).is_empty();
        let record = Record {
            wanted: voiced.then(|| vec![usual_voice().to_string()]),
            own: Some(Own {
                source,
                name: name.to_string(),
                region: REGION.into(),
                icon,
                hero,
                about: about(&manifest),
                ..Default::default()
            }),
            ..Default::default()
        };
        self.write(game, &record)?;
        Ok(game.into())
    }

    /// The id a game is in the library by.
    pub fn added(&self, source: &Source) -> Result<Option<String>, String> {
        let twintails = crate::sources(self.db)?;
        if let Some((id, _)) = twintails.iter().find(|(_, s)| s.file == source.file) {
            return Ok(Some(id.clone()));
        }
        let ids = twintails.into_iter().map(|(id, _)| id).collect();
        let own = self.own(&ids);
        let same = |r: &Record| r.own.as_ref().is_some_and(|o| o.source.file == source.file);
        Ok(own.into_iter().find(|(_, r)| same(r)).map(|(id, _)| id))
    }

    /// Notes what's in a game's folder now.
    fn arrived(&self, g: &Game, to: Version, voices: &[String]) -> Result<(), String> {
        tell_voices(&g.dir, &g.source, &g.record.voices, voices)?;
        let mut record = g.record.clone();
        record.voices = voices.to_vec();
        record.wanted = None;
        if !newer(&record.ready, to.number) {
            record.ready.clear();
        }
        if g.twintails {
            let name = to.lists["metadata"]["versioned_name"].as_str();
            write_row(self.db, &g.id, |c| {
                c.execute(
                    "UPDATE install SET version = ?2, name = COALESCE(?3, name) WHERE id = ?1",
                    params![g.id, to.number, name],
                )
            })?;
        } else if let Some(own) = &mut record.own {
            own.version = to.number.into();
            own.directory = g.dir.clone();
            own.about = about(to.manifest);
            (own.icon, own.hero) = pictures(to.manifest);
        }
        self.write(&g.id, &record)
    }

    /// Brings a game to its newest version, with the voices chosen for it.
    pub fn update(&self, id: &str, progress: &Progress) -> Result<(), String> {
        let g = self.here(id)?;
        let manifest = (self.manifest)(&g.source)?;
        let (number, lists) = newest_of(&manifest)?;
        if newer(&g.version, &number) {
            return Err(format!(
                "Twintail's list of versions ends at {number}, and {} is installed. Try again later.",
                g.version
            ));
        }
        let voices = g.wanted();
        if number == g.version && voices == g.record.voices && !half_changed(&g.dir) {
            return Ok(());
        }
        let parts = parts_of(lists, &g.region, voices)?;
        let had = self.had(&g, &manifest, lists);
        let to = Version {
            number: &number,
            lists,
            manifest: &manifest,
        };
        let work = Work {
            dir: &g.dir,
            parts: &parts,
            web: self.web,
            progress,
        };
        work.update(had.as_ref(), &|| self.arrived(&g, to, voices))
    }

    /// The version that's installed, and the patches from it. None: the manifest doesn't know it.
    fn had(&self, g: &Game, manifest: &Value, to: &Value) -> Option<Had> {
        let voices = &g.record.voices;
        let parts = parts_of(version_of(manifest, &g.version)?, &g.region, voices).ok()?;
        Some(Had {
            version: g.version.clone(),
            parts,
            patches: patches_of(to, &g.version, &g.region, voices),
        })
    }

    /// Checks every file of a game, and downloads the damaged and missing ones.
    pub fn repair(&self, id: &str, progress: &Progress) -> Result<(), String> {
        let g = self.here(id)?;
        // its files are of two versions: the update that stopped has to be finished
        if half_changed(&g.dir) {
            return self.update(id, progress);
        }
        let manifest = (self.manifest)(&g.source)?;
        let lists = version_of(&manifest, &g.version).ok_or_else(|| {
            format!(
                "There's no list of the files of version {}: only an update can check them.",
                g.version
            )
        })?;
        let work = Work {
            dir: &g.dir,
            parts: &parts_of(lists, &g.region, &g.record.voices)?,
            web: self.web,
            progress,
        };
        for name in work.repair()? {
            eprintln!("ludrift: {}: mended {name}", g.name);
        }
        Ok(())
    }

    /// The version a game can be given ahead of its release, and whether that's done.
    pub fn ahead(&self, id: &str) -> Result<Option<(String, bool)>, String> {
        let g = self.here(id)?;
        let manifest = (self.manifest)(&g.source)?;
        let ready = |number: String| {
            let done = g.record.ready == number && g.dir.join(FOLDER).is_dir();
            (number, done)
        };
        Ok(ahead_of(&manifest).map(|(number, _)| ready(number)))
    }

    /// Downloads the version that isn't out yet: its update is then only put in place.
    pub fn prepare(&self, id: &str, progress: &Progress) -> Result<(), String> {
        let mut g = self.here(id)?;
        if half_changed(&g.dir) {
            return Err("Its update stopped halfway. Finish that first.".into());
        }
        let manifest = (self.manifest)(&g.source)?;
        let (number, lists) =
            ahead_of(&manifest).ok_or("There's no version ahead of its release.")?;
        let work = Work {
            dir: &g.dir,
            parts: &parts_of(lists, &g.region, g.wanted())?,
            web: self.web,
            progress,
        };
        work.prepare(self.had(&g, &manifest, lists).as_ref())?;
        g.record.ready = number;
        self.write(id, &g.record)
    }

    /// Installs a game of Ludrift's own into a library.
    pub fn install(&self, id: &str, library: &Path, progress: &Progress) -> Result<(), String> {
        let mut g = self.game(id)?;
        if !g.version.is_empty() {
            return Err("It's installed already.".into());
        }
        let manifest = (self.manifest)(&g.source)?;
        let (number, lists) = newest_of(&manifest)?;
        let voices = g.wanted().to_vec();
        let parts = parts_of(lists, &g.region, &voices)?;
        let dir = games_dir(library).join(folder_name(&g.name));
        if g.dir != dir {
            // only its own screenshots may be there, from before it was uninstalled
            if !only(&dir, &screenshots(&manifest)) {
                return Err(format!(
                    "{} has files already. Move them, or choose another library.",
                    dir.display()
                ));
            }
            let left = g.dir.join(FOLDER);
            if !g.dir.as_os_str().is_empty() && left.is_dir() {
                // what a stopped install left in another library comes along
                let to = dir.join(FOLDER);
                files::move_folder(&left, &to, progress)?.finish()?;
                let _ = std::fs::remove_dir(&g.dir);
            }
            g.dir = dir;
            if let Some(own) = &mut g.record.own {
                own.directory = g.dir.clone();
            }
            self.write(id, &g.record)?;
        }
        std::fs::create_dir_all(&g.dir).map_err(|e| told(&g.dir, e))?;
        let to = Version {
            number: &number,
            lists,
            manifest: &manifest,
        };
        let work = Work {
            dir: &g.dir,
            parts: &parts,
            web: self.web,
            progress,
        };
        work.install(&|| self.arrived(&g, to, &voices))
    }

    /// What a stopped install left.
    pub fn leftover(&self, id: &str) -> Option<Leftover> {
        let g = self.game(id).ok()?;
        let left = g.version.is_empty() && !g.dir.as_os_str().is_empty();
        (left && g.dir.join(FOLDER).is_dir()).then(|| Leftover {
            bytes: files::size(&g.dir).unwrap_or(0),
            folder: g.dir,
        })
    }

    pub fn discard(&self, id: &str) -> Result<(), String> {
        let mut g = self.game(id)?;
        if !g.version.is_empty() {
            return Err("It's installed: nothing was deleted.".into());
        }
        self.clear(&g)?;
        if let Some(own) = &mut g.record.own {
            own.directory = PathBuf::new();
        }
        self.write(id, &g.record)
    }

    /// Deletes a game's folder, but for its screenshots. Only one in a library of Ludrift's.
    fn clear(&self, g: &Game) -> Result<(), String> {
        let same = |a: &Path, b: &Path| {
            a == b
                || std::fs::canonicalize(a)
                    .is_ok_and(|a| Ok(a) == std::fs::canonicalize(b).map_err(drop))
        };
        let folder = g.dir.parent().unwrap_or(&g.dir);
        if !self.libraries.iter().any(|l| same(folder, &games_dir(l))) {
            return Err(format!(
                "{} isn't in one of Ludrift's libraries.",
                g.dir.display()
            ));
        }
        let keep = match (&g.record.own, g.twintails) {
            (Some(own), false) => screenshots(&own.about),
            _ => crate::on_disk(self.db.parent().unwrap_or(self.db), &g.source)
                .map_or_else(|| "ScreenShot".into(), |m| screenshots(&m)),
        };
        match std::fs::symlink_metadata(&g.dir) {
            Ok(m) if m.is_dir() => remove_but(&g.dir, &keep)
                .map(|_| ())
                .map_err(|e| told(&g.dir, e)),
            Ok(_) => Err(format!("{} isn't a folder.", g.dir.display())),
            // gone already, not on a drive that isn't there
            Err(e) if e.kind() == ErrorKind::NotFound && folder.is_dir() => Ok(()),
            Err(e) => Err(told(&g.dir, e)),
        }
    }

    pub fn move_to(&self, id: &str, library: &Path, progress: &Progress) -> Result<(), String> {
        let mut g = self.here(id)?;
        let to = games_dir(library).join(g.dir.file_name().ok_or("It has no folder.")?);
        let moved = files::move_folder(&g.dir, &to, progress)?;
        let noted = if g.twintails {
            let to = to.display().to_string();
            write_row(self.db, id, |c| {
                c.execute(
                    "UPDATE install SET directory = ?2 WHERE id = ?1",
                    params![id, to],
                )
            })
        } else {
            if let Some(own) = &mut g.record.own {
                own.directory = to;
            }
            self.write(id, &g.record)
        };
        match noted {
            Ok(()) => moved.finish(),
            Err(why) => moved.undo().and(Err(why)),
        }
    }

    /// Deletes a game's files. It stays in the library, to be installed again: Twintail forgets it.
    pub fn uninstall(&self, id: &str, was: Option<&StoreGame>) -> Result<(), String> {
        let g = self.game(id)?;
        if g.twintails && (self.twintail_runs)() {
            return Err("Twintail is open. Close it first.".into());
        }
        self.clear(&g)?;
        let mut record = g.record.clone();
        let voices = std::mem::take(&mut record.voices);
        record.wanted.get_or_insert(voices);
        record.ready.clear();
        if g.twintails {
            let data = self.db.parent().unwrap_or(self.db);
            let manifest = crate::on_disk(data, &g.source).unwrap_or_default();
            let was = was.cloned().unwrap_or_default();
            if is_ours(&g.source) {
                record.own = Some(Own {
                    name: match was.name.is_empty() {
                        true => g.name.clone(),
                        false => was.name,
                    },
                    region: g.region.clone(),
                    icon: was.art.icon,
                    hero: was.art.hero,
                    playtime_minutes: was.playtime_minutes,
                    last_played: was.last_played,
                    about: about(&manifest),
                    source: g.source.clone(),
                    ..Default::default()
                });
            } else {
                record = Record::default();
            }
            self.write(id, &record)?;
            return write_row(self.db, id, |c| {
                c.execute("DELETE FROM install WHERE id = ?1", params![id])
            });
        }
        if let Some(own) = &mut record.own {
            own.version.clear();
            own.directory = PathBuf::new();
        }
        self.write(id, &record)
    }

    /// The voice languages a game has to choose from. Empty: its voices aren't downloads of their own.
    pub fn voices(&self, id: &str) -> Result<Vec<Voice>, String> {
        let g = self.game(id)?;
        if !is_ours(&g.source) {
            return Ok(Vec::new());
        }
        let manifest = (self.manifest)(&g.source)?;
        let told = match g.version.is_empty() {
            true => Vec::new(),
            false => told_voices(&g.dir, &g.source),
        };
        let has = |id: &str| g.record.voices.iter().any(|v| v == id);
        Ok(languages(&manifest, &g.region)
            .into_iter()
            .map(|(id, bytes)| Voice {
                id: id.into(),
                bytes,
                wanted: g.wanted().iter().any(|v| v == id),
                here: has(id),
                games_own: !has(id) && told.contains(&id),
            })
            .collect())
    }

    /// Chooses a game's voices. An installed one gets them with its next [`Desk::update`].
    pub fn choose_voices(&self, id: &str, voices: &[String]) -> Result<(), String> {
        let g = self.game(id)?;
        let known = |v: &&String| VOICES.iter().any(|(id, ..)| id == v);
        if let Some(other) = voices.iter().find(|v| !known(v)) {
            return Err(format!("“{other}” isn't a voice language."));
        }
        // always in the same order, each once
        let chosen: Vec<String> = VOICES
            .iter()
            .filter(|(id, ..)| voices.iter().any(|v| v == id))
            .map(|(id, ..)| id.to_string())
            .collect();
        let mut record = g.record;
        let same = !g.version.is_empty() && chosen == record.voices;
        record.wanted = (!same).then_some(chosen);
        self.write(id, &record)
    }
}

/// The version a game is brought to.
#[derive(Clone, Copy)]
struct Version<'a> {
    number: &'a str,
    lists: &'a Value,
    manifest: &'a Value,
}

/// The voice languages a manifest's newest version has, and how much each downloads.
fn languages(manifest: &Value, region: &str) -> Vec<(&'static str, u64)> {
    let Ok((_, newest)) = newest_of(manifest) else {
        return Vec::new();
    };
    let bytes = |l: &Value| -> u64 {
        let size = &l["compressed_size"];
        size.as_u64()
            .or_else(|| size.as_str()?.parse().ok())
            .unwrap_or(0)
    };
    VOICES
        .iter()
        .filter_map(|(id, ..)| {
            let mut lists = all(&newest["audio"]["full"])
                .filter(|l| l["language"].as_str() == Some(id) && in_region(l, region))
                .peekable();
            lists.peek()?;
            Some((*id, lists.map(bytes).sum()))
        })
        .collect()
}

/// Writes to one game in Twintail's database.
fn write_row(
    db: &Path,
    id: &str,
    write: impl FnOnce(&Connection) -> rusqlite::Result<usize>,
) -> Result<(), String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let wrote = Connection::open_with_flags(db, flags).and_then(|c| {
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        write(&c)
    });
    match wrote {
        Ok(1) => Ok(()),
        Ok(n) => Err(format!("Twintail's database has {n} games {id}.")),
        Err(e) => Err(format!("Twintail's database: {e}")),
    }
}

#[cfg(test)]
mod tests;
