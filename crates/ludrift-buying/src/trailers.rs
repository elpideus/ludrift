//! A game's official trailers, for one whose store page has none (your own games, ones straight from their makers): the
//! ones on YouTube that its makers put there. The search is `game.videos`' own; what's official is
//! told by whose channel a video is on:
//!
//! 1. a verified channel named like the game or one of its makers, and the consoles' own channels;
//! 2. else a channel with that name that isn't verified (small games' never are);
//! 3. else the press's copy of an "official trailer".
//!
//! Regional channels ("VALORANT - France"), fans' and reactions fall out by that. A maker's channel
//! has its other games too: the title has to name this one, and not go on into a sequel's name.

use crate::videos::search;
use crate::{Get, fetch, has_phrase, name_forms, plain, without_edition};
use ludrift_core::{Trailer, Video};
use std::path::Path;

/// At most this many: the media has the screenshots too.
const MOST: usize = 4;
/// How long a trailer lasts, in seconds. Shorter is an ad, longer a show or a compilation.
const LENGTH: std::ops::RangeInclusive<u32> = 10..=600;

const TRAILER: [&str; 5] = ["trailer", "trailers", "teaser", "cinematic", "pv"];
/// About the game as a whole: these come before a character's or an update's.
const MAIN: [&str; 11] = [
    "official",
    "launch",
    "release",
    "reveal",
    "announcement",
    "debut",
    "gameplay",
    "cinematic",
    "concept",
    "story",
    "overview",
];
/// On a game's channel, but not the game (unless its name says so).
const NOT_THE_GAME: [&str; 17] = [
    "movie",
    "film",
    "netflix",
    "anime",
    "live",
    "esports",
    "championship",
    "champions",
    "tournament",
    "world cup",
    "worlds",
    "concert",
    "soundtrack",
    "ost",
    "reaction",
    "making of",
    "behind the scenes",
];
/// What may follow the game's name in a title without making it another game's.
const GOES_ON: [&str; 44] = [
    "trailer",
    "trailers",
    "teaser",
    "cinematic",
    "pv",
    "cg",
    "official",
    "launch",
    "release",
    "reveal",
    "announcement",
    "debut",
    "gameplay",
    "concept",
    "overview",
    "promo",
    "promotional",
    "accolades",
    "beta",
    "alpha",
    "demo",
    "closed",
    "open",
    "early",
    "version",
    "update",
    "patch",
    "season",
    "pc",
    "ps4",
    "ps5",
    "xbox",
    "switch",
    "steam",
    "ultimate",
    "definitive",
    "deluxe",
    "complete",
    "enhanced",
    "anniversary",
    "goty",
    "game",
    "is",
    "e3",
];
/// Where the consoles and stores put the trailers their games' makers give them.
const PLATFORMS: [&str; 6] = [
    "playstation",
    "xbox",
    "nintendo",
    "nintendo of america",
    "epic games store",
    "gogcom",
];
const PRESS: [&str; 5] = [
    "ign",
    "gamespot",
    "gamespot trailers",
    "gametrailers",
    "game trailers",
];
/// Words channels and companies add to their name: "Battlestate" is "Battlestate Games", "KURO
/// GAMES" is "Kuro Game Co., Ltd.".
const ADDED: [&str; 24] = [
    "official",
    "game",
    "games",
    "studio",
    "studios",
    "entertainment",
    "interactive",
    "software",
    "channel",
    "global",
    "english",
    "en",
    "the",
    "inc",
    "ltd",
    "llc",
    "pte",
    "co",
    "corp",
    "corporation",
    "company",
    "limited",
    "gmbh",
    "ab",
];

/// The official trailers of the game named `name`, made by `makers`; the ones about the whole game
/// first. Empty: none found.
pub fn trailers(name: &str, makers: &[String], cache_dir: &Path) -> Result<Vec<Trailer>, String> {
    trailers_with(name, makers, cache_dir, &fetch)
}

