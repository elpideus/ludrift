//! AllKeyShop (allkeyshop.com): official stores and key resellers in one list, in euros.
//!
//! It has no public API. Its game pages carry schema.org data for search engines (a `Product` with an
//! `AggregateOffer`), and that is what Ludrift reads, not the page's layout. Its search runs in the
//! browser, so the page address is built from the title, and the page's product name must match it.

use crate::Get;
use ludrift_core::{Offer, Prices};
use serde_json::Value;
use std::collections::HashMap;

pub const SOURCE: &str = "AllKeyShop";

/// The game's prices, or `None` when AllKeyShop has no page for it.
pub fn find(title: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<Option<Prices>, String> {
    let wanted: Vec<String> = names_for(title).iter().map(|n| slug(n)).collect();
    for name in names_for(title) {
        let s = slug(&name);
        if s.is_empty() {
            continue;
        }
        let page = format!("https://www.allkeyshop.com/blog/buy-{s}-cd-key-compare-prices/");
        let Some(html) = get(&page)? else { continue };
        if let Some(prices) = parse(&html, &page, steam_id)
            && wanted.contains(&slug(&prices.title))
        {
            return Ok(Some(prices));
        }
    }
    Ok(None)
}

/// The title, then the title without its edition (`… Game of the Year Edition`).
fn names_for(title: &str) -> Vec<String> {
    let mut names = vec![title.trim().to_string()];
    let short = without_edition(title);
    if !short.is_empty() && short != names[0] {
        names.push(short);
    }
    names
}

const EDITIONS: [&str; 12] = [
    "game of the year edition",
    "goty edition",
    "goty",
    "definitive edition",
    "enhanced edition",
    "complete edition",
    "deluxe edition",
    "ultimate edition",
    "gold edition",
    "standard edition",
    "anniversary edition",
    "digital deluxe edition",
];

fn without_edition(title: &str) -> String {
    let mut t = title.trim().to_string();
    let lower = t.to_lowercase();
    for e in EDITIONS {
        if lower.ends_with(e) && t.is_char_boundary(t.len() - e.len()) {
            t.truncate(t.len() - e.len());
            break;
        }
    }
    t.trim_end_matches([' ', ':', '-', '–', '—', '(', ')'])
        .trim()
        .to_string()
}

/// `Baldur's Gate 3` → `baldurs-gate-3`; `The Witcher® 3: Wild Hunt` → `the-witcher-3-wild-hunt`.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        match c {
            // dropped without a break: Baldur's → baldurs, S.T.A.L.K.E.R. → stalker
            '\'' | '’' | '‘' | '`' | '.' | '™' | '®' | '©' => {}
            c if c.is_ascii_alphanumeric() => out.push(c),
            c => match fold(c) {
                Some(plain) => out.push_str(plain),
                None if !out.is_empty() && !out.ends_with('-') => out.push('-'),
                None => {}
            },
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A Latin letter with an accent, without it.
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
        'æ' => "ae",
        'ç' => "c",
        'è' | 'é' | 'ê' | 'ë' => "e",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'ñ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
        'œ' => "oe",
        'ß' => "ss",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        _ => return None,
    })
}

/// The prices in a game page: the lowest in-stock offer of each seller, cheapest first.
pub fn parse(html: &str, page: &str, steam_id: Option<&str>) -> Option<Prices> {
    let product = structured_data(html)
        .into_iter()
        .find(|v| is_type(v, "Product") && v["offers"].is_object())?;
    let offers = &product["offers"];
    let mut best: HashMap<String, f64> = HashMap::new();
    let mut currency = offers["priceCurrency"].as_str().map(str::to_string);
    for o in offers["offers"].as_array().into_iter().flatten() {
        if o["availability"]
            .as_str()
            .is_some_and(|a| a.ends_with("OutOfStock") || a.ends_with("Discontinued"))
        {
            continue;
        }
        let seller = o["seller"]["name"].as_str().unwrap_or("").trim();
        let Some(price) = number(&o["price"]) else {
            continue;
        };
        if seller.is_empty() || price < 0.0 {
            continue;
        }
        if currency.is_none() {
            currency = o["priceCurrency"].as_str().map(str::to_string);
        }
        best.entry(seller.to_string())
            .and_modify(|p| *p = p.min(price))
            .or_insert(price);
    }
    let mut list: Vec<Offer> = best
        .into_iter()
        .map(|(seller, price)| {
            let url = match steam_id {
                Some(id) if seller.eq_ignore_ascii_case("steam") => {
                    format!("https://store.steampowered.com/app/{id}/")
                }
                _ => page.to_string(),
            };
            Offer {
                seller,
                price,
                regular: None,
                url,
                ..Default::default()
            }
        })
        .collect();
    list.sort_by(|a, b| a.price.total_cmp(&b.price).then(a.seller.cmp(&b.seller)));
    Some(Prices {
        title: product["name"].as_str().unwrap_or("").to_string(),
        source: SOURCE.to_string(),
        page: page.to_string(),
        currency: currency.unwrap_or_else(|| "EUR".to_string()),
        offers: list,
        lowest_ever: None,
    })
}

