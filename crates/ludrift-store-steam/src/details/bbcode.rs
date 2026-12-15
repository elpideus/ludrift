//! Steam's BBCode (its news posts and events) as rich text blocks. Only the tags Steam writes are
//! tags: anything else in brackets stays words, and `\[` is a bracket.

use ludrift_core::rich::{Block, Builder, web_address, youtube};
use ludrift_core::text::decode_entities;

/// Where Steam keeps a group's pictures: `{STEAM_CLAN_IMAGE}` in a post stands for it.
const CLAN_IMAGES: &str = "https://clan.akamai.steamstatic.com/images/";

/// A post with Steam's picture placeholders made addresses.
pub fn with_addresses(text: &str) -> String {
    let mut out = text.to_string();
    for placeholder in ["{STEAM_CLAN_IMAGE}", "{STEAM_CLAN_LOC_IMAGE}"] {
        out = out
            .replace(&format!("{placeholder}/"), CLAN_IMAGES)
            .replace(placeholder, CLAN_IMAGES);
    }
    out
}

const TAGS: &[&str] = &[
    "b",
    "i",
    "u",
    "s",
    "strike",
    "spoiler",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "p",
    "url",
    "img",
    "list",
    "olist",
    "*",
    "quote",
    "code",
    "noparse",
    "hr",
    "table",
    "tr",
    "td",
    "th",
    "previewyoutube",
    "video",
    "dynamiclink",
    "carousel",
    "expand",
    "center",
    "sub",
    "sup",
];

/// A tag as Steam writes them: `[b]`, `[/b]`, `[url=…]`, `[img src="…"]`, `[*]`.
struct Tag {
    name: String,
    closing: bool,
    /// After `=`: `[url=…]`.
    value: Option<String>,
    attrs: Vec<(String, String)>,
    /// Its length in the text, brackets included.
    len: usize,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// The tag `text` starts with (at its `[`), if it is one Steam writes.
fn tag_at(text: &str) -> Option<Tag> {
    let end = text[1..].find([']', '[', '\n'])? + 1;
    if text.as_bytes()[end] != b']' || end > 4096 {
        return None;
    }
    let inner = &text[1..end];
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name_len = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '*'))
        .unwrap_or(inner.len());
    let name = inner[..name_len].to_ascii_lowercase();
    if !TAGS.contains(&name.as_str()) {
        return None;
    }
    let mut rest = &inner[name_len..];
    if closing && !rest.trim().is_empty() {
        return None;
    }
    let mut value = None;
    if let Some(after) = rest.strip_prefix('=') {
        let (v, r) = word(after);
        value = Some(v);
        rest = r;
    } else if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        let Some((key, after)) = rest.split_once('=') else {
            break;
        };
        let key = key.trim().to_ascii_lowercase();
        let (v, r) = word(after.trim_start());
        attrs.push((key, v));
        rest = r;
    }
    Some(Tag {
        name,
        closing,
        value,
        attrs,
        len: end + 1,
    })
}

/// A value: quoted, or up to the next space. Gives it and what follows.
fn word(text: &str) -> (String, &str) {
    if let Some(q) = text.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let body = &text[1..];
        return match body.find(q) {
            Some(at) => (decode_entities(&body[..at]), &body[at + 1..]),
            None => (decode_entities(body), ""),
        };
    }
    let at = text.find(char::is_whitespace).unwrap_or(text.len());
    (decode_entities(&text[..at]), &text[at..])
}

fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    (0..(h.len() + 1).saturating_sub(n.len()))
        .find(|&at| h[at..at + n.len()].eq_ignore_ascii_case(n))
}

/// Words with Steam's line breaks: one is a new line, two a new paragraph.
fn words(b: &mut Builder, text: &str) {
    let text = decode_entities(text);
    let mut lines = text.split('\n');
    if let Some(first) = lines.next() {
        b.text(first);
    }
    for line in lines {
        b.line_break();
        b.text(line);
    }
}