pub(crate) fn trailers_with(
    name: &str,
    makers: &[String],
    cache_dir: &Path,
    get: &Get<'_>,
) -> Result<Vec<Trailer>, String> {
    let name = without_edition(name);
    if plain(&name).is_empty() {
        return Err("No game name given.".to_string());
    }
    // the search `game.videos` makes too; the narrower one only when that has none about the whole
    // game (a game with a new trailer for each update)
    let mut found = search(&name, "trailer", cache_dir, get)?;
    let (mut best, main) = official(&name, makers, &found);
    if !main && let Ok(more) = search(&name, "official trailer", cache_dir, get) {
        found.extend(more);
        best = official(&name, makers, &found).0;
    }
    Ok(best.into_iter().map(as_trailer).collect())
}

fn as_trailer(v: Video) -> Trailer {
    Trailer {
        name: v.title,
        thumbnail: Some(v.thumbnail),
        youtube: Some(v.url),
        ..Trailer::default()
    }
}

/// Whose channel a video is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Channel {
    /// The game's or its makers'.
    Makers,
    Platform,
    /// Named like the game or its makers, but YouTube hasn't verified it.
    Unverified,
    Press,
}

/// The official trailers among a search's videos, and whether one is about the whole game.
fn official(name: &str, makers: &[String], found: &[Video]) -> (Vec<Video>, bool) {
    let forms = name_forms(name);
    let games: Vec<String> = forms.iter().map(|f| bare(f)).collect();
    let makers: Vec<String> = makers
        .iter()
        .map(|m| bare(m))
        .filter(|m| !m.is_empty())
        .collect();
    let mut kept: Vec<(Channel, bool, &Video)> = Vec::new();
    for v in found {
        let title = plain(&v.title);
        let has = |list: &[&str]| list.iter().any(|w| has_phrase(&title, w));
        let elsewhere = NOT_THE_GAME
            .iter()
            .any(|w| has_phrase(&title, w) && !forms.iter().any(|f| has_phrase(f, w)));
        if !has(&TRAILER) || elsewhere || !v.length_secs.is_some_and(|s| LENGTH.contains(&s)) {
            continue;
        }
        let named = names(&v.title, &forms);
        let on = plain(&v.channel);
        let its_own = games.contains(&bare(&v.channel));
        let channel = if its_own || makers.contains(&bare(&v.channel)) {
            match v.channel_verified {
                true => Channel::Makers,
                false => Channel::Unverified,
            }
        } else if v.channel_verified && PLATFORMS.contains(&on.as_str()) {
            Channel::Platform
        } else if v.channel_verified && PRESS.contains(&on.as_str()) && has(&["official"]) {
            Channel::Press
        } else {
            continue;
        };
        // on the game's own channel everything is about it; elsewhere the title has to say so
        if !(its_own && channel == Channel::Makers) && !matches!(named, Named::Game { .. }) {
            continue;
        }
        let main = !has(&["spoiler", "spoilers"])
            && match named {
                Named::Game { trailer } => trailer || has(&MAIN),
                Named::No => has(&MAIN),
                Named::Another => false,
            };
        kept.push((channel, main, v));
    }
    // the sure ones; without any, the next best
    let sure = |c: Channel| matches!(c, Channel::Makers | Channel::Platform);
    let best = kept.iter().map(|(c, ..)| *c).min();
    kept.retain(|(c, ..)| Some(*c) == best || (sure(*c) && best.is_some_and(sure)));
    // (a stable sort: YouTube's order within each)
    kept.sort_by_key(|(c, main, _)| (!main, *c));
    let main = kept.first().is_some_and(|(_, main, _)| *main);
    let mut out: Vec<Video> = Vec::new();
    for (_, _, v) in kept {
        // the same trailer on another channel lasts as long
        let again = out.iter().any(|o| {
            o.id == v.id
                || (o.channel != v.channel
                    && o.length_secs
                        .unwrap_or(0)
                        .abs_diff(v.length_secs.unwrap_or(0))
                        <= 1)
        });
        if !again {
            out.push(v.clone());
        }
    }
    out.truncate(MOST);
    (out, main)
}

/// A channel's, company's or game's name without what they add to it, its letters and digits only:
/// `Punishing Gray Raven Official` → `punishinggrayraven`.
fn bare(name: &str) -> String {
    let words = plain(name);
    let own: String = words
        .split(' ')
        .filter(|w| !ADDED.contains(w))
        .collect::<Vec<_>>()
        .concat();
    match own.is_empty() {
        true => words.replace(' ', ""),
        false => own,
    }
}

