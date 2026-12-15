//! CheapShark (cheapshark.com): official stores only, in dollars, with a link to each deal. Used when
//! AllKeyShop has no page for a game or doesn't answer. Free, no key; it asks for a real User-Agent.

use crate::allkeyshop::slug;
use crate::{Get, WEEK, cached, sellers};
use ludrift_core::{Offer, PriceHistory, PricePoint, Prices};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub const SOURCE: &str = "CheapShark";
const API: &str = "https://www.cheapshark.com/api/1.0";

/// The game's prices, or `None` when CheapShark doesn't know it.
pub fn find(
    title: &str,
    steam_id: Option<&str>,
    get: &Get<'_>,
    cache_dir: &Path,
) -> Result<Option<Prices>, String> {
    let Some(game) = game_id(title, steam_id, get)? else {
        return Ok(None);
    };
    let Some(text) = get(&format!("{API}/games?id={game}"))? else {
        return Ok(None);
    };
    let stores = cached(
        &format!("{API}/stores"),
        &cache_dir.join("cheapshark-stores.json"),
        WEEK,
        get,
    )
    .ok()
    .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    .map(|v| store_names(&v))
    .unwrap_or_default();
    let data: Value =
        serde_json::from_str(&text).map_err(|_| "CheapShark sent no data".to_string())?;
    Ok(Some(parse(&data, &stores)))
}

/// The lowest price CheapShark has seen of the game (it keeps no history of its own to give), or
/// `None` when it doesn't know the game.
pub fn lowest_ever(
    title: &str,
    steam_id: Option<&str>,
    get: &Get<'_>,
) -> Result<Option<PriceHistory>, String> {
    let Some(game) = game_id(title, steam_id, get)? else {
        return Ok(None);
    };
    let Some(text) = get(&format!("{API}/games?id={game}"))? else {
        return Ok(None);
    };
    let data: Value =
        serde_json::from_str(&text).map_err(|_| "CheapShark sent no data".to_string())?;
    Ok(parse_lowest(&data))
}

/// A `games?id=` answer's `cheapestPriceEver` (official stores only, in dollars).
pub fn parse_lowest(data: &Value) -> Option<PriceHistory> {
    let ever = &data["cheapestPriceEver"];
    let price = number(&ever["price"])?;
    let at = ever["date"].as_i64().unwrap_or(0);
    let point = PricePoint {
        at: at - at.rem_euclid(86_400),
        price,
        shop: None,
        official: true,
    };
    Some(PriceHistory {
        points: Vec::new(),
        currency: "USD".to_string(),
        lowest_ever: Some(point.clone()),
        lowest_official: Some(point),
        source: SOURCE.to_string(),
        url: Some("https://www.cheapshark.com".to_string()),
    })
}

/// CheapShark's id for the game: by Steam app id, else by a title search whose name matches.
fn game_id(title: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<Option<String>, String> {
    if let Some(id) = steam_id.filter(|id| id.chars().all(|c| c.is_ascii_digit()))
        && let Some(text) = get(&format!("{API}/games?steamAppID={id}"))?
        && let Some(found) = first_id(&text, None)
    {
        return Ok(Some(found));
    }
    let query = encode(title.trim());
    if query.is_empty() {
        return Ok(None);
    }
    Ok(get(&format!("{API}/games?title={query}&limit=20"))?
        .and_then(|text| first_id(&text, Some(&slug(title)))))
}

/// The first result's `gameID`; with `name`, the first whose name has that slug.
fn first_id(text: &str, name: Option<&str>) -> Option<String> {
    let list: Value = serde_json::from_str(text).ok()?;
    list.as_array()?
        .iter()
        .find(|g| name.is_none_or(|n| slug(g["external"].as_str().unwrap_or("")) == n))
        .and_then(|g| g["gameID"].as_str().map(str::to_string))
}

fn store_names(stores: &Value) -> HashMap<String, String> {
    stores
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some((
                s["storeID"].as_str()?.to_string(),
                s["storeName"].as_str()?.to_string(),
            ))
        })
        .collect()
}

