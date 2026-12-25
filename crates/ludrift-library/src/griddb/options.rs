//! SteamGridDB's pictures to choose from (`art.options`): what it says of each one, what can be
//! asked for, and a page at a time.
//!
//! What SteamGridDB can sort out itself is asked of it (its API, version 2:
//! <https://www.steamgriddb.com/api/v2>): the lists differ from kind to kind. It has no parameter for
//! the language or the order: for those every page is read (each kept a day), and sorted out here.

use super::{Result, kind_ok};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// The most pictures SteamGridDB gives at once.
const PAGE: usize = 50;
/// The most pages read to sort them out here: a thousand pictures.
const MOST_PAGES: usize = 20;

/// Which pictures to list, and for which game.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    pub game: String,
    /// cover, hero (the page's background), logo or icon.
    pub kind: String,
    /// Only these styles. Covers: alternate, blurred, white_logo, material, no_logo. Heroes:
    /// alternate, blurred, material. Logos: official, white, black, custom. Icons: official, custom.
    #[serde(default)]
    pub styles: Vec<String>,
    /// Only these sizes. Covers: 600x900, 660x930, 342x482 (these three when none is given), 460x215,
    /// 920x430, 512x512, 1024x1024. Heroes: 1920x620, 3840x1240, 1600x650. Icons: one side (256).
    /// Logos have none.
    #[serde(default)]
    pub dimensions: Vec<String>,
    /// Only these file types: image/png, image/jpeg, image/webp, image/vnd.microsoft.icon.
    #[serde(default)]
    pub mimes: Vec<String>,
    /// static, animated, or both (static when none is given).
    #[serde(default)]
    pub types: Vec<String>,
    /// Only in these languages, by their code: en, it, pt…
    #[serde(default)]
    pub languages: Vec<String>,
    /// Adult pictures too.
    #[serde(default)]
    pub nsfw: bool,
    /// Jokes too.
    #[serde(default)]
    pub humor: bool,
    /// Flashing pictures too, which can set off a seizure.
    #[serde(default)]
    pub epilepsy: bool,
    /// best (SteamGridDB's own order) or newest.
    #[serde(default)]
    pub order: Order,
    /// Which page, from 0: the answer then also says how many match and whether there are more.
    /// Left out: the first page's pictures alone, as a list.
    pub page: Option<usize>,
    /// How many to a page, 50 at most (and when left out).
    pub limit: Option<usize>,
    /// Reads every page first, so that the languages in the answer are all there are.
    #[serde(default)]
    pub whole: bool,
}

/// The order of the pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Best,
    Newest,
}

/// A picture to choose from, and what SteamGridDB says of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// SteamGridDB's number for it: a newer picture has a higher one.
    pub id: u64,
    pub url: String,
    /// A smaller one to show while choosing. An animated picture's is a video (webm).
    pub thumb: String,
    pub width: u32,
    pub height: u32,
    /// Where it's from: "steamgriddb", or a store.
    pub from: String,
    pub style: Option<String>,
    pub animated: bool,
    /// Its file type: image/png.
    pub mime: Option<String>,
    /// The code of the language of its words: en.
    pub language: Option<String>,
    pub author: Option<String>,
    pub score: i64,
    pub upvotes: u64,
    pub downvotes: u64,
    pub nsfw: bool,
    pub humor: bool,
    pub epilepsy: bool,
}

/// A page of pictures.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Page {
    pub pictures: Vec<Picture>,
    pub page: usize,
    /// How many match, on every page. SteamGridDB counts a few it doesn't give.
    pub total: usize,
    /// There's another page after this one.
    pub more: bool,
    /// The languages of the pictures read for this answer, whatever language was asked for.
    pub languages: Vec<String>,
    /// Those are all there are: every page was read.
    pub every_language: bool,
}

/// What `art.options` answers: a page when one was asked for, else the pictures alone.
#[derive(Serialize)]
#[serde(untagged)]
pub enum Answer {
    Page(Page),
    List(Vec<Picture>),
}

impl Answer {
    pub fn of(page: Page, ask: &Ask) -> Answer {
        match ask.page {
            Some(_) => Answer::Page(page),
            None => Answer::List(page.pictures),
        }
    }
}

