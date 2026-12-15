//! What players and critics think of a game:
//!
//! - **Steam**: its players' score, all time and over the last 30 days, from Steam's public review
//!   service (`IUserReviewsService/GetAppReviews`, no key; it replaced `store.steampowered.com/
//!   appreviews`, which now sends everyone to the store's front page). Reviews of Steam purchases in
//!   every language, review bombs left out: what Steam's store page shows.
//! - **Metacritic**: its critics' and users' scores, from the data its own site reads
//!   (`backend.metacritic.com`, no key). The game's page is the one Steam links to, else the one
//!   named like the game, when its title is the game's.

use crate::{DAY, Get, encode, fetch, kept, name_forms, plain, without_edition};
use ludrift_core::{Critics, Score};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MONTH: i64 = 30 * 24 * 60 * 60;
/// Steam shows a recent score only from this many reviews.
const RECENT_FROM: u64 = 10;

/// The scores of the game `name` (and Steam's, with its Steam app id).
pub fn critics(name: &str, steam_id: Option<&str>, cache_dir: &Path) -> Result<Critics, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    critics_with(name, steam_id, now, cache_dir, &fetch)
}

pub(crate) fn critics_with(
    name: &str,
    steam_id: Option<&str>,
    now: i64,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Critics, String> {
    let steam_id = steam_id
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
    let mut scores = Vec::new();
    let mut errors = Vec::new();
    let mut asked = 0;
    if let Some(id) = steam_id {
        asked += 1;
        match kept(
            &cache_dir.join(format!("critics-steam-{id}.json")),
            DAY,
            || steam(id, now, get),
        ) {
            Ok(list) => scores.extend(list),
            Err(e) => errors.push(e),
        }
    }
    let key = match steam_id {
        Some(id) => id.to_string(),
        None => slug(name),
    };
    if !key.is_empty() {
        asked += 1;
        match kept(
            &cache_dir.join(format!("critics-metacritic-{key}.json")),
            DAY,
            || metacritic(name, steam_id, get),
        ) {
            Ok(list) => scores.extend(list),
            Err(e) => errors.push(e),
        }
    }
    if asked > 0 && errors.len() == asked {
        return Err(errors.join(" "));
    }
    Ok(Critics {
        scores,
        time_to_beat: None,
    })
}

/// Steam's score over all time, and over the last 30 days when there are enough reviews.
fn steam(id: &str, now: i64, get: &Get<'_>) -> Result<Vec<Score>, String> {
    let appid: u64 = id
        .parse()
        .map_err(|_| format!("“{id}” isn't a Steam app id."))?;
    let ask = |input: Value| -> Result<Option<Value>, String> {
        let url = format!(
            "https://api.steampowered.com/IUserReviewsService/GetAppReviews/v1/?input_json={}",
            encode(&input.to_string())
        );
        get(&url)?
            .map(|text| {
                serde_json::from_str::<Value>(&text)
                    .map_err(|_| "Steam sent no review summary.".to_string())
            })
            .transpose()
    };
    let query = json!({ "appid": appid, "num_per_page": 1, "languages": ["all"] });
    let mut recent = query.clone();
    recent["date_range_start"] = json!(now - MONTH);
    recent["date_range_end"] = json!(now);
    let mut list = Vec::new();
    list.extend(ask(query)?.and_then(|v| steam_score(&v, id, false)));
    list.extend(
        ask(recent)?
            .and_then(|v| steam_score(&v, id, true))
            .filter(|s| s.count.is_some_and(|n| n >= RECENT_FROM)),
    );
    Ok(list)
}

/// A GetAppReviews answer's summary as a score: the percent of reviews that recommend the game.
pub(crate) fn steam_score(v: &Value, id: &str, recent: bool) -> Option<Score> {
    let s = &v["response"]["query_summary"];
    let total = s["total_reviews"].as_u64().filter(|&n| n > 0)?;
    let positive = s["total_positive"].as_u64().unwrap_or(0);
    let percent = positive as f64 * 100.0 / total as f64;
    Some(Score {
        source: "Steam".to_string(),
        kind: "players".to_string(),
        recent,
        label: s["review_score_desc"].as_str().map(str::to_string),
        score: (percent * 10.0).round() / 10.0,
        out_of: 100.0,
        count: Some(total),
        url: Some(format!(
            "https://store.steampowered.com/app/{id}/#app_reviews_hash"
        )),
    })
}

/// Metacritic's critics' and users' scores.
fn metacritic(name: &str, steam_id: Option<&str>, get: &Get<'_>) -> Result<Vec<Score>, String> {
    // the page Steam links to, with the critics' score Steam knows
    let linked = match steam_id {
        Some(id) => get(&format!(
            "https://store.steampowered.com/api/appdetails?appids={id}&filters=metacritic"
        ))?
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| steam_link(&v, id)),
        None => None,
    };
    let (page, checked) = match &linked {
        Some(l) => (l.slug.clone(), true),
        None => (slug(name), false),
    };
    if page.is_empty() {
        return Ok(Vec::new());
    }
    let base = "https://backend.metacritic.com";
    let product = get(&format!(
        "{base}/games/metacritic/{page}/web?componentName=product"
    ))?
    .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let Some(product) = product.filter(|p| checked || same_game(p, name)) else {
        // Metacritic's own data isn't there: what Steam knows of it
        return Ok(linked.and_then(|l| l.score).into_iter().collect());
    };
    let mut list = Vec::new();
    list.extend(critics_score(&product).or_else(|| linked.and_then(|l| l.score)));
    let users = get(&format!(
        "{base}/reviews/metacritic/user/games/{page}/stats/web"
    ))?
    .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    list.extend(users.as_ref().and_then(users_score));
    Ok(list)
}

