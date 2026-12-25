//! "Latest": a source's id in place of a build's name (`ge-proton`), in a game's settings, its presets
//! and Windows games' default. It stands for the source's newest build on this PC, looked up at each
//! start; with none here, a start brings its newest release. The source `valve` is the newest numbered
//! Proton in Ludrift's Steam, which that Steam fetches and updates.
//!
//! A source's id always means its Latest, also where a build has the same name (CachyOS's package puts
//! its Proton in a folder called `proton-cachyos`).

use crate::{Kind, Runtime, SOURCES, folder_of, natural};
use serde::Serialize;
use std::cmp::Ordering;

/// Valve's own Proton, as a source.
pub const VALVE: &str = "valve";

/// Whether a build's name is a source's Latest.
pub fn is(name: &str) -> bool {
    name == VALVE || SOURCES.iter().any(|s| s.id == name)
}

/// One of Valve's numbered Protons, by its name ("Proton 10.0"): not Experimental or Hotfix.
fn numbered(name: &str) -> bool {
    name.strip_prefix("Proton ")
        .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// Which of two builds of a source came out first: by the days their releases did (`dated`), else by
/// the numbers in their folders' names.
fn age(a: &Runtime, b: &Runtime, dated: bool) -> Ordering {
    let by_day = match dated {
        true => a.published.cmp(&b.published),
        false => Ordering::Equal,
    };
    by_day.then_with(|| natural(&folder_of(&a.path), &folder_of(&b.path)))
}

/// Whether `a` came out before `b`, a build of the same source.
pub(crate) fn older(a: &Runtime, b: &Runtime) -> bool {
    let dated = a.published.is_some() && b.published.is_some();
    age(a, b, dated).is_lt()
}

/// The newest build here of a source, by its id.
pub fn here<'a>(all: &'a [Runtime], source: &str) -> Option<&'a Runtime> {
    let of: Vec<&Runtime> = all
        .iter()
        .filter(|r| match source {
            VALVE => r.source == "valve" && numbered(&r.name),
            s => r.from == Some(s),
        })
        .collect();
    let dated = of.iter().all(|r| r.published.is_some());
    of.into_iter().max_by(|a, b| age(a, b, dated))
}

/// What a source's Latest is now.
#[derive(Debug, Serialize)]
pub struct Latest {
    /// What a game's settings or the default name it by.
    pub id: &'static str,
    /// The source's name.
    pub name: &'static str,
    pub kind: Kind,
    /// The build it stands for, by its listed name. None: none is here, and a start brings one.
    pub build: Option<String>,
    /// Ludrift brings the source's newest builds by itself.
    pub keep_new: bool,
}

/// Every source's Latest. Valve's is left out while Ludrift's Steam has none of its numbered
/// Protons: only a Steam game's start brings one.
pub fn list(all: &[Runtime], kept_new: &[String]) -> Vec<Latest> {
    let build = |id: &str| here(all, id).map(|r| r.name.clone());
    let sources = SOURCES.iter().map(|s| Latest {
        id: s.id,
        name: s.name,
        kind: s.kind,
        build: build(s.id),
        keep_new: kept_new.iter().any(|k| k == s.id),
    });
    let valve = build(VALVE).map(|b| Latest {
        id: VALVE,
        name: "Valve's Proton",
        kind: Kind::Proton,
        build: Some(b),
        keep_new: false,
    });
    sources.chain(valve).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn build(folder: &str, from: Option<&'static str>, published: Option<&str>) -> Runtime {
        Runtime {
            id: folder.into(),
            name: folder.into(),
            kind: Kind::Proton,
            source: if from.is_some() { "ludrift" } else { "valve" },
            path: Path::new("/r").join(folder),
            version: None,
            removable: true,
            from,
            release: None,
            published: published.map(String::from),
        }
    }

    #[test]
    fn the_newest_here_is_told_by_its_day_else_by_its_numbers() {
        let ge = Some("ge-proton");
        let name = |all: &[Runtime], id| here(all, id).map(|r| r.name.clone());
        let mut all = vec![
            build("GE-Proton9-27", ge, None),
            build("GE-Proton10-9", ge, Some("2026-08-01")),
            build("GE-Proton10-25", ge, Some("2026-11-30")),
            build("dwproton-11.0-9", Some("dw-proton"), None),
        ];
        assert_eq!(name(&all, "ge-proton").as_deref(), Some("GE-Proton10-25"));
        assert_eq!(name(&all, "dw-proton").as_deref(), Some("dwproton-11.0-9"));
        assert_eq!(name(&all, "proton-em"), None);
        // a project that starts counting again: the day tells, once every build has one
        all.remove(0);
        all.push(build("GE-Proton1-1", ge, Some("2026-12-20")));
        assert_eq!(name(&all, "ge-proton").as_deref(), Some("GE-Proton1-1"));
        assert!(older(&all[1], &all[3]) && !older(&all[3], &all[1]));
        // two of one day: the numbers
        all.push(build("GE-Proton1-2", ge, Some("2026-12-20")));
        assert_eq!(name(&all, "ge-proton").as_deref(), Some("GE-Proton1-2"));
    }

    #[test]
    fn valves_is_its_newest_numbered_proton() {
        let names = [
            "Proton - Experimental",
            "Proton 9.0 (Beta)",
            "Proton 10.0",
            "Proton Hotfix",
        ];
        let all: Vec<Runtime> = names.iter().map(|n| build(n, None, None)).collect();
        assert_eq!(here(&all, VALVE).unwrap().name, "Proton 10.0");
        let last = |all: &[Runtime]| list(all, &[]).pop().unwrap().id;
        assert_eq!(last(&all), VALVE);
        // Experimental alone has no Latest
        assert!(here(&all[..1], VALVE).is_none());
        assert_ne!(last(&all[..1]), VALVE);
    }

    #[test]
    fn a_sources_id_is_its_latest_whatever_a_build_is_called() {
        // CachyOS's package, in a folder with the source's id for a name
        let mut package = build("proton-cachyos", None, None);
        package.source = "steam-system";
        assert!(is("proton-cachyos") && is(VALVE) && !is("GE-Proton10-25"));
        assert!(here(&[package], "proton-cachyos").is_none());
    }
}
