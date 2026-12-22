//! Apple's App Store, through its public search (`itunes.apple.com/search`, no key). Many games that
//! come with their own launcher instead of a PC store are on phones too: its page has their
//! description, pictures, genres and what players think.

use crate::names::same;
use crate::{Get, date, encode};
use ludrift_core::{Block, GameDetails, Rating, SitePage, Span};
use serde_json::Value;

pub const NAME: &str = "App Store";

/// The game with exactly this name; `search` is how it's searched for.
pub fn find(name: &str, search: &str, get: &Get) -> Result<Option<GameDetails>, String> {
    let url = format!(
        "https://itunes.apple.com/search?term={}&media=software&entity=software&country=us&limit=10",
        encode(search)
    );
    let games = games(get(&url)?)?;
    Ok(games
        .iter()
        .find(|g| g["trackName"].as_str().is_some_and(|n| same(n, name)))
        .map(details))
}

/// The game with this id.
pub fn by_id(id: &str, get: &Get) -> Result<Option<GameDetails>, String> {
    let url = format!("https://itunes.apple.com/lookup?id={id}&country=us");
    Ok(games(get(&url)?)?.first().map(details))
}

/// The id in a link to a game's page (`https://apps.apple.com/us/app/silver-palace/id6758292278`).
pub fn id_in(link: &str) -> Option<String> {
    let (_, path) = link.split_once("apps.apple.com/")?;
    path.split(['/', '?', '#'])
        .filter_map(|part| part.strip_prefix("id"))
        .find(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

/// The games in an answer; other apps are left out.
fn games(answer: Option<String>) -> Result<Vec<Value>, String> {
    let Some(text) = answer else {
        return Ok(Vec::new());
    };
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| "The App Store answered with something else than data.".to_string())?;
    Ok(v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["genres"]
                .as_array()
                .is_some_and(|g| g.iter().any(|g| g == "Games"))
        })
        .cloned()
        .collect())
}

fn details(g: &Value) -> GameDetails {
    let text = |key: &str| {
        g[key]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let pictures = |key: &str| -> Vec<String> {
        g[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| full_size(u.as_str()?))
            .collect()
    };
    let description = text("description");
    let mut screenshots = pictures("screenshotUrls");
    if screenshots.is_empty() {
        screenshots = pictures("ipadScreenshotUrls");
    }
    let players = g["userRatingCount"].as_u64().unwrap_or(0);
    let url = text("trackViewUrl").map(|u| u.split('?').next().unwrap_or(&u).to_string());
    GameDetails {
        title: text("trackName"),
        kind: Some("game".into()),
        about: description.as_deref().map(blocks).unwrap_or_default(),
        description,
        developers: text("artistName").into_iter().collect(),
        release_date: text("releaseDate").and_then(|d| date::from_iso(&d)),
        genres: g["genres"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|g| *g != "Games")
            .map(str::to_string)
            .collect(),
        screenshots,
        website: text("sellerUrl").filter(|u| crate::is_web(u)),
        player_rating: g["averageUserRating"]
            .as_f64()
            .filter(|_| players > 0)
            .map(|stars| Rating::from_percent(stars * 20.0, players, Some(NAME.into()))),
        pages: url
            .into_iter()
            .filter(|u| crate::is_web(u))
            .map(|url| SitePage {
                name: NAME.into(),
                url,
            })
            .collect(),
        ..Default::default()
    }
}

/// A picture's address at a size for a window: the search gives small ones (`…/320x480bb.jpg`), and
/// the size asked for is the box the picture fits in.
fn full_size(url: &str) -> Option<String> {
    let (picture, size) = url.rsplit_once('/')?;
    (url.starts_with("https://") && size.contains("bb."))
        .then(|| format!("{picture}/1920x1920bb.jpg"))
}

/// A description as blocks. It's plain text whose makers write headings as short lines of their own,
/// some between dashes or brackets, and lists with a mark before each item.
fn blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for part in text.replace("\r\n", "\n").split("\n\n") {
        let lines: Vec<&str> = part
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let mut words: Vec<&str> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let next = lines.get(i + 1);
            let heading = match framed(line) {
                Some(inside) => Some((inside, 2)),
                // the first line of its paragraph, over longer ones
                None => (words.is_empty()
                    && short(line)
                    && next.is_some_and(|n| !short(n) && item(n).is_none()))
                .then_some((*line, 3)),
            };
            if let Some((text, level)) = heading {
                paragraph(&mut out, &mut words);
                out.push(Block::Heading {
                    text: text.to_string(),
                    level,
                });
            } else if let Some(text) = item(line) {
                paragraph(&mut out, &mut words);
                let spans = vec![plain(text)];
                match out.last_mut() {
                    Some(Block::List { items, .. }) => items.push(spans),
                    _ => out.push(Block::List {
                        items: vec![spans],
                        ordered: false,
                    }),
                }
            } else {
                words.push(line);
            }
        }
        paragraph(&mut out, &mut words);
    }
    out
}

fn plain(text: &str) -> Span {
    Span {
        text: text.to_string(),
        ..Default::default()
    }
}

