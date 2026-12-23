//! What Steam's record of an installed app (`appmanifest_<app>.acf`) says about its build, and
//! writing another build into it. Steam reads these when it starts and writes them when it closes:
//! they're only written while it's closed.

use crate::Vdf;
use std::collections::BTreeMap;

/// The build Steam has of an app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub build: String,
    /// The branch it's on; empty: the public one.
    pub branch: String,
    pub depots: Vec<InstalledDepot>,
    /// Steam's state of it (`StateFlags`): 4 installed, 2 an update is wanted…
    pub flags: u64,
    /// When Steam last changed its files (Unix seconds).
    pub updated: u64,
}

/// One of an app's depots, as it's installed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstalledDepot {
    pub depot: u64,
    pub manifest: String,
    pub size: u64,
    /// The DLC it belongs to.
    pub dlc: Option<u64>,
}

impl Installed {
    /// Each depot's manifest.
    pub fn parts(&self) -> BTreeMap<u64, String> {
        self.depots
            .iter()
            .map(|d| (d.depot, d.manifest.clone()))
            .collect()
    }

    /// Steam means to update it: when it starts, or by itself.
    pub fn wants_update(&self) -> bool {
        // 2: an update is required, 256: it runs, 512: it's paused, 1024: it began
        self.flags & (2 | 256 | 512 | 1024) != 0
    }
}

/// Reads an `appmanifest_<app>.acf`. `None`: it isn't one.
pub fn installed_build(text: &str) -> Option<Installed> {
    let v = Vdf::parse(text);
    let app = v.get("AppState")?;
    let field = |v: &Vdf, k: &str| v.get(k).and_then(Vdf::str).unwrap_or("").to_string();
    let number = |v: &Vdf, k: &str| field(v, k).parse::<u64>().ok();
    let branch = app
        .path(&["UserConfig", "BetaKey"])
        .and_then(Vdf::str)
        .filter(|b| !b.eq_ignore_ascii_case("public"))
        .unwrap_or("");
    Some(Installed {
        build: field(app, "buildid"),
        branch: branch.to_string(),
        depots: app
            .get("InstalledDepots")
            .into_iter()
            .flat_map(Vdf::entries)
            .filter_map(|(id, d)| {
                Some(InstalledDepot {
                    depot: id.parse().ok()?,
                    manifest: field(d, "manifest"),
                    size: number(d, "size").unwrap_or(0),
                    dlc: number(d, "dlcappid"),
                })
            })
            .collect(),
        flags: number(app, "StateFlags").unwrap_or(0),
        updated: number(app, "LastUpdated").unwrap_or(0),
    })
}

/// How Steam is to take the build written into its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The newest, and it's to leave it alone.
    Held,
    /// The newest.
    Newest,
    /// One it still has to update.
    Behind,
}

/// The record with another build in it: its number, its branch, and the manifest and size of each
/// depot named (the others stay; one with no manifest goes).
pub fn with_build(
    text: &str,
    build: &str,
    branch: &str,
    depots: &BTreeMap<u64, (String, u64)>,
    told: Told,
) -> String {
    let mut v = Vdf::parse(text);
    let of = |id: &str| id.parse().ok().and_then(|n: u64| depots.get(&n));
    let installed = v.map_at(&["AppState", "InstalledDepots"]);
    installed.retain(|(id, _)| of(id).is_none_or(|(manifest, _)| !manifest.is_empty()));
    for (id, d) in installed.iter_mut() {
        let (Some((manifest, size)), Vdf::Map(fields)) = (of(id), d) else {
            continue;
        };
        set(fields, "manifest", manifest);
        if *size > 0 {
            set(fields, "size", &size.to_string());
        }
    }
    // what the user chose, and what's in place: two that differ are an update to Steam
    for of in ["UserConfig", "MountedConfig"] {
        if v.path(&["AppState", of]).is_none() {
            continue;
        }
        let config = v.map_at(&["AppState", of]);
        match branch {
            "" => config.retain(|(k, _)| !k.eq_ignore_ascii_case("BetaKey")),
            _ => set(config, "BetaKey", branch),
        }
    }
    let app = v.map_at(&["AppState"]);
    set(app, "buildid", build);
    let newest = told != Told::Behind;
    // 6: installed, and an update is wanted
    set(app, "StateFlags", if newest { "4" } else { "6" });
    set(app, "TargetBuildID", if newest { build } else { "0" });
    // 1: only when it's started. By default Steam updates what it can while it runs for another game
    let when = if told == Told::Held { "1" } else { "0" };
    set(app, "AutoUpdateBehavior", when);
    // nothing is under way, and no check of all its files is due
    for k in [
        "UpdateResult",
        "BytesToDownload",
        "BytesDownloaded",
        "BytesToStage",
        "BytesStaged",
        "ScheduledAutoUpdate",
    ] {
        if app.iter().any(|(key, _)| key.eq_ignore_ascii_case(k)) {
            set(app, k, "0");
        }
    }
    app.retain(|(k, _)| !k.eq_ignore_ascii_case("FullValidateAfterNextUpdate"));
    v.to_text()
}

