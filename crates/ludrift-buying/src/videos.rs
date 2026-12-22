//! YouTube videos about a game, from YouTube's own search page (no key): the page carries its
//! results as data (`var ytInitialData = {…};`). Four searches ("<name> before you buy", "trailer",
//! "gameplay", "review"); each video's title says what it is and must name the game. Shorts, live
//! streams (and their recordings), premieres, members-only videos, playlists, channels and ads are
//! left out.

use crate::{DAY, Get, encode, fetch, has_phrase, kept, name_forms, plain, without_edition};
use ludrift_core::Video;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// The kinds, in the order they're listed, with the words searched for each.
const KINDS: [(&str, &str); 4] = [
    ("before_you_buy", "before you buy"),
    ("trailer", "trailer"),
    ("gameplay", "gameplay"),
    ("review", "review"),
];
/// At most this many of each kind.
const PER_KIND: usize = 6;

/// Titles that ask whether to buy it (gameranx's "Before You Buy" and the like).
const BEFORE_YOU_BUY: [&str; 12] = [
    "before you buy",
    "before buying",
    "should you buy",
    "should i buy",
    "worth it",
    "worth buying",
    "worth playing",
    "worth your time",
    "worth the money",
    "worth the price",
    "buy or wait",
    "is it good",
];
const TRAILER: [&str; 3] = ["trailer", "trailers", "teaser"];
const REVIEW: [&str; 2] = ["review", "reviews"];
const GAMEPLAY: [&str; 11] = [
    "gameplay",
    "walkthrough",
    "lets play",
    "playthrough",
    "first look",
    "first hour",
    "first hours",
    "no commentary",
    "part 1",
    "episode 1",
    "ep 1",
];
/// Not gameplay to watch, even when the gameplay search finds it.
const NOT_GAMEPLAY: [&str; 12] = [
    "guide",
    "tips",
    "tutorial",
    "how to",
    "explained",
    "beginner",
    "beginners",
    "news",
    "mod",
    "mods",
    "tier list",
    "settings",
];

/// Videos about the game named `name`: before you buy, trailers, gameplay, reviews, each kind
/// together, up to 6 of each.
pub fn videos(name: &str, cache_dir: &Path) -> Result<Vec<Video>, String> {
    videos_with(name, cache_dir, &fetch)
}

