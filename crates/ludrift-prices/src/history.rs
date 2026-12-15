//! A game's price over time (`prices.history`).
//!
//! - **AllKeyShop** first: the cheapest official store and the cheapest key shop of each day, in
//!   euros, as its game page's chart has them (years back).
//! - **CheapShark** when AllKeyShop has no page for the game: only the lowest price it has seen in
//!   an official store, in dollars.
//!
//! IsThereAnyDeal needs a key and SteamDB refuses automated readers, so neither is asked.
//!
//! An answer is kept for 12 hours. When the network fails, an older answer is used.

use crate::{FRESH_FOR, Get, allkeyshop, cheapshark, is_fresh, slug};
use ludrift_core::PriceHistory;
use std::path::Path;

/// What `title` has cost over time. `steam_id` finds it more surely (CheapShark).
pub fn history(
    title: &str,
    steam_id: Option<&str>,
    cache_dir: &Path,
) -> Result<PriceHistory, String> {
    history_with(title, steam_id, cache_dir, &crate::fetch)
}

pub(crate) fn history_with(
    title: &str,
    steam_id: Option<&str>,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<PriceHistory, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("No game name given.".to_string());
    }
    let key = match steam_id {
        Some(id) => format!("{}-{id}", slug(title)),
        None => slug(title),
    };
    let file = cache_dir.join(format!("{key}.history.json"));
    let cached: Option<PriceHistory> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let cached = match cached {
        Some(h) if is_fresh(&file, FRESH_FOR) => return Ok(h),
        other => other,
    };
    match look_up(title, steam_id, get) {
        Ok(h) => {
            let _ = std::fs::create_dir_all(cache_dir);
            if let Ok(text) = serde_json::to_string(&h) {
                let _ = std::fs::write(&file, text);
            }
            Ok(h)
        }
        Err(e) => cached.ok_or(e),
    }
}