/// Sets a value of a list, in its place when it's there.
fn set(map: &mut Vec<(String, Vdf)>, key: &str, value: &str) {
    let value = Vdf::Str(value.to_string());
    match map.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
        Some((_, v)) => *v = value,
        None => map.push((key.to_string(), value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record as Steam writes it.
    const RECORD: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"1001\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"A Game\"\n\t\"StateFlags\"\t\t\"6\"\n\t\"installdir\"\t\t\"A Game\"\n\t\"LastUpdated\"\t\t\"1700000000\"\n\t\"LastPlayed\"\t\t\"1700000500\"\n\t\"SizeOnDisk\"\t\t\"3000\"\n\t\"buildid\"\t\t\"8\"\n\t\"UpdateResult\"\t\t\"13\"\n\t\"BytesToDownload\"\t\t\"900\"\n\t\"BytesDownloaded\"\t\t\"20\"\n\t\"TargetBuildID\"\t\t\"9\"\n\t\"AutoUpdateBehavior\"\t\t\"0\"\n\t\"FullValidateAfterNextUpdate\"\t\t\"1\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"1002\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"111\"\n\t\t\t\"size\"\t\t\"2000\"\n\t\t}\n\t\t\"1003\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"333\"\n\t\t\t\"size\"\t\t\"1000\"\n\t\t\t\"dlcappid\"\t\t\"1010\"\n\t\t}\n\t}\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t\t\"BetaKey\"\t\t\"beta\"\n\t}\n}\n";

    #[test]
    fn the_build_of_an_installed_game() {
        let i = installed_build(RECORD).unwrap();
        assert_eq!((i.build.as_str(), i.branch.as_str()), ("8", "beta"));
        assert_eq!(i.updated, 1_700_000_000);
        assert!(i.wants_update());
        assert_eq!(i.depots.len(), 2);
        assert_eq!(i.depots[1].dlc, Some(1010));
        assert_eq!(i.parts()[&1002], "111");
        // on the public branch, however it's written
        let public = RECORD.replace("\"beta\"", "\"public\"");
        assert_eq!(installed_build(&public).unwrap().branch, "");
        assert_eq!(installed_build("nothing"), None);
    }

    #[test]
    fn a_held_game_is_the_newest_to_steam() {
        let newest = BTreeMap::from([(1002, ("112".to_string(), 2100)), (9999, ("1".into(), 1))]);
        let text = with_build(RECORD, "9", "beta", &newest, Told::Held);
        let i = installed_build(&text).unwrap();
        assert_eq!((i.build.as_str(), i.flags), ("9", 4));
        assert!(!i.wants_update());
        assert_eq!(
            (i.depots[0].manifest.as_str(), i.depots[0].size),
            ("112", 2100)
        );
        // what isn't named stays; a depot it doesn't have isn't added
        assert_eq!(i.depots[1].manifest, "333");
        assert_eq!(i.depots.len(), 2);
        assert_eq!(i.branch, "beta");
        for (k, v) in [
            ("TargetBuildID", "9"),
            ("AutoUpdateBehavior", "1"),
            ("BytesToDownload", "0"),
            ("UpdateResult", "0"),
            ("LastPlayed", "1700000500"),
        ] {
            assert!(text.contains(&format!("\t\"{k}\"\t\t\"{v}\"\n")), "{k}");
        }
        assert!(!text.contains("FullValidate"));
        // and back: Steam sees the build that is there, and updates it
        let old = BTreeMap::from([(1002, ("111".to_string(), 2000))]);
        let behind = with_build(&text, "8", "", &old, Told::Behind);
        let i = installed_build(&behind).unwrap();
        assert_eq!((i.build.as_str(), i.flags), ("8", 6));
        assert_eq!((i.parts()[&1002].as_str(), i.branch.as_str()), ("111", ""));
        assert!(!behind.contains("BetaKey") && behind.contains("\"AutoUpdateBehavior\"\t\t\"0\""));
        // a depot that isn't there any more goes: Steam fetches it again
        let gone = BTreeMap::from([(1003, (String::new(), 0))]);
        let i = with_build(RECORD, "9", "beta", &gone, Told::Newest);
        let i = installed_build(&i).unwrap();
        assert_eq!((i.depots.len(), i.flags), (1, 4));
    }
}
