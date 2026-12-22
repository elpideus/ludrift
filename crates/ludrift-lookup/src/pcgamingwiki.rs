//! PCGamingWiki: who made a PC game, when it came out, what it needs and its site. No key. Its pages
//! are read as wikitext (`action=parse`): the facts are in templates with named fields.

use crate::names::same;
use crate::{Get, date, encode};
use ludrift_core::{GameDetails, SitePage};
use serde_json::Value;

pub const NAME: &str = "PCGamingWiki";
const API: &str = "https://www.pcgamingwiki.com/w/api.php";

/// A game's page.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub details: GameDetails,
    /// Its Steam app id, also of a game Steam doesn't sell any more: its search leaves those out.
    pub steam_id: Option<String>,
}

/// The page of the game with exactly this name; `search` is how it's searched for.
pub fn find(name: &str, search: &str, get: &Get) -> Result<Option<Page>, String> {
    let found = json(get(&format!(
        "{API}?action=opensearch&search={}&limit=10&format=json",
        encode(search)
    ))?)?;
    let Some(title) = found[1]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|t| same(t, name))
    else {
        return Ok(None);
    };
    let page = json(get(&format!(
        "{API}?action=parse&page={}&prop=wikitext&redirects=1&format=json",
        encode(title)
    ))?)?;
    Ok(page["parse"]["wikitext"]["*"]
        .as_str()
        .and_then(|text| page_of(title, text)))
}

fn json(answer: Option<String>) -> Result<Value, String> {
    match answer {
        Some(text) => serde_json::from_str(&text)
            .map_err(|_| "PCGamingWiki answered with something else than data.".to_string()),
        None => Ok(Value::Null),
    }
}

/// What a page tells. `None`: it isn't a game's.
fn page_of(title: &str, text: &str) -> Option<Page> {
    let text = without_notes(text);
    let game = templates(&text, "Infobox game").into_iter().next()?;
    let rows = |row: &str| templates(&text, &format!("Infobox game/row/{row}"));
    let names = |row: &str| -> Vec<String> {
        let all = rows(row);
        // a row with more fields is a company for one region only
        let main: Vec<_> = all.iter().filter(|r| r.at(1).is_none()).collect();
        let used = if main.is_empty() {
            all.iter().collect()
        } else {
            main
        };
        used.into_iter().filter_map(|r| r.at(0)).collect()
    };
    let dates = rows("date");
    let released = dates
        .iter()
        .find(|r| r.at(0).as_deref() == Some("Windows"))
        .or(dates.first())
        .and_then(|r| date::from_words(&r.at(1)?));
    let needs = templates(&text, "System requirements");
    let needs = needs
        .iter()
        .find(|r| r.field("OSfamily").as_deref() == Some("Windows"))
        .or(needs.first());
    let details = GameDetails {
        title: Some(title.to_string()),
        kind: Some("game".into()),
        developers: names("developer"),
        publishers: names("publisher"),
        release_date: released,
        genres: rows("taxonomy/genres")
            .first()
            .and_then(|r| r.at(0))
            .map(|g| g.split(',').map(|g| g.trim().to_string()).collect())
            .unwrap_or_default(),
        requirements_minimum: needs.and_then(|n| requirements(n, "min")),
        requirements_recommended: needs.and_then(|n| requirements(n, "rec")),
        website: game.field("official site").filter(|u| crate::is_web(u)),
        pages: vec![SitePage {
            name: NAME.into(),
            url: format!(
                "https://www.pcgamingwiki.com/wiki/{}",
                encode(&title.replace(' ', "_"))
            ),
        }],
        ..Default::default()
    };
    Some(Page {
        details,
        steam_id: game
            .field("steam appid")
            .filter(|id| id.chars().all(|c| c.is_ascii_digit())),
    })
}

