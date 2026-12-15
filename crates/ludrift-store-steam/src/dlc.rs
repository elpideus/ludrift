//! A game's DLC in Steam (`game.dlc`).
//!
//! Which there are: the store page's list (`appdetails`' `dlc`) and Steam's app info
//! (`extended/listofdlc`: Ludrift's own Steam's app cache when it has met the game, else
//! steamcmd.net's copy). The two differ: the page lists what's on sale, the app info everything,
//! also what the game includes for free and what was withdrawn. Names, pictures, prices and release
//! come from `IStoreBrowseService/GetItems`, as in the shop window; only app ids and the country go
//! out. Kept a day in `~/.cache/ludrift/steam/storefront/dlc-<id>.json`; offline, the older copy,
//! else the names Ludrift's Steam knows.
//!
//! What the store no longer sells (unlisted, hidden or gone) is left out, unless the account has
//! it.
//!
//! Whether the account has one: Ludrift's own Steam's package cache
//! (`ludrift_steam::licensed_apps`): its own licenses and what its family shares. Whether it's
//! installed: the game's manifest (the depots of its DLC, the DLC turned off) and the game's app
//! info (which DLC have files of their own; one without only unlocks what the game has). That
//! Steam's files are only read; it isn't started.

use crate::details::{self, get_json};
use crate::storefront::{self, HIDDEN};
use ludrift_core::Dlc;
use ludrift_steam::{AppInfo, ManifestDlc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Apps asked for in one request.
const BATCH: usize = 100;
/// Steam's types: DLC, and a soundtrack.
const DLC: u64 = 4;
const MUSIC: u64 = 11;

/// A DLC as the store shows it: what the cache keeps.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Shown {
    id: u64,
    name: String,
    picture: Option<String>,
    price: Option<f64>,
    regular: Option<f64>,
    discount: u8,
    currency: Option<String>,
    free: bool,
    coming_soon: bool,
    release: Option<String>,
    /// When it came out (Unix seconds), for the order.
    released: Option<i64>,
    soundtrack: bool,
    /// The store sells it: shown, listed, not hidden.
    listed: bool,
    /// Its store page; None when the store doesn't know it.
    url: Option<String>,
}

/// What Ludrift's Steam tells about the account and the game.
#[derive(Default)]
pub(crate) struct Local {
    /// The apps the account has. None: no account signed in, or its packages can't be read.
    owned: Option<HashSet<u64>>,
    /// The game's manifest. None: not installed.
    manifest: Option<ManifestDlc>,
    /// The game's app info, when that Steam has met it.
    game: Option<AppInfo>,
}

impl Local {
    fn read(root: &Path, id: u64) -> Local {
        let signed_in = ludrift_steam::active_user(root).is_some();
        Local {
            owned: signed_in
                .then(|| ludrift_steam::licensed_apps(root).ok())
                .flatten(),
            manifest: ludrift_steam::manifest_dlc(root, id),
            game: ludrift_steam::app_info(root, id),
        }
    }

    fn owns(&self, id: u64) -> Option<bool> {
        self.owned.as_ref().map(|o| o.contains(&id))
    }
}

/// The DLC of the Steam game `app`: `root` is Ludrift's Steam, `store` the shop window's cache,
/// `pages` the store pages' cache.
pub fn dlc(app: &str, root: &Path, store: &Path, pages: &Path) -> Result<Vec<Dlc>, String> {
    let id: u64 = app
        .trim()
        .parse()
        .map_err(|_| format!("“{app}” isn't a Steam app id"))?;
    let local = Local::read(root, id);
    let fetched = kept(&store.join(format!("dlc-{id}.json")), DAY, || {
        from_store(id, local.game.as_ref(), store, pages)
    });
    let (shown, offline) = match fetched {
        Ok(shown) => (shown, false),
        Err(_) if local.game.as_ref().is_some_and(|g| !g.dlc.is_empty()) => (Vec::new(), true),
        Err(e) => return Err(e),
    };
    // what the store gave no name, and the app info's DLC it gave nothing for: the app cache names
    let missing: Vec<u64> = local
        .game
        .iter()
        .flat_map(|g| g.dlc.iter().copied())
        .filter(|i| !shown.iter().any(|s| s.id == *i))
        .collect();
    let unnamed: Vec<u64> = shown
        .iter()
        .filter(|s| s.name.is_empty())
        .map(|s| s.id)
        .chain(missing.iter().copied())
        .collect();
    let names = if unnamed.is_empty() {
        BTreeMap::new()
    } else {
        ludrift_steam::apps_info(root, &unnamed)
    };
    Ok(listed(shown, &missing, &names, offline, &local))
}

