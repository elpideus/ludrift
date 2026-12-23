//! Other versions of Epic's games. Epic tells only the newest one, and has no list of older ones and
//! no branches. But legendary keeps the manifest of each version it installed, and Epic's servers
//! still have the files of many: so a game can go back to a version Ludrift had, as long as Epic
//! keeps its files.

use crate::{
    EpicStore, cache_file, config_dir, download_in, json_file, keep_private, plain, valid,
};
use ludrift_core::beside::Beside;
use ludrift_core::trade::{Trade, write_down};
use ludrift_core::versions::{self, Build, Can, Listed, Plan, Target, Versions, Wanted};
use ludrift_core::{Progress, files};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const STORE: &str = "epic";

/// A version whose manifest legendary kept.
#[derive(Clone, Debug, PartialEq)]
struct Known {
    version: String,
    /// When its manifest came here (Unix seconds).
    since: u64,
    file: PathBuf,
}

/// A name as legendary writes it in a file's.
fn in_a_name(text: &str) -> String {
    text.chars()
        .filter(|c| !"<>:\"/\\|?*".contains(*c))
        .collect()
}

/// The versions of a game whose manifests are here (`manifests/<app>_<platform>_<version>.manifest`),
/// the last one first.
fn known(config: &Path, id: &str, platform: &str) -> Vec<Known> {
    let start = in_a_name(&format!("{id}_{platform}_"));
    let mut out: Vec<Known> = std::fs::read_dir(config.join("manifests"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let version = name.strip_prefix(&start)?.strip_suffix(".manifest")?;
            let made = e.metadata().ok()?.modified().ok()?;
            Some(Known {
                version: version.to_string(),
                since: made.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                file: e.path(),
            })
        })
        .collect();
    out.sort_by(|a, b| (b.since, &b.version).cmp(&(a.since, &a.version)));
    out
}

/// legendary's record of an installed game.
struct Has {
    entry: Value,
    folder: PathBuf,
    platform: String,
}

fn has(config: &Path, id: &str) -> Option<Has> {
    let entry = json_file(&config.join("installed.json"))[id].clone();
    let text = |k: &str| entry[k].as_str().map(str::to_string);
    Some(Has {
        folder: PathBuf::from(text("install_path")?),
        platform: text("platform").unwrap_or_else(|| "Windows".into()),
        entry,
    })
}

/// An installed game's folder.
fn folder(id: &str) -> Result<PathBuf, String> {
    plain(id)?;
    Ok(has(&config_dir(), id).ok_or("It isn't installed.")?.folder)
}

impl Has {
    fn build(&self) -> Build {
        Build {
            id: in_a_name(self.entry["version"].as_str().unwrap_or("")),
            ..Default::default()
        }
    }
}

/// The records of everything in a game's folder: its own, and its DLC's.
fn records(config: &Path, folder: &Path) -> Value {
    let all = json_file(&config.join("installed.json"));
    let ours = all.as_object().into_iter().flatten().filter(|(_, e)| {
        e["install_path"]
            .as_str()
            .is_some_and(|p| Path::new(p) == folder)
    });
    Value::Object(ours.map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// The same records, with the folder somewhere else.
fn placed(records: &Value, folder: &Path) -> Value {
    let mut out = records.clone();
    for (_, e) in out.as_object_mut().into_iter().flatten() {
        e["install_path"] = json!(folder);
        // where the version's manifest was taken from: legendary has its own copy
        e["manifest_path"] = Value::Null;
    }
    out
}

/// Puts these records into legendary's list, whole or not at all.
fn write_records(config: &Path, records: &Value) -> Result<(), String> {
    let file = config.join("installed.json");
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    // a list that can't be read is never written over
    let text = std::fs::read_to_string(&file).map_err(told)?;
    let mut all: Value = serde_json::from_str(&text).map_err(|e| format!("installed.json: {e}"))?;
    let list = all.as_object_mut().ok_or("installed.json isn't a list.")?;
    for (id, e) in records.as_object().into_iter().flatten() {
        list.insert(id.clone(), e.clone());
    }
    let tmp = file.with_extension("ludrift-tmp");
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &file))
        .map_err(told)
}