fn paragraph(out: &mut Vec<Block>, lines: &mut Vec<&str>) {
    if !lines.is_empty() {
        out.push(Block::Paragraph {
            spans: vec![plain(&lines.join("\n"))],
        });
        lines.clear();
    }
}

/// A line that reads as a title: short, without a sentence's end.
fn short(line: &str) -> bool {
    line.chars().count() <= 60 && !line.ends_with(['.', '!', '?', ',', ';', ':', '…', '。', '！'])
}

/// What's between the marks of a line like "— GAME FEATURES —" or "【Story】".
fn framed(line: &str) -> Option<&str> {
    let mark = |c: char| "—–-=*~◆■★【】《》[]<>".contains(c) || c.is_whitespace();
    let inside = line.trim_matches(mark);
    let both = line.starts_with(mark) && line.ends_with(mark);
    (both && !inside.is_empty() && inside.chars().count() <= 60).then_some(inside)
}

/// A list item's words, without its mark.
fn item(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(['•', '●', '・', '▪', '◦', '-', '*', '–'])?;
    // "-5 °C" is no item, "•Item" is one
    (rest.starts_with(' ') || line.starts_with(['•', '●', '・', '▪', '◦']))
        .then(|| rest.trim())
        .filter(|t| !t.is_empty())
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"{"resultCount":3,"results":[
  {"trackName":"Example Quest Wallpapers","genres":["Entertainment"],"trackId":1},
  {"trackName":"Example Quest: Pocket","genres":["Games"],"trackId":2},
  {"trackName":"Example Quest","genres":["Games","Role Playing"],"trackId":3,
   "artistName":"Example Studio Ltd.","sellerUrl":"https://quest.example.com/home",
   "trackViewUrl":"https://apps.apple.com/us/app/example-quest/id3?uo=4",
   "releaseDate":"2026-12-10T08:00:00Z","averageUserRating":3.8,"userRatingCount":2417,
   "screenshotUrls":["https://is1-ssl.mzstatic.com/image/thumb/a/01.png/320x480bb.jpg","http://plain.example/2.png/320x480bb.jpg"],
   "ipadScreenshotUrls":["https://is1-ssl.mzstatic.com/image/thumb/b/01.png/360x480bb.jpg"],
   "description":"The hero returns.\nThe town needs one.\n\nWelcome back.\n\n— FEATURES —\nA Big Town\nIt has many streets, and every one of them leads to a door that nobody has opened yet.\n\n• Swords\n• Shields"}
]}"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(_: &str) -> Result<Option<String>, String> {
        Ok(Some(SAMPLE.into()))
    }

    #[test]
    fn the_game_with_exactly_the_name() {
        let d = find("ExampleQuest", "Example Quest", &answer)
            .unwrap()
            .unwrap();
        assert_eq!(d.title.as_deref(), Some("Example Quest"));
        assert_eq!(d.developers, ["Example Studio Ltd."]);
        assert_eq!(d.genres, ["Role Playing"]);
        assert_eq!(d.release_date.as_deref(), Some("10 Dec, 2026"));
        assert_eq!(
            d.screenshots,
            ["https://is1-ssl.mzstatic.com/image/thumb/a/01.png/1920x1920bb.jpg"]
        );
        assert_eq!(d.website.as_deref(), Some("https://quest.example.com/home"));
        let r = d.player_rating.unwrap();
        assert_eq!((r.stars, r.reviews), (4.0, 2417));
        assert_eq!(
            d.pages[0].url,
            "https://apps.apple.com/us/app/example-quest/id3"
        );
        // not a game, and another game
        assert!(
            find("Example Quest Wallpapers", "x", &answer)
                .unwrap()
                .is_none()
        );
        assert!(find("Example", "x", &answer).unwrap().is_none());
    }

    #[test]
    fn a_description_gets_its_headings_and_lists() {
        let d = find("Example Quest", "x", &answer).unwrap().unwrap();
        let says = |t: &str| vec![plain(t)];
        assert_eq!(
            d.about,
            [
                Block::Paragraph {
                    spans: says("The hero returns.\nThe town needs one.")
                },
                Block::Paragraph {
                    spans: says("Welcome back.")
                },
                Block::Heading {
                    text: "FEATURES".into(),
                    level: 2
                },
                Block::Heading {
                    text: "A Big Town".into(),
                    level: 3
                },
                Block::Paragraph {
                    spans: says(
                        "It has many streets, and every one of them leads to a door that nobody has opened yet."
                    )
                },
                Block::List {
                    items: vec![says("Swords"), says("Shields")],
                    ordered: false
                },
            ]
        );
    }

    #[test]
    fn the_id_in_a_link() {
        let id = |l| id_in(l);
        assert_eq!(
            id("https://apps.apple.com/us/app/silver-palace/id6758292278?uo=4").as_deref(),
            Some("6758292278")
        );
        assert_eq!(id("https://apps.apple.com/us/app/idle-game"), None);
        assert_eq!(id("https://example.com/id5"), None);
    }
}