/// Whether a title names a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Named {
    No,
    /// It does; `trailer`: "<name> Trailer".
    Game {
        trailer: bool,
    },
    /// Its name goes on into another's: a sequel, a spin-off, a film ("Hades II").
    Another,
}

/// A title's word; `apart`: a dash, a bar, a bracket… comes before it.
struct Word {
    text: String,
    apart: bool,
}

fn words(title: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let (mut open, mut apart) = (false, false);
    let mut before = ' ';
    let mut chars = title.chars().flat_map(char::to_lowercase).peekable();
    while let Some(c) = chars.next() {
        let after = chars.peek().copied().unwrap_or(' ');
        match c {
            // some titles use this letter as a bar
            '丨' => (open, apart) = (false, true),
            c if c.is_alphanumeric() => {
                if !open {
                    out.push(Word {
                        text: String::new(),
                        apart,
                    });
                    (open, apart) = (true, false);
                }
                out.last_mut().unwrap().text.push(c);
            }
            // a version's: 1.0
            '.' if open && before.is_ascii_digit() && after.is_ascii_digit() => {
                out.last_mut().unwrap().text.push('.');
            }
            // dropped without a break, as in `plain`
            '\'' | '’' | '‘' | '`' | '.' | '™' | '®' | '©' => {}
            _ => {
                open = false;
                let within = c == '-' && !before.is_whitespace() && !after.is_whitespace();
                apart |= !(c.is_whitespace() || within || matches!(c, ':' | '&' | '+' | '×'));
            }
        }
        before = c;
    }
    out
}

