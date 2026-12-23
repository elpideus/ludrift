//! Other builds of GOG's games: GOG lists every build it still has, with its version and its branch,
//! and gogdl installs any of them (`--build`, `--branch`, `--password`). Nobody makes a game update
//! itself here: one that stays on its version just isn't updated.

use crate::{GogStore, agent, build_of, download_to, folder_of, gogdl_dir, valid, valid_id};
use ludrift_core::beside::Beside;
use ludrift_core::trade::{Trade, write_down};
use ludrift_core::versions::{
    self, Branch, Build, Can, Listed, Plan, Record, Target, Versions, Wanted,
};
use ludrift_core::{Progress, files};
use serde_json::Value;
use std::path::{Path, PathBuf};

const STORE: &str = "gog";

/// The builds in GOG's answer, the newest first. Only those of its present kind ("generation 2"):
/// gogdl can't put an older kind over one.
pub fn builds_from(list: &Value) -> Vec<Build> {
    let items = list["items"].as_array().map(Vec::as_slice);
    items
        .unwrap_or_default()
        .iter()
        .filter(|b| b["generation"].as_u64().unwrap_or(2) == 2)
        .filter_map(|b| {
            Some(Build {
                id: b["build_id"].as_str()?.to_string(),
                name: b["version_name"].as_str().unwrap_or("").trim().to_string(),
                date: seconds(b["date_published"].as_str().unwrap_or("")).unwrap_or(0),
                branch: b["branch"].as_str().unwrap_or("").to_string(),
                ..Default::default()
            })
        })
        .collect()
}

/// `2024-11-05T10:31:15+0000` in Unix seconds.
fn seconds(date: &str) -> Option<u64> {
    let n = |r: std::ops::Range<usize>| date.get(r)?.parse::<i64>().ok();
    let (year, month, day) = (n(0..4)?, n(5..7)?, n(8..10)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // the days since 1970, with the year beginning in March: February's end is the year's
    let (y, m) = (if month > 2 { year } else { year - 1 }, (month + 9) % 12);
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day - 1 - 719_468;
    let clock = n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?;
    // `+0200`, `+02:00` or `Z`
    let zone = date.get(19..).unwrap_or("").replace(':', "");
    let off = match (zone.get(0..1), zone.get(1..3), zone.get(3..5)) {
        (Some(sign @ ("+" | "-")), Some(h), Some(min)) => {
            let off = h.parse::<i64>().ok()? * 3600 + min.parse::<i64>().ok()? * 60;
            if sign == "+" { off } else { -off }
        }
        _ => 0,
    };
    u64::try_from(days * 86_400 + clock - off).ok()
}

/// The branches of some builds, each at its newest: the one everybody gets first. `open`: the builds
/// anybody sees; a branch that isn't among them needs its password.
pub fn branches_from(builds: &[Build], open: &[Build]) -> Vec<Branch> {
    let mut out: Vec<Branch> = Vec::new();
    for b in builds {
        if out.iter().any(|x| x.name == b.branch) {
            continue;
        }
        out.push(Branch {
            name: b.branch.clone(),
            about: b.name.clone(),
            build: b.id.clone(),
            date: b.date,
            password: !open.iter().any(|o| o.branch == b.branch),
        });
    }
    out.sort_by_key(|b| !b.name.is_empty());
    out
}

/// GOG's list of a game's builds. With a password, the branch it opens is in it.
pub fn fetch(id: u64, password: Option<&str>) -> Result<Value, String> {
    let url = format!("https://content-system.gog.com/products/{id}/os/windows/builds");
    let mut ask = agent().get(url).query("generation", "2");
    if let Some(p) = password {
        ask = ask.query("password", p);
    }
    let text = ask
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("GOG didn't answer: {e}"))?;
    serde_json::from_str(&text).map_err(|_| "GOG sent no list of builds.".into())
}

/// The branch the build that's there was taken from, as Ludrift remembers it.
fn branch_of(r: &Record, build: &str) -> String {
    let b = r.seen.iter().find(|b| b.id == build);
    b.map(|b| b.branch.clone()).unwrap_or_default()
}

/// The branch an installed game is on.
pub fn branch(id: &str, dir: &Path) -> String {
    let build = valid_id(id).ok().and_then(|gid| build_of(dir, gid));
    build.map_or_else(String::new, |b| branch_of(&versions::record(STORE, id), &b))
}