/// One level of requirements, a line each, as stores write them (`verdict` reads them so).
fn requirements(t: &Template, level: &str) -> Option<String> {
    let one = |name: &str| t.field(&format!("{level}{name}"));
    // other makers' cards and processors: "GPU", "GPU2", "GPU3"
    let any = |name: &str| {
        let all: Vec<String> = ["", "2", "3"]
            .iter()
            .filter_map(|n| one(&format!("{name}{n}")))
            .collect();
        (!all.is_empty()).then(|| all.join(" / "))
    };
    let system = t.field("OSfamily").unwrap_or_else(|| "Windows".into());
    let graphics = match (any("GPU"), one("VRAM")) {
        (Some(card), Some(memory)) => Some(format!("{card}, video memory {memory}")),
        (None, Some(memory)) => Some(format!("video memory {memory}")),
        (card, None) => card,
    };
    let lines: Vec<String> = [
        (
            "OS",
            // "10", "XP"
            one("OS").map(|v| match system == "Windows" && !v.contains("Windows") {
                true => format!("Windows {v}"),
                false => v,
            }),
        ),
        ("Processor", any("CPU")),
        ("Memory", one("RAM")),
        ("Graphics", graphics),
        ("DirectX", one("DX")),
        ("Storage", one("HD")),
        ("Other", one("other")),
    ]
    .into_iter()
    .filter_map(|(label, value)| Some(format!("• {label}: {}", value?)))
    .collect();
    // the system alone says nothing
    (lines.len() > 1).then(|| lines.join("\n"))
}

/// A template's fields, as the page writes them: `{{name|first|key = value}}`.
#[derive(Debug)]
struct Template(Vec<String>);

impl Template {
    /// The unnamed field at a place.
    fn at(&self, place: usize) -> Option<String> {
        self.0
            .iter()
            .filter(|f| !is_named(f))
            .nth(place)
            .map(|f| words(f))
            .filter(|f| !f.is_empty())
    }

    fn field(&self, name: &str) -> Option<String> {
        self.0.iter().find_map(|f| {
            let (key, value) = f.split_once('=')?;
            let value = words(value);
            (key.trim().eq_ignore_ascii_case(name) && !value.is_empty()).then_some(value)
        })
    }
}

/// `key = value`, not an address with a `=` in it.
fn is_named(field: &str) -> bool {
    field
        .split_once('=')
        .is_some_and(|(key, _)| key.trim().chars().all(|c| c.is_alphanumeric() || c == ' '))
}

/// Every template of this name in a text, in order.
fn templates(text: &str, name: &str) -> Vec<Template> {
    let mut out = Vec::new();
    let mut from = 0;
    let start = format!("{{{{{name}");
    while let Some(at) = text[from..].find(&start) {
        let inside = from + at + start.len();
        from = inside;
        // `Infobox game/row/…` isn't `Infobox game`
        if !text[inside..].trim_start().starts_with(['|', '}']) {
            continue;
        }
        if let Some(fields) = fields(&text[inside..]) {
            out.push(Template(fields));
        }
    }
    out
}

/// The fields up to the template's end: apart at the `|` that aren't in a template or a link of
/// their own. `None`: it has no end.
fn fields(text: &str) -> Option<Vec<String>> {
    let mut depth = 0;
    let mut fields = vec![String::new()];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let double = chars.peek() == Some(&c);
        match c {
            '{' | '[' if double => depth += 1,
            '}' if double && depth == 0 => {
                // what's before the first `|` is the rest of the name
                fields.remove(0);
                return Some(fields);
            }
            '}' | ']' if double => depth -= 1,
            '|' if depth == 0 => {
                fields.push(String::new());
                continue;
            }
            _ => {
                fields.last_mut()?.push(c);
                continue;
            }
        }
        chars.next();
        let field = fields.last_mut()?;
        field.push(c);
        field.push(c);
    }
    None
}

/// A text without its comments and references.
fn without_notes(text: &str) -> String {
    let text = cut(text, "<!--", "-->");
    // a reference without words first: it has no end tag
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("<ref") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>') else {
            return out;
        };
        let tag = &rest[at..at + end + 1];
        rest = &rest[at + end + 1..];
        if !tag.ends_with("/>") {
            rest = rest.split_once("</ref>").map_or("", |(_, after)| after);
        }
    }
    out.push_str(rest);
    out
}