/// AllKeyShop, then CheapShark. Neither knowing the game is an empty history; both failing is an
/// error.
fn look_up(title: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<PriceHistory, String> {
    let mut errors = Vec::new();
    match allkeyshop::history(title, steam_id, get) {
        Ok(Some(h)) if !h.points.is_empty() => return Ok(h),
        Ok(_) => {}
        Err(e) => errors.push(e),
    }
    match cheapshark::lowest_ever(title, steam_id, get) {
        Ok(Some(h)) => return Ok(h),
        Ok(None) => {}
        Err(e) => errors.push(e),
    }
    if errors.len() == 2 {
        return Err(errors.join(" "));
    }
    Ok(PriceHistory::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::cell::Cell;

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    const DAY: i64 = 86_400;
    /// 2026-12-15, as days since 1970.
    const DEC_15: i64 = 20_802;

    #[test]
    fn allkeyshop_history_is_two_step_lines() {
        // AllKeyShop's history of Cyberpunk 2077 in December 2026, trimmed
        let data: Value = serde_json::from_str(&fixture("allkeyshop-history-10539.json")).unwrap();
        let h = allkeyshop::parse_history(&data, "https://aks/page");
        assert_eq!(h.source, "AllKeyShop");
        assert_eq!(h.currency, "EUR");
        assert_eq!(h.url.as_deref(), Some("https://aks/page"));
        assert!(h.points.windows(2).all(|w| w[0].at <= w[1].at));
        assert!(h.points.iter().all(|p| p.at % DAY == 0));
        let official: Vec<(i64, f64, Option<&str>)> = h
            .points
            .iter()
            .filter(|p| p.official)
            .map(|p| (p.at / DAY, p.price, p.shop.as_deref()))
            .collect();
        // Humble's prices over its first years (a span each), then Steam's sale, then its full price
        // today
        assert_eq!(
            official.first(),
            Some(&(DEC_15 - 1522, 49.99, Some("Humble Store")))
        );
        assert_eq!(
            &official[official.len() - 2..],
            [
                (DEC_15 - 7, 17.99, Some("Steam")),
                (DEC_15, 59.99, Some("Steam"))
            ]
        );
        // a key shop line too, starting earlier
        let first = &h.points[0];
        assert!(!first.official);
        assert_eq!(first.shop.as_deref(), Some("Kinguin"));
        // the lowest: Kinguin's 12.74 of 9 December; officially Steam's 17.99 from 8 December
        let low = h.lowest_ever.unwrap();
        assert_eq!(
            (low.at / DAY, low.price, low.shop.as_deref(), low.official),
            (DEC_15 - 6, 12.74, Some("Kinguin"), false)
        );
        let low = h.lowest_official.unwrap();
        assert_eq!(
            (low.at / DAY, low.price, low.shop.as_deref()),
            (DEC_15 - 7, 17.99, Some("Steam"))
        );
    }

    #[test]
    fn other_editions_are_left_out_when_there_is_a_standard_one() {
        let data = serde_json::json!({
            "officialMerchants": "1",
            "editions": {"1": {"id": "1", "name": "Standard Edition"}, "21": {"id": "21", "name": "Ultimate Edition"}},
            "merchants": {"47": {"id": "47", "name": "Kinguin"}},
            "history": [
                {"merchant_id": 47, "edition": "1", "min_discount_price": 20.0,
                 "start": "2026-12-13 01:00:00", "end": "2026-12-13 23:00:00"},
                {"merchant_id": 47, "edition": "21", "min_discount_price": 10.0,
                 "start": "2026-12-13 01:00:00", "end": "2026-12-13 23:00:00"},
                {"merchant_id": 47, "edition": "1", "min_discount_price": 0.01,
                 "start": "2026-12-13 01:00:00", "end": "2026-12-13 23:00:00"},
                null
            ]
        });
        let h = allkeyshop::parse_history(&data, "");
        let prices: Vec<f64> = h.points.iter().map(|p| p.price).collect();
        assert_eq!(prices, [20.0]);
        assert_eq!(h.points[0].at / DAY, DEC_15 - 2);
        // no standard edition: every edition counts
        let mut other = data.clone();
        other["editions"] = serde_json::json!({"21": {"id": "21", "name": "Ultimate Edition"}});
        other["history"][0]["edition"] = "8".into();
        other["history"][2]["edition"] = "8".into();
        let h = allkeyshop::parse_history(&other, "");
        assert_eq!(h.points[0].price, 10.0);
    }

    #[test]
    fn product_id_from_the_page() {
        let html = include_str!("../tests/fixtures/allkeyshop-baldurs-gate-3.html");
        // the trimmed page has no script of its own: its schema.org sku
        assert_eq!(allkeyshop::product_id(html).as_deref(), Some("29331"));
        let own = r#"<script>window.__aksConfig = {"siteId":4,"productId":"10539","productType":"game"};</script>"#;
        assert_eq!(allkeyshop::product_id(own).as_deref(), Some("10539"));
        assert_eq!(allkeyshop::product_id("<html></html>"), None);
    }

    #[test]
    fn cheapshark_gives_the_lowest_ever() {
        let data: Value = serde_json::from_str(&fixture("cheapshark-game-225369.json")).unwrap();
        let h = cheapshark::parse_lowest(&data).unwrap();
        assert_eq!(h.source, "CheapShark");
        assert_eq!(h.currency, "USD");
        assert!(h.points.is_empty());
        let low = h.lowest_ever.unwrap();
        assert_eq!((low.price, low.at), (19.99, 1_639_440_000));
        assert!(low.official);
    }

    fn online(asked: &Cell<u32>) -> impl Fn(&str) -> Result<Option<String>, String> + '_ {
        move |url: &str| {
            asked.set(asked.get() + 1);
            Ok(match url {
                "https://www.allkeyshop.com/blog/buy-baldurs-gate-3-cd-key-compare-prices/" => {
                    Some(include_str!("../tests/fixtures/allkeyshop-baldurs-gate-3.html").into())
                }
                u if u.starts_with("https://www.allkeyshop.com/api/price_history_api.php?normalised_name=29331&currency=EUR&") => {
                    Some(fixture("allkeyshop-history-10539.json"))
                }
                u if u.contains("cheapshark") => panic!("AllKeyShop has it: {u}"),
                _ => None,
            })
        }
    }

    #[test]
    fn allkeyshop_first_kept_and_used_offline() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Cell::new(0);
        let h = history_with(
            "Baldur's Gate 3",
            Some("1086940"),
            dir.path(),
            &online(&asked),
        )
        .unwrap();
        assert_eq!(h.source, "AllKeyShop");
        assert_eq!(asked.get(), 2);
        assert_eq!(
            h.url.as_deref(),
            Some("https://www.allkeyshop.com/blog/buy-baldurs-gate-3-cd-key-compare-prices/")
        );
        // fresh: not asked again
        history_with(
            "Baldur's Gate 3",
            Some("1086940"),
            dir.path(),
            &online(&asked),
        )
        .unwrap();
        assert_eq!(asked.get(), 2);
        // stale and offline: the old answer
        let file = dir.path().join("baldurs-gate-3-1086940.history.json");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(13 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline".into()) };
        let again = history_with("Baldur's Gate 3", Some("1086940"), dir.path(), &offline);
        assert_eq!(again.unwrap(), h);
        assert!(history_with("Other Game", None, dir.path(), &offline).is_err());
    }

    #[test]
    fn cheapshark_when_allkeyshop_has_no_page() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(match url {
                u if u.ends_with("games?steamAppID=1062090") => {
                    Some(r#"[{"gameID":"225369","external":"Timberborn"}]"#.into())
                }
                u if u.ends_with("games?id=225369") => Some(fixture("cheapshark-game-225369.json")),
                _ => None,
            })
        };
        let h = history_with("Timberborn", Some("1062090"), dir.path(), &get).unwrap();
        assert_eq!(h.source, "CheapShark");
        assert_eq!(h.lowest_ever.unwrap().price, 19.99);
        // nobody knows it: an empty history
        let nothing = |_: &str| -> Result<Option<String>, String> { Ok(None) };
        let h = history_with("Unknown Game", None, dir.path(), &nothing).unwrap();
        assert!(h.points.is_empty() && h.source.is_empty());
    }
}