/// The Metacritic page Steam links a game to, and the critics' score Steam shows.
struct Linked {
    slug: String,
    score: Option<Score>,
}

fn steam_link(v: &Value, id: &str) -> Option<Linked> {
    let m = &v[id]["data"]["metacritic"];
    let url = m["url"].as_str()?;
    // https://www.metacritic.com/game/pc/cyberpunk-2077?ftag=… → cyberpunk-2077
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let slug = path.trim_end_matches('/').rsplit('/').next()?.to_string();
    if slug.is_empty() || slug.contains('.') {
        return None;
    }
    let score = m["score"].as_f64().map(|s| Score {
        source: "Metacritic".to_string(),
        kind: "critics".to_string(),
        score: s,
        out_of: 100.0,
        url: Some(format!("https://www.metacritic.com/game/{slug}/")),
        ..Default::default()
    });
    Some(Linked { slug, score })
}

/// Metacritic's page name for a game: `Baldur's Gate 3` → `baldurs-gate-3`.
fn slug(name: &str) -> String {
    plain(&without_edition(name)).replace(' ', "-")
}

/// The product is the game named `name`.
fn same_game(product: &Value, name: &str) -> bool {
    let title = product["data"]["item"]["title"].as_str().unwrap_or("");
    let forms = name_forms(name);
    !title.is_empty() && name_forms(title).iter().any(|f| forms.contains(f))
}

/// The critics' score: the PC version's, else the game's.
pub(crate) fn critics_score(product: &Value) -> Option<Score> {
    let item = &product["data"]["item"];
    let pc = item["platforms"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["name"] == "PC")
        .map(|p| &p["criticScoreSummary"]);
    let summary = pc
        .filter(|s| s["score"].is_number())
        .unwrap_or(&item["criticScoreSummary"]);
    metacritic_score(summary, "critics")
}

pub(crate) fn users_score(stats: &Value) -> Option<Score> {
    metacritic_score(&stats["data"]["item"], "players")
}

