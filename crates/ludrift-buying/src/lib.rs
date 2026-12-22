//! Buying help: what tells whether a game is worth buying, for the Store's game page.
//!
//! - `game.players`: how many play it now and over its life (Steam, SteamCharts).
//! - `game.videos`: "before you buy" videos, trailers, gameplay and reviews (YouTube's search page).
//! - `game.trailers`: its official ones: its store's, else its makers' on YouTube.
//! - `videos.stream`: what Ludrift's own player plays for one of them (yt-dlp, Ludrift's own copy).
//! - `game.critics`: Steam's players' score, all time and recent, and Metacritic's critics' and
//!   users' scores.
//!
//! The price over time is `prices.history`, in `ludrift-prices`.
//!
//! None of these sources needs a key. Requests carry only the game's name, its Steam app id or a
//! video's id, and Ludrift's neutral User-Agent. Every answer is kept in Ludrift's cache; when a
//! source doesn't answer, the older answer is used (not a video's streams: they expire).
//!
//! Left out: OpenCritic (its data comes only through an API that needs a RapidAPI key) and
//! HowLongToBeat (its search refuses plain requests; reaching it means copying a token out of its
//! scripts and posing as a browser).

mod critics;
mod players;
mod stream;
mod trailers;
mod videos;

use ludrift_core::{
    ActionError, Context, GameDetails, Module, ModuleInfo, Registrar, Safety, Subject, action,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub use critics::critics;
pub use players::players;
pub use stream::stream;
pub use trailers::trailers;
pub use videos::videos;

/// Sent with every request: names the program, nothing about the user.
pub const USER_AGENT: &str = "Ludrift/0.1 (Linux game launcher)";
pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Fetches a page: `Ok(None)` when it doesn't exist (404), `Err` when the site doesn't answer.
pub(crate) type Get<'a> = dyn Fn(&str) -> Result<Option<String>, String> + 'a;

/// An answer kept in `file` for `fresh_for`. When a new one can't be had, the older one is used.
pub(crate) fn kept<T: Serialize + DeserializeOwned>(
    file: &Path,
    fresh_for: Duration,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let old: Option<T> = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for);
    let old = match old {
        Some(answer) if fresh => return Ok(answer),
        other => other,
    };
    match make() {
        Ok(answer) => {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(text) = serde_json::to_string(&answer) {
                let _ = std::fs::write(file, text);
            }
            Ok(answer)
        }
        Err(e) => old.ok_or(e),
    }
}

pub(crate) fn fetch(url: &str) -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let host = url.split('/').nth(2).unwrap_or(url);
    match agent.get(url).call() {
        Ok(mut r) => r
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_string()
            .map(Some)
            .map_err(|e| format!("{host}: unreadable answer: {e}.")),
        Err(ureq::Error::StatusCode(404 | 410)) => Ok(None),
        Err(e) => Err(format!("{host} didn't answer: {e}.")),
    }
}

/// Percent-encoding for a query value.
pub(crate) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A name in plain lowercase words, for comparing names: `Baldur's Gate™ 3` → `baldurs gate 3`,
/// `The Witcher 3: Wild Hunt` → `the witcher 3 wild hunt`.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            // dropped without a break: Baldur's → baldurs, S.T.A.L.K.E.R. → stalker
            '\'' | '’' | '‘' | '`' | '.' | '™' | '®' | '©' => {}
            c if c.is_alphanumeric() => out.push(c),
            _ if !out.is_empty() && !out.ends_with(' ') => out.push(' '),
            _ => {}
        }
    }
    out.trim_end().to_string()
}

/// `plain(name)` and the other ways people write the same game: without its edition
/// (`… Game of the Year Edition`), without a leading "the".
pub(crate) fn name_forms(name: &str) -> Vec<String> {
    let mut forms: Vec<String> = Vec::new();
    for form in [plain(name), plain(&without_edition(name))] {
        let short = form.strip_prefix("the ").map(str::to_string);
        for f in std::iter::once(form).chain(short) {
            if !f.is_empty() && !forms.contains(&f) {
                forms.push(f);
            }
        }
    }
    forms
}