/// The list as `game.dlc` gives it, from the store's DLC and the app cache's names: what's sold or
/// owned, in the store's order, marked. Offline, every DLC the app cache knows counts as sold.
fn listed(
    shown: Vec<Shown>,
    missing: &[u64],
    names: &BTreeMap<u64, AppInfo>,
    offline: bool,
    local: &Local,
) -> Vec<Dlc> {
    let mut list = shown;
    for s in list.iter_mut().filter(|s| s.name.is_empty()) {
        if let Some(info) = names.get(&s.id) {
            s.name = info.name.clone();
            s.soundtrack = info.kind == "music";
        }
    }
    for id in missing {
        if let Some(info) = names
            .get(id)
            .filter(|i| i.kind == "dlc" || i.kind == "music")
        {
            list.push(Shown {
                id: *id,
                name: info.name.clone(),
                soundtrack: info.kind == "music",
                listed: offline,
                url: offline.then(|| format!("https://store.steampowered.com/app/{id}/")),
                ..Default::default()
            });
        }
    }
    list.retain(|s| !s.name.is_empty() && (s.listed || local.owns(s.id) == Some(true)));
    order(&mut list);
    list.into_iter().map(|s| marked(s, local)).collect()
}

/// The store's order: DLC before soundtracks; what's coming first, then the newest; then by name.
fn order(list: &mut [Shown]) {
    list.sort_by(|a, b| {
        a.soundtrack
            .cmp(&b.soundtrack)
            .then(b.coming_soon.cmp(&a.coming_soon))
            .then(b.released.cmp(&a.released))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// A DLC as `game.dlc` gives it: the store's data, owned and installed as Ludrift's Steam tells.
fn marked(s: Shown, local: &Local) -> Dlc {
    let owned = local.owns(s.id);
    Dlc {
        store: "steam".into(),
        id: s.id.to_string(),
        installed: installed(s.id, owned, local),
        owned,
        name: s.name,
        picture: s.picture,
        price: s.price,
        regular: s.regular,
        discount: s.discount,
        currency: s.currency,
        free: s.free,
        coming_soon: s.coming_soon,
        release: s.release,
        soundtrack: s.soundtrack,
        url: s.url,
    }
}

/// Whether a DLC is on this PC: the account has it, the game is installed, the DLC isn't turned
/// off, and its depots are installed (or it has none: it only unlocks what the game has).
fn installed(dlc: u64, owned: Option<bool>, local: &Local) -> Option<bool> {
    match owned {
        None => return None,
        Some(false) => return Some(false),
        Some(true) => {}
    }
    let Some(manifest) = &local.manifest else {
        return Some(false);
    };
    if manifest.disabled.contains(&dlc) {
        return Some(false);
    }
    let depots: Vec<u64> = local
        .game
        .iter()
        .flat_map(|g| g.dlc_depots.iter())
        .filter(|(_, d)| *d == dlc)
        .map(|(depot, _)| *depot)
        .collect();
    let there = manifest
        .depots
        .iter()
        .any(|(depot, d)| *d == Some(dlc) || depots.contains(depot));
    if there {
        return Some(true);
    }
    // files of its own, not installed; or none at all. Without the game's app info: can't tell.
    local.game.as_ref().map(|_| depots.is_empty())
}

/// The DLC the store shows, in no order: its page's list and the app info's, asked of GetItems.
fn from_store(
    id: u64,
    game: Option<&AppInfo>,
    store: &Path,
    pages: &Path,
) -> Result<Vec<Shown>, String> {
    let app = id.to_string();
    let page = details::dlc_ids(&app, pages);
    let info = match game {
        Some(g) => Some(g.dlc.clone()),
        None => details::web_dlc_ids(&app, pages),
    };
    let mut ids: Vec<u64> = match (page, info) {
        (Err(e), None) => return Err(e),
        (page, info) => page
            .into_iter()
            .flatten()
            .chain(info.into_iter().flatten())
            .collect(),
    };
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let region = storefront::region(store)?;
    let mut list = Vec::new();
    for batch in ids.chunks(BATCH) {
        let input = json!({
            "ids": batch.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": storefront::context(&region),
            "data_request": { "include_assets": true, "include_release": true },
        });
        let answer = get_json(&storefront::service_url(
            "IStoreBrowseService/GetItems",
            &input,
        ))?;
        list.extend(shown_in(&answer, region.currency.as_deref()));
    }
    Ok(list)
}

/// The DLC of a GetItems answer. What the store doesn't know comes without an id and is left out.
pub(crate) fn shown_in(v: &Value, currency: Option<&str>) -> Vec<Shown> {
    v["response"]["store_items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["appid"]
                .as_u64()
                .or_else(|| i["id"].as_u64())
                .filter(|id| *id > 0)?;
            let known = i["success"].as_u64() == Some(1);
            let kind = i["type"].as_u64();
            let hidden = i["content_descriptorids"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|d| d.as_u64().is_some_and(|d| HIDDEN.contains(&d)));
            let listed = known
                && i["visible"].as_bool() != Some(false)
                && i["unlisted"].as_bool() != Some(true)
                && matches!(kind, Some(DLC | MUSIC))
                && !hidden;
            let cost = storefront::cost(i);
            let release = &i["release"];
            let url = match i["store_url_path"].as_str() {
                Some(path) if !path.is_empty() && !path.contains("..") => {
                    format!("https://store.steampowered.com/{path}")
                }
                _ => format!("https://store.steampowered.com/app/{id}/"),
            };
            Some(Shown {
                id,
                name: i["name"].as_str().unwrap_or("").trim().to_string(),
                picture: storefront::picture(i, "header")
                    .or_else(|| storefront::picture(i, "main_capsule")),
                price: cost.price,
                regular: cost.regular,
                discount: cost.discount,
                currency: currency
                    .filter(|_| cost.price.is_some())
                    .map(str::to_string),
                free: cost.free,
                coming_soon: release["is_coming_soon"].as_bool().unwrap_or(false)
                    || i["is_coming_soon"].as_bool().unwrap_or(false),
                release: storefront::release(release),
                released: release["steam_release_date"].as_i64().filter(|d| *d > 0),
                soundtrack: kind == Some(MUSIC),
                listed,
                url: known.then_some(url),
            })
        })
        .collect()
}

/// An answer kept in `file` for `fresh_for`. When a new one can't be had, the older one is used.
fn kept<T: Serialize + DeserializeOwned>(
    file: &Path,
    fresh_for: Duration,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let old: Option<T> = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for);
    let old = match old {
        Some(answer) if fresh => return Ok(answer),
        other => other,
    };
    match make() {
        Ok(answer) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(text) = serde_json::to_string(&answer) {
                let _ = std::fs::write(file, text);
            }
            Ok(answer)
        }
        Err(e) => old.ok_or(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Shown> {
        let v: Value =
            serde_json::from_str(include_str!("../samples/storefront/dlc-items.json")).unwrap();
        shown_in(&v, Some("EUR"))
    }

    fn find(list: &[Shown], id: u64) -> &Shown {
        list.iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn the_stores_answer_tells_what_it_sells() {
        let list = sample();
        // the item the store doesn't know (success 15, app id 0) is left out
        assert_eq!(list.len(), 6);
        let hos = find(&list, 378649);
        assert_eq!(hos.name, "The Witcher 3: Wild Hunt - Hearts of Stone");
        assert!(!hos.listed, "unlisted: sold only in the Complete Edition");
        assert_eq!(hos.release.as_deref(), Some("12 Oct, 2015"));
        assert!(hos.picture.as_deref().is_some_and(|p| p.ends_with(
            "/steam/apps/378649/48e242724931e89a71474b9f5ca080243e3ac772/header.jpg?t=1787687969"
        )));
        assert_eq!(
            hos.url.as_deref(),
            Some(
                "https://store.steampowered.com/app/378649/The_Witcher_3_Wild_Hunt_Hearts_of_Stone"
            )
        );
        let ost = find(&list, 1229320);
        assert!(ost.listed && ost.soundtrack);
        assert_eq!(
            (ost.price, ost.currency.as_deref()),
            (Some(9.99), Some("EUR"))
        );
        let coming = find(&list, 5006530);
        assert!(coming.coming_soon && coming.listed);
        assert_eq!(coming.release.as_deref(), Some("Coming soon"));
        assert_eq!((coming.price, coming.currency.as_deref()), (None, None));
        let toolkit = find(&list, 2956320);
        assert!(toolkit.free && toolkit.price.is_none());
        let pack = find(&list, 346791);
        assert_eq!(
            (pack.price, pack.regular, pack.discount),
            (Some(9.0), Some(12.0), 25)
        );
        assert!(
            !find(&list, 999990).listed,
            "adult-only content stays hidden"
        );
    }

    fn game(dlc: &[u64], depots: &[(u64, u64)]) -> AppInfo {
        AppInfo {
            name: "The Witcher 3: Wild Hunt".into(),
            kind: "game".into(),
            dlc: dlc.to_vec(),
            dlc_depots: depots.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn whats_sold_or_owned_is_listed_owned_marked() {
        let local = Local {
            owned: Some(HashSet::from([292030, 378649])),
            manifest: None,
            game: Some(game(&[378649, 1229320, 5006530, 77], &[])),
        };
        // 77: unknown to the store, withdrawn; the app cache names it
        let names = BTreeMap::from([(
            77,
            AppInfo {
                name: "Old DLC".into(),
                kind: "dlc".into(),
                ..Default::default()
            },
        )]);
        let list = listed(sample(), &[77], &names, false, &local);
        let ids: Vec<&str> = list.iter().map(|d| d.id.as_str()).collect();
        // DLC first: coming, then newest; soundtracks last. The unlisted one is owned: it stays.
        assert_eq!(ids, ["5006530", "2956320", "378649", "346791", "1229320"]);
        let hos = &list[2];
        assert_eq!((hos.owned, hos.installed), (Some(true), Some(false)));
        assert_eq!(list[0].owned, Some(false));
        assert!(list.iter().all(|d| d.store == "steam"));
        // the withdrawn DLC the account has is named from the app cache
        let mut local = local;
        local.owned.as_mut().unwrap().insert(77);
        let list = listed(sample(), &[77], &names, false, &local);
        let old = list.iter().find(|d| d.id == "77").unwrap();
        assert_eq!((old.name.as_str(), old.url.as_deref()), ("Old DLC", None));
        // no account: can't tell, and only what's sold
        let none = Local {
            owned: None,
            ..Default::default()
        };
        let list = listed(sample(), &[], &BTreeMap::new(), false, &none);
        assert_eq!(list.len(), 4);
        assert!(
            list.iter()
                .all(|d| d.owned.is_none() && d.installed.is_none())
        );
    }

    #[test]
    fn installed_needs_the_game_its_depots_and_no_switch_off() {
        let manifest = |depots: &[(u64, Option<u64>)], disabled: &[u64]| ManifestDlc {
            depots: depots.to_vec(),
            disabled: disabled.to_vec(),
        };
        let local = |manifest: Option<ManifestDlc>, game: Option<AppInfo>| Local {
            owned: Some(HashSet::from([1, 2, 3])),
            manifest,
            game,
        };
        // DLC 1 has depot 11 (the manifest says), 2 has depot 21 (only the app info says), 3 none
        let info = game(&[1, 2, 3], &[(11, 1), (21, 2)]);
        let there = local(
            Some(manifest(&[(10, None), (11, Some(1)), (21, None)], &[])),
            Some(info.clone()),
        );
        assert_eq!(installed(1, Some(true), &there), Some(true));
        assert_eq!(installed(2, Some(true), &there), Some(true));
        assert_eq!(
            installed(3, Some(true), &there),
            Some(true),
            "nothing to download"
        );
        assert_eq!(installed(4, Some(false), &there), Some(false));
        assert_eq!(installed(4, None, &there), None);
        let partly = local(Some(manifest(&[(10, None)], &[3])), Some(info.clone()));
        assert_eq!(installed(1, Some(true), &partly), Some(false));
        assert_eq!(installed(3, Some(true), &partly), Some(false), "turned off");
        let game_gone = local(None, Some(info));
        assert_eq!(installed(3, Some(true), &game_gone), Some(false));
        // without the game's app info: a depot the manifest names, else can't tell
        let unknown = local(Some(manifest(&[(11, Some(1))], &[])), None);
        assert_eq!(installed(1, Some(true), &unknown), Some(true));
        assert_eq!(installed(3, Some(true), &unknown), None);
    }

    #[test]
    fn a_fresh_cache_is_used_and_offline_the_app_cache_names() {
        let d = tempfile::tempdir().unwrap();
        let (root, store, pages) = (
            d.path().join("steam"),
            d.path().join("s"),
            d.path().join("p"),
        );
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(
            store.join("dlc-292030.json"),
            serde_json::to_string(&sample()).unwrap(),
        )
        .unwrap();
        // no Steam there: nothing owned or installed can be told
        let list = dlc("292030", &root, &store, &pages).unwrap();
        assert_eq!(list.len(), 4);
        assert!(list.iter().all(|d| d.owned.is_none()));
        assert!(dlc("not an id", &root, &store, &pages).is_err());
        // offline with nothing kept: the DLC Ludrift's Steam knows, named by its app cache
        let offline = Local {
            game: Some(game(&[5], &[])),
            ..Default::default()
        };
        let names = BTreeMap::from([(
            5,
            AppInfo {
                name: "Known DLC".into(),
                kind: "dlc".into(),
                ..Default::default()
            },
        )]);
        let list = listed(Vec::new(), &[5], &names, true, &offline);
        assert_eq!(list.len(), 1);
        assert_eq!(
            list[0].url.as_deref(),
            Some("https://store.steampowered.com/app/5/")
        );
    }
}