/// Every schema.org item in a page's `application/ld+json` blocks.
fn structured_data(html: &str) -> Vec<Value> {
    let mut items = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("application/ld+json") {
        rest = &rest[at..];
        let Some(open) = rest.find('>') else { break };
        let Some(close) = rest[open..].find("</script>") else {
            break;
        };
        if let Ok(v) = serde_json::from_str::<Value>(&rest[open + 1..open + close]) {
            flatten(v, &mut items);
        }
        rest = &rest[open + close..];
    }
    items
}

fn flatten(v: Value, into: &mut Vec<Value>) {
    match v {
        Value::Array(list) => list.into_iter().for_each(|v| flatten(v, into)),
        Value::Object(mut map) => {
            if let Some(graph) = map.remove("@graph") {
                flatten(graph, into);
            }
            if !map.is_empty() {
                into.push(Value::Object(map));
            }
        }
        _ => {}
    }
}

fn is_type(v: &Value, t: &str) -> bool {
    match &v["@type"] {
        Value::String(s) => s == t,
        Value::Array(list) => list.iter().any(|s| s == t),
        _ => false,
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><head>
<script type="application/ld+json">{"@context":"https://schema.org","@graph":[
 {"@type":"WebPage","name":"Buy Example Quest"},
 {"@type":"Product","name":"Example Quest","offers":{"@type":"AggregateOffer","priceCurrency":"EUR","offers":[
   {"price":"3.10","seller":{"name":"Key Shop A"},"availability":"https://schema.org/InStock"},
   {"price":"2.40","seller":{"name":"Key Shop B"},"availability":"https://schema.org/InStock"},
   {"price":"1.00","seller":{"name":"Key Shop C"},"availability":"https://schema.org/OutOfStock"},
   {"price":"9.99","seller":{"name":"Steam"},"availability":"https://schema.org/InStock"},
   {"price":"2.90","seller":{"name":"Key Shop A"},"availability":"https://schema.org/InStock"},
   {"price":"24.99","seller":{"name":"Steam"},"availability":"https://schema.org/InStock"}
 ]}}]}</script>
</head><body></body></html>"#;

    #[test]
    fn page_offers_are_one_per_seller_cheapest_first() {
        let p = parse(PAGE, "https://aks/page", Some("4242")).unwrap();
        assert_eq!(p.title, "Example Quest");
        assert_eq!(p.currency, "EUR");
        let list: Vec<(&str, f64)> = p
            .offers
            .iter()
            .map(|o| (o.seller.as_str(), o.price))
            .collect();
        // Key Shop C is out of stock; Key Shop A and Steam keep their lowest price
        assert_eq!(
            list,
            [("Key Shop B", 2.40), ("Key Shop A", 2.90), ("Steam", 9.99)]
        );
        assert_eq!(p.offers[0].url, "https://aks/page");
        assert_eq!(p.offers[2].url, "https://store.steampowered.com/app/4242/");
    }

    #[test]
    fn a_page_without_offers_gives_nothing() {
        assert_eq!(parse("<html>no data</html>", "x", None), None);
    }

    #[test]
    fn slugs_follow_allkeyshop_addresses() {
        assert_eq!(slug("Baldur's Gate 3"), "baldurs-gate-3");
        assert_eq!(slug("The Witcher® 3: Wild Hunt"), "the-witcher-3-wild-hunt");
        assert_eq!(slug("S.T.A.L.K.E.R. 2"), "stalker-2");
        assert_eq!(slug("Pokémon-like: Été"), "pokemon-like-ete");
        assert_eq!(slug("  Hollow Knight  "), "hollow-knight");
    }

    #[test]
    fn editions_are_tried_without_their_suffix() {
        assert_eq!(
            names_for("Fallout 4: Game of the Year Edition"),
            ["Fallout 4: Game of the Year Edition", "Fallout 4"]
        );
        assert_eq!(names_for("Syberia"), ["Syberia"]);
    }

    #[test]
    fn find_tries_pages_and_checks_the_name() {
        let get = |url: &str| -> Result<Option<String>, String> {
            Ok(match url {
                u if u.contains("buy-example-quest-cd-key") => Some(PAGE.to_string()),
                u if u.contains("buy-other-game-cd-key") => Some(PAGE.to_string()),
                _ => None,
            })
        };
        let found = find("Example Quest: Deluxe Edition", None, &get).unwrap();
        assert_eq!(found.unwrap().offers.len(), 3);
        // a page whose product is another game is not used
        assert_eq!(find("Other Game", None, &get).unwrap(), None);
        assert_eq!(find("Missing", None, &get).unwrap(), None);
    }
}
