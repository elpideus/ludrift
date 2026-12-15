//! A game's DLC in GOG (`game.dlc`).
//!
//! Which there are, their names, pictures, release and pages: GOG's public product API with its DLC
//! expanded (`api.gog.com/products/<id>?expand=expanded_dlcs`). Prices: its public price API
//! (`api.gog.com/products/prices`), for the country GOG sees this address in
//! (`www.gog.com/userData.json`, asked without a sign-in). Only product ids and the country go out.
//! Kept a day in `~/.cache/ludrift/gog/`; offline, the older copy.
//!
//! Whether the account has one: its list of products (`embed.gog.com/user/data/games`, with
//! Ludrift's own GOG sign-in; kept an hour), which names DLC as it names games. Not signed in:
//! can't tell. A DLC GOG keeps secret (pre-order bonuses and the like) can't be named without the
//! sign-in's own APIs and is left out. Installed: gogdl puts a `goggame-<id>.info` for each DLC
//! into the game's folder.

use ludrift_core::Dlc;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The DLC of the GOG game `id`.
pub fn dlc(id: &str) -> Result<Vec<Dlc>, String> {
    let gid: u64 = id
        .trim()
        .parse()
        .map_err(|_| format!("“{id}” isn't a GOG id"))?;
    let dir = crate::cache_dir();
    let product = cached(
        &format!("https://api.gog.com/products/{gid}?expand=expanded_dlcs"),
        &dir.join(format!("dlc-{gid}.json")),
        DAY,
    )?;
    let ids: Vec<String> = expanded(&product)
        .filter_map(|d| d["id"].as_u64())
        .map(|i| i.to_string())
        .collect();
    let region = region(&dir);
    let prices = match (&region, ids.is_empty()) {
        (Some((country, _)), false) => cached(
            &format!(
                "https://api.gog.com/products/prices?ids={}&countryCode={country}",
                ids.join(",")
            ),
            &dir.join(format!("dlc-prices-{gid}.json")),
            DAY,
        )
        .unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let owned = owned(&dir);
    let currency = region.as_ref().and_then(|(_, c)| c.as_deref());
    Ok(dlc_from(
        &product,
        &prices,
        currency,
        owned.as_deref(),
        &crate::installed_everywhere(),
        now(),
    ))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The DLC the product lists, expanded.
fn expanded(product: &Value) -> impl Iterator<Item = &Value> {
    product["expanded_dlcs"].as_array().into_iter().flatten()
}

/// The list as `game.dlc` gives it. `prices`: GOG's price answer (Null: not known); `owned`: the
/// account's products (None: not signed in); `installed`: product id → folder, of what's installed
/// (DLC included); `now`: Unix seconds.
pub fn dlc_from(
    product: &Value,
    prices: &Value,
    currency: Option<&str>,
    owned: Option<&[u64]>,
    installed: &HashMap<u64, PathBuf>,
    now: i64,
) -> Vec<Dlc> {
    let game_installed = product["id"]
        .as_u64()
        .is_some_and(|g| installed.contains_key(&g));
    let priced: HashMap<u64, &Value> = prices["_embedded"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let e = &i["_embedded"];
            Some((e["product"]["id"].as_u64()?, &e["prices"]))
        })
        .collect();
    let prices_known = !prices.is_null();
    let mut list: Vec<(Option<i64>, Dlc)> = expanded(product)
        .filter_map(|d| {
            let id = d["id"].as_u64()?;
            let name = d["title"]
                .as_str()
                .map(str::trim)
                .filter(|t| !t.is_empty())?;
            let has = owned.map(|o| o.contains(&id));
            let (at, release) = match d["release_date"].as_str().and_then(date) {
                Some((at, text)) => (Some(at), Some(text)),
                None => (None, None),
            };
            let coming = d["is_pre_order"].as_bool() == Some(true)
                || d["in_development"]["active"].as_bool() == Some(true)
                || at.is_some_and(|at| at > now);
            let price = priced.get(&id).and_then(|p| price(p, currency));
            let priced = price.is_some();
            // a DLC with no price that isn't coming isn't sold
            let sold =
                d["is_secret"].as_bool() != Some(true) && (!prices_known || priced || coming);
            if !sold && has != Some(true) {
                return None;
            }
            let (now_price, regular, discount, code) = price.unwrap_or_default();
            let free = priced && now_price == 0.0;
            let images = &d["images"];
            let picture = ["logo2x", "logo"]
                .iter()
                .find_map(|k| images[k].as_str().and_then(tile))
                .or_else(|| images["background"].as_str().and_then(web));
            let installed = match has {
                None => None,
                Some(false) => Some(false),
                Some(true) => Some(game_installed && installed.contains_key(&id)),
            };
            Some((
                at,
                Dlc {
                    store: "gog".into(),
                    id: id.to_string(),
                    name: name.to_string(),
                    picture,
                    price: (priced && !free).then_some(now_price),
                    regular: regular.filter(|_| discount > 0),
                    discount,
                    currency: code.filter(|_| priced && !free),
                    free,
                    coming_soon: coming,
                    release,
                    soundtrack: false,
                    owned: has,
                    installed,
                    url: d["links"]["product_card"].as_str().and_then(web),
                },
            ))
        })
        .collect();
    // what's coming first, then the newest, then by name
    list.sort_by(|(a, x), (b, y)| {
        y.coming_soon
            .cmp(&x.coming_soon)
            .then(b.cmp(a))
            .then_with(|| x.name.cmp(&y.name))
    });
    list.into_iter().map(|(_, d)| d).collect()
}

/// A price of GOG's answer in the region's currency, else its first: (now, before the discount,
/// the discount, the currency). GOG writes cents and the code: `"1799 EUR"`.
fn price(prices: &Value, currency: Option<&str>) -> Option<(f64, Option<f64>, u8, Option<String>)> {
    let list = prices.as_array()?;
    let p = list
        .iter()
        .find(|p| currency.is_some() && p["currency"]["code"].as_str() == currency)
        .or_else(|| list.first())?;
    let cents = |key: &str| -> Option<f64> {
        let n: u64 = p[key].as_str()?.split_whitespace().next()?.parse().ok()?;
        Some(n as f64 / 100.0)
    };
    let now = cents("finalPrice")?;
    let before = cents("basePrice").filter(|b| *b > now);
    let discount = before.map_or(0, |b| {
        ((1.0 - now / b) * 100.0).round().clamp(0.0, 100.0) as u8
    });
    Some((
        now,
        before,
        discount,
        p["currency"]["code"].as_str().map(str::to_string),
    ))
}

/// `2023-09-26T00:50:00+0200` as (Unix seconds at its midnight UTC, "26 Sep, 2023").
fn date(text: &str) -> Option<(i64, String)> {
    let mut parts = text.get(..10)?.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // days since 1970-01-01 (the proleptic Gregorian calendar)
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mm = i64::from(m);
    let doy = (153 * (if mm > 2 { mm - 3 } else { mm + 9 }) + 2) / 5 + i64::from(d) - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((
        days * 86_400,
        format!("{d} {}, {y}", MONTHS[(m - 1) as usize]),
    ))
}

/// GOG's wide store tile of a product's picture: the same picture asked for in that size (796×364,
/// about Steam's header's shape). The API gives its small Galaxy tile (`<hash>_glx_logo_2x.jpg`,
/// 200×120).
fn tile(url: &str) -> Option<String> {
    let file = url.rsplit('/').next()?;
    let hash: String = file.chars().take_while(char::is_ascii_hexdigit).collect();
    (hash.len() == 64)
        .then(|| format!("https://images.gog-statics.com/{hash}_product_tile_398_2x.jpg"))
}

/// An https address; GOG writes its pictures' without the scheme (`//images…`).
fn web(url: &str) -> Option<String> {
    let url = url.trim();
    if let Some(rest) = url.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    url.starts_with("https://").then(|| url.to_string())
}

/// The country (and its currency) GOG sees this address in, kept a day.
fn region(dir: &Path) -> Option<(String, Option<String>)> {
    let v = cached(
        "https://www.gog.com/userData.json",
        &dir.join("region.json"),
        DAY,
    )
    .ok()?;
    let country = v["country"]
        .as_str()
        .filter(|c| c.len() == 2 && c.chars().all(|x| x.is_ascii_alphabetic()))?;
    let currency = v["selectedCurrency"]["code"].as_str().map(str::to_string);
    Some((country.to_ascii_uppercase(), currency))
}

/// The account's products, kept an hour; offline, the older list. None: not signed in.
fn owned(dir: &Path) -> Option<Vec<u64>> {
    if !crate::signed_in() {
        return None;
    }
    let file = dir.join("owned.json");
    let old: Option<Vec<u64>> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(list) = &old
        && fresh(&file, HOUR)
    {
        return Some(list.clone());
    }
    match crate::owned() {
        Ok(list) => {
            let _ = std::fs::create_dir_all(dir);
            if let Ok(text) = serde_json::to_string(&list) {
                let _ = std::fs::write(&file, text);
            }
            Some(list)
        }
        Err(_) => old,
    }
}

fn fresh(file: &Path, fresh_for: Duration) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for)
}

