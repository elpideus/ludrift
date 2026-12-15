//! AllKeyShop (allkeyshop.com): official stores and key resellers in one list, in euros.
//!
//! It has no public API. Its game pages carry schema.org data for search engines (a `Product`), and
//! the offer list the page's own script reads (`gamePageTrans`): each offer with its edition, region
//! and coupon. That is what Ludrift reads, not the page's layout; older pages listed the offers in
//! the schema.org data. Its search runs in the browser, so the page address is built from the title,
//! and the page's product name must match it.
//!
//! The price history comes from what the page's chart reads (`historyChartConfig`): an address of
//! AllKeyShop's own, given the page's product id, that lists every offer's price over time.

use crate::{Get, sellers};
use ludrift_core::{Offer, PriceHistory, PricePoint, Prices};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const SOURCE: &str = "AllKeyShop";

/// The game's prices, or `None` when AllKeyShop has no page for it.
pub fn find(title: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<Option<Prices>, String> {
    Ok(page(title, steam_id, get)?.map(|p| p.prices))
}

/// A game's page at AllKeyShop.
pub struct Page {
    pub url: String,
    pub html: String,
    pub prices: Prices,
}

/// The game's page, or `None` when AllKeyShop has none for it.
pub fn page(title: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<Option<Page>, String> {
    let wanted: Vec<String> = names_for(title).iter().map(|n| slug(n)).collect();
    for name in names_for(title) {
        let s = slug(&name);
        if s.is_empty() {
            continue;
        }
        let url = format!("https://www.allkeyshop.com/blog/buy-{s}-cd-key-compare-prices/");
        let Some(html) = get(&url)? else { continue };
        if let Some(prices) = parse(&html, &url, steam_id)
            && wanted.contains(&slug(&prices.title))
        {
            return Ok(Some(Page { url, html, prices }));
        }
    }
    Ok(None)
}

/// The game's price over time, or `None` when AllKeyShop has no page for it.
pub fn history(
    title: &str,
    steam_id: Option<&str>,
    get: &Get<'_>,
) -> Result<Option<PriceHistory>, String> {
    let Some(page) = page(title, steam_id, get)? else {
        return Ok(None);
    };
    let Some(id) = product_id(&page.html) else {
        return Ok(None);
    };
    let url = format!(
        "https://www.allkeyshop.com/api/price_history_api.php?normalised_name={id}&currency=EUR&database=allkeyshop.com&v2=1"
    );
    let Some(text) = get(&url)? else {
        return Ok(None);
    };
    let data: Value =
        serde_json::from_str(&text).map_err(|_| "AllKeyShop sent no price history.".to_string())?;
    Ok(Some(parse_history(&data, &page.url)))
}

/// The page's product id: its own script's (`"productId":"10539"`), else its schema.org `sku`.
pub fn product_id(html: &str) -> Option<String> {
    let own = html.find("\"productId\":\"").and_then(|at| {
        let rest = &html[at + "\"productId\":\"".len()..];
        rest.split('"').next().map(str::to_string)
    });
    own.or_else(|| {
        structured_data(html)
            .into_iter()
            .find(|v| is_type(v, "Product"))
            .and_then(|p| match &p["sku"] {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
    })
    .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
}

/// AllKeyShop's price history as two step lines, the cheapest official store and the cheapest key
/// shop of each day, as its own chart draws them: each offer's price (its coupon counted) over the
/// days it was seen; a day nobody was seen keeps the day before's price. The standard edition only,
/// when the game has one, so a bundle or a deluxe edition doesn't stand for the game.
pub fn parse_history(data: &Value, page: &str) -> PriceHistory {
    let official: HashSet<String> = data["officialMerchants"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .collect();
    let lines: Vec<&Value> = data["history"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l.is_object())
        .collect();
    let standard = data["editions"]
        .as_object()
        .into_iter()
        .flatten()
        .find(|(_, e)| {
            e["name"]
                .as_str()
                .is_some_and(|n| n.to_lowercase().starts_with("standard"))
        })
        .map(|(id, _)| id.clone())
        .filter(|id| lines.iter().any(|l| key(&l["edition"]) == *id));
    // the cheapest of each day: [key shops, official stores], day → (price, merchant)
    let mut days: [BTreeMap<i64, (f64, String)>; 2] = [BTreeMap::new(), BTreeMap::new()];
    for line in lines {
        if standard
            .as_ref()
            .is_some_and(|s| key(&line["edition"]) != *s)
        {
            continue;
        }
        let Some(price) = number(&line["min_discount_price"]).filter(|p| *p > 0.02) else {
            continue;
        };
        let price = (price * 100.0).round() / 100.0;
        let (Some(start), Some(end)) = (day(&line["start"]), day(&line["end"])) else {
            continue;
        };
        let merchant = key(&line["merchant_id"]);
        let series = &mut days[usize::from(official.contains(&merchant))];
        // a span of years at most
        for d in start..=end.min(start + 5000) {
            match series.get(&d) {
                Some((p, _)) if *p <= price => {}
                _ => {
                    series.insert(d, (price, merchant.clone()));
                }
            }
        }
    }
    let shop = |merchant: &str| {
        data["merchants"][merchant]["name"]
            .as_str()
            .map(|n| n.trim().to_string())
    };
    let point = |d: i64, (price, merchant): &(f64, String), official: bool| PricePoint {
        at: d * 86_400,
        price: *price,
        shop: shop(merchant),
        official,
    };
    let mut points = Vec::new();
    let mut lowest: [Option<PricePoint>; 2] = [None, None];
    for (kind, series) in days.iter().enumerate() {
        let official = kind == 1;
        let mut last: Option<f64> = None;
        for (&d, entry) in series {
            if last.is_none_or(|p| (p - entry.0).abs() > 0.001) {
                points.push(point(d, entry, official));
                last = Some(entry.0);
            }
            if lowest[kind].as_ref().is_none_or(|l| entry.0 < l.price) {
                lowest[kind] = Some(point(d, entry, official));
            }
        }
    }
    points.sort_by_key(|p| (p.at, !p.official));
    let [keyshop, official] = lowest;
    let lowest_ever = match (&keyshop, &official) {
        (Some(k), Some(o)) if o.price <= k.price => official.clone(),
        (Some(_), _) => keyshop,
        (None, _) => official.clone(),
    };
    PriceHistory {
        points,
        currency: "EUR".to_string(),
        lowest_ever,
        lowest_official: official,
        source: SOURCE.to_string(),
        url: Some(page.to_string()),
    }
}

/// `"2026-12-14 00:12:20"` → days since 1970-01-01.
fn day(v: &Value) -> Option<i64> {
    let date = v.as_str()?.split([' ', 'T']).next()?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// An id as text, whether the data has it as text or as a number.
fn key(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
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

/// The prices in a game page: the lowest offer of each seller, cheapest first.
pub fn parse(html: &str, page: &str, steam_id: Option<&str>) -> Option<Prices> {
    let product = structured_data(html)
        .into_iter()
        .find(|v| is_type(v, "Product") && v["offers"].is_object())?;
    let mut currency = product["offers"]["priceCurrency"]
        .as_str()
        .map(str::to_string);
    let all = match page_offers(html, steam_id, currency.as_deref().unwrap_or("EUR")) {
        Some(list) => list,
        None => schema_offers(&product["offers"], page, steam_id, &mut currency),
    };
    let mut best: HashMap<String, Offer> = HashMap::new();
    for offer in all {
        match best.get(&offer.seller) {
            Some(o) if o.price <= offer.price => {}
            _ => {
                best.insert(offer.seller.clone(), offer);
            }
        }
    }
    let mut list: Vec<Offer> = best.into_values().collect();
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

/// An offer of `seller`, with what Ludrift knows of it.
fn offer(seller: &str, price: f64, url: String, official: bool) -> Offer {
    let known = sellers::known(seller);
    Offer {
        seller: seller.to_string(),
        price,
        regular: None,
        url,
        site: known.map(|k| k.site.to_string()),
        official: official || known.is_some_and(|k| k.official),
        ..Default::default()
    }
}

/// Steam's offer opens its store page, when the game's app id is known.
fn steam_page(seller: &str, steam_id: Option<&str>) -> Option<String> {
    steam_id
        .filter(|_| seller.eq_ignore_ascii_case("steam"))
        .map(|id| format!("https://store.steampowered.com/app/{id}/"))
}

/// The offers in the page's own data (`var gamePageTrans = {…};`). Accounts (a login to a shared
/// account, not a key) and what is out of stock are left out, as AllKeyShop's page does. The price
/// is what a card pays: the coupon counted, the seller's fees in.
fn page_offers(html: &str, steam_id: Option<&str>, currency: &str) -> Option<Vec<Offer>> {
    let at = html.find("var gamePageTrans")?;
    let start = at + html[at..].find('{')?;
    let data: Value = serde_json::Deserializer::from_str(&html[start..])
        .into_iter::<Value>()
        .next()?
        .ok()?;
    let list = data["prices"].as_array()?;
    let key = |v: &Value| match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    let offers = list
        .iter()
        .filter(|p| p["account"].as_bool() != Some(true))
        .filter(|p| !matches!(number(&p["dispo"]), Some(d) if d <= 0.0))
        .filter_map(|p| {
            let merchant = key(&p["merchant"]);
            let seller = p["merchantName"]
                .as_str()
                .or_else(|| data["merchants"][&merchant]["name"].as_str())?
                .trim();
            let price = number(&p["priceCard"]).or_else(|| number(&p["price"]))?;
            if seller.is_empty() || price < 0.0 {
                return None;
            }
            let coupon = p["voucher_code"]
                .as_str()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string);
            let url = steam_page(seller, steam_id).unwrap_or_else(|| {
                let mut url = format!(
                    "https://www.allkeyshop.com/redirection/offer/{}/{}?locale=en&merchant={}",
                    currency.to_ascii_lowercase(),
                    key(&p["id"]),
                    encode(&merchant)
                );
                if let Some(c) = &coupon {
                    url.push_str(&format!("&coupon={}", encode(c)));
                }
                url
            });
            let official = p["isOfficial"].as_bool() == Some(true)
                || data["merchants"][&merchant]["official"].as_bool() == Some(true);
            Some(Offer {
                edition: data["editions"][key(&p["edition"])]["name"]
                    .as_str()
                    .map(str::to_string),
                region: data["regions"][key(&p["region"])]["filter_name"]
                    .as_str()
                    .map(quieter),
                coupon,
                ..offer(seller, price, url, official)
            })
        })
        .collect();
    Some(offers)
}

/// The offers older pages listed in their schema.org data.
fn schema_offers(
    offers: &Value,
    page: &str,
    steam_id: Option<&str>,
    currency: &mut Option<String>,
) -> Vec<Offer> {
    let mut list = Vec::new();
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
            *currency = o["priceCurrency"].as_str().map(str::to_string);
        }
        let url = steam_page(seller, steam_id).unwrap_or_else(|| page.to_string());
        list.push(offer(seller, price, url, false));
    }
    list
}

/// AllKeyShop's region names in quieter letters: `STEAM GIFT EU` → `Steam Gift EU`,
/// `XBOX/PC  EUROPE` → `Xbox/PC Europe`.
fn quieter(name: &str) -> String {
    name.split_whitespace()
        .map(|word| {
            word.split('/')
                .map(|part| {
                    let shout = !part.chars().any(|c| c.is_lowercase());
                    if part.chars().count() <= 3 || !shout {
                        return part.to_string();
                    }
                    let mut chars = part.chars();
                    let first = chars.next().map(|c| c.to_uppercase().to_string());
                    first.unwrap_or_default() + &chars.as_str().to_lowercase()
                })
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Percent-encoding for a query value.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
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
        assert!(p.offers[2].official && !p.offers[0].official);
        assert_eq!(p.offers[0].site, None);
    }

    #[test]
    fn the_pages_own_offer_list() {
        // AllKeyShop's page of December 2026, trimmed: its schema.org data has no offers any more
        let html = include_str!("../tests/fixtures/allkeyshop-baldurs-gate-3.html");
        let page = "https://www.allkeyshop.com/blog/buy-baldurs-gate-3-cd-key-compare-prices/";
        let p = parse(html, page, Some("1086940")).unwrap();
        assert_eq!(p.title, "Baldur's Gate 3");
        assert_eq!(p.currency, "EUR");
        let list: Vec<(&str, f64)> = p
            .offers
            .iter()
            .map(|o| (o.seller.as_str(), o.price))
            .collect();
        // the account offers are left out; each seller's cheapest, with card fees
        assert_eq!(
            list,
            [
                ("G2A", 26.52),
                ("Driffle", 26.53),
                ("GAMIVO", 26.6),
                ("Gog.com", 59.99),
                ("Instant Gaming", 59.99),
                ("Steam", 59.99)
            ]
        );
        let g2a = &p.offers[0];
        assert_eq!(
            g2a.url,
            "https://www.allkeyshop.com/redirection/offer/eur/133238216?locale=en&merchant=61&coupon=AKSG2AB8"
        );
        assert_eq!(g2a.coupon.as_deref(), Some("AKSG2AB8"));
        assert_eq!(g2a.edition.as_deref(), Some("Standard"));
        assert_eq!(g2a.region.as_deref(), Some("Steam Gift EU"));
        assert_eq!(g2a.site.as_deref(), Some("https://www.g2a.com"));
        assert!(!g2a.official);
        let steam = &p.offers[5];
        assert!(steam.official);
        assert_eq!(steam.url, "https://store.steampowered.com/app/1086940/");
        assert_eq!(steam.region.as_deref(), Some("Steam Global"));
        assert_eq!(steam.coupon, None);
        let gog = &p.offers[3];
        assert!(gog.official);
        assert_eq!(gog.site.as_deref(), Some("https://www.gog.com"));
        assert_eq!(gog.region.as_deref(), Some("GOG Global"));
        assert!(!p.offers[4].official, "Instant Gaming resells keys");
    }

    #[test]
    fn region_names_in_quieter_letters() {
        assert_eq!(quieter("XBOX/PC  EUROPE"), "Xbox/PC Europe");
        assert_eq!(quieter("STEAM GIFT ROW"), "Steam Gift ROW");
        assert_eq!(quieter("BATTLE.NET GLOBAL"), "Battle.net Global");
        assert_eq!(quieter("XBOX X|S EUROPE"), "Xbox X|S Europe");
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
