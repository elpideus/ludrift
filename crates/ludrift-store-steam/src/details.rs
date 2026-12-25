//! Game details from Steam's public store API (`store.steampowered.com/api/appdetails`), cached on
//! disk for a week. When the network fails, an older cached copy is used.

mod bbcode;

use ludrift_core::rich::{Block, blocks_from_html, plain_text, web_address};
use ludrift_core::text::plain_from_html;
use ludrift_core::{GameDetails, News, Rating, Review, ReviewPage, ReviewQuery, Trailer};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub fn details(id: &str, cache_dir: &Path) -> Result<Option<GameDetails>, String> {
    Ok(parse(&entry(id, cache_dir)?))
}

/// The DLC the store's page lists for a game (`dlc`), from the same answer as its details.
pub fn dlc_ids(id: &str, cache_dir: &Path) -> Result<Vec<u64>, String> {
    let entry = entry(id, cache_dir)?;
    Ok(entry["data"]["dlc"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .collect())
}

/// The store API's answer for an app, kept a week; offline, the older copy.
fn entry(id: &str, cache_dir: &Path) -> Result<Value, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let file = cache_dir.join(format!("{id}.json"));
    let cached = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < FRESH_FOR);
    if let (true, Some(data)) = (fresh, &cached) {
        return Ok(data.clone());
    }
    match fetch(id) {
        Ok(data) => {
            let _ = std::fs::create_dir_all(cache_dir);
            let _ = std::fs::write(&file, data.to_string());
            Ok(data)
        }
        Err(e) => cached.ok_or(e),
    }
}

/// A JSON answer from the web, kept in `file` for `fresh_for`. When the network fails, an older
/// copy is used.
pub fn cached_json(url: &str, file: &Path, fresh_for: Duration) -> Result<Value, String> {
    let cached = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for);
    if let (true, Some(v)) = (fresh, &cached) {
        return Ok(v.clone());
    }
    match get_json(url) {
        Ok(v) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, v.to_string());
            Ok(v)
        }
        Err(e) => cached.ok_or(e),
    }
}

/// A JSON answer from the web, not kept.
pub fn get_json(url: &str) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let host = url.split('/').nth(2).unwrap_or(url);
    agent
        .get(url)
        .call()
        .map_err(|e| format!("{host} didn't answer: {e}"))
        .and_then(|mut r| {
            r.body_mut()
                .read_to_string()
                .map_err(|e| format!("{host}: unreadable answer: {e}"))
        })
        .and_then(|t| {
            serde_json::from_str::<Value>(&t)
                .map_err(|_| format!("{host} answered with a web page, not data"))
        })
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Steam's reviews of an app: the summary as a rating, and the most helpful reviews.
pub fn reviews(id: &str, cache_dir: &Path) -> Result<(Option<Rating>, Vec<Review>), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let v = cached_json(
        &review_url(id, &ReviewQuery::default()),
        &cache_dir.join(format!("reviews-{id}.json")),
        DAY,
    )?;
    Ok(parse_reviews(&v))
}

/// A page of reviews as the query asks (kept a day per query and page).
pub fn review_page(id: &str, q: &ReviewQuery, cache_dir: &Path) -> Result<ReviewPage, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let url = review_url(id, q);
    // one cache file per query and page
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let v = cached_json(
        &url,
        &cache_dir.join(format!("reviews-{id}-{:016x}.json", fnv(query))),
        DAY,
    )?;
    let (_, mut reviews) = parse_reviews(&v);
    if let Some(h) = q.min_hours {
        reviews.retain(|r| r.playtime_minutes >= u64::from(h) * 60);
    }
    let v = &v["response"];
    let cursor = v["cursor"]
        .as_str()
        .filter(|c| !c.is_empty() && Some(*c) != q.cursor.as_deref())
        .filter(|_| v["reviews"].as_array().is_some_and(|a| !a.is_empty()))
        .map(str::to_string);
    Ok(ReviewPage { reviews, cursor })
}

/// Steam's review address for a query: its public review service (`IUserReviewsService/
/// GetAppReviews`, no key), which replaced `store.steampowered.com/appreviews`. Its filters are
/// numbers: `filter` 1 is newest first, `review_type` 1 positive and 2 negative.
fn review_url(id: &str, q: &ReviewQuery) -> String {
    let encode = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    let language = q
        .language
        .as_deref()
        .filter(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_lowercase()))
        .unwrap_or("all");
    let mut input = serde_json::json!({
        "appid": id.parse::<u64>().unwrap_or(0),
        "num_per_page": 20,
        "languages": [language],
    });
    if q.newest {
        input["filter"] = 1.into();
    }
    if let Some(up) = q.positive {
        input["review_type"] = if up { 1 } else { 2 }.into();
    }
    if q.with_bombs {
        input["filter_offtopic_activity"] = false.into();
    }
    if let Some(c) = q.cursor.as_deref().filter(|c| *c != "*") {
        input["cursor"] = c.into();
    }
    format!(
        "https://api.steampowered.com/IUserReviewsService/GetAppReviews/v1/?input_json={}",
        encode(&input.to_string())
    )
}

