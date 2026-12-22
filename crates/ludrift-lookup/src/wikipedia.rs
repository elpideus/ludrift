//! Wikipedia: the start of a game's article, for one the App Store doesn't have. No key.

use crate::names::same;
use crate::{Get, encode};
use ludrift_core::{Block, GameDetails, SitePage, Span};
use serde_json::Value;

pub const NAME: &str = "Wikipedia";

/// The article about the game with this name: only one that Wikipedia itself describes as a video
/// game ("2007 rhythm video game"), since most games' names mean something else too.
pub fn find(name: &str, search: &str, get: &Get) -> Result<Option<GameDetails>, String> {
    let url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&titles={}&prop=extracts%7Cpageprops%7Cinfo&inprop=url&exintro=1&explaintext=1&redirects=1&format=json&formatversion=2",
        encode(&format!("{search} (video game)|{search}"))
    );
    let Some(text) = get(&url)? else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| "Wikipedia answered with something else than data.".to_string())?;
    Ok(v["query"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|p| article(p, name)))
}

fn article(p: &Value, name: &str) -> Option<GameDetails> {
    let title = p["title"].as_str()?;
    let title = title.strip_suffix(" (video game)").unwrap_or(title);
    let what = p["pageprops"]["wikibase-shortdesc"]
        .as_str()?
        .to_lowercase();
    let one_game = what.contains("video game")
        && !["series", "franchise", "developer", "publisher", "company"]
            .iter()
            .any(|w| what.contains(w));
    if !same(title, name) || !one_game {
        return None;
    }
    let text = without_marks(p["extract"].as_str()?);
    let paragraphs: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if paragraphs.is_empty() {
        return None;
    }
    Some(GameDetails {
        title: Some(title.to_string()),
        kind: Some("game".into()),
        description: Some(paragraphs.join("\n\n")),
        about: paragraphs
            .iter()
            .map(|t| Block::Paragraph {
                spans: vec![Span {
                    text: t.to_string(),
                    ..Default::default()
                }],
            })
            .collect(),
        pages: p["fullurl"]
            .as_str()
            .filter(|u| crate::is_web(u))
            .map(|url| SitePage {
                name: NAME.into(),
                url: url.into(),
            })
            .into_iter()
            .collect(),
        ..Default::default()
    })
}

/// The text without its references' marks ("[1:38]").
fn without_marks(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(']').filter(|end| {
            *end > 1
                && rest[1..*end]
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == ':' || c == '–' || c == '-')
        });
        let skip = match end {
            Some(end) => end + 1,
            None => {
                out.push('[');
                1
            }
        };
        rest = &rest[skip..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(pages: &str) -> impl Fn(&str) -> Result<Option<String>, String> {
        let text = format!(r#"{{"query":{{"pages":[{pages}]}}}}"#);
        move |_| Ok(Some(text.clone()))
    }

    #[test]
    fn only_an_article_about_a_video_game() {
        let get = answer(
            r#"{"title":"Doors","extract":"Doors open.","pageprops":{"wikibase-shortdesc":"Movable barriers"}},
               {"title":"Doors (video game)","fullurl":"https://en.wikipedia.org/wiki/Doors_(video_game)",
                "extract":"Doors is a game[1:38] about doors [sic].\nIt has many.",
                "pageprops":{"wikibase-shortdesc":"2020 puzzle video game"}}"#,
        );
        let d = find("doors", "doors", &get).unwrap().unwrap();
        assert_eq!(d.title.as_deref(), Some("Doors"));
        assert_eq!(
            d.description.as_deref(),
            Some("Doors is a game about doors [sic].\n\nIt has many.")
        );
        assert_eq!(d.about.len(), 2);
        assert_eq!(d.pages[0].name, "Wikipedia");
    }

    #[test]
    fn a_series_or_a_missing_article_is_none() {
        let series = answer(
            r#"{"title":"Doors","extract":"x","pageprops":{"wikibase-shortdesc":"Video game series"}},
               {"title":"Doors (video game)","missing":true}"#,
        );
        assert_eq!(find("Doors", "Doors", &series).unwrap(), None);
        assert_eq!(find("Doors", "Doors", &|_| Ok(None)).unwrap(), None);
    }
}