/// A JSON answer from the web, kept in `file` for `fresh_for`; offline, the older copy.
fn cached(url: &str, file: &Path, fresh_for: Duration) -> Result<Value, String> {
    let old: Option<Value> = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(v) = &old
        && fresh(file, fresh_for)
    {
        return Ok(v.clone());
    }
    let fetched = crate::agent()
        .get(url)
        .call()
        .map_err(|e| format!("GOG didn't answer: {e}"))
        .and_then(|mut r| {
            r.body_mut()
                .read_to_string()
                .map_err(|e| format!("GOG: {e}"))
        })
        .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| "GOG sent no data".into()));
    match fetched {
        Ok(v) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, v.to_string());
            Ok(v)
        }
        Err(e) => old.ok_or(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn product() -> Value {
        let dlc = |id: u64, title: &str, date: Option<&str>| {
            let hash = format!("{id:0>64}");
            json!({"id": id, "title": title, "release_date": date, "is_secret": false,
                "is_pre_order": false, "in_development": {"active": false, "until": null},
                "game_type": "dlc",
                "images": {"logo2x": format!("//images-2.gog-statics.com/{hash}_glx_logo_2x.jpg")},
                "links": {"product_card": format!("https://www.gog.com/game/dlc_{id}")}})
        };
        json!({"id": 1423049311u64, "title": "Cyberpunk 2077",
        "dlcs": {"products": [{"id": 1}, {"id": 2}, {"id": 3}, {"id": 4}, {"id": 9}]},
        "expanded_dlcs": [
            dlc(1, "Phantom Liberty", Some("2023-09-26T00:50:00+0200")),
            dlc(2, "Quadra Sport", None),
            dlc(3, "Interactive Map", Some("2021-08-18T11:50:00+0200")),
            dlc(4, "Next Expansion", Some("2027-03-01T00:00:00+0100")),
        ]})
    }

    fn prices() -> Value {
        let item = |id: u64, base: u64, now: u64| {
            json!({"_embedded": {"product": {"id": id}, "prices": [
                {"currency": {"code": "USD"}, "basePrice": format!("{base} USD"), "finalPrice": format!("{now} USD")},
                {"currency": {"code": "EUR"}, "basePrice": format!("{base} EUR"), "finalPrice": format!("{now} EUR")},
            ]}})
        };
        json!({"_embedded": {"items": [item(1, 2999, 1799), item(3, 499, 499), item(4, 0, 0)]}})
    }

    #[test]
    fn gogs_dlc_with_prices_and_the_accounts() {
        // 2027-01-01
        let now = 1_798_761_600;
        let installed = HashMap::from([
            (1423049311, PathBuf::from("/L/PC_Games/GOG/Cyberpunk 2077")),
            (1, PathBuf::from("/L/PC_Games/GOG/Cyberpunk 2077")),
        ]);
        let list = dlc_from(
            &product(),
            &prices(),
            Some("EUR"),
            Some(&[1423049311, 1, 2]),
            &installed,
            now,
        );
        let row: Vec<_> = list
            .iter()
            .map(|d| (d.id.as_str(), d.owned, d.installed))
            .collect();
        // coming first, then the newest; 2 isn't sold but is owned
        assert_eq!(
            row,
            [
                ("4", Some(false), Some(false)),
                ("1", Some(true), Some(true)),
                ("3", Some(false), Some(false)),
                ("2", Some(true), Some(false)),
            ]
        );
        let pl = &list[1];
        assert_eq!(
            (pl.price, pl.regular, pl.discount, pl.currency.as_deref()),
            (Some(17.99), Some(29.99), 40, Some("EUR"))
        );
        assert_eq!(pl.release.as_deref(), Some("26 Sep, 2023"));
        assert_eq!(
            pl.picture.as_deref(),
            Some(
                "https://images.gog-statics.com/0000000000000000000000000000000000000000000000000000000000000001_product_tile_398_2x.jpg"
            )
        );
        assert_eq!(pl.url.as_deref(), Some("https://www.gog.com/game/dlc_1"));
        let map = &list[2];
        assert_eq!(
            (map.price, map.regular, map.discount),
            (Some(4.99), None, 0)
        );
        let next = &list[0];
        assert!(next.coming_soon && next.free && next.price.is_none());
        // not signed in, prices not known: everything not secret, nothing told
        let list = dlc_from(&product(), &Value::Null, None, None, &HashMap::new(), now);
        assert_eq!(list.len(), 4);
        assert!(
            list.iter()
                .all(|d| d.owned.is_none() && d.installed.is_none())
        );
        assert!(list.iter().all(|d| d.price.is_none()));
    }

    #[test]
    fn gogs_dates_and_addresses() {
        assert_eq!(
            date("2023-09-26T00:50:00+0200"),
            Some((1_695_686_400, "26 Sep, 2023".into()))
        );
        assert_eq!(
            date("2000-02-29"),
            Some((951_782_400, "29 Feb, 2000".into()))
        );
        assert_eq!(date("soon"), None);
        assert_eq!(
            web("//x.gog-statics.com/a.jpg").as_deref(),
            Some("https://x.gog-statics.com/a.jpg")
        );
        assert_eq!(web("http://x/a.jpg"), None);
        assert_eq!(
            tile("//images-2.gog-statics.com/short_glx_logo_2x.jpg"),
            None
        );
    }
}