const EDITIONS: [&str; 13] = [
    "game of the year edition",
    "goty edition",
    "goty",
    "definitive edition",
    "enhanced edition",
    "complete edition",
    "deluxe edition",
    "digital deluxe edition",
    "ultimate edition",
    "gold edition",
    "standard edition",
    "anniversary edition",
    "director's cut",
];

/// The name without the edition at its end.
pub(crate) fn without_edition(name: &str) -> String {
    let mut t = name.trim().to_string();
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

/// Whether `text` has `phrase` in it as whole words (both already `plain`).
pub(crate) fn has_phrase(text: &str, phrase: &str) -> bool {
    format!(" {text} ").contains(&format!(" {phrase} "))
}

/// Days since 1970-01-01 of a date (the proleptic Gregorian calendar).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("buying")
}

/// The game an action is about: its name, and its Steam app id when it has one.
struct Game {
    name: String,
    steam_id: Option<String>,
}

/// A library game (`#12`, its name; one that was looked up by the name it was found by), a game in a store (`steam:46500`), or any game's name.
fn game(cx: &Context, reference: &str) -> Result<Game, ActionError> {
    match cx.call("game.copies", json!({ "game": reference })) {
        Ok(info) => {
            let info: Subject = serde_json::from_value(info)
                .map_err(|e| ActionError::failed(format!("game.copies: {e}")))?;
            Ok(Game {
                name: info.title().to_string(),
                steam_id: info.steam_id().map(str::to_string),
            })
        }
        Err(e) => {
            let r = reference.trim();
            // a library number or a store's id that isn't found stays an error; anything else is
            // taken as a game's name
            let store_id = r
                .split_once(':')
                .is_some_and(|(s, _)| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase()));
            if r.is_empty() || r.starts_with('#') || store_id {
                return Err(e);
            }
            Ok(Game {
                name: r.to_string(),
                steam_id: None,
            })
        }
    }
}

/// The game's Steam app id: its Steam copy's, else the Steam game with exactly its name.
fn steam_id(cx: &Context, game: &Game) -> Option<String> {
    if game.steam_id.is_some() {
        return game.steam_id.clone();
    }
    let found = cx
        .call(
            "storefront.search",
            json!({ "term": without_edition(&game.name) }),
        )
        .ok()?;
    steam_match(&found, &game.name)
}