/// A short, stable hash for cache names (FNV-1a).
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn parse_reviews(v: &Value) -> (Option<Rating>, Vec<Review>) {
    // the service's answer is wrapped (the old address's wasn't)
    let v = if v.get("response").is_some() {
        &v["response"]
    } else {
        v
    };
    let s = &v["query_summary"];
    let total = s["total_reviews"].as_u64().unwrap_or(0);
    let positive = s["total_positive"].as_u64().unwrap_or(0);
    let rating = (total > 0).then(|| {
        Rating::from_percent(
            positive as f64 * 100.0 / total as f64,
            total,
            s["review_score_desc"].as_str().map(str::to_string),
        )
    });
    let list = v["reviews"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let text = r["review"].as_str()?.trim().to_string();
                    (!text.is_empty()).then(|| Review {
                        positive: r["voted_up"].as_bool().unwrap_or(false),
                        text: plain_from_bbcode(&text),
                        playtime_minutes: r["author"]["playtime_at_review"]
                            .as_u64()
                            .or_else(|| r["author"]["playtime_forever"].as_u64())
                            .unwrap_or(0),
                        helpful: r["votes_up"].as_u64().unwrap_or(0),
                        date: r["timestamp_created"].as_i64(),
                        language: r["language"].as_str().map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (rating, list)
}

/// Steam's news for a game (announcements and press), newest first, whole posts. Kept six hours.
pub fn news(id: &str, cache_dir: &Path) -> Result<Vec<News>, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let v = cached_json(
        &format!(
            "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={id}&count=20&maxlength=0&format=json"
        ),
        &cache_dir.join(format!("news-whole-{id}.json")),
        Duration::from_secs(6 * 60 * 60),
    )?;
    Ok(parse_news(&v))
}

/// A post as blocks: the developers' posts are BBCode; the press's are HTML, or plain text.
fn post_blocks(contents: &str, bbcode: bool) -> Vec<Block> {
    let lower = contents.to_ascii_lowercase();
    let html = [
        "<p", "<br", "<img", "<a ", "<div", "<ul", "<h1", "<h2", "<h3",
    ]
    .iter()
    .any(|t| lower.contains(t));
    if html && !bbcode {
        blocks_from_html(&bbcode::with_addresses(contents))
    } else {
        bbcode::blocks(contents)
    }
}

/// The start of a post: about 300 characters of its words, cut at a word.
fn summary_of(body: &[Block]) -> String {
    let words = plain_text(body)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if words.chars().count() <= 300 {
        return words;
    }
    let cut: String = words.chars().take(300).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':']))
}

/// A post's first picture: a picture, else a video's still.
fn first_picture(body: &[Block]) -> Option<String> {
    body.iter()
        .find_map(|b| match b {
            Block::Image { url, .. } => Some(url.clone()),
            _ => None,
        })
        .or_else(|| {
            body.iter().find_map(|b| match b {
                Block::Video { poster, .. } => poster.clone(),
                _ => None,
            })
        })
}

fn parse_news(v: &Value) -> Vec<News> {
    v["appnews"]["newsitems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| {
            let title = n["title"].as_str()?.trim().to_string();
            let app = n["appid"].as_u64().unwrap_or(0);
            let gid = n["gid"].as_str().unwrap_or("");
            let official = n["feed_type"].as_u64() == Some(1)
                || n["feedname"].as_str() == Some("steam_community_announcements");
            // the developers' own posts open on Steam's news page
            let url = if official && app > 0 && !gid.is_empty() {
                format!("https://store.steampowered.com/news/app/{app}/view/{gid}")
            } else {
                n["url"].as_str()?.replace(' ', "%20")
            };
            if !url.starts_with("https://") {
                return None;
            }
            let body = post_blocks(n["contents"].as_str().unwrap_or(""), official);
            Some(News {
                title,
                url,
                date: n["date"].as_i64(),
                source: n["feedlabel"].as_str().unwrap_or("").to_string(),
                summary: summary_of(&body),
                image: first_picture(&body),
                official,
                body,
            })
        })
        .collect()
}

