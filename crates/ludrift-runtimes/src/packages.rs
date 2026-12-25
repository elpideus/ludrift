//! Builds the system's package manager brings. A package keeps its folder and changes the name it's
//! listed under with each version ("proton-cachyos-11.0-20261204 (steam linux runtime)" is in
//! `proton-cachyos-slr`), so games' settings and the default name such a build by its folder.

use crate::{build_here, builds_by, installed, latest, runtimes_dir};
use ludrift_core::prefs::Prefs;
use ludrift_core::{Context, Event};
use serde::Serialize;
use serde_json::{Value, json};

/// What names a package's build: its folder's name. CachyOS has a package in a folder called
/// `proton-cachyos`, which means that source's [`latest`] already: marked, it's told apart.
pub(crate) fn id_of(folder: &str) -> String {
    match latest::is(folder) {
        true => format!("{folder} (system)"),
        false => folder.to_string(),
    }
}

/// What [`steady`] changed.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Steadied {
    /// The default build is named by its folder now.
    pub default: bool,
    /// And so are these games' builds.
    pub games: Vec<String>,
}

/// Where the default or a game names a package's build by its listed name, names it by its folder:
/// while the build still has that name, before an update changes it.
pub fn steady(cx: &Context) -> Result<Steadied, String> {
    let prefs = Prefs::load();
    let all = installed(&prefs.steam_home(), &runtimes_dir());
    let mut done = Steadied::default();
    // (another build may have that name: it's the one meant)
    let meant = |name: &str| build_here(&all, name).map(|b| &b.path);
    let moving: Vec<_> = all
        .iter()
        .filter(|r| r.id != r.name && meant(&r.name) == Some(&r.path))
        .collect();
    if moving.is_empty() {
        return Ok(done);
    }
    let named = builds_by(cx, "settings.builds", Value::Null).unwrap_or_default();
    for build in moving {
        if prefs.runtime.as_ref() == Some(&build.name) {
            cx.call("runtimes.set-default", json!({ "name": build.id }))
                .map_err(|e| e.to_string())?;
            done.default = true;
        }
        if named.contains_key(&build.name) {
            let moved = cx
                .call(
                    "settings.move-build",
                    json!({ "from": [build.name], "to": build.id }),
                )
                .map_err(|e| e.to_string())?;
            done.games
                .extend(serde_json::from_value::<Vec<String>>(moved).unwrap_or_default());
        }
    }
    if done != Steadied::default() {
        cx.emit(Event::new("runtimes.changed", json!({ "steadied": done })));
    }
    Ok(done)
}