/// What SteamGridDB takes for a kind of picture.
struct Takes {
    /// Its own name for the kind.
    what: &'static str,
    styles: &'static [&'static str],
    dimensions: &'static [&'static str],
    mimes: &'static [&'static str],
    /// The sizes asked for when none are given.
    usual: &'static [&'static str],
}

fn takes(kind: &str) -> Takes {
    const PICTURES: &[&str] = &["image/png", "image/jpeg", "image/webp"];
    match kind {
        "cover" => Takes {
            what: "grids",
            styles: &["alternate", "blurred", "white_logo", "material", "no_logo"],
            dimensions: &[
                "600x900",
                "660x930",
                "342x482",
                "460x215",
                "920x430",
                "512x512",
                "1024x1024",
            ],
            mimes: PICTURES,
            // portrait box art, as the library shows covers
            usual: &["600x900", "342x482", "660x930"],
        },
        "hero" => Takes {
            what: "heroes",
            styles: &["alternate", "blurred", "material"],
            dimensions: &["1920x620", "3840x1240", "1600x650"],
            mimes: PICTURES,
            usual: &[],
        },
        "logo" => Takes {
            what: "logos",
            styles: &["official", "white", "black", "custom"],
            dimensions: &[],
            mimes: &["image/png", "image/webp"],
            usual: &[],
        },
        _ => Takes {
            what: "icons",
            styles: &["official", "custom"],
            dimensions: &[
                "8", "10", "14", "16", "20", "24", "28", "32", "35", "40", "48", "54", "56", "57",
                "60", "64", "72", "76", "80", "90", "96", "100", "114", "120", "128", "144", "150",
                "152", "160", "180", "192", "194", "256", "310", "512", "768", "1024",
            ],
            mimes: &["image/png", "image/vnd.microsoft.icon"],
            usual: &[],
        },
    }
}

/// The values given for a filter, as SteamGridDB takes them; one it doesn't know is an error that
/// lists those it does.
fn listed(given: &[String], known: &[&str], what: &str, kind: &str) -> Result<Option<String>> {
    if given.is_empty() {
        return Ok(None);
    }
    if known.is_empty() {
        return Err(format!("SteamGridDB has no {what}s for a {kind}."));
    }
    match given.iter().find(|g| !known.contains(&g.as_str())) {
        Some(g) => Err(format!(
            "“{g}” isn't a {what} SteamGridDB has for a {kind}: {}",
            known.join(", ")
        )),
        None => Ok(Some(given.join(","))),
    }
}

/// What's asked of SteamGridDB, without the page: `styles=white&types=static&nsfw=false…`
fn query(ask: &Ask, takes: &Takes) -> Result<String> {
    let kind = ask.kind.as_str();
    let mut out = Vec::new();
    let mut add = |name: &str, value: Option<String>| {
        if let Some(v) = value {
            out.push(format!("{name}={v}"));
        }
    };
    add("styles", listed(&ask.styles, takes.styles, "style", kind)?);
    let usual = (!takes.usual.is_empty()).then(|| takes.usual.join(","));
    let sizes = listed(&ask.dimensions, takes.dimensions, "size", kind)?;
    add("dimensions", sizes.or(usual));
    add("mimes", listed(&ask.mimes, takes.mimes, "file type", kind)?);
    let types = listed(&ask.types, &["static", "animated"], "type", kind)?;
    add("types", types.or(Some("static".into())));
    for (name, too) in [
        ("nsfw", ask.nsfw),
        ("humor", ask.humor),
        ("epilepsy", ask.epilepsy),
    ] {
        add(name, Some(if too { "any" } else { "false" }.into()));
    }
    Ok(out.join("&"))
}