/// Steam reviews use BBCode ([b], [url=…]): the tags go, the words stay.
fn plain_from_bbcode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            let tag: String = chars.clone().take_while(|&x| x != ']').collect();
            let is_tag = tag.len() < 40
                && !tag.is_empty()
                && tag
                    .trim_start_matches('/')
                    .chars()
                    .next()
                    .is_some_and(|x| x.is_ascii_alphabetic() || x == '*');
            if is_tag && chars.clone().nth(tag.len()) == Some(']') {
                for _ in 0..=tag.len() {
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// The players' rating from SteamSpy's counts of positive and negative reviews, for when Steam's
/// own reviews can't be read (Steam sometimes redirects that address).
pub fn steamspy_rating(id: &str, cache_dir: &Path) -> Option<Rating> {
    let v = cached_json(
        &format!("https://steamspy.com/api.php?request=appdetails&appid={id}"),
        &cache_dir.join(format!("steamspy-{id}.json")),
        DAY,
    )
    .ok()?;
    let pos = v["positive"].as_u64()?;
    let neg = v["negative"].as_u64().unwrap_or(0);
    let total = pos + neg;
    (total > 0).then(|| Rating::from_percent(pos as f64 * 100.0 / total as f64, total, None))
}

/// ProtonDB's tier for an app ("platinum", "gold", "silver", "bronze", "borked").
pub fn protondb(id: &str, cache_dir: &Path) -> Option<String> {
    let v = cached_json(
        &format!("https://www.protondb.com/api/v1/reports/summaries/{id}.json"),
        &cache_dir.join(format!("protondb-{id}.json")),
        DAY,
    )
    .ok()?;
    v["tier"]
        .as_str()
        .filter(|t| !t.is_empty() && *t != "pending")
        .map(str::to_string)
}

/// Where a game's logo sits on its wide art, from steamcmd.net's copy of Steam's app info (for
/// games Ludrift's own Steam hasn't met; only the app id is sent). Kept a month.
pub fn logo_spot(id: &str, cache_dir: &Path) -> Option<ludrift_core::LogoSpot> {
    logo_spot_in(&app_info(id, cache_dir).ok()??)
}

/// The game's logo on Steam's servers (English, the larger one when there is one), from a copy of
/// Steam's app info on the web (steamcmd.net, kept a month).
pub fn logo(id: &str, cache_dir: &Path) -> Option<String> {
    logo_in(id, &app_info(id, cache_dir).ok()??)
}

/// A game's pictures on Steam's servers by kind (cover, hero, logo, icon), the best of each first,
/// from the same copy of its app info. A kind it doesn't have isn't there.
pub fn pictures(id: &str, cache_dir: &Path) -> Result<Pictures, String> {
    let app = app_info(id, cache_dir)?;
    Ok(app.map(|a| pictures_in(id, &a)).unwrap_or_default())
}

/// Addresses by kind of picture.
pub type Pictures = BTreeMap<&'static str, Vec<String>>;

/// The DLC Steam's app info lists for a game (`extended/listofdlc`), from steamcmd.net's copy.
pub fn web_dlc_ids(id: &str, cache_dir: &Path) -> Option<Vec<u64>> {
    let app = app_info(id, cache_dir).ok()??;
    let list = &app["extended"]["listofdlc"];
    let text = list
        .as_str()
        .map(str::to_string)
        .or_else(|| list.as_u64().map(|n| n.to_string()))?;
    Some(
        text.split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect(),
    )
}

/// A copy of Steam's app info for an app, from steamcmd.net (kept a month). `None`: it knows no such
/// app.
fn app_info(id: &str, cache_dir: &Path) -> Result<Option<Value>, String> {
    let v = cached_json(
        &format!("https://api.steamcmd.net/v1/info/{id}"),
        &cache_dir.join(format!("appinfo-{id}.json")),
        DAY * 30,
    )?;
    Ok(Some(v["data"][id].clone()).filter(|a| a.is_object()))
}

/// Where Steam's servers keep a game's library pictures.
fn assets_of(id: &str) -> String {
    format!("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{id}/")
}

/// The files of a library picture in an app's info: `common/library_assets_full/<asset>`, English
/// and the larger one first, another language's when there's no English one; else the plain names
/// older games have (`plain`).
fn asset(app: &Value, asset: &str, plain: &[&str]) -> Vec<String> {
    let full = &app["common"]["library_assets_full"][asset];
    let sizes = [&full["image2x"], &full["image"]];
    let file = |v: &Value| v.as_str().map(String::from);
    let mut files: Vec<String> = sizes.iter().filter_map(|s| file(&s["english"])).collect();
    if files.is_empty() {
        let any = |s: &&Value| s.as_object().and_then(|o| o.values().find_map(file));
        files.extend(sizes.iter().filter_map(any));
    }
    if files.is_empty() && app["common"]["library_assets"][asset].is_string() {
        files.extend(plain.iter().map(|p| p.to_string()));
    }
    files
}

/// The logo in an app's info, the plain `logo.png` of older games too.
fn logo_in(id: &str, app: &Value) -> Option<String> {
    let file = asset(app, "library_logo", &["logo.png"])
        .into_iter()
        .next()?;
    Some(format!("{}{file}", assets_of(id)))
}

fn pictures_in(id: &str, app: &Value) -> Pictures {
    let base = assets_of(id);
    let kept = |name: &str, plain: &[&str]| -> Vec<String> {
        let files = asset(app, name, plain);
        files.iter().map(|f| format!("{base}{f}")).collect()
    };
    // the program's own icon has larger sizes in it, and no ground; the other is 32 pixels wide
    let icons = [("clienticon", "ico"), ("icon", "jpg")]
        .into_iter()
        .filter_map(|(field, ext)| {
            let hash = app["common"][field].as_str().filter(|h| !h.is_empty())?;
            Some(format!(
                "https://shared.akamai.steamstatic.com/community_assets/images/apps/{id}/{hash}.{ext}"
            ))
        })
        .collect();
    Pictures::from([
        (
            "cover",
            kept(
                "library_capsule",
                &["library_600x900_2x.jpg", "library_600x900.jpg"],
            ),
        ),
        ("hero", kept("library_hero", &["library_hero.jpg"])),
        ("logo", kept("library_logo", &["logo.png"])),
        ("icon", icons),
    ])
    .into_iter()
    .filter(|(_, found)| !found.is_empty())
    .collect()
}

/// The logo spot in an app's info: `common/library_assets/logo_position`.
fn logo_spot_in(app: &Value) -> Option<ludrift_core::LogoSpot> {
    let p = &app["common"]["library_assets"]["logo_position"];
    let number = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse().ok())
            .or_else(|| v.as_f64().map(|f| f as f32))
    };
    Some(ludrift_core::LogoSpot {
        pinned: p["pinned_position"].as_str()?.to_string(),
        width_pct: number(&p["width_pct"])?,
        height_pct: number(&p["height_pct"])?,
    })
}