/// A `games?id=` answer: the cheapest deal of each store, cheapest first.
pub fn parse(data: &Value, stores: &HashMap<String, String>) -> Prices {
    let mut best: HashMap<String, Offer> = HashMap::new();
    for d in data["deals"].as_array().into_iter().flatten() {
        let Some(price) = number(&d["price"]) else {
            continue;
        };
        let store = d["storeID"].as_str().unwrap_or("");
        let seller = stores
            .get(store)
            .cloned()
            .unwrap_or_else(|| format!("Store {store}"));
        let regular = number(&d["retailPrice"]).filter(|r| *r > price);
        let url = format!(
            "https://www.cheapshark.com/redirect?dealID={}",
            d["dealID"].as_str().unwrap_or("")
        );
        // CheapShark follows official stores only
        let known = sellers::known(&seller);
        let offer = Offer {
            seller: seller.clone(),
            price,
            regular,
            url,
            site: known.map(|k| k.site.to_string()),
            official: known.is_none_or(|k| k.official),
            ..Default::default()
        };
        match best.get(&seller) {
            Some(o) if o.price <= price => {}
            _ => {
                best.insert(seller, offer);
            }
        }
    }
    let mut offers: Vec<Offer> = best.into_values().collect();
    offers.sort_by(|a, b| a.price.total_cmp(&b.price).then(a.seller.cmp(&b.seller)));
    Prices {
        title: data["info"]["title"].as_str().unwrap_or("").to_string(),
        source: SOURCE.to_string(),
        page: "https://www.cheapshark.com".to_string(),
        currency: "USD".to_string(),
        offers,
        lowest_ever: number(&data["cheapestPriceEver"]["price"]),
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Percent-encoding for a query value.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stores() -> HashMap<String, String> {
        store_names(&json!([
            {"storeID": "1", "storeName": "Steam", "isActive": 1},
            {"storeID": "7", "storeName": "GOG", "isActive": 1}
        ]))
    }

    #[test]
    fn deals_become_offers_with_store_names() {
        let data = json!({
            "info": {"title": "Example Quest", "steamAppID": "4242"},
            "cheapestPriceEver": {"price": "0.90", "date": 1733301579},
            "deals": [
                {"storeID": "1", "dealID": "a%2Fb", "price": "2.59", "retailPrice": "12.99", "savings": "80"},
                {"storeID": "7", "dealID": "c", "price": "2.59", "retailPrice": "12.99", "savings": "80"},
                {"storeID": "99", "dealID": "d", "price": "12.99", "retailPrice": "12.99", "savings": "0"},
                {"storeID": "1", "dealID": "e", "price": "5.00", "retailPrice": "12.99", "savings": "60"}
            ]
        });
        let p = parse(&data, &stores());
        assert_eq!(p.title, "Example Quest");
        assert_eq!(p.currency, "USD");
        assert_eq!(p.lowest_ever, Some(0.90));
        let list: Vec<(&str, f64, Option<f64>)> = p
            .offers
            .iter()
            .map(|o| (o.seller.as_str(), o.price, o.regular))
            .collect();
        assert_eq!(
            list,
            [
                ("GOG", 2.59, Some(12.99)),
                ("Steam", 2.59, Some(12.99)),
                ("Store 99", 12.99, None)
            ]
        );
        assert_eq!(
            p.offers[1].url,
            "https://www.cheapshark.com/redirect?dealID=a%2Fb"
        );
        assert_eq!(p.offers[0].site.as_deref(), Some("https://www.gog.com"));
        assert_eq!(
            p.offers[1].site.as_deref(),
            Some("https://store.steampowered.com")
        );
        assert!(p.offers.iter().all(|o| o.official));
        assert_eq!(p.offers[2].site, None);
    }

    #[test]
    fn games_are_found_by_steam_id_then_by_name() {
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(Some(match url {
                u if u.ends_with("steamAppID=4242") => r#"[{"gameID":"280","external":"Example"}]"#,
                u if u.ends_with("steamAppID=1") => "[]",
                u if u.contains("title=Example%20Quest") => {
                    r#"[{"gameID":"5","external":"Example Quest 2"},{"gameID":"6","external":"Example Quest"}]"#
                }
                _ => "[]",
            }
            .to_string()))
        };
        assert_eq!(
            game_id("Example Quest", Some("4242"), &get).unwrap(),
            Some("280".into())
        );
        assert_eq!(
            game_id("Example Quest", Some("1"), &get).unwrap(),
            Some("6".into())
        );
        assert_eq!(game_id("Nothing", None, &get).unwrap(), None);
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("Baldur's Gate 3"), "Baldur%27s%20Gate%203");
        assert_eq!(encode("Été"), "%C3%89t%C3%A9");
    }
}
