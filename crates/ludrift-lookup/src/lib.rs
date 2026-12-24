//! What's known about a game that no store of the user's has a page of: one they added themselves, one
//! straight from its maker, one of Epic's (which tells little more than its name). It's found by its name, and
//! only by its whole name: a page about another game is worse than none.
//!
//! - **Steam** first (`storefront.search`): when it has the game, its page tells everything. Games it
//!   doesn't sell any more keep their page, but its search leaves them out: PCGamingWiki knows it.
//! - Else the **App Store** (description, pictures, genres, players' rating) and **PCGamingWiki**
//!   (developer, publisher, release date on PC, requirements, site) together, and **Wikipedia** for
//!   the description when the App Store doesn't have the game.
//!
//! None of them needs a key. Requests carry only the game's name and Ludrift's neutral User-Agent.
//! What's found is kept a week in Ludrift's cache, that nothing was a day; offline, the older answer.

mod appstore;
mod date;
mod names;
mod pcgamingwiki;
mod wikipedia;

use ludrift_core::{
    ActionError, Context, GameDetails, Known, Module, ModuleInfo, Registrar, Safety, action,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// Sent with every request: names the program, nothing about the user.
const USER_AGENT: &str = "Ludrift/0.1 (Linux game launcher)";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// A game's page asks for the same game several times at once, and again when it's opened again:
/// one answer serves them, also one that couldn't be had.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// Fetches an address: `Ok(None)` when it doesn't exist (404), `Err` when the site doesn't answer.
type Get<'a> = dyn Fn(&str) -> Result<Option<String>, String> + 'a;
/// Steam, as far as it's asked here.
trait Steam {
    /// The games a search finds: (app id, name).
    fn search(&self, term: &str) -> Result<Vec<(String, String)>, String>;
    /// Whether it has a page of this app.
    fn has_page(&self, id: &str) -> Result<bool, String>;
}

type Answer = Result<Option<Known>, String>;

fn fetch(url: &str) -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let host = url.split('/').nth(2).unwrap_or(url);
    match agent.get(url).call() {
        Ok(mut r) => r
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map(Some)
            .map_err(|e| format!("{host}: unreadable answer: {e}.")),
        Err(ureq::Error::StatusCode(404 | 410)) => Ok(None),
        Err(e) => Err(format!("{host} didn't answer: {e}.")),
    }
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

/// An address a browser may open: these come from pages anyone can edit.
fn is_web(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// What was asked for: a name, or a page the user gave.
#[derive(Debug, PartialEq)]
enum Ask {
    Name(String),
    Steam(String),
    AppStore(String),
}

impl Ask {
    fn read(text: &str) -> Result<Ask, String> {
        let text = text.trim();
        if !text.contains("://") {
            return match names::key(text).is_empty() {
                true => Err("No game name given.".into()),
                false => Ok(Ask::Name(text.to_string())),
            };
        }
        let steam = text
            .split_once("store.steampowered.com/app/")
            .map(|(_, rest)| {
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .filter(|id| !id.is_empty());
        steam
            .map(Ask::Steam)
            .or_else(|| appstore::id_in(text).map(Ask::AppStore))
            .ok_or_else(|| "That isn't a game's page on Steam or the App Store.".into())
    }

    /// The name of its file in the cache.
    fn file(&self) -> String {
        match self {
            // letters of any alphabet are fine in a file's name, but its length has an end
            Ask::Name(n) => format!(
                "{}.json",
                names::key(n).chars().take(60).collect::<String>()
            ),
            Ask::Steam(id) => format!("steam-{id}.json"),
            Ask::AppStore(id) => format!("appstore-{id}.json"),
        }
    }
}

/// An answer as it's kept. `None` inside: nothing was found.
#[derive(Serialize, Deserialize)]
struct Kept {
    known: Option<Known>,
}

fn kept(file: &Path) -> Option<(Option<Known>, bool)> {
    let text = std::fs::read_to_string(file).ok()?;
    let known = serde_json::from_str::<Kept>(&text).ok()?.known;
    let fresh_for = if known.is_some() { 7 * DAY } else { DAY };
    let fresh = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < fresh_for);
    Some((known, fresh))
}

/// The answers of this session, by file: one at a time each, so that many asking at once wait for
/// the first one's.
type Session = HashMap<PathBuf, Arc<Mutex<Option<(Instant, Answer)>>>>;
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The game with this name (or this page), from the session, the cache or the sites.
fn find(ask: &Ask, dir: &Path, steam: &dyn Steam, get: &Get) -> Answer {
    let file = dir.join(ask.file());
    let slot = SESSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .entry(file.clone())
        .or_default()
        .clone();
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, answer)) = &*slot
        && at.elapsed() < AGAIN
    {
        return answer.clone();
    }
    let old = kept(&file);
    if let Some((known, true)) = old {
        return Ok(known);
    }
    let (answer, whole) = look(ask, steam, get);
    let answer = match (answer, old) {
        (Ok(known), _) if whole => {
            let _ = std::fs::create_dir_all(dir);
            let _ = serde_json::to_string(&Kept {
                known: known.clone(),
            })
            .map(|text| std::fs::write(&file, text));
            Ok(known)
        }
        // a site didn't answer: what was known before is more
        (_, Some((known, _))) => Ok(known),
        (answer, None) => answer,
    };
    *slot = Some((Instant::now(), answer.clone()));
    answer
}

/// Asks the sites. Also tells whether every one it needed answered.
fn look(ask: &Ask, steam: &dyn Steam, get: &Get) -> (Answer, bool) {
    let mut errors: Vec<String> = Vec::new();
    let on_wiki = |name: &str, errors: &mut Vec<String>| {
        first(name, errors, |search| pcgamingwiki::find(name, search, get))
    };
    let known = match ask {
        Ask::Steam(id) => {
            return (
                Ok(Some(Known {
                    title: String::new(),
                    on_steam: Some(id.clone()),
                    ..Default::default()
                })),
                true,
            );
        }
        Ask::AppStore(id) => match appstore::by_id(id, get) {
            Ok(Some(d)) => {
                let title = d.title.clone().unwrap_or_default();
                let wiki = on_wiki(&title, &mut errors).map(|p| p.details);
                together(&title, Some(d), true, wiki, get, &mut errors)
            }
            Ok(None) => None,
            Err(e) => {
                errors.push(e);
                None
            }
        },
        Ask::Name(name) => {
            let on_steam = first(name, &mut errors, |search| {
                Ok(steam
                    .search(search)?
                    .into_iter()
                    .find(|(_, n)| names::same(n, name)))
            });
            let wiki = match on_steam {
                Some(_) => None,
                None => on_wiki(name, &mut errors),
            };
            // one its search doesn't show
            let on_steam = on_steam.or_else(|| {
                let page = wiki.as_ref()?;
                let id = page.steam_id.clone()?;
                match steam.has_page(&id) {
                    Ok(true) => Some((id, page.details.title.clone()?)),
                    Ok(false) => None,
                    Err(e) => {
                        errors.push(e);
                        None
                    }
                }
            });
            match on_steam {
                Some((id, title)) => Some(Known {
                    title,
                    on_steam: Some(id),
                    ..Default::default()
                }),
                None => {
                    let d = first(name, &mut errors, |search| {
                        appstore::find(name, search, get)
                    });
                    together(name, d, false, wiki.map(|p| p.details), get, &mut errors)
                }
            }
        }
    };
    let whole = errors.is_empty();
    match known {
        None if !whole => {
            errors.dedup();
            (Err(errors.join(" ")), false)
        }
        known => (Ok(known), whole),
    }
}

/// The first answer to a name's searches. One that fails ends them: the site doesn't answer.
fn first<T>(
    name: &str,
    errors: &mut Vec<String>,
    ask: impl Fn(&str) -> Result<Option<T>, String>,
) -> Option<T> {
    for search in names::searches(name) {
        match ask(&search) {
            Ok(None) => {}
            Ok(found) => return found,
            Err(e) => {
                errors.push(e);
                return None;
            }
        }
    }
    None
}

/// The App Store's answer with PCGamingWiki's, and Wikipedia's description when there's none. `sure`:
/// the user gave the App Store's page; else it's only used when it's the game's own.
fn together(
    name: &str,
    app: Option<GameDetails>,
    sure: bool,
    wiki: Option<GameDetails>,
    get: &Get,
    errors: &mut Vec<String>,
) -> Option<Known> {
    let app = app.filter(|d| sure || is_the_game(d, wiki.as_ref()));
    let described = app.as_ref().is_some_and(|d| d.description.is_some());
    let article = match described {
        true => None,
        false => first(name, errors, |search| wikipedia::find(name, search, get)),
    };
    let known = [app, article, wiki].into_iter().flatten().reduce(merge)?;
    Some(Known {
        title: known.title.clone().unwrap_or_else(|| name.to_string()),
        on_steam: None,
        details: known,
    })
}

/// So many ratings that an app isn't someone else's with the same name.
const MANY: u64 = 500;

/// Whether an app found by its name is the PC game: anyone can publish an app called like one. Its
/// maker is one PCGamingWiki names, or very many people rated it.
fn is_the_game(app: &GameDetails, wiki: Option<&GameDetails>) -> bool {
    let words = |name: &str| {
        let plain: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect();
        format!(
            " {} ",
            plain.split_whitespace().collect::<Vec<_>>().join(" ")
        )
    };
    let makers: Vec<String> = wiki
        .into_iter()
        .flat_map(|w| w.developers.iter().chain(&w.publishers))
        .map(|m| words(m))
        .filter(|m| !m.trim().is_empty())
        .collect();
    let same_maker = app.developers.iter().map(|m| words(m)).any(|app| {
        // "Elementa" is "ELEMENTA GAMES PTE. LTD."
        makers.iter().any(|m| app.contains(m) || m.contains(&app))
    });
    same_maker
        || app
            .player_rating
            .as_ref()
            .is_some_and(|r| r.reviews >= MANY)
}

/// Two sites' details as one. The second is PCGamingWiki's or comes before it: what it says about
/// the game on PC counts more than the phones' page, the rest fills what the first doesn't have.
fn merge(a: GameDetails, b: GameDetails) -> GameDetails {
    let list = |pc: Vec<String>, phone: Vec<String>| if pc.is_empty() { phone } else { pc };
    GameDetails {
        title: a.title.or(b.title),
        kind: a.kind.or(b.kind),
        about: if a.about.is_empty() { b.about } else { a.about },
        description: a.description.or(b.description),
        developers: list(b.developers, a.developers),
        publishers: list(b.publishers, a.publishers),
        release_date: b.release_date.or(a.release_date),
        genres: list(b.genres, a.genres),
        requirements_minimum: b.requirements_minimum.or(a.requirements_minimum),
        requirements_recommended: b.requirements_recommended.or(a.requirements_recommended),
        website: b.website.or(a.website),
        pages: a.pages.into_iter().chain(b.pages).collect(),
        // only the App Store has these
        screenshots: list(a.screenshots, b.screenshots),
        player_rating: a.player_rating.or(b.player_rating),
        ..Default::default()
    }
}

fn cache_dir() -> PathBuf {
    ludrift_core::dirs::cache().join("lookup")
}

/// This Ludrift's Steam, when it has it.
struct OnSteam<'a, 'b>(&'a Context<'b>);

impl Steam for OnSteam<'_, '_> {
    fn search(&self, term: &str) -> Result<Vec<(String, String)>, String> {
        if self.0.engine().action("storefront.search").is_none() {
            return Ok(Vec::new());
        }
        let found = self
            .0
            .call("storefront.search", json!({ "term": term }))
            .map_err(|e| e.to_string())?;
        Ok(found
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                Some((
                    i["app_id"].as_str()?.to_string(),
                    i["name"].as_str()?.to_string(),
                ))
            })
            .collect())
    }

    /// The store keeps the page: whoever shows it next has it at once.
    fn has_page(&self, id: &str) -> Result<bool, String> {
        match self.0.engine().store("steam") {
            Some(steam) => Ok(steam.details(id)?.is_some()),
            None => Ok(false),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FindInput {
    /// The game's whole name, or a link to its page on Steam or the App Store.
    name: String,
}

pub struct LookupModule;

impl Module for LookupModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "lookup",
            name: "Game lookup",
            summary: "What's known about a game no store of yours has a page of, found by its name.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "lookup.find",
            "Finds a game by its whole name on Steam, the App Store, PCGamingWiki and Wikipedia, and shows what they tell about it (may use the network).",
            Safety::Reads,
            |cx, i: FindInput| {
                let ask = Ask::read(&i.name).map_err(ActionError::BadInput)?;
                find(&ask, &cache_dir(), &OnSteam(cx), &fetch)
                    .map_err(ActionError::Failed)
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A Steam whose search a function answers. It has the page of app 7 only.
    impl<F: Fn(&str) -> Result<Vec<(String, String)>, String>> Steam for F {
        fn search(&self, term: &str) -> Result<Vec<(String, String)>, String> {
            self(term)
        }
        fn has_page(&self, id: &str) -> Result<bool, String> {
            Ok(id == "7")
        }
    }

    fn no_steam(_: &str) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }

    fn sites(url: &str) -> Result<Option<String>, String> {
        Ok(if url.contains("itunes.apple.com") {
            Some(appstore::SAMPLE.into())
        } else if url.contains("pcgamingwiki.com") {
            pcgamingwiki::sample_answer(url)
        } else {
            None
        })
    }

    fn name(text: &str) -> Ask {
        Ask::read(text).unwrap()
    }

    #[test]
    fn a_name_or_a_page_is_asked_for() {
        assert_eq!(name(" SilverPalace "), Ask::Name("SilverPalace".into()));
        assert_eq!(
            name("https://store.steampowered.com/app/46500/Syberia/"),
            Ask::Steam("46500".into())
        );
        assert_eq!(
            name("https://apps.apple.com/us/app/silver-palace/id6758292278"),
            Ask::AppStore("6758292278".into())
        );
        assert!(Ask::read("https://example.com/app/5").is_err());
        assert!(Ask::read(" ! ").is_err());
        assert_eq!(name("../../Etc/x").file(), "etcx.json");
    }

    #[test]
    fn the_sites_tell_it_together() {
        let dir = tempfile::tempdir().unwrap();
        let known = find(&name("ExampleQuest"), dir.path(), &no_steam, &sites)
            .unwrap()
            .unwrap();
        assert_eq!(known.title, "Example Quest");
        let d = known.details;
        // the App Store's words and pictures, PCGamingWiki's facts
        assert!(d.description.unwrap().starts_with("The hero returns."));
        assert_eq!(d.screenshots.len(), 1);
        assert_eq!(d.developers, ["Example Studio"]);
        assert_eq!(d.release_date.as_deref(), Some("14 Dec, 2026"));
        assert!(d.requirements_minimum.is_some());
        let pages: Vec<_> = d.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(pages, ["App Store", "PCGamingWiki"]);
    }

    #[test]
    fn steam_comes_first_with_exactly_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let steam = |_: &str| {
            Ok(vec![
                ("1".into(), "Example Quest: Soundtrack".into()),
                ("2".into(), "Example Quest™".into()),
            ])
        };
        let nobody = |_: &str| panic!("Steam is enough");
        let known = find(&name("ExampleQuest"), dir.path(), &steam, &nobody)
            .unwrap()
            .unwrap();
        assert_eq!(known.on_steam.as_deref(), Some("2"));
        assert_eq!(known.title, "Example Quest™");
    }

    #[test]
    fn a_game_steam_only_keeps_the_page_of_is_found_there() {
        let wiki = |id: &'static str| {
            move |url: &str| {
                assert!(!url.contains("wikipedia"), "{url}");
                Ok(sites(url)?
                    .map(|a| a.replace("|steam appid  = ", &format!("|steam appid  = {id}"))))
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let known = find(&name("Example Quest®"), dir.path(), &no_steam, &wiki("7"))
            .unwrap()
            .unwrap();
        assert_eq!(known.on_steam.as_deref(), Some("7"));
        assert_eq!(known.title, "Example Quest");
        // a page that's gone: what the other sites tell
        let dir = tempfile::tempdir().unwrap();
        let known = find(&name("Example Quest®"), dir.path(), &no_steam, &wiki("8"))
            .unwrap()
            .unwrap();
        assert_eq!(known.on_steam, None);
        assert!(known.details.description.is_some());
    }

    #[test]
    fn answers_are_kept_also_that_there_is_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let asked = Cell::new(0);
        let nothing = |_: &str| {
            asked.set(asked.get() + 1);
            Ok(None)
        };
        let ask = name("My Script");
        assert_eq!(find(&ask, dir.path(), &no_steam, &nothing), Ok(None));
        let first = asked.get();
        assert!(first > 0);
        assert_eq!(find(&ask, dir.path(), &no_steam, &nothing), Ok(None));
        assert_eq!(asked.get(), first);
        assert_eq!(kept(&dir.path().join(ask.file())), Some((None, true)));
    }

    #[test]
    fn a_site_that_fails_isnt_kept_and_the_older_answer_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let offline = |_: &str| Err("offline".to_string());
        let ask = name("Example Quest");
        let file = dir.path().join(ask.file());
        assert_eq!(
            find(&ask, dir.path(), &no_steam, &offline),
            Err("offline".into())
        );
        assert!(!file.exists());

        // another folder: the session remembers the failure for this one
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(ask.file());
        let old = Kept {
            known: Some(Known {
                title: "Older".into(),
                ..Default::default()
            }),
        };
        std::fs::write(&file, serde_json::to_string(&old).unwrap()).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() - 30 * DAY)
            .unwrap();
        let known = find(&ask, dir.path(), &no_steam, &offline)
            .unwrap()
            .unwrap();
        assert_eq!(known.title, "Older");
    }

    #[test]
    fn one_site_down_still_shows_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let get = |url: &str| {
            if url.contains("itunes") {
                return Err("itunes.apple.com didn't answer.".to_string());
            }
            sites(url)
        };
        let ask = name("Example Quest");
        let known = find(&ask, dir.path(), &no_steam, &get).unwrap().unwrap();
        assert_eq!(known.details.developers, ["Example Studio"]);
        // asked again next time
        assert!(!dir.path().join(ask.file()).exists());
    }

    #[test]
    fn an_app_that_only_shares_the_name_is_left_out() {
        let app = |maker: &str, reviews| GameDetails {
            developers: vec![maker.into()],
            player_rating: Some(ludrift_core::Rating {
                stars: 3.0,
                summary: None,
                reviews,
            }),
            ..Default::default()
        };
        let wiki = GameDetails {
            developers: vec!["Silver Studio".into()],
            publishers: vec!["Elementa".into()],
            ..Default::default()
        };
        assert!(is_the_game(
            &app("ELEMENTA GAMES PTE. LTD.", 0),
            Some(&wiki)
        ));
        assert!(!is_the_game(&app("Elemental Fun", 3), Some(&wiki)));
        assert!(is_the_game(
            &app("Another Name of Theirs", 582_267),
            Some(&wiki)
        ));
        assert!(!is_the_game(&app("Someone", 3), None));

        // a page the user gave is taken as it is
        let dir = tempfile::tempdir().unwrap();
        let few = |url: &str| {
            Ok(url.contains("itunes").then(|| {
                r#"{"results":[{"trackName":"Tiny","genres":["Games"],"artistName":"Someone",
                    "trackViewUrl":"https://apps.apple.com/us/app/tiny/id9","description":"Small."}]}"#
                    .to_string()
            }))
        };
        assert_eq!(find(&name("Tiny"), dir.path(), &no_steam, &few), Ok(None));
        let link = name("https://apps.apple.com/us/app/tiny/id9");
        let known = find(&link, dir.path(), &no_steam, &few).unwrap().unwrap();
        assert_eq!(known.title, "Tiny");
    }

    #[test]
    fn only_web_addresses_are_links() {
        assert!(is_web("https://example.com/a?b=1"));
        assert!(!is_web("file:///etc/passwd"));
        assert!(!is_web("javascript:alert(1)"));
        assert!(!is_web("https://example.com/a b"));
    }
}