pub(crate) fn videos_with(
    name: &str,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Vec<Video>, String> {
    let name = without_edition(name);
    if plain(&name).is_empty() {
        return Err("No game name given.".to_string());
    }
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for (kind, what) in KINDS {
        match search(&name, what, cache_dir, get) {
            Ok(list) => found.push((kind, list)),
            Err(e) => errors.push(e),
        }
    }
    if found.is_empty() {
        errors.dedup();
        return Err(errors.join(" "));
    }
    Ok(pick(&name, &found))
}

/// The real videos a search for a game and `what` ("trailer") finds, kept for a day.
pub(crate) fn search(
    name: &str,
    what: &str,
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Vec<Video>, String> {
    let query = format!("{} {what}", plain(name));
    let file = cache_dir.join(format!("videos-{}.json", query.replace(' ', "-")));
    kept(&file, DAY, || search_page(&query, get))
}

/// The real videos a search finds, in YouTube's order (their kind not yet known).
fn search_page(query: &str, get: &Get<'_>) -> Result<Vec<Video>, String> {
    let url = format!(
        "https://www.youtube.com/results?search_query={}&hl=en",
        encode(query)
    );
    match get(&url)? {
        Some(html) => parse(&html),
        None => Ok(Vec::new()),
    }
}

/// The videos in a search page.
pub(crate) fn parse(html: &str) -> Result<Vec<Video>, String> {
    let data = initial_data(html).ok_or_else(|| "YouTube sent no search results.".to_string())?;
    let mut out = Vec::new();
    collect(&data["contents"], &mut out);
    Ok(out)
}

/// The page's `ytInitialData`.
fn initial_data(html: &str) -> Option<Value> {
    let at = ["var ytInitialData = ", "window[\"ytInitialData\"] = "]
        .iter()
        .find_map(|marker| html.find(marker).map(|i| i + marker.len()))?;
    serde_json::Deserializer::from_str(&html[at..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// Every `videoRenderer` under `v`, in order. Shelves of Shorts, playlists (`lockupViewModel`),
/// channels and ads have other names and are passed over.
fn collect(v: &Value, out: &mut Vec<Video>) {
    match v {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "videoRenderer" {
                    out.extend(video(child));
                } else {
                    collect(child, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|i| collect(i, out)),
        _ => {}
    }
}

/// One result, when it's a real video: not a Short, not live, not a premiere, not for members.
fn video(v: &Value) -> Option<Video> {
    let id = v["videoId"].as_str().filter(|id| !id.is_empty())?;
    let endpoint = &v["navigationEndpoint"];
    let path = endpoint["commandMetadata"]["webCommandMetadata"]["url"]
        .as_str()
        .unwrap_or("");
    if path.starts_with("/shorts/") || endpoint["reelWatchEndpoint"].is_object() {
        return None;
    }
    if v["upcomingEventData"].is_object() {
        return None;
    }
    let badges = v["badges"].as_array().into_iter().flatten();
    if badges.map(|b| &b["metadataBadgeRenderer"]).any(|b| {
        let style = b["style"].as_str().unwrap_or("");
        let label = b["label"].as_str().unwrap_or("");
        style.contains("LIVE") || style.contains("MEMBERS") || label.eq_ignore_ascii_case("live")
    }) {
        return None;
    }
    // no length: live now, or not out yet
    let length = text(&v["lengthText"]).and_then(|t| seconds(&t))?;
    let published = text(&v["publishedTimeText"]);
    if published
        .as_deref()
        .is_some_and(|p| p.starts_with("Streamed"))
    {
        return None;
    }
    let title = text(&v["title"])?;
    let channel = text(&v["ownerText"])
        .or_else(|| text(&v["longBylineText"]))
        .unwrap_or_default();
    let channel_verified = v["ownerBadges"].as_array().into_iter().flatten().any(|b| {
        b["metadataBadgeRenderer"]["style"]
            .as_str()
            .is_some_and(|s| s.contains("VERIFIED"))
    });
    let thumbnail = v["thumbnail"]["thumbnails"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["url"]
                .as_str()
                .is_some_and(|u| u.starts_with("https://i.ytimg.com/"))
        })
        .max_by_key(|t| t["width"].as_u64().unwrap_or(0))
        .and_then(|t| t["url"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    Some(Video {
        id: id.to_string(),
        kind: String::new(),
        title,
        channel,
        channel_verified,
        length_secs: Some(length),
        views: text(&v["viewCountText"]).and_then(|t| views(&t)),
        published,
        thumbnail,
        url: format!("https://www.youtube.com/watch?v={id}"),
    })
}

/// YouTube's text: `{"simpleText": …}` or `{"runs": [{"text": …}, …]}`.
fn text(v: &Value) -> Option<String> {
    let t = match v["simpleText"].as_str() {
        Some(s) => s.to_string(),
        None => v["runs"]
            .as_array()?
            .iter()
            .filter_map(|r| r["text"].as_str())
            .collect(),
    };
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// `5:32` → 332, `1:31:29` → 5489.
fn seconds(text: &str) -> Option<u32> {
    let mut total: u32 = 0;
    for part in text.trim().split(':') {
        total = total.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    Some(total)
}

/// `27,058 views` → 27058, `1 view` → 1, `No views` → 0.
fn views(text: &str) -> Option<u64> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    if !text.to_lowercase().contains("view") {
        return None;
    }
    match digits.parse() {
        Ok(n) => Some(n),
        Err(_) => text.to_lowercase().starts_with("no ").then_some(0),
    }
}

/// What a video is, from its title; `searched` is the kind its search was for. None: none of the
/// kinds.
fn kind_of(title: &str, searched: &str) -> Option<&'static str> {
    let t = plain(title);
    let any = |list: &[&str]| list.iter().any(|w| has_phrase(&t, w));
    if any(&BEFORE_YOU_BUY) {
        Some("before_you_buy")
    } else if any(&TRAILER) {
        Some("trailer")
    } else if any(&REVIEW) {
        Some("review")
    } else if any(&GAMEPLAY) || (searched == "gameplay" && !any(&NOT_GAMEPLAY)) {
        Some("gameplay")
    } else {
        None
    }
}

/// The videos about the game, in the kinds' order, at most `PER_KIND` of each. Within a kind, its
/// own search's videos come first, in YouTube's order; gameranx's "Before You Buy" leads its kind.
fn pick(name: &str, found: &[(&str, Vec<Video>)]) -> Vec<Video> {
    let forms = name_forms(name);
    let about_it = |v: &Video| {
        let t = plain(&v.title);
        forms.iter().any(|f| has_phrase(&t, f))
    };
    let mut seen = HashSet::new();
    let mut lists: Vec<Vec<Video>> = vec![Vec::new(); KINDS.len()];
    // first each search's own kind, then what the other searches found of it
    for own in [true, false] {
        for (searched, list) in found {
            for v in list.iter().filter(|v| about_it(v)) {
                let Some(kind) = kind_of(&v.title, searched) else {
                    continue;
                };
                if (kind == *searched) != own || seen.contains(&v.id) {
                    continue;
                }
                let Some(slot) = KINDS.iter().position(|(k, _)| *k == kind) else {
                    continue;
                };
                seen.insert(v.id.clone());
                lists[slot].push(Video {
                    kind: kind.to_string(),
                    ..v.clone()
                });
            }
        }
    }
    // gameranx's series first (a stable sort keeps the rest in order)
    lists[0].sort_by_key(|v| !v.channel.eq_ignore_ascii_case("gameranx"));
    lists
        .into_iter()
        .flat_map(|l| l.into_iter().take(PER_KIND))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> String {
        let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn search_page_gives_its_videos() {
        let list = parse(&fixture("youtube-cyberpunk-2077-before-you-buy.html")).unwrap();
        let first = &list[0];
        assert_eq!(first.id, "8WP6qnR5NXM");
        assert_eq!(first.title, "Cyberpunk 2077 (Next-Gen) - Before You Buy");
        assert_eq!(first.channel, "gameranx");
        assert!(first.channel_verified);
        assert_eq!(first.length_secs, Some(8 * 60 + 19));
        assert_eq!(first.views, Some(1_814_655));
        assert_eq!(first.published.as_deref(), Some("4y ago"));
        assert!(
            first
                .thumbnail
                .starts_with("https://i.ytimg.com/vi/8WP6qnR5NXM/")
        );
        assert_eq!(first.url, "https://www.youtube.com/watch?v=8WP6qnR5NXM");
        // the shelves of Shorts in the page are not videos
        assert!(list.iter().all(|v| v.length_secs.is_some()));
        let unverified = list.iter().find(|v| v.channel == "MuklukYoutube").unwrap();
        assert!(!unverified.channel_verified);
    }

    #[test]
    fn shorts_live_streams_and_premieres_are_left_out() {
        let page = |item: Value| {
            format!(
                "<script>var ytInitialData = {};</script>",
                json!({"contents": {"itemSectionRenderer": {"contents": [item]}}})
            )
        };
        let base = json!({
            "videoId": "abc", "title": {"runs": [{"text": "Game - Trailer"}]},
            "lengthText": {"simpleText": "1:00"}, "viewCountText": {"simpleText": "No views"},
            "navigationEndpoint": {"commandMetadata": {"webCommandMetadata": {"url": "/watch?v=abc"}}}
        });
        let with = |key: &str, value: Value| {
            let mut v = base.clone();
            v[key] = value;
            json!({"videoRenderer": v})
        };
        let one = parse(&page(json!({"videoRenderer": base.clone()}))).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].views, Some(0));
        assert_eq!(one[0].thumbnail, "https://i.ytimg.com/vi/abc/hqdefault.jpg");
        let short = with(
            "navigationEndpoint",
            json!({"commandMetadata": {"webCommandMetadata": {"url": "/shorts/abc"}}}),
        );
        let live = with(
            "badges",
            json!([{"metadataBadgeRenderer": {"style": "BADGE_STYLE_TYPE_LIVE_NOW", "label": "LIVE"}}]),
        );
        let mut no_length = base.clone();
        no_length.as_object_mut().unwrap().remove("lengthText");
        let streamed = with(
            "publishedTimeText",
            json!({"simpleText": "Streamed 2 years ago"}),
        );
        let premiere = with("upcomingEventData", json!({"startTime": "1800000000"}));
        let members = with(
            "badges",
            json!([{"metadataBadgeRenderer": {"style": "BADGE_STYLE_TYPE_MEMBERS_ONLY"}}]),
        );
        for item in [
            short,
            live,
            json!({"videoRenderer": no_length}),
            streamed,
            premiere,
            members,
        ] {
            assert!(parse(&page(item)).unwrap().is_empty());
        }
        assert!(parse("<html>consent</html>").is_err());
    }

    #[test]
    fn titles_say_what_a_video_is() {
        assert_eq!(
            kind_of("Cyberpunk 2077 - Before You Buy (4K)", "before_you_buy"),
            Some("before_you_buy")
        );
        assert_eq!(
            kind_of(
                "Timberborn : Is It WORTH It? (Spoiler-Free Game Review)",
                "review"
            ),
            Some("before_you_buy")
        );
        assert_eq!(
            kind_of(
                "Timberborn - Official Version 1.0 Launch Trailer",
                "trailer"
            ),
            Some("trailer")
        );
        assert_eq!(
            kind_of(
                "Timberborn: The Good, the Bad, and the Ugly | Review",
                "review"
            ),
            Some("review")
        );
        assert_eq!(
            kind_of("Timberborn - Part 1 - The Beginning", "trailer"),
            Some("gameplay")
        );
        // untold: gameplay only when the gameplay search found it, and not a guide
        assert_eq!(
            kind_of("Can I Beat TIMBERBORN?", "gameplay"),
            Some("gameplay")
        );
        assert_eq!(kind_of("Can I Beat TIMBERBORN?", "review"), None);
        assert_eq!(kind_of("Timberborn Tips & Tricks", "gameplay"), None);
    }

    #[test]
    fn videos_are_about_the_game_and_sorted_by_kind() {
        let found: Vec<(&str, Vec<Video>)> = [
            (
                "before_you_buy",
                "youtube-cyberpunk-2077-before-you-buy.html",
            ),
            ("trailer", "youtube-timberborn-trailer.html"),
        ]
        .into_iter()
        .map(|(kind, file)| (kind, parse(&fixture(file)).unwrap()))
        .collect();
        let list = pick("Cyberpunk 2077", &found);
        // another game's "Before You Buy" (Far Cry 6) and Timberborn's trailers are left out
        assert!(
            list.iter()
                .all(|v| v.title.to_lowercase().contains("cyberpunk 2077"))
        );
        let buy: Vec<&Video> = list.iter().filter(|v| v.kind == "before_you_buy").collect();
        assert_eq!(buy.len(), PER_KIND);
        // gameranx first
        assert!(buy[..3].iter().all(|v| v.channel == "gameranx"));
        // each kind together, in the kinds' order
        let kinds: Vec<&str> = list.iter().map(|v| v.kind.as_str()).collect();
        let mut sorted = kinds.clone();
        sorted.sort_by_key(|k| KINDS.iter().position(|(kind, _)| kind == k));
        assert_eq!(kinds, sorted);
        let ids: HashSet<&str> = list.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids.len(), list.len());
    }

    #[test]
    fn four_searches_kept_and_used_offline() {
        let dir = tempfile::tempdir().unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let get = |url: &str| -> Result<Option<String>, String> {
            asked.borrow_mut().push(url.to_string());
            let file = match url {
                u if u.contains("before%20you%20buy") => "youtube-timberborn-before-you-buy.html",
                u if u.contains("trailer") => "youtube-timberborn-trailer.html",
                u if u.contains("gameplay") => "youtube-timberborn-gameplay.html",
                _ => return Ok(None),
            };
            Ok(Some(fixture(file)))
        };
        let list = videos_with("Timberborn", dir.path(), &get).unwrap();
        assert_eq!(asked.borrow().len(), 4);
        assert!(asked.borrow()[0].starts_with(
            "https://www.youtube.com/results?search_query=timberborn%20before%20you%20buy&hl=en"
        ));
        for kind in ["before_you_buy", "trailer", "gameplay", "review"] {
            let n = list.iter().filter(|v| v.kind == kind).count();
            assert!((1..=PER_KIND).contains(&n), "{kind}: {n}");
        }
        assert!(
            list.iter()
                .all(|v| v.title.to_lowercase().contains("timberborn"))
        );
        // a fan game with a similar name is not Timberborn
        assert!(!list.iter().any(|v| v.title.contains("TimberEmpires")));
        let offline = |_: &str| -> Result<Option<String>, String> { Err("offline".into()) };
        assert_eq!(
            videos_with("Timberborn", dir.path(), &offline).unwrap(),
            list
        );
        assert!(videos_with("Other Game", dir.path(), &offline).is_err());
    }
}