/// A folder of settings for legendary in which the game is in `next`: what it writes about the
/// install stays there until the end. The rest (the sign-in, what it knows of the games) is Ludrift's
/// own, through links.
fn lend(config: &Path, own: &Path, records: &Value, next: &Path) -> Result<(), String> {
    let told = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir_all(own.join("tmp")).map_err(|e| told(own, e))?;
    keep_private(own);
    for name in [
        "user.json",
        "config.ini",
        "assets.json",
        "aliases.json",
        "entitlements.json",
        "version.json",
        "metadata",
        "manifests",
    ] {
        let (from, to) = (config.join(name), own.join(name));
        if from.exists() && std::fs::symlink_metadata(&to).is_err() {
            std::os::unix::fs::symlink(&from, &to).map_err(|e| told(&to, e))?;
        }
    }
    let list = own.join("installed.json");
    std::fs::write(&list, placed(records, next).to_string()).map_err(|e| told(&list, e))
}

/// The newest version, as the account's list had it last.
fn newest(library: &Value, id: &str, platform: &str) -> Option<Build> {
    let g = library
        .as_array()?
        .iter()
        .find(|g| g["app_name"].as_str() == Some(id))?;
    let version = g["asset_infos"][platform]["build_version"].as_str()?;
    Some(Build {
        id: in_a_name(version),
        ..Default::default()
    })
}

/// What a change comes to.
#[derive(Debug, PartialEq)]
enum Way {
    /// It's there.
    There,
    /// Kept beside the game, by its name.
    Back(String),
    /// legendary takes it to the newest.
    Update,
    /// Its manifest is here.
    Older(Known),
}

fn way(now: &Build, newest: Option<&Build>, known: &[Known], to: &Target) -> Result<Way, String> {
    match to {
        Target::Kept(name) => Ok(Way::Back(name.clone())),
        Target::Newest if newest.is_some_and(|n| n.id == now.id) => Ok(Way::There),
        Target::Newest => Ok(Way::Update),
        Target::Build(v) if *v == now.id => Ok(Way::There),
        Target::Build(v) if newest.is_some_and(|n| n.id == *v) => Ok(Way::Update),
        Target::Build(v) => known
            .iter()
            .find(|k| k.version == *v)
            .cloned()
            .map(Way::Older)
            .ok_or_else(|| "Ludrift never had that version: Epic tells only the newest.".into()),
        Target::Branch(_) => Err("Epic's games have no branches.".into()),
        Target::Parts(_) => Err("Epic's versions can't be chosen by a manifest's number.".into()),
    }
}

impl Versions for EpicStore {
    fn now(&self, id: &str) -> Option<Build> {
        plain(id).ok()?;
        Some(has(&config_dir(), id)?.build()).filter(|b| !b.id.is_empty())
    }

    fn list(&self, id: &str, _password: Option<&str>) -> Result<Listed, String> {
        plain(id)?;
        let config = config_dir();
        let has = has(&config, id).ok_or("It isn't installed.")?;
        let builds: Vec<Build> = known(&config, id, &has.platform)
            .into_iter()
            .map(|k| Build {
                id: k.version,
                date: k.since,
                ..Default::default()
            })
            .collect();
        let mut now = has.build();
        if let Some(b) = builds.iter().find(|b| b.id == now.id) {
            now.date = b.date;
        }
        Ok(Listed {
            now: Some(now),
            newest: newest(&json_file(&cache_file()), id, &has.platform),
            builds,
            can: Can {
                builds: true,
                ..Default::default()
            },
            since: true,
            ..Default::default()
        })
    }

    fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, String> {
        plain(id)?;
        let config = config_dir();
        let has = has(&config, id).ok_or("It isn't installed.")?;
        let now = has.build();
        let newest = newest(&json_file(&cache_file()), id, &has.platform);
        let all = known(&config, id, &has.platform);
        let mut plan = Plan {
            from: Some(now.clone()),
            free: files::space(&has.folder).map(|(free, _)| free),
            ..Default::default()
        };
        if !files::shares_blocks(&has.folder) {
            plan.keeping = files::size(&has.folder).ok();
        }
        match way(&now, newest.as_ref(), &all, &wanted.to)? {
            Way::There => (plan.same, plan.to) = (true, Some(now)),
            Way::Update => plan.to = newest,
            Way::Older(k) => {
                plan.holds = true;
                plan.to = Some(Build {
                    id: k.version,
                    date: k.since,
                    ..Default::default()
                });
            }
            Way::Back(name) => {
                let k = versions::record(STORE, id).kept;
                let k = k.into_iter().find(|k| k.name == name);
                let to = k.ok_or("That version isn't there any more.")?.build;
                plan.holds = newest.is_none_or(|n| n.id != to.id);
                (plan.to, plan.download) = (Some(to), Some(0));
            }
        }
        Ok(plan)
    }