/// One of Metacritic's summaries (`score`, `max`, `reviewCount`, `sentiment`, `url`); None when it
/// has no score yet ("tbd").
fn metacritic_score(s: &Value, kind: &str) -> Option<Score> {
    let score = s["score"].as_f64()?;
    let count = s["reviewCount"].as_u64().filter(|&n| n > 0)?;
    Some(Score {
        source: "Metacritic".to_string(),
        kind: kind.to_string(),
        recent: false,
        label: s["sentiment"].as_str().map(str::to_string),
        score,
        out_of: s["max"].as_f64().unwrap_or(100.0),
        count: Some(count),
        url: s["url"]
            .as_str()
            .map(|u| format!("https://www.metacritic.com{u}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn json(name: &str) -> Value {
        serde_json::from_str(&fixture(name)).unwrap()
    }

    #[test]
    fn steam_summaries_become_scores() {
        let all = steam_score(&json("steam-reviews-1062090.json"), "1062090", false).unwrap();
        assert_eq!(all.source, "Steam");
        assert_eq!(all.kind, "players");
        assert_eq!(all.label.as_deref(), Some("Overwhelmingly Positive"));
        assert_eq!(all.count, Some(40556));
        assert_eq!(all.score, 96.1);
        assert_eq!(all.out_of, 100.0);
        assert_eq!(
            all.url.as_deref(),
            Some("https://store.steampowered.com/app/1062090/#app_reviews_hash")
        );
        let recent =
            steam_score(&json("steam-reviews-1062090-recent.json"), "1062090", true).unwrap();
        assert!(recent.recent);
        assert_eq!(recent.count, Some(1310));
        assert_eq!(recent.score, 98.9);
        let none = serde_json::json!({"response": {"query_summary": {"total_reviews": 0}}});
        assert_eq!(steam_score(&none, "1", false), None);
    }

    #[test]
    fn metacritic_data_becomes_scores() {
        let critics = critics_score(&json("metacritic-product-timberborn.json")).unwrap();
        assert_eq!(
            (
                critics.kind.as_str(),
                critics.score,
                critics.out_of,
                critics.count
            ),
            ("critics", 85.0, 100.0, Some(12))
        );
        assert_eq!(critics.label.as_deref(), Some("Generally favorable"));
        assert_eq!(
            critics.url.as_deref(),
            Some("https://www.metacritic.com/game/timberborn/critic-reviews/?platform=pc")
        );
        let users = users_score(&json("metacritic-user-timberborn.json")).unwrap();
        assert_eq!(
            (users.kind.as_str(), users.score, users.out_of, users.count),
            ("players", 7.3, 10.0, Some(39))
        );
        assert_eq!(users.label.as_deref(), Some("Mixed or average"));
        assert!(same_game(
            &json("metacritic-product-timberborn.json"),
            "Timberborn"
        ));
        assert!(!same_game(
            &json("metacritic-product-timberborn.json"),
            "Timberborn 2"
        ));
    }

    #[test]
    fn steam_links_its_metacritic_page() {
        let l = steam_link(&json("steam-appdetails-metacritic-1091500.json"), "1091500").unwrap();
        assert_eq!(l.slug, "cyberpunk-2077");
        let score = l.score.unwrap();
        assert_eq!((score.score, score.count), (86.0, None));
        assert_eq!(slug("Baldur's Gate 3"), "baldurs-gate-3");
        assert_eq!(slug("The Witcher 3: Wild Hunt"), "the-witcher-3-wild-hunt");
    }

    const NOW: i64 = 1_797_300_000;

    fn online(url: &str) -> Result<Option<String>, String> {
        let file = match url {
            u if u.contains("GetAppReviews") && u.contains("date_range_start") => {
                assert!(u.contains(&encode(&format!("\"date_range_end\":{NOW}"))));
                "steam-reviews-1062090-recent.json"
            }
            u if u.contains("GetAppReviews") => "steam-reviews-1062090.json",
            u if u.contains("appdetails") => "steam-appdetails-metacritic-1062090.json",
            u if u.ends_with("/games/metacritic/timberborn/web?componentName=product") => {
                "metacritic-product-timberborn.json"
            }
            u if u.ends_with("/user/games/timberborn/stats/web") => {
                "metacritic-user-timberborn.json"
            }
            _ => return Ok(None),
        };
        Ok(Some(fixture(file)))
    }

    #[test]
    fn steam_first_then_metacritic() {
        let dir = tempfile::tempdir().unwrap();
        let c = critics_with("Timberborn", Some("1062090"), NOW, dir.path(), &online).unwrap();
        let what: Vec<(&str, &str, bool)> = c
            .scores
            .iter()
            .map(|s| (s.source.as_str(), s.kind.as_str(), s.recent))
            .collect();
        assert_eq!(
            what,
            [
                ("Steam", "players", false),
                ("Steam", "players", true),
                ("Metacritic", "critics", false),
                ("Metacritic", "players", false),
            ]
        );
        assert_eq!(c.time_to_beat, None);
        // offline: the kept answers
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline".into()) };
        assert_eq!(
            critics_with("Timberborn", Some("1062090"), NOW, dir.path(), &offline).unwrap(),
            c
        );
        assert!(critics_with("Other", Some("5"), NOW, dir.path(), &offline).is_err());
    }

    #[test]
    fn without_steam_metacritic_by_name_when_the_title_matches() {
        let dir = tempfile::tempdir().unwrap();
        let c = critics_with("Timberborn", None, NOW, dir.path(), &online).unwrap();
        assert_eq!(c.scores.len(), 2);
        assert!(c.scores.iter().all(|s| s.source == "Metacritic"));
        // a page with this name is another game: nothing
        let other = |url: &str| -> Result<Option<String>, String> {
            Ok(url
                .contains("/games/metacritic/timberborn-2/")
                .then(|| fixture("metacritic-product-timberborn.json")))
        };
        let c = critics_with("Timberborn 2", None, NOW, dir.path(), &other).unwrap();
        assert!(c.scores.is_empty());
    }

    #[test]
    fn steam_reviews_are_asked_of_the_review_service() {
        let asked = std::cell::RefCell::new(Vec::new());
        let get = |url: &str| -> Result<Option<String>, String> {
            asked.borrow_mut().push(url.to_string());
            online(url)
        };
        steam("1062090", NOW, &get).unwrap();
        let first = &asked.borrow()[0];
        assert!(first.starts_with(
            "https://api.steampowered.com/IUserReviewsService/GetAppReviews/v1/?input_json="
        ));
        assert!(first.contains(&encode("\"appid\":1062090")));
        assert!(first.contains(&encode("\"languages\":[\"all\"]")));
    }
}