/// The app's entry of the API's answer: `{"success": true, "data": {…}}`.
fn fetch(id: &str) -> Result<Value, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let body = agent
        .get(format!(
            "https://store.steampowered.com/api/appdetails?appids={id}&l=english"
        ))
        .call()
        .map_err(|e| format!("Steam's store didn't answer: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Steam's store sent an unreadable answer: {e}"))?;
    let mut all: Value =
        serde_json::from_str(&body).map_err(|e| format!("Steam's store sent bad JSON: {e}"))?;
    Ok(all.get_mut(id).map(Value::take).unwrap_or(Value::Null))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(plain_from_html).filter(|s| !s.is_empty())
}

/// A requirements list without the heading Steam puts in it ("Minimum:"): the page shows its own.
fn requirement(v: &Value, heading: &str) -> Option<String> {
    let text = text(v)?;
    let rest = text.strip_prefix(heading).unwrap_or(&text).trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// Turns the API's entry into [`GameDetails`]. `None` when Steam has no store page for it.
pub fn parse(entry: &Value) -> Option<GameDetails> {
    if entry.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let d = entry.get("data")?;
    let requirements = &d["pc_requirements"];
    // what the store's page shows: the detailed description (any section above "About This
    // Game", with its pictures, then that), else the about, else the short one
    let about = [
        &d["detailed_description"],
        &d["about_the_game"],
        &d["short_description"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .map(blocks_from_html)
    .find(|b| !b.is_empty())
    .unwrap_or_default();
    Some(GameDetails {
        title: d["name"].as_str().map(|n| n.trim().to_string()),
        kind: d["type"].as_str().map(str::to_string),
        description: text(&d["about_the_game"]).or_else(|| text(&d["short_description"])),
        about,
        developers: strings(&d["developers"]),
        publishers: strings(&d["publishers"]),
        release_date: d["release_date"]["date"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        genres: d["genres"]
            .as_array()
            .map(|g| {
                g.iter()
                    .filter_map(|x| x["description"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        requirements_minimum: requirement(&requirements["minimum"], "Minimum:"),
        requirements_recommended: requirement(&requirements["recommended"], "Recommended:"),
        screenshots: d["screenshots"]
            .as_array()
            .map(|s| {
                s.iter()
                    .filter_map(|x| x["path_full"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        trailers: d["movies"]
            .as_array()
            .map(|m| {
                m.iter()
                    .filter_map(|x| {
                        let stream = x["hls_h264"].as_str().or_else(|| x["dash_h264"].as_str())?;
                        // older answers had files: {"480": …, "max": …}
                        let file = |kind: &str| {
                            x[kind]["max"]
                                .as_str()
                                .or_else(|| x[kind]["480"].as_str())
                                .and_then(web_address)
                        };
                        // Steam keeps a few silent seconds of it beside the stream
                        let folder = stream
                            .rsplit_once('/')
                            .map(|(folder, _)| folder)
                            .filter(|f| f.contains("/store_trailers/"));
                        let preview = |ext: &str| folder.map(|f| format!("{f}/microtrailer.{ext}"));
                        Some(Trailer {
                            name: x["name"].as_str().unwrap_or("Trailer").to_string(),
                            stream: stream.to_string(),
                            thumbnail: x["thumbnail"].as_str().map(str::to_string),
                            mp4: file("mp4"),
                            webm: file("webm"),
                            preview_mp4: preview("mp4"),
                            preview_webm: preview("webm"),
                            youtube: None,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        website: d["website"]
            .as_str()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(str::to_string),
        header_image: d["header_image"].as_str().and_then(web_address),
        // as uploaded; Steam's own copy is darkened for its page
        background: d["background_raw"]
            .as_str()
            .or_else(|| d["background"].as_str())
            .and_then(web_address),
        native_linux: d["platforms"]["linux"].as_bool().unwrap_or(false),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_logo_spot_is_read_from_app_info() {
        let app = serde_json::json!({ "common": { "library_assets": { "logo_position":
            { "height_pct": "99.3", "pinned_position": "CenterCenter", "width_pct": "100" } } } });
        let spot = super::logo_spot_in(&app).unwrap();
        assert_eq!(spot.pinned, "CenterCenter");
        assert!((spot.height_pct - 99.3).abs() < 0.01 && spot.width_pct == 100.);
        assert!(super::logo_spot_in(&serde_json::json!({ "common": {} })).is_none());
        let app = serde_json::json!({ "common": { "library_assets_full": { "library_logo": {
            "image": { "english": "d18a/logo.png" },
            "image2x": { "english": "d18a/logo_2x.png" } } } } });
        assert_eq!(
            super::logo_in("4732690", &app).as_deref(),
            Some(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/4732690/d18a/logo_2x.png"
            )
        );
        let old = serde_json::json!({ "common": { "library_assets": { "library_logo": "en" } } });
        assert!(
            super::logo_in("10", &old)
                .unwrap()
                .ends_with("/apps/10/logo.png")
        );
        assert!(super::logo_in("10", &serde_json::json!({ "common": {} })).is_none());
    }

    #[test]
    fn an_apps_pictures_are_read_from_its_info() {
        let app = serde_json::json!({ "common": { "icon": "c19f", "clienticon": "a93a",
            "library_assets_full": {
                "library_capsule": {
                    "image": { "english": "library_600x900.jpg", "schinese": "cn.jpg" },
                    "image2x": { "english": "library_600x900_2x.jpg" } },
                // only in another language
                "library_hero": { "image": { "schinese": "library_hero_schinese.jpg" } } },
            "library_assets": { "library_logo": "en" } } });
        let found = super::pictures_in("268910", &app);
        let names = |kind: &str| -> Vec<&str> {
            let all = found.get(kind).into_iter().flatten();
            all.map(|u| u.rsplit('/').next().unwrap()).collect()
        };
        assert_eq!(
            names("cover"),
            ["library_600x900_2x.jpg", "library_600x900.jpg"]
        );
        assert_eq!(names("hero"), ["library_hero_schinese.jpg"]);
        assert_eq!(names("logo"), ["logo.png"]);
        assert_eq!(names("icon"), ["a93a.ico", "c19f.jpg"]);
        assert!(found["icon"][0].contains("/community_assets/images/apps/268910/"));
        // DiRT Showdown has an icon and nothing else
        let bare = serde_json::json!({ "common": { "icon": "cc23" } });
        let found = super::pictures_in("201700", &bare);
        assert_eq!(found.keys().collect::<Vec<_>>(), [&"icon"]);
    }

    #[test]
    fn review_queries_become_steam_addresses() {
        // the query Steam's review service is given
        let input = |url: &str| -> serde_json::Value {
            let json = url.split_once("input_json=").unwrap().1;
            let bytes = json.as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%' {
                    out.push(u8::from_str_radix(&json[i + 1..i + 3], 16).unwrap());
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            serde_json::from_slice(&out).unwrap()
        };
        let all = review_url("367520", &ReviewQuery::default());
        assert!(all.starts_with(
            "https://api.steampowered.com/IUserReviewsService/GetAppReviews/v1/?input_json="
        ));
        assert_eq!(
            input(&all),
            serde_json::json!({ "appid": 367520, "num_per_page": 20, "languages": ["all"] })
        );
        let q = ReviewQuery {
            positive: Some(false),
            language: Some("italian".into()),
            newest: true,
            with_bombs: true,
            min_hours: Some(10),
            cursor: Some("AoJ4+abc=".into()),
        };
        assert_eq!(
            input(&review_url("367520", &q)),
            serde_json::json!({
                "appid": 367520, "num_per_page": 20, "languages": ["italian"], "filter": 1,
                "review_type": 2, "filter_offtopic_activity": false, "cursor": "AoJ4+abc="
            })
        );
        // a language that isn't a plain word is ignored
        let odd = ReviewQuery {
            language: Some("en&x=1".into()),
            ..Default::default()
        };
        assert_eq!(input(&review_url("1", &odd))["languages"][0], "all");
    }

    #[test]
    fn the_review_services_answer_is_read() {
        let v = serde_json::json!({ "response": {
            "query_summary": { "total_reviews": 4, "total_positive": 3,
                "review_score_desc": "Positive" },
            "reviews": [{ "review": "Good.", "voted_up": true, "votes_up": 2,
                "timestamp_created": 1, "language": "english",
                "author": { "playtime_at_review": 90 } }],
            "cursor": "next"
        }});
        let (rating, reviews) = parse_reviews(&v);
        assert_eq!(rating.unwrap().reviews, 4);
        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0].playtime_minutes, 90);
    }

    #[test]
    fn news_posts_read() {
        let v = serde_json::json!({"appnews": {"newsitems": [
            {"gid": "18", "title": "Patch 1.5 Now Live", "url": "https://x/a", "contents": "[b]Patch[/b] notes [url=https://y]here[/url]", "feedlabel": "Community Announcements", "date": 1774585536, "feed_type": 1, "appid": 367520},
            {"gid": "19", "title": "Press piece", "url": "https://steamstore-a.akamaihd.net/news/externalpost/PC Gamer/19", "contents": "Words", "feedlabel": "PC Gamer", "date": 1770586182, "feed_type": 0, "appid": 367520},
            {"gid": "20", "title": "Bad link", "url": "javascript:x", "contents": "", "feed_type": 0, "appid": 367520}
        ]}});
        let news = parse_news(&v);
        assert_eq!(news.len(), 2);
        assert_eq!(
            news[0].url,
            "https://store.steampowered.com/news/app/367520/view/18"
        );
        assert_eq!(news[0].summary, "Patch notes here");
        assert_eq!(
            news[1].url,
            "https://steamstore-a.akamaihd.net/news/externalpost/PC%20Gamer/19"
        );
        assert_eq!(news[1].source, "PC Gamer");
        assert!(news[0].official && !news[1].official);
    }

    fn fixture(name: &str) -> Value {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    fn words(spans: &[ludrift_core::Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    /// What kind each block is, with its first words: "video", "paragraph: Jianghu…".
    fn outline(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match b {
                Block::Heading { text, .. } => format!("heading: {text}"),
                Block::Paragraph { spans } => {
                    format!(
                        "paragraph: {}",
                        words(spans).chars().take(24).collect::<String>()
                    )
                }
                Block::List { items, .. } => format!("list of {}", items.len()),
                Block::Quote { .. } => "quote".into(),
                Block::Image { .. } => "image".into(),
                Block::Video { .. } => "video".into(),
                Block::Rule => "rule".into(),
            })
            .collect()
    }

    #[test]
    fn where_winds_meet_keeps_its_videos_between_the_words() {
        // Steam's answer of December 2026, trimmed; its GIFs are silent looping videos now
        let d = parse(&fixture("appdetails-3564740.json")).unwrap();
        assert_eq!(
            outline(&d.about),
            [
                "video",
                "paragraph: Jianghu knows no bounds.",
                "paragraph: Gameplay content is enti",
                "video",
                "heading: A Living Open-World History",
                "paragraph: Jianghu knows no bounds.",
            ]
        );
        let Block::Video {
            webm,
            mp4,
            poster,
            looping,
        } = &d.about[0]
        else {
            panic!()
        };
        assert!(
            webm.as_deref()
                .unwrap()
                .ends_with("f6c04dcf8267cbf9eb80b68c6f0decb0.webm?t=1794552485")
        );
        assert!(
            mp4.as_deref()
                .unwrap()
                .ends_with("f6c04dcf8267cbf9eb80b68c6f0decb0.mp4?t=1794552485")
        );
        assert!(
            poster
                .as_deref()
                .unwrap()
                .ends_with(".poster.avif?t=1794552485")
        );
        assert!(looping);
        let Block::Paragraph { spans } = &d.about[1] else {
            panic!()
        };
        let bold: Vec<&str> = spans
            .iter()
            .filter(|s| s.bold)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(bold, ["No pay-to-win."]);
        // the plain text stays for the terminal and AI
        assert!(
            d.description
                .unwrap()
                .starts_with("Jianghu knows no bounds.")
        );
        assert!(d.header_image.unwrap().contains("header_alt_assets_11.jpg"));
        assert!(d.background.unwrap().contains("page_bg_raw.jpg"));
        let t = &d.trailers[0];
        assert!(t.stream.ends_with("hls_264_master.m3u8?t=1794539114"));
        assert_eq!(
            t.preview_webm.as_deref(),
            Some(
                "https://video.akamai.steamstatic.com/store_trailers/3564740/43645753/b5c360bb4bd8e051fc0abcd096abc8205ae88a15/1794537588/microtrailer.webm"
            )
        );
        assert!(
            t.preview_mp4
                .as_deref()
                .unwrap()
                .ends_with("/microtrailer.mp4")
        );
        assert_eq!((t.mp4.as_deref(), t.webm.as_deref()), (None, None));
    }

    #[test]
    fn hades_ii_keeps_its_picture_and_styles() {
        let d = parse(&fixture("appdetails-1145350.json")).unwrap();
        assert_eq!(
            outline(&d.about),
            [
                "video",
                "paragraph: The first-ever sequel fr",
                "heading: BATTLE BEYOND THE UNDERWORLD",
                "paragraph: As the immortal Princess",
                "paragraph: Thanks to a variety of p",
                "image",
                "heading: SIGNATURE SUPERGIANT STYLE",
                "paragraph: Rich, atmospheric presen",
            ]
        );
        let Block::Paragraph { spans } = &d.about[1] else {
            panic!()
        };
        assert!(spans.iter().any(|s| s.italic && s.text == "god-like "));
        let Block::Image { url, link } = &d.about[5] else {
            panic!()
        };
        assert!(url.ends_with("47ef79096a49518c61cc4a7e6aaae855.avif?t=1779901265"));
        assert_eq!(link, &None);
        // a video with only a webm
        let Block::Video { webm, mp4, .. } = &d.about[0] else {
            panic!()
        };
        assert!(webm.is_some() && mp4.is_none());
    }

    #[test]
    fn whole_news_posts_with_pictures() {
        let news = parse_news(&fixture("news-whole.json"));
        assert_eq!(news.len(), 6);

        // the press: HTML, its picture first
        let press = &news[0];
        assert!(!press.official);
        assert_eq!(
            press.image.as_deref(),
            Some("https://i.playground.ru/e/JbjfZ4_2dXK5lq2yOVnitg.jpeg")
        );
        assert_eq!(
            outline(&press.body)[..2],
            ["image", "paragraph: В тизере игры Where Wind"]
        );
        assert!(press.summary.starts_with("В тизере игры Where Winds Meet"));

        // the developers: BBCode, a picture only
        let showcase = &news[1];
        assert!(showcase.official);
        assert_eq!(
            showcase.image.as_deref(),
            Some(
                "https://clan.akamai.steamstatic.com/images/45573336/5835602c4f5d9ce62ba9e1f6f1182bf996e824f4.jpg"
            )
        );
        assert_eq!(outline(&showcase.body), ["image"]);
        assert_eq!(showcase.summary, "");

        // patch notes: no picture, Steam's escaped brackets
        let notes = &news[2];
        assert_eq!(notes.image, None);
        let Block::Paragraph { spans } = &notes.body[0] else {
            panic!()
        };
        assert!(spans[0].bold);
        assert_eq!(words(spans), "November 27, 2026 Fixes and Optimizations");
        let Block::Paragraph { spans } = &notes.body[1] else {
            panic!()
        };
        assert!(words(spans).contains("for Set: [Ebon Scales] looped"));
        assert!(notes.summary.contains("Set: [Ebon Scales]"));

        // a link and a picture at the end
        let vote = &news[3];
        assert!(vote.body.iter().any(|b| matches!(b, Block::Paragraph { spans }
            if spans.iter().any(|s| s.link.as_deref() == Some("https://store.steampowered.com/steamawards/nominations/2026/")))));
        assert!(matches!(vote.body.last(), Some(Block::Image { .. })));
        assert!(
            vote.summary
                .starts_with("Dear Wanderers, A year has passed")
        );

        // headings, a linked picture and YouTube previews
        let hades = &news[4];
        assert_eq!(
            outline(&hades.body),
            [
                "paragraph: Time flies! Somehow a fu",
                "paragraph: See below for a few exci",
                "image",
                "heading: Noclip Presents: Developing Hell II",
                "paragraph: We're excited to team up",
                "image",
                "paragraph: Please consider supporti",
                "heading: Ballads of the Underworld",
                "paragraph: Back in June, we put on ",
                "image",
                "paragraph: We're also planning to m",
            ]
        );
        assert_eq!(
            hades.body[2],
            Block::Image {
                url: "https://clan.akamai.steamstatic.com/images/43315153/0f50e2db80ea083a5e4aee744157ac9583c97375.png".into(),
                link: Some("https://clan.akamai.steamstatic.com/images/43315153/5c87c23476f4c30782d9eb589f6a02dbece7dacf.png".into())
            }
        );
        assert_eq!(
            hades.body[5],
            Block::Image {
                url: "https://img.youtube.com/vi/UWFfmD8n-xA/hqdefault.jpg".into(),
                link: Some("https://www.youtube.com/watch?v=UWFfmD8n-xA".into())
            }
        );

        // videos: the post's picture is the first one's still
        let cs = &news[5];
        assert_eq!(
            cs.image.as_deref(),
            Some(
                "https://clan.fastly.steamstatic.com/images/3381077/8e96d2f497ad35d8e7919ee24cfc3c97ebde0dff.png"
            )
        );
        assert!(matches!(
            &cs.body[0],
            Block::Video {
                looping: true,
                mp4: Some(_),
                webm: Some(_),
                ..
            }
        ));
        assert!(cs.body.iter().any(|b| matches!(b, Block::Heading { text, .. } if text == "PGL Major Singapore 2026 Tournament Items")));
    }
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({"success": true, "data": {
            "type": "game", "name": "Syberia",
            "about_the_game": "<p>Kate Walker &amp; the trains.</p>",
            "developers": ["Microids"], "publishers": ["Microids"],
            "release_date": {"coming_soon": false, "date": "19 May, 2011"},
            "genres": [{"id": "25", "description": "Adventure"}],
            "pc_requirements": {"minimum": "<strong>Minimum:</strong><br><ul><li>OS: Windows XP</li></ul>"},
            "screenshots": [{"id": 0, "path_full": "https://example.com/1.jpg"}],
            "movies": [{"id": 1, "name": "Trailer", "thumbnail": "https://example.com/t.jpg", "hls_h264": "https://example.com/m.m3u8"}],
            "website": "javascript:alert(1)"
        }})
    }

    #[test]
    fn parses_the_store_answer() {
        let d = parse(&sample()).unwrap();
        assert_eq!(d.kind.as_deref(), Some("game"));
        assert_eq!(d.description.as_deref(), Some("Kate Walker & the trains."));
        assert_eq!(d.developers, ["Microids"]);
        assert_eq!(d.release_date.as_deref(), Some("19 May, 2011"));
        assert_eq!(d.genres, ["Adventure"]);
        assert_eq!(d.requirements_minimum.as_deref(), Some("• OS: Windows XP"));
        assert_eq!(d.requirements_recommended, None);
        assert_eq!(d.trailers[0].stream, "https://example.com/m.m3u8");
        assert_eq!(d.website, None, "only web links");
        assert!(parse(&json!({"success": false})).is_none());
    }

    #[test]
    fn reviews_become_a_rating_and_plain_text() {
        let v = json!({"query_summary": {"review_score_desc": "Very Positive", "total_positive": 87, "total_reviews": 100},
            "reviews": [{"review": "[b]Great[/b] game. [url=https://x]link[/url] [i]8/10[/i]", "voted_up": true, "votes_up": 12,
                         "author": {"playtime_at_review": 600}, "timestamp_created": 1, "language": "english"},
                        {"review": "  ", "voted_up": false}]});
        let (rating, list) = parse_reviews(&v);
        let r = rating.unwrap();
        assert_eq!(r.stars, 4.5, "87 % is 4.5 stars");
        assert_eq!(r.summary.as_deref(), Some("Very Positive"));
        assert_eq!(list.len(), 1, "empty reviews are left out");
        assert_eq!(list[0].text, "Great game. link 8/10");
        assert_eq!(list[0].playtime_minutes, 600);
        assert_eq!(
            plain_from_bbcode("a [not a tag here and long enough to be text] b"),
            "a [not a tag here and long enough to be text] b"
        );
    }

    #[test]
    fn a_fresh_cache_is_used_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("46500.json"), sample().to_string()).unwrap();
        let d = details("46500", dir.path()).unwrap().unwrap();
        assert_eq!(d.publishers, ["Microids"]);
        assert!(details("../x", dir.path()).is_err());
    }
}