    fn switch(&self, id: &str, wanted: &Wanted, progress: &Progress) -> Result<(), String> {
        valid(id)?;
        let config = config_dir();
        let has = has(&config, id).ok_or("It isn't installed.")?;
        let now = has.build();
        let newest = newest(&json_file(&cache_file()), id, &has.platform);
        let all = known(&config, id, &has.platform);
        let write = |records: &Value| write_records(&config, records);
        let trade = Trade {
            store: STORE,
            id,
            beside: Beside::of(&has.folder)?,
            now: now.clone(),
            record: records(&config, &has.folder),
            keep: wanted.keep,
            write: &write,
        };
        let kept = versions::record(STORE, id).kept;
        let is_newest = |b: &Build| newest.as_ref().is_some_and(|n| n.id == b.id);
        let (name, more) = match way(&now, newest.as_ref(), &all, &wanted.to)? {
            Way::There => return Ok(()),
            Way::Back(name) => {
                let k = kept.into_iter().find(|k| k.name == name);
                let mut k = k.ok_or("That version isn't there any more.")?;
                // the game may have moved since
                k.record = placed(&k.record, &has.folder);
                let stay = !is_newest(&k.build);
                return trade.back(k, stay);
            }
            Way::Update => {
                let name = newest.as_ref().map_or("the newest", |n| n.id.as_str());
                (name.to_string(), None)
            }
            Way::Older(k) => (k.version, Some(k.file)),
        };
        if let Some(mut k) = kept.into_iter().find(|k| k.build.id == name) {
            k.record = placed(&k.record, &has.folder);
            let stay = !is_newest(&k.build);
            return trade.back(k, stay);
        }
        let manifest = more.map(|f| f.display().to_string());
        trade.make(&name, manifest.is_some(), progress, &|next| {
            let own = next.with_file_name("legendary");
            // once, so that a second try goes on from the first
            if !own.join("installed.json").is_file() {
                lend(&config, &own, &trade.record, next)?;
            }
            let mut args = vec!["install", id, "-y", "--skip-sdl", "--update-only"];
            if let Some(m) = &manifest {
                // its DLC would be asked for with the game's manifest
                args.extend(["--manifest", m, "--skip-dlcs"]);
            }
            let said = download_in(&own, &args, progress)?;
            let made = self::has(&own, id).ok_or("legendary lost track of the game.")?;
            let to = made.build();
            let right = match &manifest {
                Some(_) => to.id == name,
                None => to.id != now.id || said.contains("up to date"),
            };
            if !right {
                return Err(format!("It's still version {}. legendary: {said}", to.id));
            }
            Ok((to, placed(&records(&own, next), &has.folder)))
        })
    }

    fn left(&self, id: &str) -> Option<u64> {
        Beside::of(&folder(id).ok()?).ok()?.left()
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        Beside::of(&folder(id)?)?.drop_next();
        Ok(())
    }