/// A text without what's between two marks.
fn cut(text: &str, start: &str, end: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(start) {
        out.push_str(before);
        rest = after.split_once(end).map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// A field's words: links by what they show, templates and tags left out.
fn words(field: &str) -> String {
    let mut text = field.to_string();
    // the innermost first
    while let Some(end) = text.find("}}") {
        let Some(start) = text[..end].rfind("{{") else {
            break;
        };
        text.replace_range(start..end + 2, "");
    }
    while let Some(end) = text.find("]]") {
        let Some(start) = text[..end].rfind("[[") else {
            break;
        };
        let shown = text[start + 2..end].rsplit('|').next().unwrap_or("");
        let shown = shown.to_string();
        text.replace_range(start..end + 2, &shown);
    }
    for tag in ["<br>", "<br/>", "<br />"] {
        text = text.replace(tag, ", ");
    }
    cut(&text, "<", ">")
        .replace("'''", "")
        .replace("''", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" ,", ",")
}

#[cfg(test)]
pub(crate) const SAMPLE: &str = "{{state|postdev}}
{{Infobox game
|cover        = Example Quest.webp
|developers   = 
{{Infobox game/row/developer| Example Studio}}
|publishers   = 
{{Infobox game/row/publisher|[[Company:Example|Example]]}}
{{Infobox game/row/publisher|Other Games|China}}
|engines      = 
{{Infobox game/row/engine|Unreal Engine 5|ref=<ref name=\"v\">{{Refcheck|user=A|date=2026-12-21}}</ref>}}
|release dates=
{{Infobox game/row/date|OS X| January 2, 2027}}
{{Infobox game/row/date|Windows| December 14, 2026<ref name=\"v\"/>}}
|taxonomy     =
{{Infobox game/row/taxonomy/genres            | Action, RPG | ref= }}
|steam appid  = 
|official site= https://quest.example.com/home?a=1
|igdb         = <!-- Only needs to be set if there is no IGDB reception row -->
}}

==System requirements==
{{System requirements
|OSfamily = OS X
|minOS    = 11
|minRAM   = 99 GB
}}
{{System requirements
|OSfamily = Windows

|minOS    = 10 22H2
|minCPU   = Intel Core i7-8700
|minCPU2  = AMD Ryzen 5 3600
|minRAM   = 12 GB
|minHD    = 115 GB
|minGPU   = Nvidia GeForce GTX 1060
|minGPU2  = AMD Radeon RX 580
|minVRAM  = 6 GB
|minDX    = 

|recOS    = 11
|recCPU   = 
|recRAM   = 
|notes    = {{ii}} [https://example.com Official]
}}";

#[cfg(test)]
pub(crate) fn sample_answer(url: &str) -> Option<String> {
    let v = if url.contains("opensearch") {
        serde_json::json!([
            "example quest",
            ["Example Quest", "Example Quest II"],
            [],
            []
        ])
    } else if url.contains("page=Example%20Quest&") {
        serde_json::json!({ "parse": { "wikitext": { "*": SAMPLE } } })
    } else {
        return None;
    };
    Some(v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_games_page_reads() {
        let get = |url: &str| Ok(sample_answer(url));
        let page = find("ExampleQuest", "Example Quest", &get)
            .unwrap()
            .unwrap();
        assert_eq!(page.steam_id, None);
        let d = page.details;
        assert_eq!(d.title.as_deref(), Some("Example Quest"));
        assert_eq!(d.developers, ["Example Studio"]);
        // the one for the whole world
        assert_eq!(d.publishers, ["Example"]);
        assert_eq!(d.release_date.as_deref(), Some("14 Dec, 2026"));
        assert_eq!(d.genres, ["Action", "RPG"]);
        assert_eq!(
            d.website.as_deref(),
            Some("https://quest.example.com/home?a=1")
        );
        assert_eq!(
            d.pages[0].url,
            "https://www.pcgamingwiki.com/wiki/Example_Quest"
        );
        assert_eq!(
            d.requirements_minimum.as_deref(),
            Some(
                "• OS: Windows 10 22H2\n\
                 • Processor: Intel Core i7-8700 / AMD Ryzen 5 3600\n\
                 • Memory: 12 GB\n\
                 • Graphics: Nvidia GeForce GTX 1060 / AMD Radeon RX 580, video memory 6 GB\n\
                 • Storage: 115 GB"
            )
        );
        // the system alone
        assert_eq!(d.requirements_recommended, None);
    }

    #[test]
    fn a_page_tells_its_steam_app() {
        let id = |field: &str| {
            page_of("X", &format!("{{{{Infobox game|steam appid = {field}}}}}"))
                .unwrap()
                .steam_id
        };
        assert_eq!(id("252950").as_deref(), Some("252950"));
        assert_eq!(id("<!-- none -->"), None);
        assert_eq!(id("../1"), None);
    }

    #[test]
    fn another_game_or_another_page_is_none() {
        let get = |url: &str| Ok(sample_answer(url));
        assert_eq!(find("Example", "Example", &get).unwrap(), None);
        assert_eq!(page_of("Glossary", "Words about {{p|game}}"), None);
        // a template without its end
        assert_eq!(page_of("X", "{{Infobox game|cover = {{a}}"), None);
        assert!(find("X", "X", &|_| Ok(Some("<html>".into()))).is_err());
    }
}