fn names(title: &str, forms: &[String]) -> Named {
    let words = words(title);
    let keys: Vec<String> = forms.iter().map(|f| f.replace(' ', "")).collect();
    let mut named = Named::No;
    for from in 0..words.len() {
        let mut so_far = String::new();
        for to in from..words.len() {
            so_far.extend(words[to].text.chars().filter(|c| c.is_alphanumeric()));
            if !keys.iter().any(|k| k.starts_with(&so_far)) {
                break;
            }
            if !keys.contains(&so_far) {
                continue;
            }
            let next = words.get(to + 1);
            let trailer = |w: Option<&Word>| w.is_some_and(|w| TRAILER.contains(&w.text.as_str()));
            let same_game = next.is_none_or(|w| {
                let version = w.text.trim_start_matches('v');
                w.apart
                    || GOES_ON.contains(&w.text.as_str())
                    || (version.contains('.')
                        && version.chars().all(|c| c.is_ascii_digit() || c == '.'))
                    || (w.text == "story" && trailer(words.get(to + 2)))
            });
            if same_game {
                return Named::Game {
                    trailer: trailer(next.filter(|w| !w.apart)),
                };
            }
            named = Named::Another;
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(title: &str, channel: &str, verified: bool, length: u32) -> Video {
        Video {
            id: format!("{channel}/{title}"),
            title: title.into(),
            channel: channel.into(),
            channel_verified: verified,
            length_secs: Some(length),
            thumbnail: "https://i.ytimg.com/vi/x/hq720.jpg".into(),
            url: "https://www.youtube.com/watch?v=x".into(),
            ..Video::default()
        }
    }

    fn titles(name: &str, makers: &[&str], found: &[Video]) -> Vec<String> {
        let makers: Vec<String> = makers.iter().map(|m| m.to_string()).collect();
        official(name, &makers, found)
            .0
            .into_iter()
            .map(|v| v.title)
            .collect()
    }

    #[test]
    fn the_games_own_channel_comes_first() {
        let found = [
            video("Example Quest - Official Reveal Trailer", "IGN", true, 179),
            video(
                "Example Quest | Mira Character Trailer",
                "Example Quest",
                true,
                183,
            ),
            video(
                "Example Quest | Official Launch Trailer - Dawn",
                "Example Quest",
                true,
                111,
            ),
            video(
                "Example Quest Trailer [4K 60FPS]",
                "02-somebody",
                false,
                185,
            ),
            video(
                "I REACT to the Example Quest trailer",
                "Loud Person",
                true,
                900,
            ),
            video(
                "Example Quest Trailer | The Age of Examples",
                "Example Quest",
                true,
                179,
            ),
            video(
                "Example Quest | Bande-annonce / Trailer",
                "Example Quest - France",
                true,
                100,
            ),
            video(
                "Example Quest Live: World Tour Trailer",
                "Example Quest",
                true,
                60,
            ),
        ];
        assert_eq!(
            titles("Example Quest", &["Sample Works"], &found),
            [
                "Example Quest | Official Launch Trailer - Dawn",
                "Example Quest Trailer | The Age of Examples",
                "Example Quest | Mira Character Trailer",
            ]
        );
    }

    #[test]
    fn spoilers_never_lead() {
        let found = [
            video(
                "Example Quest Story Teaser (Contains spoilers)",
                "Example Quest",
                true,
                200,
            ),
            video(
                "Example Quest Announcement Trailer",
                "Example Quest",
                true,
                114,
            ),
        ];
        assert_eq!(
            titles("Example Quest", &[], &found)[0],
            "Example Quest Announcement Trailer"
        );
    }

    #[test]
    fn a_makers_channel_only_for_this_game() {
        let found = [
            video(
                "EXAMPLE Resonant - Launch Trailer",
                "Sample Works",
                true,
                85,
            ),
            video("Example II | Official Trailer", "Sample Works", true, 90),
            video("Example Ultimate Edition Trailer", "Sample Works", true, 91),
            video(
                "Example 1.0 - Storyline Release Trailer",
                "Sample Works",
                true,
                220,
            ),
            video("Example - Launch Trailer | PS4", "PlayStation", true, 121),
            // the same as the maker's own
            video(
                "Example - 1.0 Release Trailer | PS5",
                "PlayStation",
                true,
                221,
            ),
            video("Other Game Trailer", "Sample Works", true, 91),
        ];
        assert_eq!(
            titles("Example", &["Sample Works Co., Ltd."], &found),
            [
                "Example 1.0 - Storyline Release Trailer",
                "Example - Launch Trailer | PS4",
                "Example Ultimate Edition Trailer",
            ]
        );
    }

    #[test]
    fn without_a_verified_channel_the_next_best() {
        let small = video("ExampleQuest Launch Trailer", "ExampleQuest", false, 103);
        let press = video("Example Quest - Official Trailer", "IGN", true, 120);
        let leak = video("Example Quest - Trailer", "IGN", true, 130);
        let fan = video(
            "Example Quest Official Concept Trailer (Fanmade)",
            "Somebody",
            false,
            114,
        );
        assert_eq!(
            titles(
                "Example Quest",
                &[],
                &[press.clone(), small, leak.clone(), fan.clone()]
            ),
            ["ExampleQuest Launch Trailer"]
        );
        assert_eq!(
            titles("Example Quest", &[], &[leak, press, fan.clone()]),
            ["Example Quest - Official Trailer"]
        );
        assert!(titles("Example Quest", &[], &[fan]).is_empty());
    }

    #[test]
    fn titles_name_the_game_or_another() {
        let of = |title: &str, name: &str| names(title, &name_forms(name));
        let game = Named::Game { trailer: false };
        assert_eq!(
            of("Example Quest™ Trailer", "Example Quest"),
            Named::Game { trailer: true }
        );
        assert_eq!(
            of("Dawn | Cinematic - Example: Quest", "Example Quest"),
            game
        );
        assert_eq!(of("Example Quest丨Beta Trailer", "Example Quest"), game);
        assert_eq!(of("Example Quest Story Trailer", "Example Quest"), game);
        assert_eq!(
            of("Example Quest Story Mode Trailer", "Example Quest"),
            Named::Another
        );
        assert_eq!(
            of("Example Quest 2 Trailer", "Example Quest"),
            Named::Another
        );
        assert_eq!(
            of("An Example Quest Movie | Trailer", "Example Quest"),
            Named::Another
        );
        assert_eq!(of("Example Questing Trailer", "Example Quest"), Named::No);
        assert_eq!(
            of("Example-Man Trailer", "Example-Man"),
            Named::Game { trailer: true }
        );
    }

    #[test]
    fn the_narrower_search_only_when_needed() {
        let dir = tempfile::tempdir().unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let page = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            Ok(Some("var ytInitialData = {\"contents\":{}};".to_string()))
        };
        assert_eq!(
            trailers_with("Example Quest", &[], dir.path(), &page).unwrap(),
            Vec::new()
        );
        let asked = asked.into_inner();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("example%20quest%20trailer&"));
        assert!(asked[1].contains("example%20quest%20official%20trailer&"));
    }
}
