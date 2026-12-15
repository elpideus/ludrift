//! Store comparison: what a game costs in every store (SPEC §15).
//!
//! - **AllKeyShop** first: official stores and key resellers in one list, in euros, with each offer's
//!   edition, region and coupon.
//! - **CheapShark** when AllKeyShop has no page for the game or doesn't answer: official stores only,
//!   in dollars.
//! - **IsThereAnyDeal** comes when a key can be set (docs/QUESTIONS.md, question 7).
//!
//! `prices.history` is the price over time: AllKeyShop's own history, CheapShark's lowest price
//! when AllKeyShop has no page (`history.rs`).
//!
//! An answer is kept for 12 hours. When the network fails, an older answer is used. Every request
//! carries Ludrift's neutral User-Agent and nothing about the user.

mod allkeyshop;
mod cheapshark;
mod history;
mod sellers;

use ludrift_core::{ActionError, Context, Module, ModuleInfo, Prices, Registrar, Safety, action};
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub use allkeyshop::slug;
pub use history::history;

/// Sent with every request: names the program, nothing about the user.
pub const USER_AGENT: &str = "Ludrift/0.1 (Linux game launcher)";
const FRESH_FOR: Duration = Duration::from_secs(12 * 60 * 60);
pub(crate) const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Fetches a page: `Ok(None)` when it doesn't exist (404), `Err` when the site doesn't answer.
pub(crate) type Get<'a> = dyn Fn(&str) -> Result<Option<String>, String> + 'a;

/// What `title` costs in every store. `steam_id` finds it more surely (CheapShark) and links the
/// Steam offer to its store page. `cache_dir` keeps answers.
pub fn compare(title: &str, steam_id: Option<&str>, cache_dir: &Path) -> Result<Prices, String> {
    compare_with(title, steam_id, cache_dir, &fetch)
}

fn compare_with(
    title: &str,
    steam_id: Option<&str>,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Prices, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("No game name given.".to_string());
    }
    let key = match steam_id {
        Some(id) => format!("{}-{id}", slug(title)),
        None => slug(title),
    };
    // v2: offers with their seller's site, edition and region
    let file = cache_dir.join(format!("{key}.v2.json"));
    let cached: Option<Prices> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let (true, Some(p)) = (is_fresh(&file, FRESH_FOR), &cached) {
        return Ok(p.clone());
    }
    match look_up(title, steam_id, cache_dir, get) {
        Ok(p) => {
            let _ = std::fs::create_dir_all(cache_dir);
            if let Ok(text) = serde_json::to_string(&p) {
                let _ = std::fs::write(&file, text);
            }
            Ok(p)
        }
        Err(e) => cached.ok_or(e),
    }
}

/// AllKeyShop, then CheapShark. Nobody selling it is an empty list; both sites failing is an error.
fn look_up(
    title: &str,
    steam_id: Option<&str>,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Prices, String> {
    let mut errors = Vec::new();
    match allkeyshop::find(title, steam_id, get) {
        Ok(Some(p)) if !p.offers.is_empty() => return Ok(p),
        Ok(_) => {}
        Err(e) => errors.push(e),
    }
    match cheapshark::find(title, steam_id, get, cache_dir) {
        Ok(Some(p)) if !p.offers.is_empty() => return Ok(p),
        Ok(_) => {}
        Err(e) => errors.push(e),
    }
    if errors.len() == 2 {
        return Err(errors.join(" "));
    }
    Ok(Prices {
        title: title.to_string(),
        ..Default::default()
    })
}

/// A page kept in `file` for `fresh_for`; an older copy when the site doesn't answer.
pub(crate) fn cached(
    url: &str,
    file: &Path,
    fresh_for: Duration,
    get: &Get<'_>,
) -> Result<String, String> {
    let old = std::fs::read_to_string(file).ok();
    if let (true, Some(text)) = (is_fresh(file, fresh_for), &old) {
        return Ok(text.clone());
    }
    match get(url) {
        Ok(Some(text)) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, &text);
            Ok(text)
        }
        Ok(None) => old.ok_or_else(|| format!("{url}: not found")),
        Err(e) => old.ok_or(e),
    }
}

fn is_fresh(file: &Path, fresh_for: Duration) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for)
}

fn fetch(url: &str) -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let host = url.split('/').nth(2).unwrap_or(url);
    match agent.get(url).call() {
        Ok(mut r) => r
            .body_mut()
            .with_config()
            // a long-sold game's price history is a few megabytes
            .limit(32 * 1024 * 1024)
            .read_to_string()
            .map(Some)
            .map_err(|e| format!("{host}: unreadable answer: {e}.")),
        Err(ureq::Error::StatusCode(404 | 410)) => Ok(None),
        Err(e) => Err(format!("{host} didn't answer: {e}.")),
    }
}

fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("prices")
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CompareInput {
    /// A game in the library (`#12` or its name), a store id (`steam:46500`), or any game's name.
    game: String,
}

/// A library game or a store's id (steam:46500): its name and Steam app id; anything else is taken
/// as a name.
fn title_and_steam_id(cx: &Context, game: &str) -> (String, Option<String>) {
    match cx.call("game.copies", serde_json::json!({ "game": game })) {
        Ok(info) => (
            info["name"].as_str().unwrap_or(game).to_string(),
            info["copies"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| c[0] == "steam")
                .and_then(|c| c[1].as_str())
                .map(str::to_string),
        ),
        Err(_) => (game.to_string(), None),
    }
}

pub struct PricesModule;

impl Module for PricesModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "prices",
            name: "Store comparison",
            summary: "What a game costs in every store, official stores and key resellers, cheapest first, and its price over time.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "prices.compare",
            "Compares what a game costs in every store, official stores and key resellers, cheapest first (uses the network).",
            Safety::Reads,
            |cx, i: CompareInput| {
                let (title, steam_id) = title_and_steam_id(cx, &i.game);
                compare(&title, steam_id.as_deref(), &cache_dir()).map_err(ActionError::failed)
            },
        ));
        r.action(action(
            "prices.history",
            "Shows a game's price over time: the cheapest official store and the cheapest key shop of each day, and the lowest ever (uses the network).",
            Safety::Reads,
            |cx, i: CompareInput| {
                let (title, steam_id) = title_and_steam_id(cx, &i.game);
                history(&title, steam_id.as_deref(), &cache_dir()).map_err(ActionError::failed)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const AKS: &str = r#"<script type="application/ld+json">{"@type":"Product","name":"Example Quest",
        "offers":{"priceCurrency":"EUR","offers":[{"price":"1.50","seller":{"name":"Shop"}}]}}</script>"#;

    #[test]
    fn allkeyshop_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(url.contains("allkeyshop").then(|| AKS.to_string()))
        };
        let p = compare_with("Example Quest", None, dir.path(), &get).unwrap();
        assert_eq!(p.source, "AllKeyShop");
        assert_eq!(p.offers[0].price, 1.50);
    }

    #[test]
    fn cheapshark_when_allkeyshop_has_no_page() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(match url {
                u if u.contains("allkeyshop") => None,
                u if u.ends_with("steamAppID=4242") => {
                    Some(r#"[{"gameID":"280","external":"Example Quest"}]"#.into())
                }
                u if u.ends_with("games?id=280") => Some(
                    r#"{"info":{"title":"Example Quest"},"deals":[{"storeID":"1","dealID":"x","price":"3.00","retailPrice":"9.00"}]}"#
                        .into(),
                ),
                u if u.ends_with("/stores") => {
                    Some(r#"[{"storeID":"1","storeName":"Steam"}]"#.into())
                }
                _ => None,
            })
        };
        let p = compare_with("Example Quest", Some("4242"), dir.path(), &get).unwrap();
        assert_eq!(p.source, "CheapShark");
        assert_eq!(p.offers[0].seller, "Steam");
        assert_eq!(p.offers[0].regular, Some(9.00));
    }

    #[test]
    fn answers_are_kept_and_used_when_offline() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Cell::new(0);
        let online = |url: &str| -> Result<Option<String>, String> {
            calls.set(calls.get() + 1);
            Ok(url.contains("allkeyshop").then(|| AKS.to_string()))
        };
        compare_with("Example Quest", None, dir.path(), &online).unwrap();
        let after_first = calls.get();
        // fresh: no new request
        compare_with("Example Quest", None, dir.path(), &online).unwrap();
        assert_eq!(calls.get(), after_first);
        // stale and offline: the old answer
        let file = dir.path().join("example-quest.v2.json");
        let old = SystemTime::now() - Duration::from_secs(13 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline".into()) };
        let p = compare_with("Example Quest", None, dir.path(), &offline).unwrap();
        assert_eq!(p.offers.len(), 1);
    }

    #[test]
    fn nobody_selling_it_is_an_empty_list_and_both_failing_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let nothing = |_: &str| -> Result<Option<String>, String> { Ok(None) };
        let p = compare_with("Unknown Game", None, dir.path(), &nothing).unwrap();
        assert!(p.offers.is_empty());
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline.".into()) };
        assert!(compare_with("Other Game", None, dir.path(), &offline).is_err());
    }
}