/// The largest size in an icon file, which SteamGridDB says only in its thumbnail's name:
/// `…/32/256x256.png`.
fn size_in_name(thumb: &str) -> Option<(u32, u32)> {
    let name = thumb.rsplit('/').next()?.split('.').next()?;
    let (w, h) = name.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The pictures in a SteamGridDB answer that the window can draw and `ask` lets through.
fn pictures_in(answer: &Value, ask: &Ask) -> Vec<Picture> {
    let words = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let url = d["url"].as_str()?.to_string();
            if !url.starts_with("https://") || url.ends_with(".webm") {
                return None;
            }
            let marked = |mark: &str| d[mark] == true;
            // asked not to, SteamGridDB doesn't give them; and none slips through
            let hidden = (marked("nsfw") && !ask.nsfw)
                || (marked("humor") && !ask.humor)
                || (marked("epilepsy") && !ask.epilepsy);
            if hidden {
                return None;
            }
            let thumb = words(&d["thumb"]).unwrap_or_else(|| url.clone());
            let side = |s: &str| d[s].as_u64().unwrap_or(0) as u32;
            let (width, height) = match (side("width"), side("height")) {
                (0, 0) => size_in_name(&thumb).unwrap_or_default(),
                size => size,
            };
            Some(Picture {
                id: d["id"].as_u64().unwrap_or(0),
                width,
                height,
                from: "steamgriddb".into(),
                style: words(&d["style"]),
                animated: thumb.ends_with(".webm"),
                mime: words(&d["mime"]),
                language: words(&d["language"]),
                author: words(&d["author"]["name"]),
                score: d["score"].as_i64().unwrap_or(0),
                upvotes: d["upvotes"].as_u64().unwrap_or(0),
                downvotes: d["downvotes"].as_u64().unwrap_or(0),
                nsfw: marked("nsfw"),
                humor: marked("humor"),
                epilepsy: marked("epilepsy"),
                url,
                thumb,
            })
        })
        .collect()
}

fn languages(pictures: &[Picture]) -> Vec<String> {
    let all: BTreeSet<&String> = pictures
        .iter()
        .filter_map(|p| p.language.as_ref())
        .collect();
    all.into_iter().cloned().collect()
}

/// Asks SteamGridDB for a path of its API.
pub type Get<'a> = dyn Fn(&str) -> Result<Value> + 'a;

/// A page of SteamGridDB's pictures for a game, which it knows as `game` (`steam/220`, `game/1`).
pub fn browse(get: &Get<'_>, game: &str, ask: &Ask) -> Result<Page> {
    kind_ok(&ask.kind)?;
    let takes = takes(&ask.kind);
    let query = query(ask, &takes)?;
    let limit = ask.limit.unwrap_or(PAGE).clamp(1, PAGE);
    let page = ask.page.unwrap_or(0);
    let read = |page: usize, limit: usize| -> Result<(Vec<Picture>, usize)> {
        let answer = get(&format!(
            "{}/{game}?{query}&limit={limit}&page={page}",
            takes.what
        ))?;
        let found = pictures_in(&answer, ask);
        let total = answer["total"].as_u64().map(|t| t as usize);
        Ok((found, total.unwrap_or(0)))
    };
    if !ask.whole && ask.languages.is_empty() && ask.order == Order::Best {
        let (pictures, total) = read(page, limit)?;
        // (a page can hold fewer than it should without being the last)
        let more = (page + 1) * limit < total;
        return Ok(Page {
            page,
            total: total.max(page * limit + pictures.len()),
            more,
            languages: languages(&pictures),
            every_language: page == 0 && !more,
            pictures,
        });
    }
    let mut all = Vec::new();
    for n in 0..MOST_PAGES {
        let (pictures, total) = read(n, PAGE)?;
        all.extend(pictures);
        if (n + 1) * PAGE >= total {
            break;
        }
    }
    // one that moved from a page to the next meanwhile
    let mut seen = HashSet::new();
    all.retain(|p| seen.insert(p.url.clone()));
    let spoken = languages(&all);
    if !ask.languages.is_empty() {
        all.retain(|p| {
            p.language
                .as_ref()
                .is_some_and(|l| ask.languages.contains(l))
        });
    }
    if ask.order == Order::Newest {
        all.sort_by_key(|p| std::cmp::Reverse(p.id));
    }
    let total = all.len();
    Ok(Page {
        pictures: all.into_iter().skip(page * limit).take(limit).collect(),
        page,
        total,
        more: (page + 1) * limit < total,
        languages: spoken,
        every_language: true,
    })
}