/// A Steam post in BBCode as blocks.
pub fn blocks(text: &str) -> Vec<Block> {
    let text = with_addresses(&text.replace("\r\n", "\n"));
    let mut b = Builder::new();
    let mut pending = String::new();
    let mut rest = text.as_str();
    let mut cells = 0;
    while let Some(c) = rest.chars().next() {
        if c == '\\' && (rest[1..].starts_with('[') || rest[1..].starts_with(']')) {
            pending.push_str(&rest[1..2]);
            rest = &rest[2..];
            continue;
        }
        let tag = (c == '[').then(|| tag_at(rest)).flatten();
        let Some(tag) = tag else {
            pending.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        };
        words(&mut b, &std::mem::take(&mut pending));
        rest = &rest[tag.len..];
        let open = !tag.closing;
        match tag.name.as_str() {
            "b" => b.bold(open),
            "i" => b.italic(open),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if open {
                    b.heading_start(tag.name[1..].parse().unwrap_or(3));
                } else {
                    b.heading_end();
                }
            }
            "p" => b.end_paragraph(),
            "url" if open => {
                let target = tag.value.clone().or_else(|| {
                    // [url]address[/url]: the words are the address
                    let end = find_ignoring_case(rest, "[/url]")?;
                    Some(rest[..end].trim().to_string()).filter(|a| !a.contains('['))
                });
                b.link_start(target.as_deref().and_then(web_address));
            }
            "url" => b.link_end(),
            "img" if open => match tag.attr("src") {
                Some(src) => {
                    if let Some(url) = web_address(src) {
                        b.image(url, None);
                    }
                }
                None => {
                    // [img]address[/img]
                    let end = find_ignoring_case(rest, "[/img]").unwrap_or(rest.len());
                    if let Some(url) = web_address(&rest[..end]) {
                        b.image(url, None);
                    }
                    rest = rest.get(end + "[/img]".len()..).unwrap_or("");
                }
            },
            "list" | "olist" if open => b.list_start(tag.name == "olist"),
            "list" | "olist" => b.list_end(),
            "*" if open => b.item_start(),
            "*" => b.item_end(),
            "quote" if open => b.quote_start(),
            "quote" => b.quote_end(),
            "code" | "noparse" if open => {
                // words as they are, up to the closing tag
                let close = format!("[/{}]", tag.name);
                let end = find_ignoring_case(rest, &close).unwrap_or(rest.len());
                if tag.name == "code" {
                    b.end_paragraph();
                }
                words(&mut b, &rest[..end]);
                if tag.name == "code" {
                    b.end_paragraph();
                }
                rest = rest.get(end + close.len()..).unwrap_or("");
            }
            "hr" if open => b.rule(),
            "table" => b.end_paragraph(),
            "tr" => {
                b.end_paragraph();
                cells = 0;
            }
            "td" | "th" if open => {
                if cells > 0 {
                    b.text(" · ");
                }
                cells += 1;
            }
            "previewyoutube" if open => {
                let id = tag.value.as_deref().unwrap_or("");
                if let Some((picture, page)) = youtube(id.split(';').next().unwrap_or(id)) {
                    b.image(picture, Some(page));
                }
            }
            "video" if open => {
                let address = |k: &str| tag.attr(k).and_then(web_address);
                b.video(
                    address("webm"),
                    address("mp4"),
                    address("poster"),
                    tag.attr("autoplay") == Some("true") && tag.attr("controls") != Some("true"),
                );
            }
            "dynamiclink" if open => {
                // a store widget on Steam: here, its address as a link of its own
                if let Some(url) = tag.attr("href").and_then(web_address) {
                    b.end_paragraph();
                    b.link_start(Some(url.clone()));
                    b.text(&url);
                    b.link_end();
                    b.end_paragraph();
                }
            }
            // u, s, spoiler, carousel…: only their words count
            _ => {}
        }
    }
    words(&mut b, &pending);
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::Span;

    fn span(text: &str) -> Span {
        Span {
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn steam_posts_become_blocks() {
        let post = "[h1]Highlights[/h1]\n[p]Fixed \\[Ebon Scales] and [Not A Tag].[/p][p][/p]\
            [p][b]Bold[/b] [i]it[/i] [url=\"https://store.steampowered.com/x\"]link[/url] [url]https://a.b/c[/url][/p]\n\
            [list]\n[*] one \n[*][p]two[/p][/*]\n[/list]\n[olist][*]first[/olist]\
            [img]{STEAM_CLAN_IMAGE}/3381077/a.png[/img][img src=\"{STEAM_CLAN_LOC_IMAGE}/1/b.jpg\"][/img]\
            [previewyoutube=fvGSQFZWcwM;full][/previewyoutube]\
            [video webm=\"https://clan/v.webm\" mp4=\"https://clan/v.mp4\" poster=\"https://clan/p.png\" autoplay=\"true\" controls=\"false\"][/video]\
            Line one\nline two\n\nNew [spoiler]hidden[/spoiler] paragraph.[hr][/hr]\
            [table][tr][th]Map[/th][th]Change[/th][/tr][tr][td]Dust[/td][td]New box[/td][/tr][/table]";
        let blocks = blocks(post);
        assert_eq!(
            blocks,
            [
                Block::Heading {
                    text: "Highlights".into(),
                    level: 1
                },
                Block::Paragraph {
                    spans: vec![span("Fixed [Ebon Scales] and [Not A Tag].")]
                },
                Block::Paragraph {
                    spans: vec![
                        Span {
                            text: "Bold".into(),
                            bold: true,
                            ..Default::default()
                        },
                        span(" "),
                        Span {
                            text: "it".into(),
                            italic: true,
                            ..Default::default()
                        },
                        span(" "),
                        Span {
                            text: "link".into(),
                            link: Some("https://store.steampowered.com/x".into()),
                            ..Default::default()
                        },
                        span(" "),
                        Span {
                            text: "https://a.b/c".into(),
                            link: Some("https://a.b/c".into()),
                            ..Default::default()
                        },
                    ]
                },
                Block::List {
                    items: vec![vec![span("one")], vec![span("two")]],
                    ordered: false
                },
                Block::List {
                    items: vec![vec![span("first")]],
                    ordered: true
                },
                Block::Image {
                    url: "https://clan.akamai.steamstatic.com/images/3381077/a.png".into(),
                    link: None
                },
                Block::Image {
                    url: "https://clan.akamai.steamstatic.com/images/1/b.jpg".into(),
                    link: None
                },
                Block::Image {
                    url: "https://img.youtube.com/vi/fvGSQFZWcwM/hqdefault.jpg".into(),
                    link: Some("https://www.youtube.com/watch?v=fvGSQFZWcwM".into())
                },
                Block::Video {
                    webm: Some("https://clan/v.webm".into()),
                    mp4: Some("https://clan/v.mp4".into()),
                    poster: Some("https://clan/p.png".into()),
                    looping: true
                },
                Block::Paragraph {
                    spans: vec![span("Line one\nline two")]
                },
                Block::Paragraph {
                    spans: vec![span("New hidden paragraph.")]
                },
                Block::Rule,
                Block::Paragraph {
                    spans: vec![span("Map · Change")]
                },
                Block::Paragraph {
                    spans: vec![span("Dust · New box")]
                },
            ]
        );
    }

    #[test]
    fn links_around_pictures_and_odd_tags() {
        let blocks = blocks(
            "[url=https://x.y/][img]https://p/q.jpg[/img][/url][url=javascript:x]no[/url] [b]open [noparse][b][/noparse]",
        );
        assert_eq!(
            blocks,
            [
                Block::Image {
                    url: "https://p/q.jpg".into(),
                    link: Some("https://x.y/".into())
                },
                Block::Paragraph {
                    spans: vec![
                        span("no "),
                        Span {
                            text: "open [b]".into(),
                            bold: true,
                            ..Default::default()
                        }
                    ]
                },
            ]
        );
        assert_eq!(
            with_addresses("{STEAM_CLAN_IMAGE}x.png"),
            "https://clan.akamai.steamstatic.com/images/x.png"
        );
    }
}