/// The app id of the search result named like `name`.
fn steam_match(found: &Value, name: &str) -> Option<String> {
    let forms = name_forms(name);
    found
        .as_array()?
        .iter()
        .find(|item| {
            let n = plain(item["name"].as_str().unwrap_or(""));
            name_forms(&n).iter().any(|f| forms.contains(f))
        })
        .and_then(|item| item["app_id"].as_str().map(str::to_string))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GameInput {
    /// The game: `#12` or its name in the library, a store id (`steam:46500`), or any game's name.
    game: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StreamInput {
    /// The video: its YouTube address (`https://www.youtube.com/watch?v=…`, `youtu.be/…`) or its id.
    url: String,
    /// Ask YouTube again, not the answer kept from the last hour (when the player failed on it).
    #[serde(default)]
    fresh: bool,
}

pub struct BuyingModule;

impl Module for BuyingModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "buying",
            name: "Buying help",
            summary: "What tells whether a game is worth buying: how many play it, videos about it, critics' and players' scores.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "game.players",
            "Shows how many people play a game on Steam: now, the peaks, and each month of its life (uses the network).",
            Safety::Reads,
            |cx, i: GameInput| {
                let g = game(cx, &i.game)?;
                match steam_id(cx, &g) {
                    Some(id) => players(&id, &cache_dir()).map_err(ActionError::failed),
                    None => Ok(ludrift_core::Players::default()),
                }
            },
        ));
        r.action(action(
            "game.videos",
            "Lists YouTube videos about a game: before you buy, trailers, gameplay and reviews, up to 6 of each (uses the network).",
            Safety::Reads,
            |cx, i: GameInput| {
                let g = game(cx, &i.game)?;
                videos(&g.name, &cache_dir()).map_err(ActionError::failed)
            },
        ));
        r.action(action(
            "game.trailers",
            "Lists a game's official trailers: its store page's, else the ones its makers have on YouTube, up to 4 (uses the network).",
            Safety::Reads,
            |cx, i: GameInput| {
                let g = game(cx, &i.game)?;
                // a game that isn't in the library has no details: its name alone then
                let details: GameDetails = cx
                    .call("game.details", json!({ "game": i.game }))
                    .ok()
                    .and_then(|d| serde_json::from_value(d).ok())
                    .unwrap_or_default();
                if !details.trailers.is_empty() {
                    return Ok(details.trailers);
                }
                let makers = [details.developers, details.publishers].concat();
                trailers(&g.name, &makers, &cache_dir()).map_err(ActionError::failed)
            },
        ));
        r.action(action(
            "videos.stream",
            "Finds what Ludrift's player plays for a YouTube video: its best stream up to 1080p, with its sound (uses the network; fetches Ludrift's own yt-dlp the first time).",
            Safety::Reads,
            |_, i: StreamInput| {
                stream(&i.url, i.fresh, &cache_dir(), &ludrift_runtimes::runtimes_dir())
                    .map_err(ActionError::failed)
            },
        ));
        r.action(action(
            "game.critics",
            "Shows what players and critics think of a game: Steam's score, all time and recent, and Metacritic's critics' and users' scores (uses the network).",
            Safety::Reads,
            |cx, i: GameInput| {
                let g = game(cx, &i.game)?;
                let id = steam_id(cx, &g);
                critics(&g.name, id.as_deref(), &cache_dir()).map_err(ActionError::failed)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_in_plain_words() {
        assert_eq!(plain("Baldur's Gate™ 3"), "baldurs gate 3");
        assert_eq!(
            plain("The Witcher® 3: Wild Hunt"),
            "the witcher 3 wild hunt"
        );
        assert_eq!(
            plain("  S.T.A.L.K.E.R. 2 — Heart of Chornobyl "),
            "stalker 2 heart of chornobyl"
        );
        assert_eq!(
            name_forms("The Witcher 3: Wild Hunt - Game of the Year Edition"),
            [
                "the witcher 3 wild hunt game of the year edition",
                "witcher 3 wild hunt game of the year edition",
                "the witcher 3 wild hunt",
                "witcher 3 wild hunt",
            ]
        );
        assert!(has_phrase("timberborn review 1 0", "timberborn"));
        assert!(!has_phrase("timberempires launch trailer", "timberborn"));
    }

    #[test]
    fn a_steam_search_result_needs_the_same_name() {
        let found = json!([
            {"app_id": "2", "name": "Hollow Knight: Silksong"},
            {"app_id": "1", "name": "Hollow Knight"},
        ]);
        assert_eq!(steam_match(&found, "Hollow Knight").as_deref(), Some("1"));
        assert_eq!(
            steam_match(&found, "Hollow Knight Silksong").as_deref(),
            Some("2")
        );
        assert_eq!(steam_match(&found, "Hollow"), None);
    }

    #[test]
    fn dates_become_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2021, 9, 1) * 86_400, 1_630_454_400);
        assert_eq!(days_from_civil(2026, 12, 15) * 86_400, 1_797_292_800);
    }

    #[test]
    fn answers_are_kept_and_the_old_one_used_when_offline() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        let first: Result<u32, String> = kept(&file, DAY, || Ok(1));
        assert_eq!(first, Ok(1));
        // fresh: not asked again
        assert_eq!(
            kept(&file, DAY, || -> Result<u32, String> { panic!() }),
            Ok(1)
        );
        // stale and offline: the old answer
        assert_eq!(
            kept(&file, Duration::ZERO, || -> Result<u32, String> {
                Err("offline".into())
            }),
            Ok(1)
        );
        let none = dir.path().join("b.json");
        assert!(
            kept(&none, DAY, || -> Result<u32, String> {
                Err("offline".into())
            })
            .is_err()
        );
    }
}