    fn mend(&self, id: &str) -> Result<(), String> {
        plain(id)?;
        let config = config_dir();
        let has = has(&config, id).ok_or("It isn't installed.")?;
        let write = |records: &Value| write_records(&config, records);
        let was = records(&config, &has.folder);
        Beside::of(&has.folder)?.mend(&|then| write_down(STORE, id, &write, &was, then))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(d: &Path) -> PathBuf {
        let config = d.join("legendary");
        std::fs::create_dir_all(config.join("manifests")).unwrap();
        for (n, name) in [
            "Sugar_Windows_++Prime+Update61-CL-537086",
            "Sugar_Windows_++Prime+Update61-CL-537503",
            "Sugarcane_Windows_5",
            "Sugar_Mac_1",
        ]
        .iter()
        .enumerate()
        {
            let file = config.join("manifests").join(format!("{name}.manifest"));
            std::fs::write(&file, "m").unwrap();
            let at = UNIX_EPOCH + std::time::Duration::from_secs(1_000 + n as u64);
            let f = std::fs::File::options().write(true).open(&file).unwrap();
            f.set_modified(at).unwrap();
        }
        std::fs::write(config.join("user.json"), "{}").unwrap();
        let entry = |app: &str, folder: &str, version: &str| {
            json!({ "app_name": app, "install_path": folder, "platform": "Windows",
                "version": version, "manifest_path": "/x", "install_size": 5 })
        };
        let list = json!({
            "Sugar": entry("Sugar", "/games/rocket", "++Prime+Update61-CL-537503"),
            "SugarDlc": entry("SugarDlc", "/games/rocket", "2"),
            "Other": entry("Other", "/games/other", "7"),
        });
        std::fs::write(config.join("installed.json"), list.to_string()).unwrap();
        config
    }

    #[test]
    fn the_versions_legendary_kept() {
        let d = tempfile::tempdir().unwrap();
        let config = config(d.path());
        let all = known(&config, "Sugar", "Windows");
        let versions: Vec<_> = all.iter().map(|k| (k.version.as_str(), k.since)).collect();
        assert_eq!(
            versions,
            [
                ("++Prime+Update61-CL-537503", 1_001),
                ("++Prime+Update61-CL-537086", 1_000)
            ]
        );
        let has = has(&config, "Sugar").unwrap();
        assert_eq!(has.build().id, "++Prime+Update61-CL-537503");
        assert!(super::has(&config, "Gone").is_none());
        assert_eq!(in_a_name("1.2/3:4"), "1.234");
    }

    #[test]
    fn how_to_get_to_a_version() {
        let d = tempfile::tempdir().unwrap();
        let all = known(&config(d.path()), "Sugar", "Windows");
        let b = |id: &str| Build {
            id: id.into(),
            ..Default::default()
        };
        let (now, newest) = (b("++Prime+Update61-CL-537503"), b("++Prime+Update62"));
        let of = |t: Target| way(&now, Some(&newest), &all, &t);
        assert_eq!(of(Target::Newest), Ok(Way::Update));
        assert_eq!(of(Target::Build(newest.id.clone())), Ok(Way::Update));
        assert_eq!(of(Target::Build(now.id.clone())), Ok(Way::There));
        let older = of(Target::Build("++Prime+Update61-CL-537086".into()));
        assert_eq!(older, Ok(Way::Older(all[1].clone())));
        assert!(of(Target::Build("1".into())).is_err());
        assert!(of(Target::Branch("beta".into())).is_err());
        assert_eq!(way(&now, Some(&now), &all, &Target::Newest), Ok(Way::There));
    }

    #[test]
    fn legendary_works_on_the_copy_only() {
        let d = tempfile::tempdir().unwrap();
        let config = config(d.path());
        let before = std::fs::read_to_string(config.join("installed.json")).unwrap();
        // the game and its DLC, not the other game
        let ours = records(&config, Path::new("/games/rocket"));
        assert_eq!(ours.as_object().unwrap().len(), 2);
        let (own, next) = (d.path().join("own"), d.path().join("next"));
        lend(&config, &own, &ours, &next).unwrap();
        let lent = json_file(&own.join("installed.json"));
        assert_eq!(lent["Sugar"]["install_path"], json!(next));
        assert_eq!(lent["SugarDlc"]["install_path"], json!(next));
        assert!(lent["Other"].is_null());
        assert!(own.join("user.json").is_symlink() && own.join("manifests").is_symlink());
        assert_eq!(
            std::fs::read_to_string(config.join("installed.json")).unwrap(),
            before
        );
        // what it wrote becomes Ludrift's, in the game's real folder
        let mut made = lent;
        made["Sugar"]["version"] = json!("older");
        write_records(&config, &placed(&made, Path::new("/games/rocket"))).unwrap();
        let all = json_file(&config.join("installed.json"));
        assert_eq!(all["Sugar"]["version"], "older");
        assert_eq!(all["Sugar"]["install_path"], "/games/rocket");
        assert_eq!(all["Other"]["version"], "7");
        // a list that can't be read is left alone
        std::fs::write(config.join("installed.json"), "{ half").unwrap();
        assert!(write_records(&config, &made).is_err());
    }

    #[test]
    fn the_newest_the_account_knows() {
        let library = json!([{ "app_name": "Sugar",
            "asset_infos": { "Windows": { "build_version": "++Prime+Update62" } } }]);
        assert_eq!(
            newest(&library, "Sugar", "Windows").unwrap().id,
            "++Prime+Update62"
        );
        assert_eq!(newest(&library, "Sugar", "Mac"), None);
        assert_eq!(newest(&Value::Null, "Sugar", "Windows"), None);
    }
}
