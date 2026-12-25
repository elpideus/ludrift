//! Steam's shop window, for Ludrift's Store page: the front page, categories, search and any
//! game's page. No sign-in, no key; prices are the user's region's.
//!
//! Where it comes from:
//! - `store.steampowered.com/api/featured`: the games Steam features on its front page. Its answer
//!   also tells the region: the country in its `steamCountry` cookie (Steam picks it from the
//!   address), the currency in its prices. The region is kept a day (`region.json`).
//! - `api.steampowered.com/IStoreQueryService/Query`: lists of games, as the store's own pages ask
//!   for them: by tag, on sale, out lately, coming soon. `sort: 10` gives the top sellers first
//!   (undocumented; it's the order of the store's "Top Sellers" search).
//! - `ISteamChartsService/GetGamesByConcurrentPlayers`: the most played games now (Steam's own
//!   chart, store.steampowered.com/charts/mostplayed).
//! - `IStoreQueryService/SearchSuggestions`: the store's search box.
//! - `IStoreBrowseService/GetItems`: the featured games' details.
//!
//! These services need a country (`country_code`), so the region comes first; the old
//! `api/storesearch` gives nothing without one either. They give each picture's exact address:
//! newer games keep their pictures under hashed paths (`apps/<id>/<hash>/header.jpg`), and the
//! plain paths don't exist for them.
//!
//! As for a visitor who isn't signed in to Steam, games with adult-only sexual content or frequent
//! nudity (content descriptors 3 and 4) are left out.
//!
//! Kept in `~/.cache/ludrift/steam/storefront/`: the front page 3 hours, a category 6, a search 1.
//! Offline, the older copy.

