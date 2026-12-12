//! Game details from Steam's public store API (`store.steampowered.com/api/appdetails`), cached on
//! disk for a week. When the network fails, an older cached copy is used.

use ludrift_core::text::plain_from_html;
use ludrift_core::{GameDetails, News, Rating, Review, ReviewPage, ReviewQuery, Trailer};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, SystemTime};

const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub fn details(id: &str, cache_dir: &Path) -> Result<Option<GameDetails>, String> {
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
        return Ok(parse(data));
    }
    match fetch(id) {
        Ok(data) => {
            let _ = std::fs::create_dir_all(cache_dir);
            let _ = std::fs::write(&file, data.to_string());
            Ok(parse(&data))
        }
        Err(e) => match cached {
            Some(data) => Ok(parse(&data)),
            None => Err(e),
        },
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
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let host = url.split('/').nth(2).unwrap_or(url);
    let fetched = agent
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
        });
    match fetched {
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

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Steam's reviews of an app: the summary as a rating, and the most helpful reviews.
pub fn reviews(id: &str, cache_dir: &Path) -> Result<(Option<Rating>, Vec<Review>), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let v = cached_json(
        &format!(
            "https://store.steampowered.com/appreviews/{id}?json=1&filter=all&language=all&purchase_type=all&num_per_page=20"
        ),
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
    let cursor = v["cursor"]
        .as_str()
        .filter(|c| !c.is_empty() && Some(*c) != q.cursor.as_deref())
        .filter(|_| v["reviews"].as_array().is_some_and(|a| !a.is_empty()))
        .map(str::to_string);
    Ok(ReviewPage { reviews, cursor })
}

/// Steam's review address for a query.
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
    let mut url = format!(
        "https://store.steampowered.com/appreviews/{id}?json=1&purchase_type=all&num_per_page=20&filter={}&language={language}&review_type={}&filter_offtopic_activity={}&cursor={}",
        if q.newest { "recent" } else { "all" },
        match q.positive {
            Some(true) => "positive",
            Some(false) => "negative",
            None => "all",
        },
        if q.with_bombs { 0 } else { 1 },
        encode(q.cursor.as_deref().unwrap_or("*")),
    );
    if let Some(h) = q.min_hours {
        url.push_str(&format!("&playtime_filter_min={h}"));
    }
    url
}

/// A short, stable hash for cache names (FNV-1a).
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn parse_reviews(v: &Value) -> (Option<Rating>, Vec<Review>) {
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

/// Steam's news for a game (announcements and press), newest first. Kept six hours.
pub fn news(id: &str, cache_dir: &Path) -> Result<Vec<News>, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("“{id}” isn't a Steam app id"));
    }
    let v = cached_json(
        &format!(
            "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={id}&count=8&format=json"
        ),
        &cache_dir.join(format!("news-full-{id}.json")),
        Duration::from_secs(6 * 60 * 60),
    )?;
    Ok(parse_news(&v))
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
            // the developers' own posts open on Steam's news page
            let url = if n["feed_type"].as_u64() == Some(1) && app > 0 && !gid.is_empty() {
                format!("https://store.steampowered.com/news/app/{app}/view/{gid}")
            } else {
                n["url"].as_str()?.replace(' ', "%20")
            };
            if !url.starts_with("https://") {
                return None;
            }
            // tags become spaces, so list items don't run together ("Patch Notes Added …")
            let contents = n["contents"].as_str().unwrap_or("").replace('[', " [");
            let summary = plain_from_bbcode(&plain_from_html(&contents))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            // the start of the post: about 300 characters, cut at a word
            let summary = if summary.chars().count() > 300 {
                let cut: String = summary.chars().take(300).collect();
                let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a);
                format!("{}…", cut.trim_end_matches([',', '.', ';', ':']))
            } else {
                summary
            };
            Some(News {
                title,
                url,
                date: n["date"].as_i64(),
                source: n["feedlabel"].as_str().unwrap_or("").to_string(),
                summary,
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
    Some(GameDetails {
        kind: d["type"].as_str().map(str::to_string),
        description: text(&d["about_the_game"]).or_else(|| text(&d["short_description"])),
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
                        Some(Trailer {
                            name: x["name"].as_str().unwrap_or("Trailer").to_string(),
                            stream: stream.to_string(),
                            thumbnail: x["thumbnail"].as_str().map(str::to_string),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        website: d["website"]
            .as_str()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .map(str::to_string),
        native_linux: d["platforms"]["linux"].as_bool().unwrap_or(false),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {

    #[test]
    fn review_queries_become_steam_addresses() {
        let all = review_url("367520", &ReviewQuery::default());
        assert!(
            all.contains(
                "filter=all&language=all&review_type=all&filter_offtopic_activity=1&cursor=%2A"
            ),
            "{all}"
        );
        let q = ReviewQuery {
            positive: Some(false),
            language: Some("italian".into()),
            newest: true,
            with_bombs: true,
            min_hours: Some(10),
            cursor: Some("AoJ4+abc=".into()),
        };
        let url = review_url("367520", &q);
        assert!(
            url.contains("filter=recent&language=italian&review_type=negative&filter_offtopic_activity=0&cursor=AoJ4%2Babc%3D&playtime_filter_min=10"),
            "{url}"
        );
        // a language that isn't a plain word is ignored
        let odd = ReviewQuery {
            language: Some("en&x=1".into()),
            ..Default::default()
        };
        assert!(review_url("1", &odd).contains("language=all"));
    }

    #[test]
    fn news_posts_read() {
        let v = serde_json::json!({"appnews": {"newsitems": [
            {"gid": "18", "title": "Patch 1.5 Now Live", "url": "https://x/a", "contents": "[b]Patch[/b] notes <a href=\"https://y\">here</a>", "feedlabel": "Community Announcements", "date": 1774585536, "feed_type": 1, "appid": 367520},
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