/// SteamGridDB's pictures of a kind, the best to show unasked first: in English or with no language
/// said, of the style and size that kind is best in, then by their score. Those less right come last
/// rather than not at all: they're all there is of some games.
pub fn best(kind: &str, mut pictures: Vec<Picture>) -> Vec<String> {
    let styles: &[&str] = match kind {
        // with the game's name on them
        "cover" => &["alternate", "white_logo", "material", "blurred", "no_logo"],
        "hero" => &["alternate", "material", "blurred"],
        // (black words don't read on most backgrounds)
        "logo" => &["official", "white", "custom", "black"],
        _ => &["official", "custom"],
    };
    let place = |p: &Picture| {
        let style = p.style.as_deref().unwrap_or("");
        styles
            .iter()
            .position(|s| *s == style)
            .unwrap_or(styles.len())
    };
    let small = |p: &Picture| match kind {
        "cover" => (p.width, p.height) != (600, 900),
        "hero" => p.width < 1920,
        "icon" => p.width < 64,
        _ => false,
    };
    pictures.retain(|p| !p.animated);
    // (a stable sort: SteamGridDB's own order counts last)
    pictures.sort_by_key(|p| {
        let foreign = p.language.as_deref().is_some_and(|l| l != "en");
        (foreign, place(p), small(p), std::cmp::Reverse(p.score))
    });
    pictures.into_iter().map(|p| p.url).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn ask(kind: &str) -> Ask {
        Ask {
            kind: kind.into(),
            ..Ask::default()
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// A picture as SteamGridDB gives it.
    fn given(id: u64, language: &str) -> Value {
        json!({ "id": id, "score": 3, "style": "alternate", "width": 600, "height": 900,
            "nsfw": false, "humor": false, "notes": null, "mime": "image/png", "language": language,
            "url": format!("https://cdn2.steamgriddb.com/grid/{id}.png"),
            "thumb": format!("https://cdn2.steamgriddb.com/thumb/{id}.jpg"), "lock": false,
            "epilepsy": false, "upvotes": 4, "downvotes": 1,
            "author": { "name": "Someone", "steam64": "0", "avatar": "https://example.com/a.jpg" } })
    }

    /// Answers with `count` pictures, their ids mixed, every seventh in Russian, a page at a time
    /// as SteamGridDB does, and keeps what it was asked.
    fn answers(count: usize, asked: &RefCell<Vec<String>>) -> impl Fn(&str) -> Result<Value> {
        move |path: &str| {
            asked.borrow_mut().push(path.to_string());
            let number = |name: &str| -> usize {
                let after = path.split(&format!("&{name}=")).nth(1).unwrap();
                after.split('&').next().unwrap().parse().unwrap()
            };
            let (page, limit) = (number("page"), number("limit"));
            let all: Vec<Value> = (0..count)
                .map(|n| {
                    let id = (n * 37 % count) as u64 + 1;
                    given(id, if n % 7 == 6 { "ru" } else { "en" })
                })
                .collect();
            let data: Vec<Value> = all.into_iter().skip(page * limit).take(limit).collect();
            Ok(
                json!({ "success": true, "page": page, "total": count, "limit": limit, "data": data }),
            )
        }
    }

    #[test]
    fn a_picture_comes_with_what_is_said_of_it() {
        let answer = json!({ "success": true, "data": [
            given(7, "it"),
            { "id": 8, "url": "https://cdn2.steamgriddb.com/grid/8.webp", "mime": "image/webp",
              "thumb": "https://cdn2.steamgriddb.com/thumb/8.webm", "style": "no_logo",
              "width": 600, "height": 900, "author": { "name": "" } },
            // an icon file: its size is only in its thumbnail's name
            { "id": 9, "url": "https://cdn2.steamgriddb.com/icon/9.ico", "width": 0, "height": 0,
              "thumb": "https://cdn2.steamgriddb.com/icon/9/32/256x256.png" },
            // a video, and no https: neither is a picture to draw
            { "id": 10, "url": "https://cdn2.steamgriddb.com/grid/10.webm" },
            { "id": 11, "url": "http://example.com/11.png" }
        ]});
        let got = pictures_in(&answer, &ask("cover"));
        assert_eq!(got.iter().map(|p| p.id).collect::<Vec<_>>(), [7, 8, 9]);
        let first = &got[0];
        assert_eq!(first.style.as_deref(), Some("alternate"));
        assert_eq!((first.width, first.height), (600, 900));
        assert_eq!(first.mime.as_deref(), Some("image/png"));
        assert_eq!(first.language.as_deref(), Some("it"));
        assert_eq!(first.author.as_deref(), Some("Someone"));
        assert_eq!((first.score, first.upvotes, first.downvotes), (3, 4, 1));
        assert!(!first.animated);
        assert!(got[1].animated && got[1].author.is_none());
        assert_eq!((got[2].width, got[2].height), (256, 256));
    }

    #[test]
    fn the_best_of_a_kind_comes_first() {
        let of =
            |url: &str, style: &str, language: Option<&str>, size: (u32, u32), score| Picture {
                url: url.into(),
                style: Some(style.into()),
                language: language.map(Into::into),
                width: size.0,
                height: size.1,
                score,
                ..Picture::default()
            };
        let en = Some("en");
        let logos = vec![
            of("white", "white", en, (900, 300), 90),
            of("russian", "official", Some("ru"), (900, 300), 99),
            of("black", "black", en, (900, 300), 95),
            of("official", "official", None, (900, 300), 1),
            of("better", "official", en, (900, 300), 5),
        ];
        assert_eq!(
            best("logo", logos),
            ["better", "official", "white", "black", "russian"]
        );
        let covers = vec![
            of("bare", "no_logo", en, (600, 900), 50),
            of("small", "alternate", en, (342, 482), 40),
            of("right", "alternate", en, (600, 900), 3),
            Picture {
                animated: true,
                ..of("moving", "alternate", en, (600, 900), 99)
            },
        ];
        assert_eq!(best("cover", covers), ["right", "small", "bare"]);
    }

    #[test]
    fn marked_pictures_are_only_there_when_asked_for() {
        let marked = |mark: &str| {
            let mut p = given(1, "en");
            p[mark] = true.into();
            p
        };
        let answer = json!({ "data": [marked("nsfw"), marked("humor"), marked("epilepsy")] });
        assert!(pictures_in(&answer, &ask("cover")).is_empty());
        let adult = Ask {
            nsfw: true,
            ..ask("cover")
        };
        let got = pictures_in(&answer, &adult);
        assert!(got.len() == 1 && got[0].nsfw);
    }

    #[test]
    fn each_kind_asks_for_what_steamgriddb_takes() {
        let of = |a: &Ask| query(a, &takes(&a.kind));
        assert_eq!(
            of(&ask("cover")).unwrap(),
            "dimensions=600x900,342x482,660x930&types=static&nsfw=false&humor=false&epilepsy=false"
        );
        let logo = Ask {
            styles: words(&["white", "official"]),
            types: words(&["static", "animated"]),
            humor: true,
            ..ask("logo")
        };
        assert_eq!(
            of(&logo).unwrap(),
            "styles=white,official&types=static,animated&nsfw=false&humor=any&epilepsy=false"
        );
        let icon = Ask {
            dimensions: words(&["256", "512"]),
            mimes: words(&["image/png"]),
            ..ask("icon")
        };
        assert!(
            of(&icon)
                .unwrap()
                .starts_with("dimensions=256,512&mimes=image/png&")
        );
        // what a kind doesn't have is said, with what it has
        let wrong = Ask {
            styles: words(&["white"]),
            ..ask("hero")
        };
        let why = of(&wrong).unwrap_err();
        assert!(
            why.contains("“white”") && why.ends_with("alternate, blurred, material"),
            "{why}"
        );
        let sized = Ask {
            dimensions: words(&["600x900"]),
            ..ask("logo")
        };
        assert_eq!(
            of(&sized).unwrap_err(),
            "SteamGridDB has no sizes for a logo."
        );
        let never = |_: &str| -> Result<Value> { panic!("nothing is asked") };
        assert!(browse(&never, "game/1", &ask("banner")).is_err());
    }

    #[test]
    fn pages_go_on_to_the_last() {
        let asked = RefCell::default();
        let get = answers(120, &asked);
        let page = |n| {
            browse(
                &get,
                "steam/220",
                &Ask {
                    page: Some(n),
                    ..ask("cover")
                },
            )
            .unwrap()
        };
        let first = page(0);
        assert_eq!((first.pictures.len(), first.total), (50, 120));
        assert!(first.more && !first.every_language);
        assert_eq!(first.languages, ["en", "ru"]);
        let last = page(2);
        assert_eq!((last.pictures.len(), last.more), (20, false));
        assert!(page(3).pictures.is_empty());
        // one page at a time
        let asked = asked.borrow();
        assert_eq!(asked.len(), 3);
        assert!(asked[0].starts_with("grids/steam/220?dimensions="));
        assert!(asked[1].ends_with("&limit=50&page=2"));
    }

    #[test]
    fn a_page_short_of_pictures_is_not_the_last() {
        // SteamGridDB counts pictures it doesn't give
        let get = |_: &str| {
            Ok(
                json!({ "success": true, "page": 0, "total": 137, "limit": 50,
                "data": (0..45).map(|n| given(n, "en")).collect::<Vec<_>>() }),
            )
        };
        let first = Ask {
            page: Some(0),
            ..ask("icon")
        };
        let page = browse(&get, "game/1", &first).unwrap();
        assert!(page.more && page.pictures.len() == 45);
        let none = |_: &str| Ok(json!({ "success": true, "page": 0, "total": 0, "data": [] }));
        let page = browse(&none, "game/1", &first).unwrap();
        assert!(page.pictures.is_empty() && !page.more && page.total == 0);
    }

    #[test]
    fn languages_and_the_newest_are_sorted_out_over_every_page() {
        let asked = RefCell::default();
        let get = answers(120, &asked);
        let russian = Ask {
            languages: words(&["ru"]),
            page: Some(0),
            limit: Some(10),
            ..ask("cover")
        };
        let page = browse(&get, "game/1", &russian).unwrap();
        assert_eq!((page.pictures.len(), page.total), (10, 17));
        assert!(page.more && page.every_language);
        assert!(
            page.pictures
                .iter()
                .all(|p| p.language.as_deref() == Some("ru"))
        );
        assert_eq!(
            page.languages,
            ["en", "ru"],
            "the others can still be asked"
        );
        assert_eq!(asked.borrow().len(), 3);
        let newest = Ask {
            order: Order::Newest,
            page: Some(1),
            limit: Some(2),
            ..ask("cover")
        };
        let page = browse(&get, "game/1", &newest).unwrap();
        assert_eq!(
            page.pictures.iter().map(|p| p.id).collect::<Vec<_>>(),
            [118, 117]
        );
        // an error on the way is the answer
        let breaks = |path: &str| match path.ends_with("page=1") {
            true => Err("Too many".to_string()),
            false => get(path),
        };
        assert_eq!(browse(&breaks, "game/1", &russian).unwrap_err(), "Too many");
    }

    #[test]
    fn an_ask_with_no_page_gets_the_list_it_always_did() {
        let old: Ask = serde_json::from_value(json!({ "game": "#7", "kind": "cover" })).unwrap();
        let asked = RefCell::default();
        let get = answers(3, &asked);
        let page = || browse(&get, "game/1", &old).unwrap();
        let list = serde_json::to_value(Answer::of(page(), &old)).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 3);
        for field in ["url", "thumb", "width", "height", "from"] {
            assert!(!list[0][field].is_null(), "{field}");
        }
        let paged = Ask {
            page: Some(0),
            ..old.clone()
        };
        let whole = serde_json::to_value(Answer::of(page(), &paged)).unwrap();
        assert_eq!(whole["total"], 3);
        assert_eq!(whole["pictures"], list);
        // a filter written wrong isn't quietly nothing
        let wrong = json!({ "game": "#7", "kind": "cover", "style": "white" });
        assert!(serde_json::from_value::<Ask>(wrong).is_err());
    }
}