use crate::details::cached_json;
use ludrift_core::{
    ActionError, NoInput, Registrar, Safety, StoreCategory, StoreHome, StoreItem, StoreSection,
    action, dirs,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const FEATURED: &str = "https://store.steampowered.com/api/featured?l=english";
pub(crate) const ASSETS: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";
/// Content descriptors Steam hides from visitors who aren't signed in: adult-only sexual content,
/// frequent nudity or sexual content.
pub(crate) const HIDDEN: [u64; 2] = [3, 4];
/// The query sort that puts the top sellers first.
const TOP_SELLERS: u32 = 10;
/// Games in a row of the front page.
const ROW: usize = 20;
/// Games in a category.
const CATEGORY: usize = 50;
/// Results of a search, at most.
const SEARCH: usize = 50;

/// The categories to browse by: Steam tags, by their ids.
const CATEGORIES: [(u32, &str); 16] = [
    (19, "Action"),
    (21, "Adventure"),
    (122, "RPG"),
    (9, "Strategy"),
    (599, "Simulation"),
    (492, "Indie"),
    (699, "Racing"),
    (701, "Sports"),
    (597, "Casual"),
    (1774, "Shooter"),
    (1695, "Open World"),
    (1662, "Survival"),
    (1667, "Horror"),
    (1664, "Puzzle"),
    (1685, "Co-op"),
    (113, "Free to Play"),
];

pub(crate) fn register(r: &mut Registrar) {
    r.action(action(
        "storefront.home",
        "Shows Steam's front page: the featured games, then top sellers, specials, most played, new releases and coming soon, with pictures and prices (may use the network).",
        Safety::Reads,
        |_, _: NoInput| home(&cache()).map_err(ActionError::Failed),
    ));
    r.action(action(
        "storefront.categories",
        "Lists the categories to browse Steam's store by (genres and tags), with their ids.",
        Safety::Reads,
        |_, _: NoInput| Ok(categories()),
    ));
    r.action(action(
        "storefront.category",
        "Shows a category's most popular games in Steam's store, up to 50, with pictures and prices (may use the network).",
        Safety::Reads,
        |_, i: CategoryInput| category(&i.id, &cache()).map_err(ActionError::Failed),
    ));
    r.action(action(
        "storefront.search",
        "Searches Steam's store for games and DLC, with pictures and prices (may use the network).",
        Safety::Reads,
        |_, i: SearchInput| search(&i.term, &cache()).map_err(ActionError::Failed),
    ));
    r.action(action(
        "storefront.details",
        "Shows any Steam game's store page details: description, developers, release date, genres, requirements, trailers, rating (may use the network).",
        Safety::Reads,
        // the Steam store's own details, as a library game's page has them
        |cx, i: AppInput| match cx.engine().store("steam") {
            Some(steam) => steam.details(i.app_id.trim()).map_err(ActionError::Failed),
            None => Ok(None),
        },
    ));
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CategoryInput {
    /// The category: its id from storefront categories (a Steam tag id), or its name.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchInput {
    /// What to look for: a game's name, or part of it.
    term: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppInput {
    /// The Steam app id.
    app_id: String,
}

pub(crate) fn cache() -> PathBuf {
    dirs::cache().join("steam/storefront")
}

/// The front page: the featured games, then the rows in their order. A row that can't be read is
/// left out; nothing at all is an error.
pub fn home(dir: &Path) -> Result<StoreHome, String> {
    let region = region(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let rows = [
        ("top-sellers", "Top sellers", Some(json!({}))),
        (
            "specials",
            "Specials",
            Some(json!({ "price_filters": { "min_discount_percent": 1 } })),
        ),
        ("most-played", "Most played", None),
        (
            "new-releases",
            "New releases",
            // out in the last 30 days (release_date_type 1: between the two dates)
            Some(json!({
                "released_only": true,
                "release_date_filter": {
                    "release_date_type": 1,
                    "start_date": now.saturating_sub(30 * 24 * 60 * 60),
                    "end_date": now,
                },
            })),
        ),
        (
            "coming-soon",
            "Coming soon",
            Some(json!({ "coming_soon_only": true })),
        ),
    ];
    let currency = region.currency.as_deref();
    let (featured, rows) = std::thread::scope(|s| {
        let region = &region;
        let featured = s.spawn(move || featured(region, dir));
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(id, title, filters)| {
                let file = dir.join(format!("{id}.json"));
                let items = s.spawn(move || match filters {
                    Some(f) => cached_json(&query_url(region, ROW, f), &file, 3 * HOUR)
                        .map(|v| query_items(&v, currency, false)),
                    None => cached_json(&charts_url(region), &file, 3 * HOUR)
                        .map(|v| chart_items(&v, currency)),
                });
                (id, title, items)
            })
            .collect();
        let rows: Vec<_> = rows
            .into_iter()
            .map(|(id, title, items)| (id, title, joined(items)))
            .collect();
        (joined(featured), rows)
    });
    let mut first_error = None;
    let mut sections = Vec::new();
    for (id, title, items) in rows {
        match items {
            Ok(mut items) => {
                items.truncate(ROW);
                sections.push(StoreSection {
                    id: id.into(),
                    title: title.into(),
                    items,
                });
            }
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    let featured = match featured {
        Ok(f) => f,
        Err(e) => {
            first_error.get_or_insert(e);
            Vec::new()
        }
    };
    if featured.is_empty() && sections.is_empty() {
        return Err(first_error.unwrap_or_else(|| "Steam's store has nothing to show.".into()));
    }
    Ok(StoreHome { featured, sections })
}

fn joined<T>(h: std::thread::ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    h.join()
        .unwrap_or_else(|_| Err("reading Steam's store stopped".into()))
}

/// The categories to browse by.
pub fn categories() -> Vec<StoreCategory> {
    CATEGORIES
        .iter()
        .map(|(id, name)| StoreCategory {
            id: id.to_string(),
            name: name.to_string(),
        })
        .collect()
}

/// A category's most popular games, top sellers first.
pub fn category(id: &str, dir: &Path) -> Result<StoreSection, String> {
    let (tag, title) = find_category(id)
        .ok_or_else(|| format!("“{id}” isn't a category. See: ludrift storefront categories"))?;
    let region = region(dir)?;
    let v = cached_json(
        &query_url(
            &region,
            CATEGORY,
            json!({ "tagids_must_match": [{ "tagids": [tag] }] }),
        ),
        &dir.join(format!("category-{tag}.json")),
        6 * HOUR,
    )?;
    let mut items = query_items(&v, region.currency.as_deref(), false);
    items.truncate(CATEGORY);
    Ok(StoreSection {
        id: tag.to_string(),
        title,
        items,
    })
}

/// A category by its tag id or its name; another Steam tag by its id.
fn find_category(id: &str) -> Option<(u32, String)> {
    let id = id.trim();
    if let Some((tag, name)) = CATEGORIES
        .iter()
        .find(|(tag, name)| tag.to_string() == id || name.eq_ignore_ascii_case(id))
    {
        return Some((*tag, name.to_string()));
    }
    let tag: u32 = id.parse().ok().filter(|t| *t > 0)?;
    Some((tag, format!("Tag {tag}")))
}

/// Games and DLC whose names match, the closest first.
pub fn search(term: &str, dir: &Path) -> Result<Vec<StoreItem>, String> {
    let term: String = term
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(100)
        .collect();
    if term.is_empty() {
        return Err("Nothing to search for.".into());
    }
    let region = region(dir)?;
    forget_old(dir, "search-", DAY);
    let input = json!({
        "context": context(&region),
        "search_term": term,
        "max_results": SEARCH,
        "filters": {
            "type_filters": { "include_games": true, "include_dlc": true },
            "content_descriptors_excluded": HIDDEN,
        },
        "use_spellcheck": true,
        "data_request": data_request(),
    });
    let v = cached_json(
        &service_url("IStoreQueryService/SearchSuggestions", &input),
        &dir.join(format!("search-{:016x}.json", fnv(&term.to_lowercase()))),
        HOUR,
    )?;
    Ok(query_items(&v, region.currency.as_deref(), true))
}

/// The featured games, in Steam's order.
fn featured(region: &Region, dir: &Path) -> Result<Vec<StoreItem>, String> {
    let v = cached_json(FEATURED, &dir.join("featured.json"), 3 * HOUR)?;
    let ids = featured_ids(&v);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let input = json!({
        "ids": ids.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
        "context": context(region),
        "data_request": data_request(),
    });
    let answer = cached_json(
        &service_url("IStoreBrowseService/GetItems", &input),
        &dir.join("featured-items.json"),
        3 * HOUR,
    )?;
    let items = query_items(&answer, region.currency.as_deref(), false);
    // in the front page's order
    Ok(ids
        .iter()
        .filter_map(|id| items.iter().find(|i| i.app_id == id.to_string()).cloned())
        .collect())
}

/// The apps of the front page's big capsules (`featured_win`), each once, ten at most.
fn featured_ids(v: &Value) -> Vec<u64> {
    let mut ids = Vec::new();
    for i in v["featured_win"].as_array().into_iter().flatten() {
        // type 0: an app (1 a package, 2 a bundle)
        if i["type"].as_u64().unwrap_or(0) != 0 {
            continue;
        }
        if let Some(id) = i["id"].as_u64().filter(|id| !ids.contains(id)) {
            ids.push(id);
        }
    }
    ids.truncate(10);
    ids
}

/// Where the user shops, as Steam tells from their address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Region {
    /// ISO 3166 code: IT.
    pub(crate) country: String,
    /// ISO 4217 code: EUR.
    pub(crate) currency: Option<String>,
}

/// The region, kept a day; the older copy when Steam can't be asked.
pub(crate) fn region(dir: &Path) -> Result<Region, String> {
    let file = dir.join("region.json");
    let old: Option<Region> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    if let Some(r) = &old
        && fresh(&file, DAY)
    {
        return Ok(r.clone());
    }
    match ask_region() {
        Ok(r) => {
            let _ = std::fs::create_dir_all(dir);
            if let Ok(text) = serde_json::to_string(&r) {
                let _ = std::fs::write(&file, text);
            }
            Ok(r)
        }
        Err(e) => old.ok_or(e),
    }
}

fn ask_region() -> Result<Region, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut answer = agent
        .get(FEATURED)
        .call()
        .map_err(|e| format!("Steam's store didn't answer: {e}"))?;
    let country = answer
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|c| c.to_str().ok())
        .find_map(country_in);
    let body = answer
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Steam's store sent an unreadable answer: {e}"))?;
    let v: Value = serde_json::from_str(&body)
        .map_err(|_| "Steam's store answered with a web page, not data".to_string())?;
    Ok(Region {
        country: country.ok_or("Steam's store didn't say which country this is")?,
        currency: currency_in(&v),
    })
}

/// The country in Steam's cookie: `steamCountry=IT%7C…; path=/`.
fn country_in(cookie: &str) -> Option<String> {
    let value = cookie.trim().strip_prefix("steamCountry=")?;
    let code: String = value
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    (code.len() == 2).then(|| code.to_ascii_uppercase())
}

/// The currency of the featured games' prices.
fn currency_in(featured: &Value) -> Option<String> {
    [
        "featured_win",
        "featured_linux",
        "featured_mac",
        "large_capsules",
    ]
    .iter()
    .flat_map(|k| featured[k].as_array().into_iter().flatten())
    .find_map(|i| i["currency"].as_str())
    .filter(|c| c.len() == 3 && c.chars().all(|x| x.is_ascii_uppercase()))
    .map(str::to_string)
}

pub(crate) fn context(region: &Region) -> Value {
    json!({ "language": "english", "country_code": region.country })
}

/// What the services tell of each game: pictures, release, platforms (and the best price, always).
fn data_request() -> Value {
    json!({ "include_assets": true, "include_release": true, "include_platforms": true })
}

/// Top-selling games that pass `filters`, games only, hidden content left out.
fn query_url(region: &Region, count: usize, mut filters: Value) -> String {
    filters["type_filters"] = json!({ "include_games": true });
    filters["content_descriptors_excluded"] = json!(HIDDEN);
    let input = json!({
        "query": { "start": 0, "count": count, "sort": TOP_SELLERS, "filters": filters },
        "context": context(region),
        "data_request": data_request(),
    });
    service_url("IStoreQueryService/Query", &input)
}

fn charts_url(region: &Region) -> String {
    let input = json!({ "context": context(region), "data_request": data_request() });
    service_url("ISteamChartsService/GetGamesByConcurrentPlayers", &input)
}

/// A Steam web service's address, its input as JSON.
pub(crate) fn service_url(method: &str, input: &Value) -> String {
    format!(
        "https://api.steampowered.com/{method}/v1/?input_json={}",
        encode(&input.to_string())
    )
}

/// The games of a store service's answer (`store_items`), in its order, each once.
fn query_items(v: &Value, currency: Option<&str>, dlc: bool) -> Vec<StoreItem> {
    once(
        v["response"]["store_items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| item(i, currency, dlc)),
    )
}

/// The games of Steam's chart of the most played, in its order.
fn chart_items(v: &Value, currency: Option<&str>) -> Vec<StoreItem> {
    once(
        v["response"]["ranks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| item(&r["item"], currency, false)),
    )
}

fn once(items: impl Iterator<Item = StoreItem>) -> Vec<StoreItem> {
    let mut list: Vec<StoreItem> = Vec::new();
    for i in items {
        if !list.iter().any(|x| x.app_id == i.app_id) {
            list.push(i);
        }
    }
    list
}

/// One of the store services' items as a tile. None: not a game (nor DLC, when `dlc`), not
/// shown in the store, or with hidden content.
fn item(i: &Value, currency: Option<&str>, dlc: bool) -> Option<StoreItem> {
    if i["success"].as_u64() != Some(1)
        || i["visible"].as_bool() == Some(false)
        || i["item_type"].as_u64().unwrap_or(0) != 0
    {
        return None;
    }
    // type 0: a game, 4: DLC (6 software, 10 hardware…)
    let is_dlc = match i["type"].as_u64().unwrap_or(0) {
        0 => false,
        4 if dlc => true,
        _ => return None,
    };
    let hidden = i["content_descriptorids"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| d.as_u64().is_some_and(|d| HIDDEN.contains(&d)));
    if hidden {
        return None;
    }
    let id = i["appid"].as_u64().or_else(|| i["id"].as_u64())?;
    let name = i["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())?;
    let picture = |key: &str| picture(i, key);
    let cost = cost(i);
    let platforms = &i["platforms"];
    Some(StoreItem {
        direct: None,
        app_id: id.to_string(),
        name: name.to_string(),
        header: picture("header"),
        capsule: picture("main_capsule"),
        // the plain one is 300×450
        portrait: picture("library_capsule_2x").or_else(|| picture("library_capsule")),
        hero: picture("library_hero"),
        price: cost.price,
        regular: cost.regular,
        discount: cost.discount,
        sale_ends: cost.ends,
        currency: currency
            .filter(|_| cost.price.is_some())
            .map(str::to_string),
        free: cost.free,
        coming_soon: i["release"]["is_coming_soon"].as_bool().unwrap_or(false),
        release: release(&i["release"]),
        released: i["release"]["steam_release_date"]
            .as_i64()
            .filter(|d| *d > 0),
        linux: platforms["steamos_linux"].as_bool().unwrap_or(false),
        windows: platforms["windows"].as_bool().unwrap_or(false),
        deck: match platforms["steam_deck_compat_category"].as_u64() {
            Some(3) => Some("Verified".into()),
            Some(2) => Some("Playable".into()),
            Some(1) => Some("Unsupported".into()),
            _ => None,
        },
        dlc: is_dlc,
    })
}

/// One of an item's pictures (`assets`), by its key: `header`, `main_capsule`…
pub(crate) fn picture(i: &Value, key: &str) -> Option<String> {
    let assets = &i["assets"];
    let format = assets["asset_url_format"].as_str()?;
    let file = assets[key].as_str().filter(|f| !f.is_empty())?;
    Some(format!("{ASSETS}{}", format.replace("${FILENAME}", file)))
}

/// What an item costs, from its best purchase option.
pub(crate) struct Cost {
    /// None: free, or no price.
    pub(crate) price: Option<f64>,
    /// None: no discount.
    pub(crate) regular: Option<f64>,
    pub(crate) discount: u8,
    /// When the discount ends (Unix seconds), when the store says.
    pub(crate) ends: Option<i64>,
    pub(crate) free: bool,
}

pub(crate) fn cost(i: &Value) -> Cost {
    let buy = &i["best_purchase_option"];
    // int64 comes as text
    let cents = |key: &str| -> Option<f64> {
        let v = &buy[key];
        let c = v
            .as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))?;
        Some(c as f64 / 100.0)
    };
    let free = i["is_free"].as_bool().unwrap_or(false);
    let price = cents("final_price_in_cents").filter(|_| !free);
    let discount = buy["discount_pct"]
        .as_u64()
        .filter(|_| price.is_some())
        .unwrap_or(0)
        .min(100) as u8;
    // the first to end, when several count
    let ends = buy["active_discounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| d["discount_end_date"].as_i64().filter(|t| *t > 0))
        .min()
        .filter(|_| discount > 0);
    Cost {
        price,
        regular: cents("original_price_in_cents").filter(|_| discount > 0),
        discount,
        ends,
        free,
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The release as the store writes it: "3 Sep, 2019", "April 2027", "Q2 2027", "2027",
/// "To be announced".
pub(crate) fn release(r: &Value) -> Option<String> {
    let message = r["custom_release_date_message"]
        .as_str()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_string);
    let date = r["steam_release_date"]
        .as_i64()
        .filter(|d| *d > 0)
        // the store's dates are Pacific time
        .map(|d| ymd(d - 7 * 60 * 60));
    let Some((y, m, d)) = date else {
        return message.or_else(|| match r["coming_soon_display"].as_str() {
            Some("text_tba") => Some("To be announced".into()),
            Some("text_comingsoon") => Some("Coming soon".into()),
            _ => None,
        });
    };
    let month = MONTHS[(m - 1) as usize];
    Some(match r["coming_soon_display"].as_str() {
        Some("date_year") => format!("{y}"),
        Some("date_quarter") => format!("Q{} {y}", (m - 1) / 3 + 1),
        Some("date_month") => format!("{month} {y}"),
        Some("text_tba" | "text_comingsoon") if message.is_some() => message?,
        _ => format!("{d} {}, {y}", &month[..3]),
    })
}

/// Year, month and day of a Unix time.
fn ymd(secs: i64) -> (i64, u32, u32) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn fresh(file: &Path, fresh_for: Duration) -> bool {
    std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for)
}

/// Removes the cached files whose names start so, older than `age`.
fn forget_old(dir: &Path, start: &str, age: Duration) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(start));
        if ours && !fresh(&path, age) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Percent-encoding for a query string.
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

/// A short, stable hash for cache names (FNV-1a).
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Value {
        let text = match name {
            "query" => include_str!("../samples/storefront/query.json"),
            "charts" => include_str!("../samples/storefront/charts.json"),
            "items" => include_str!("../samples/storefront/items.json"),
            "search" => include_str!("../samples/storefront/search.json"),
            "featured" => include_str!("../samples/storefront/featured.json"),
            _ => unreachable!(),
        };
        serde_json::from_str(text).unwrap()
    }

    fn italy() -> Region {
        Region {
            country: "IT".into(),
            currency: Some("EUR".into()),
        }
    }

    #[test]
    fn query_answers_become_tiles() {
        let items = query_items(&sample("query"), Some("EUR"), false);
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Spyro™ Reignited Trilogy",
                "Path of Exile 2",
                "iRacing",
                "The Witcher 4",
                "BioShock"
            ]
        );
        let spyro = &items[0];
        assert_eq!(spyro.app_id, "996580");
        assert_eq!(spyro.price, Some(3.99));
        assert_eq!(spyro.regular, Some(39.99));
        assert_eq!(spyro.discount, 90);
        assert_eq!(spyro.sale_ends, Some(1797530400));
        assert_eq!(spyro.released, Some(1567530000));
        assert_eq!(spyro.currency.as_deref(), Some("EUR"));
        assert_eq!(spyro.release.as_deref(), Some("3 Sep, 2019"));
        assert_eq!(spyro.deck.as_deref(), Some("Verified"));
        assert!(spyro.windows && !spyro.linux && !spyro.free && !spyro.coming_soon);
        assert_eq!(
            spyro.header.as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/996580/header.jpg?t=1797034079"
            )
        );
        assert_eq!(
            spyro.portrait.as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/996580/library_600x900_2x.jpg?t=1797034079"
            )
        );
        // free to play: no price
        let poe = &items[1];
        assert!(poe.free);
        assert_eq!((poe.price, poe.currency.as_deref()), (None, None));
        // a full price, no discount
        let iracing = &items[2];
        assert!(iracing.price.is_some_and(|p| p > 0.0));
        assert_eq!((iracing.regular, iracing.discount), (None, 0));
        assert_eq!(iracing.sale_ends, None);
        // coming, with no date yet; another in a year
        let witcher = &items[3];
        assert!(witcher.coming_soon);
        assert_eq!(witcher.price, None);
        assert_eq!(witcher.release.as_deref(), Some("To be announced"));
        // newer pictures have hashed paths: they're taken as they come
        assert!(
            witcher
                .hero
                .as_deref()
                .is_some_and(|h| h.contains("/5660540/")
                    && h.ends_with("/library_hero.jpg?t=1796997076")
                    && h.split('/').count() == 9)
        );
        assert_eq!(items[4].release.as_deref(), Some("2028"));
    }

    #[test]
    fn hardware_software_and_hidden_content_are_left_out() {
        let items = query_items(&sample("items"), Some("EUR"), false);
        // a game; not the adult-only game, the Steam Deck, nor a bundle that failed
        assert_eq!(items.len(), 1);
        let d = &items[0];
        assert_eq!(d.name, "Dropnauts");
        assert!(d.linux && d.windows);
        assert_eq!(
            (d.price, d.regular, d.discount),
            (Some(19.59), Some(24.49), 20)
        );
        assert_eq!(d.deck, None, "not rated");
        assert!(d.capsule.as_deref().is_some_and(|c| c.ends_with(
            "/5533400/c40e061a5a756a92ee7395f97d6e2b55492b6a60/capsule_616x353.jpg?t=1797271287"
        )));
        // the chart's software (Wallpaper Engine) goes, its games stay in order
        let chart = chart_items(&sample("charts"), Some("EUR"));
        let names: Vec<_> = chart.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Counter-Strike 2", "Dota 2"]);
        assert!(chart[0].free && chart[0].linux);
    }

    #[test]
    fn search_keeps_dlc_and_tells_it() {
        let items = query_items(&sample("search"), Some("EUR"), true);
        assert_eq!(items.len(), 2);
        assert!(!items[0].dlc);
        assert_eq!(items[0].name, "ELDEN RING");
        assert!(
            items[0]
                .portrait
                .as_deref()
                .is_some_and(|p| p.contains("library_600x900_2x.jpg"))
        );
        // Steam has no library pictures for this DLC
        assert_eq!(
            (items[1].portrait.as_ref(), items[1].hero.as_ref()),
            (None, None)
        );
        assert!(items[1].header.is_some());
        assert!(items[1].dlc);
        // elsewhere, DLC isn't a game
        assert_eq!(query_items(&sample("search"), None, false).len(), 1);
    }

    #[test]
    fn the_featured_answer_tells_ids_and_currency() {
        let v = sample("featured");
        assert_eq!(featured_ids(&v), [4893850, 5533400, 3585490], "each once");
        assert_eq!(currency_in(&v).as_deref(), Some("EUR"));
        assert_eq!(
            country_in("steamCountry=IT%7Cd766881ebc52f40715a8baac8817866f; path=/; secure")
                .as_deref(),
            Some("IT")
        );
        assert_eq!(
            country_in("sessionid=527a51ba85610acd5172a9c3; Path=/"),
            None
        );
        assert_eq!(country_in("steamCountry=; path=/"), None);
    }

    #[test]
    fn releases_read_like_the_store() {
        let r = |v: Value| release(&v);
        assert_eq!(
            r(json!({"steam_release_date": 1345568400})).as_deref(),
            Some("21 Aug, 2012")
        );
        // midnight Pacific time is still that day
        assert_eq!(
            r(json!({"steam_release_date": 1797321600})).as_deref(),
            Some("15 Dec, 2026")
        );
        assert_eq!(
            r(json!({"steam_release_date": 1806649200, "is_coming_soon": true, "coming_soon_display": "date_month"})).as_deref(),
            Some("April 2027")
        );
        assert_eq!(
            r(json!({"steam_release_date": 1806649200, "coming_soon_display": "date_quarter"}))
                .as_deref(),
            Some("Q2 2027")
        );
        assert_eq!(
            r(json!({"is_coming_soon": true, "custom_release_date_message": "Coming soon", "coming_soon_display": "text_comingsoon"})).as_deref(),
            Some("Coming soon")
        );
        assert_eq!(
            r(json!({"coming_soon_display": "text_tba"})).as_deref(),
            Some("To be announced")
        );
        assert_eq!(r(json!({})), None);
        assert_eq!(ymd(951_782_400), (2000, 2, 29));
    }

    #[test]
    fn queries_ask_for_games_in_the_region() {
        let url = query_url(
            &italy(),
            50,
            json!({ "tagids_must_match": [{ "tagids": [19] }] }),
        );
        assert!(url.starts_with(
            "https://api.steampowered.com/IStoreQueryService/Query/v1/?input_json=%7B"
        ));
        let input: Value =
            serde_json::from_str(&decode(url.split_once("input_json=").unwrap().1)).unwrap();
        assert_eq!(input["context"]["country_code"], "IT");
        assert_eq!(input["query"]["sort"], 10);
        assert_eq!(input["query"]["count"], 50);
        assert_eq!(
            input["query"]["filters"]["type_filters"]["include_games"],
            true
        );
        assert_eq!(
            input["query"]["filters"]["content_descriptors_excluded"],
            json!([3, 4])
        );
        assert_eq!(
            input["query"]["filters"]["tagids_must_match"][0]["tagids"][0],
            19
        );
        assert_eq!(input["data_request"]["include_assets"], true);
    }

    fn decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn categories_by_id_or_name() {
        assert_eq!(categories().len(), CATEGORIES.len());
        assert_eq!(
            categories()[0],
            StoreCategory {
                id: "19".into(),
                name: "Action".into()
            }
        );
        assert_eq!(find_category("19"), Some((19, "Action".into())));
        assert_eq!(
            find_category(" open world "),
            Some((1695, "Open World".into()))
        );
        assert_eq!(find_category("3810"), Some((3810, "Tag 3810".into())));
        assert_eq!(find_category("nope"), None);
        assert_eq!(find_category("0"), None);
    }

    /// What a fresh cache has: no network needed.
    fn cached(dir: &Path) {
        std::fs::write(
            dir.join("region.json"),
            r#"{"country":"IT","currency":"EUR"}"#,
        )
        .unwrap();
        let put = |file: &str, sample_name: &str| {
            std::fs::write(dir.join(file), sample(sample_name).to_string()).unwrap();
        };
        put("featured.json", "featured");
        put("featured-items.json", "items");
        for row in [
            "top-sellers",
            "specials",
            "new-releases",
            "coming-soon",
            "category-19",
        ] {
            put(&format!("{row}.json"), "query");
        }
        put("most-played.json", "charts");
    }

    #[test]
    fn a_fresh_cache_is_used_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        cached(dir.path());
        let home = home(dir.path()).unwrap();
        // the featured games GetItems knows, in Steam's order
        assert_eq!(home.featured.len(), 1);
        assert_eq!(home.featured[0].name, "Dropnauts");
        let rows: Vec<_> = home
            .sections
            .iter()
            .map(|s| (s.id.as_str(), s.title.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("top-sellers", "Top sellers"),
                ("specials", "Specials"),
                ("most-played", "Most played"),
                ("new-releases", "New releases"),
                ("coming-soon", "Coming soon"),
            ]
        );
        assert_eq!(home.sections[2].items[0].name, "Counter-Strike 2");
        let action = category("action", dir.path()).unwrap();
        assert_eq!(
            (action.id.as_str(), action.title.as_str()),
            ("19", "Action")
        );
        assert_eq!(action.items.len(), 5);
        assert!(category("nothing like it", dir.path()).is_err());
        assert!(search("   ", dir.path()).is_err());
    }

    #[test]
    fn old_searches_are_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("search-1.json");
        std::fs::write(&old, "{}").unwrap();
        std::fs::write(dir.path().join("region.json"), "{}").unwrap();
        forget_old(dir.path(), "search-", Duration::ZERO);
        assert!(!old.exists());
        assert!(dir.path().join("region.json").exists());
    }
}