/// What to tell gogdl so that it takes the build that's there again. A game that doesn't stay on its
/// version can as well have the newest one.
pub fn the_same(id: &str, dir: &Path) -> Result<Vec<String>, String> {
    let gid = valid_id(id)?;
    let r = versions::record(STORE, id);
    let build = build_of(dir, gid).filter(|_| r.stay);
    match build {
        Some(b) => words_for(&builds_from(&fetch(gid, None)?), &b),
        None => Ok(Vec::new()),
    }
}

/// `--build` and `--branch` for a build in GOG's list. For one that isn't there gogdl would take the
/// newest, without a word.
fn words_for(all: &[Build], build: &str) -> Result<Vec<String>, String> {
    let b = all.iter().find(|b| b.id == build).ok_or(
        "It stays on its version, but GOG doesn't list that one now: its files can't be put right.",
    )?;
    let mut words = vec!["--build".to_string(), b.id.clone()];
    if !b.branch.is_empty() {
        words.extend(["--branch".to_string(), b.branch.clone()]);
    }
    Ok(words)
}

/// gogdl's own record of an install, in a folder of its settings.
fn record_file(config: &Path, id: &str) -> PathBuf {
    config.join("heroic_gogdl/manifests").join(id)
}

fn read_record(config: &Path, id: &str) -> Value {
    std::fs::read_to_string(record_file(config, id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

/// Writes gogdl's record, whole or not at all; Null: there's none.
fn write_record(config: &Path, id: &str, record: &Value) -> Result<(), String> {
    let file = record_file(config, id);
    let told = |e: std::io::Error| format!("{}: {e}", file.display());
    if record.is_null() {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(told(e)),
            _ => Ok(()),
        };
    }
    let tmp = file.with_extension("ludrift-tmp");
    std::fs::create_dir_all(file.parent().unwrap_or(config)).map_err(told)?;
    std::fs::write(&tmp, record.to_string())
        .and_then(|()| std::fs::rename(&tmp, &file))
        .map_err(told)
}

/// What a wish comes to: the build, and whether the game then stays on it. `None`: it's a kept one.
fn wanted_build(
    all: &[Build],
    now: &Build,
    wanted: &Wanted,
) -> Result<Option<(Build, bool)>, String> {
    let head = |branch: &str| all.iter().find(|b| b.branch == branch).cloned();
    Ok(Some(match &wanted.to {
        Target::Kept(_) => return Ok(None),
        Target::Newest => {
            let to = head(&now.branch).ok_or_else(|| match now.branch.as_str() {
                "" => "GOG lists no build of it.".to_string(),
                b => format!("GOG doesn't list “{b}” any more, or it needs its password."),
            })?;
            (to, false)
        }
        Target::Branch(name) => {
            let to = head(name).ok_or_else(|| match wanted.password {
                Some(_) => "The password opens no such branch.".to_string(),
                None => format!("“{name}” isn't there, or it needs its password."),
            })?;
            (to, false)
        }
        Target::Build(id) => {
            let to = all.iter().find(|b| b.id == *id).cloned();
            let to = to.ok_or("GOG doesn't have that build any more.")?;
            let newest = head(&to.branch).is_some_and(|h| h.id == to.id);
            (to, !newest)
        }
        Target::Parts(_) => return Err("GOG's builds have a number of their own.".into()),
    }))
}

impl GogStore {
    /// The build that's there, with what's remembered of it.
    fn there(&self, id: &str) -> Option<Build> {
        let gid = valid_id(id).ok()?;
        let build = build_of(&folder_of(gid).ok()?, gid)?;
        let seen = versions::record(STORE, id).seen;
        Some(
            seen.into_iter()
                .find(|b| b.id == build)
                .unwrap_or_else(|| Build {
                    id: build,
                    ..Default::default()
                }),
        )
    }
}

impl Versions for GogStore {
    fn now(&self, id: &str) -> Option<Build> {
        self.there(id)
    }

    fn list(&self, id: &str, password: Option<&str>) -> Result<Listed, String> {
        let gid = valid_id(id)?;
        let mut now = self.there(id).ok_or("It isn't installed.")?;
        let seen = versions::record(STORE, id).seen;
        let mut out = Listed {
            can: Can {
                branches: true,
                passwords: true,
                builds: true,
                lists: true,
                manifests: false,
            },
            ..Default::default()
        };
        match fetch(gid, None) {
            Ok(list) => {
                let open = builds_from(&list);
                out.hidden = list["has_private_branches"] == true;
                let all = match password {
                    Some(p) => builds_from(&fetch(gid, Some(p))?),
                    None => open.clone(),
                };
                if let Some(known) = all.iter().find(|b| b.id == now.id) {
                    now = known.clone();
                }
                out.branches = branches_from(&all, &open);
                out.newest = all.iter().find(|b| b.branch == now.branch).cloned();
                out.builds = all;
            }
            // what was here before can't be had without GOG either: it's shown all the same
            Err(e) => (out.builds, out.problem) = (seen, Some(e)),
        }
        out.now = Some(now);
        Ok(out)
    }

    fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, String> {
        let dir = folder_of(valid_id(id)?)?;
        let now = self.there(id).ok_or("It isn't installed.")?;
        let mut plan = Plan {
            from: Some(now.clone()),
            free: files::space(&dir).map(|(free, _)| free),
            ..Default::default()
        };
        if !files::shares_blocks(&dir) {
            plan.keeping = files::size(&dir).ok();
        }
        if let Target::Kept(name) = &wanted.to {
            let kept = versions::record(STORE, id).kept;
            let k = kept.into_iter().find(|k| k.name == *name);
            plan.to = Some(k.ok_or("That version isn't there any more.")?.build);
            (plan.download, plan.holds) = (Some(0), true);
            return Ok(plan);
        }
        let list = fetch(valid_id(id)?, wanted.password.as_deref())?;
        if let Some((to, holds)) = wanted_build(&builds_from(&list), &now, wanted)? {
            plan.same = to.id == now.id;
            (plan.to, plan.holds) = (Some(to), holds);
        }
        Ok(plan)
    }

    fn switch(&self, id: &str, wanted: &Wanted, progress: &Progress) -> Result<(), String> {
        let dir = folder_of(valid_id(id)?)?;
        let now = self.there(id).ok_or("It isn't installed.")?;
        let config = gogdl_dir();
        let write = |record: &Value| write_record(&config, id, record);
        let trade = Trade {
            store: STORE,
            id,
            beside: Beside::of(&dir)?,
            now: now.clone(),
            record: read_record(&config, id),
            keep: wanted.keep,
            write: &write,
        };
        let kept = versions::record(STORE, id).kept;
        if let Target::Kept(name) = &wanted.to {
            let k = kept.into_iter().find(|k| k.name == *name);
            let k = k.ok_or("That version isn't there any more.")?;
            // which one is the newest only GOG knows; not told, it stays
            let newest = fetch(valid_id(id)?, None)
                .ok()
                .and_then(|l| builds_from(&l).into_iter().find(|b| b.branch.is_empty()));
            let stay = newest.is_none_or(|n| n.id != k.build.id);
            return trade.back(k, stay);
        }
        let gid = valid(id)?;
        let list = fetch(gid, wanted.password.as_deref())?;
        let Some((to, stay)) = wanted_build(&builds_from(&list), &now, wanted)? else {
            return Ok(());
        };
        if to.id == now.id {
            // the same files, now as that branch's
            return versions::change(STORE, id, |r| {
                r.saw(&to);
                r.stay = stay;
            });
        }
        // it's here already
        if let Some(k) = kept.into_iter().find(|k| k.build.same(&to)) {
            return trade.back(k, stay);
        }
        trade.make(&to.id, stay, progress, &|next| {
            // gogdl's record of this install, for it to compare with: a copy, so that the real one is
            // the game's as it is until the end
            let own = next.with_file_name("gogdl");
            if !record_file(&own, id).is_file() {
                write_record(&own, id, &trade.record)?;
            }
            let words = words_for(std::slice::from_ref(&to), &to.id)?;
            let mut more: Vec<&str> = words.iter().map(String::as_str).collect();
            if let Some(p) = &wanted.password {
                more.extend(["--password", p.as_str()]);
            }
            download_to("update", id, next, &own, &more, progress)?;
            // gogdl can stop on a problem and still end well
            if build_of(next, gid).as_deref() != Some(&to.id) {
                return Err("gogdl ended, but it isn't the build that was asked for.".into());
            }
            Ok((to.clone(), read_record(&own, id)))
        })
    }

    fn left(&self, id: &str) -> Option<u64> {
        Beside::of(&folder_of(valid_id(id).ok()?).ok()?)
            .ok()?
            .left()
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        Beside::of(&folder_of(valid_id(id)?)?)?.drop_next();
        Ok(())
    }

    fn mend(&self, id: &str) -> Result<(), String> {
        let config = gogdl_dir();
        let write = |record: &Value| write_record(&config, id, record);
        let was = read_record(&config, id);
        Beside::of(&folder_of(valid_id(id)?)?)?
            .mend(&|then| write_down(STORE, id, &write, &was, then))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// GOG's answer, as it sends it.
    fn list() -> Value {
        let item = |id: &str, version: &str, date: &str, branch: Value, generation: u64| {
            json!({
                "build_id": id, "product_id": "1", "os": "windows", "branch": branch,
                "version_name": version, "tags": ["csb_10_6_1"], "public": true,
                "date_published": date, "generation": generation,
                "link": "https://gog-cdn/meta"
            })
        };
        json!({
            "total_count": 5, "count": 5, "has_private_branches": true,
            "items": [
                item("58", "2.1 beta ", "2024-12-01T00:00:00+0000", json!("beta"), 2),
                item("57", "2.0", "2024-11-05T10:31:15+0000", Value::Null, 2),
                item("56", "2.0 beta", "2024-10-01T00:00:00+0000", json!("beta"), 2),
                item("55", "1.9", "2023-02-28T23:59:59+0200", Value::Null, 2),
                item("3091", "1.0", "2016-01-01T00:00:00+0000", Value::Null, 1),
            ]
        })
    }

    #[test]
    fn gogs_builds_and_branches() {
        let all = builds_from(&list());
        let ids: Vec<_> = all.iter().map(|b| b.id.as_str()).collect();
        // the old kind isn't among them
        assert_eq!(ids, ["58", "57", "56", "55"]);
        assert_eq!(
            (all[0].name.as_str(), all[0].branch.as_str()),
            ("2.1 beta", "beta")
        );
        assert_eq!(all[1].date, 1_730_802_675);
        let branches = branches_from(&all, &all);
        let names: Vec<_> = branches
            .iter()
            .map(|b| (b.name.as_str(), b.build.as_str(), b.password))
            .collect();
        assert_eq!(names, [("", "57", false), ("beta", "58", false)]);
        // one that only the password showed
        let open: Vec<Build> = all
            .iter()
            .filter(|b| b.branch.is_empty())
            .cloned()
            .collect();
        assert!(branches_from(&all, &open)[1].password);
        assert!(builds_from(&Value::Null).is_empty());
    }

    #[test]
    fn dates_of_builds() {
        assert_eq!(seconds("1970-01-01T00:00:00+0000"), Some(0));
        assert_eq!(seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(seconds("2024-02-29T12:00:00+0100"), Some(1_709_204_400));
        assert_eq!(seconds("2023-02-28T23:59:59+02:00"), Some(1_677_621_599));
        for no in ["", "2024", "2024-13-01T00:00:00Z", "yesterday, or so it is"] {
            assert_eq!(seconds(no), None, "{no}");
        }
    }

    #[test]
    fn which_build_is_wanted() {
        let all = builds_from(&list());
        let now = all[3].clone();
        let of = |to: Target| {
            let w = Wanted {
                to,
                password: None,
                keep: false,
            };
            wanted_build(&all, &now, &w).map(|b| b.map(|(b, stay)| (b.id, stay)))
        };
        let is = |id: &str, stay| Ok(Some((id.to_string(), stay)));
        assert_eq!(of(Target::Newest), is("57", false));
        assert_eq!(of(Target::Branch("beta".into())), is("58", false));
        assert_eq!(of(Target::Branch(String::new())), is("57", false));
        // an older one stays; the newest of its branch doesn't have to
        assert_eq!(of(Target::Build("56".into())), is("56", true));
        assert_eq!(of(Target::Build("57".into())), is("57", false));
        assert_eq!(of(Target::Kept("v1".into())), Ok(None));
        assert!(of(Target::Build("3091".into())).is_err());
        assert!(of(Target::Branch("press".into())).is_err());
        assert!(of(Target::Parts(Default::default())).is_err());
    }

    #[test]
    fn gogdl_is_told_the_build() {
        let all = builds_from(&list());
        assert_eq!(words_for(&all, "55").unwrap(), ["--build", "55"]);
        let beta = ["--build", "56", "--branch", "beta"];
        assert_eq!(words_for(&all, "56").unwrap(), beta);
        assert!(words_for(&all, "3091").is_err());
    }

    #[test]
    fn gogdls_record_comes_and_goes() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(read_record(d.path(), "1"), Value::Null);
        write_record(d.path(), "1", &Value::Null).unwrap();
        write_record(d.path(), "1", &json!({ "version": 2 })).unwrap();
        assert_eq!(read_record(d.path(), "1")["version"], 2);
        write_record(d.path(), "1", &Value::Null).unwrap();
        assert!(!record_file(d.path(), "1").exists());
    }
}
