//! Rich text for game pages and news: headings, paragraphs with bold, italic and links, lists,
//! pictures and videos, in reading order. [`blocks_from_html`] reads store HTML; a reader for another
//! markup (Steam's BBCode) drives the same [`Builder`].

use crate::text::decode_entities;
use serde::{Deserialize, Serialize};

/// One block of rich text.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    /// A heading, level 1 (biggest) to 3.
    Heading { text: String, level: u8 },
    /// A paragraph. A line break is a `\n` in a span's text.
    Paragraph { spans: Vec<Span> },
    /// A list, each item its spans. A list inside a list is flattened into it.
    List {
        items: Vec<Vec<Span>>,
        #[serde(default)]
        ordered: bool,
    },
    /// A quotation.
    Quote { spans: Vec<Span> },
    /// A picture (http or https); a click opens `link`.
    Image {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
    /// A video file, as webm, mp4 or both, with a still to show until it plays.
    Video {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        webm: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mp4: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
        /// Plays by itself, silent, on a loop: a GIF (Steam turns uploaded GIFs into these).
        #[serde(default, skip_serializing_if = "is_false")]
        looping: bool,
    },
    /// A dividing line.
    Rule,
}

/// Words with one style.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    /// Opens this address (http or https).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The words of blocks as plain text: blocks apart by a blank line, list items with "• ".
pub fn plain_text(blocks: &[Block]) -> String {
    let words = |spans: &[Span]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
    let parts: Vec<String> = blocks
        .iter()
        .filter_map(|b| match b {
            Block::Heading { text, .. } => Some(text.clone()),
            Block::Paragraph { spans } | Block::Quote { spans } => Some(words(spans)),
            Block::List { items, .. } => Some(
                items
                    .iter()
                    .map(|i| format!("• {}", words(i)))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            _ => None,
        })
        .collect();
    parts.join("\n\n")
}

/// The style text gets as it comes.
#[derive(Clone, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    link: Option<String>,
}

/// Builds blocks from a markup's events: words, styles, breaks, lists, pictures. White space in
/// words shrinks to one space as in HTML; empty paragraphs are left out.
#[derive(Default)]
pub struct Builder {
    blocks: Vec<Block>,
    /// The words being gathered: a paragraph, a heading, a quote or a list item.
    run: Vec<Span>,
    bold: usize,
    italic: usize,
    links: Vec<Option<String>>,
    heading: Option<u8>,
    quote: usize,
    /// The open lists, innermost last: ordered or not.
    lists: Vec<bool>,
    items: Vec<Vec<Span>>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }

    fn style(&self) -> Style {
        Style {
            bold: self.bold > 0,
            italic: self.italic > 0,
            link: self.links.last().cloned().flatten(),
        }
    }

    fn last_char(&self) -> Option<char> {
        self.run.last().and_then(|s| s.text.chars().last())
    }

    fn push(&mut self, c: char, style: &Style) {
        match self.run.last_mut() {
            Some(s) if s.bold == style.bold && s.italic == style.italic && s.link == style.link => {
                s.text.push(c)
            }
            _ => self.run.push(Span {
                text: c.to_string(),
                bold: style.bold,
                italic: style.italic,
                link: style.link.clone(),
            }),
        }
    }

    /// Words, in the current style.
    pub fn text(&mut self, text: &str) {
        let style = self.style();
        for c in text.chars() {
            if c.is_whitespace() {
                // one space, never at the start of a line
                if self.last_char().is_some_and(|l| l != ' ' && l != '\n') {
                    self.push(' ', &style);
                }
            } else {
                self.push(c, &style);
            }
        }
    }

    fn trim_end_spaces(&mut self) {
        while let Some(last) = self.run.last_mut() {
            let kept = last.text.trim_end_matches(' ').len();
            last.text.truncate(kept);
            if !last.text.is_empty() {
                break;
            }
            self.run.pop();
        }
    }

    /// A line break; two in a row end the paragraph.
    pub fn line_break(&mut self) {
        if self.heading.is_some() {
            self.text(" ");
            return;
        }
        match self.last_char() {
            None => {}
            Some('\n') => self.end_paragraph(),
            Some(_) => {
                self.trim_end_spaces();
                let style = self.style();
                self.push('\n', &style);
            }
        }
    }

    /// The end of a paragraph, or the start of one: nothing happens before there are words.
    pub fn end_paragraph(&mut self) {
        if self.heading.is_some() {
            self.text(" ");
            return;
        }
        if !self.lists.is_empty() {
            // inside a list item: a new line of the item
            if self.last_char().is_some_and(|c| c != '\n') {
                self.trim_end_spaces();
                let style = self.style();
                self.push('\n', &style);
            }
            return;
        }
        let spans = trimmed(std::mem::take(&mut self.run));
        if spans.is_empty() {
            return;
        }
        self.blocks.push(if self.quote > 0 {
            Block::Quote { spans }
        } else {
            Block::Paragraph { spans }
        });
    }

    pub fn bold(&mut self, on: bool) {
        self.bold = if on {
            self.bold + 1
        } else {
            self.bold.saturating_sub(1)
        };
    }

    pub fn italic(&mut self, on: bool) {
        self.italic = if on {
            self.italic + 1
        } else {
            self.italic.saturating_sub(1)
        };
    }

    /// The start of a link; `None` for one Ludrift doesn't open (only http and https).
    pub fn link_start(&mut self, url: Option<String>) {
        self.links.push(url);
    }

    pub fn link_end(&mut self) {
        self.links.pop();
    }

    pub fn heading_start(&mut self, level: u8) {
        self.heading_end();
        if self.lists.is_empty() {
            self.end_paragraph();
        } else {
            self.break_list();
        }
        self.heading = Some(level.clamp(1, 3));
    }

    pub fn heading_end(&mut self) {
        let Some(level) = self.heading.take() else {
            return;
        };
        let words: String = std::mem::take(&mut self.run)
            .iter()
            .map(|s| s.text.as_str())
            .collect();
        let text = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            self.blocks.push(Block::Heading { text, level });
        }
    }

    pub fn quote_start(&mut self) {
        self.end_paragraph();
        self.quote += 1;
    }

    pub fn quote_end(&mut self) {
        self.end_paragraph();
        self.quote = self.quote.saturating_sub(1);
    }

    pub fn list_start(&mut self, ordered: bool) {
        self.heading_end();
        if self.lists.is_empty() {
            self.end_paragraph();
        } else {
            self.item_end();
        }
        self.lists.push(ordered);
    }

    /// A new list item; outside a list, the start of one.
    pub fn item_start(&mut self) {
        if self.lists.is_empty() {
            self.list_start(false);
        } else {
            self.item_end();
        }
    }

    pub fn item_end(&mut self) {
        let spans = trimmed(std::mem::take(&mut self.run));
        if !spans.is_empty() {
            self.items.push(spans);
        }
    }

    pub fn list_end(&mut self) {
        let Some(ordered) = self.lists.last().copied() else {
            return;
        };
        self.item_end();
        self.lists.pop();
        if self.lists.is_empty() {
            self.flush_list(ordered);
        }
    }

    fn flush_list(&mut self, ordered: bool) {
        if !self.items.is_empty() {
            let items = std::mem::take(&mut self.items);
            self.blocks.push(Block::List { items, ordered });
        }
    }

    /// A block inside a list: the items so far become a list of their own before it.
    fn break_list(&mut self) {
        self.item_end();
        if let Some(&ordered) = self.lists.first() {
            self.flush_list(ordered);
        }
    }

    /// A picture; `link` (else the link it is in) opens when it's clicked.
    pub fn image(&mut self, url: String, link: Option<String>) {
        let link = link.or_else(|| self.links.last().cloned().flatten());
        self.block(Block::Image { url, link });
    }

    pub fn video(
        &mut self,
        webm: Option<String>,
        mp4: Option<String>,
        poster: Option<String>,
        looping: bool,
    ) {
        if webm.is_some() || mp4.is_some() {
            self.block(Block::Video {
                webm,
                mp4,
                poster,
                looping,
            });
        }
    }

    pub fn rule(&mut self) {
        self.block(Block::Rule);
    }

    fn block(&mut self, block: Block) {
        self.heading_end();
        if self.lists.is_empty() {
            self.end_paragraph();
        } else {
            self.break_list();
        }
        // a rule at the start, or after another, separates nothing
        if block == Block::Rule && matches!(self.blocks.last(), None | Some(Block::Rule)) {
            return;
        }
        self.blocks.push(block);
    }

    pub fn finish(mut self) -> Vec<Block> {
        self.heading_end();
        while !self.lists.is_empty() {
            self.list_end();
        }
        self.end_paragraph();
        while self.blocks.last() == Some(&Block::Rule) {
            self.blocks.pop();
        }
        self.blocks
    }
}

/// Spans without white space at their start and end.
fn trimmed(mut spans: Vec<Span>) -> Vec<Span> {
    while let Some(first) = spans.first_mut() {
        let rest = first.text.trim_start().to_string();
        if rest.is_empty() {
            spans.remove(0);
        } else {
            first.text = rest;
            break;
        }
    }
    while let Some(last) = spans.last_mut() {
        let kept = last.text.trim_end().len();
        last.text.truncate(kept);
        if last.text.is_empty() {
            spans.pop();
        } else {
            break;
        }
    }
    spans
}

/// An address as Ludrift opens or fetches it: http or https only (`//host/…` becomes https), Steam's
/// link filter unwrapped to the real address. `None` for anything else.
pub fn web_address(url: &str) -> Option<String> {
    let url = url.trim();
    if url.chars().any(char::is_control) {
        return None;
    }
    let url = match url.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    };
    let lower = url.to_ascii_lowercase();
    let after = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    if after.is_empty() || after.starts_with('/') {
        return None;
    }
    if let Some(real) = unfiltered(&url) {
        return web_address(&real);
    }
    Some(url.replace(' ', "%20"))
}

/// The real address in Steam's link filter (`https://steamcommunity.com/linkfilter/?u=<encoded>`).
fn unfiltered(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "steamcommunity.com" && host != "www.steamcommunity.com" {
        return None;
    }
    let query = path.strip_prefix("linkfilter")?.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "u" || key == "url").then(|| percent_decoded(value))
    })
}

/// `%XX` escapes as the bytes they stand for.
pub fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A YouTube video's preview picture and its page, from its id.
pub fn youtube(id: &str) -> Option<(String, String)> {
    let ok = (6..=20).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| {
        (
            format!("https://img.youtube.com/vi/{id}/hqdefault.jpg"),
            format!("https://www.youtube.com/watch?v={id}"),
        )
    })
}

/// The id in a YouTube player's address (`https://www.youtube.com/embed/<id>?…`).
fn youtube_embed(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    let host = host.trim_start_matches("www.");
    if host != "youtube.com" && host != "youtube-nocookie.com" {
        return None;
    }
    let id = path.strip_prefix("embed/")?;
    Some(id.split(['?', '/', '&', '#']).next().unwrap_or(id))
}

/// A piece of HTML: words, or a tag.
#[derive(Debug, PartialEq)]
pub enum Token<'a> {
    Text(&'a str),
    Tag(Tag),
}

#[derive(Debug, Default, PartialEq)]
pub struct Tag {
    /// Lowercase.
    pub name: String,
    pub closing: bool,
    /// Lowercase names; values with their entities decoded.
    pub attrs: Vec<(String, String)>,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }
}

/// HTML as tokens, tolerant of broken markup: a `<` that starts no tag is text; comments, and what is
/// inside `<script>` and `<style>`, are left out.
pub fn tokens(html: &str) -> Vec<Token<'_>> {
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut text_from) = (0, 0);
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if html[i..].starts_with("<!--") {
            push_text(&mut out, &html[text_from..i]);
            i = html[i + 4..]
                .find("-->")
                .map_or(html.len(), |e| i + 4 + e + 3);
            text_from = i;
            continue;
        }
        let starts_tag = bytes
            .get(i + 1)
            .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?'));
        let Some(end) = starts_tag.then(|| tag_end(html, i + 1)).flatten() else {
            i += 1;
            continue;
        };
        push_text(&mut out, &html[text_from..i]);
        let inner = &html[i + 1..end];
        i = end + 1;
        text_from = i;
        let Some(tag) = parse_tag(inner) else {
            continue;
        };
        let raw = !tag.closing && matches!(tag.name.as_str(), "script" | "style");
        let close = format!("</{}", tag.name);
        out.push(Token::Tag(tag));
        if raw {
            i = find_ignoring_case(&html[i..], &close).map_or(html.len(), |p| i + p);
            text_from = i;
        }
    }
    push_text(&mut out, &html[text_from..]);
    out
}

fn push_text<'a>(out: &mut Vec<Token<'a>>, text: &'a str) {
    if !text.is_empty() {
        out.push(Token::Text(text));
    }
}

/// Where a tag that starts at `from` ends (its `>`), with quoted values skipped.
fn tag_end(html: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (at, b) in html.as_bytes()[from..].iter().enumerate() {
        match (quote, b) {
            (None, b'"' | b'\'') => quote = Some(*b),
            (Some(q), _) if q == *b => quote = None,
            (None, b'>') => return Some(from + at),
            _ => {}
        }
    }
    // an unclosed quote: the first `>` then
    html[from..].find('>').map(|at| from + at)
}

fn find_ignoring_case(haystack: &str, needle: &str) -> Option<usize> {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    (0..h.len().saturating_sub(n.len() - 1)).find(|&at| h[at..at + n.len()].eq_ignore_ascii_case(n))
}

/// `a href="x"` or `/a`: a tag's name and attributes. `None` for `<!…>` and `<?…>`.
fn parse_tag(inner: &str) -> Option<Tag> {
    let inner = inner.trim();
    let (closing, rest) = match inner.strip_prefix('/') {
        Some(r) => (true, r.trim_start()),
        None => (false, inner),
    };
    let name_len = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    if name_len == 0 {
        return None;
    }
    let name = rest[..name_len].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut chars = rest[name_len..].char_indices().peekable();
    let rest = &rest[name_len..];
    while let Some(&(at, c)) = chars.peek() {
        if c.is_whitespace() || c == '/' {
            chars.next();
            continue;
        }
        // a name
        let mut end = at;
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() || c == '=' || c == '/' {
                break;
            }
            end = i + c.len_utf8();
            chars.next();
        }
        let key = rest[at..end].to_ascii_lowercase();
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let mut value = String::new();
        if chars.next_if(|(_, c)| *c == '=').is_some() {
            while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
            match chars.peek().map(|&(_, c)| c) {
                Some(q @ ('"' | '\'')) => {
                    chars.next();
                    for (_, c) in chars.by_ref() {
                        if c == q {
                            break;
                        }
                        value.push(c);
                    }
                }
                _ => {
                    while let Some((_, c)) = chars.next_if(|(_, c)| !c.is_whitespace()) {
                        value.push(c);
                    }
                }
            }
        }
        if !key.is_empty() {
            attrs.push((key, decode_entities(&value)));
        }
    }
    Some(Tag {
        name,
        closing,
        attrs,
    })
}

/// A video's parts, gathered from its tag and its `<source>`s.
#[derive(Default)]
struct VideoParts {
    webm: Option<String>,
    mp4: Option<String>,
    poster: Option<String>,
    looping: bool,
}

impl VideoParts {
    fn add(&mut self, src: Option<&str>, kind: Option<&str>) {
        let Some(url) = src.and_then(web_address) else {
            return;
        };
        let kind = kind.unwrap_or("").to_ascii_lowercase();
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if kind.contains("webm") || path.ends_with(".webm") {
            self.webm.get_or_insert(url);
        } else if kind.contains("mp4") || path.ends_with(".mp4") || path.ends_with(".m4v") {
            self.mp4.get_or_insert(url);
        }
    }
}

/// A tracking pixel: a picture at most 2 pixels wide and high.
fn tiny(tag: &Tag) -> bool {
    let size = |k| tag.attr(k).and_then(|v| v.trim().parse::<u32>().ok());
    matches!((size("width"), size("height")), (Some(w), Some(h)) if w <= 2 && h <= 2)
}

/// Store HTML as blocks: Steam's and GOG's descriptions, news written in HTML.
pub fn blocks_from_html(html: &str) -> Vec<Block> {
    let mut b = Builder::new();
    let mut video: Option<VideoParts> = None;
    let mut cells = 0;
    for token in tokens(html) {
        let tag = match token {
            Token::Text(t) => {
                if video.is_none() {
                    b.text(&decode_entities(t));
                }
                continue;
            }
            Token::Tag(tag) => tag,
        };
        let open = !tag.closing;
        match tag.name.as_str() {
            "br" => b.line_break(),
            "p" | "div" | "section" | "article" | "header" | "footer" | "center" | "figure"
            | "figcaption" | "pre" | "dl" | "dt" | "dd" | "table" | "tbody" | "thead" => {
                b.end_paragraph()
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if open {
                    b.heading_start(tag.name[1..].parse().unwrap_or(3));
                } else {
                    b.heading_end();
                }
            }
            "b" | "strong" => b.bold(open),
            "i" | "em" | "cite" => b.italic(open),
            "a" if open => b.link_start(tag.attr("href").and_then(web_address)),
            "a" => b.link_end(),
            "ul" | "ol" if open => b.list_start(tag.name == "ol"),
            "ul" | "ol" => b.list_end(),
            "li" if open => b.item_start(),
            "li" => b.item_end(),
            "blockquote" if open => b.quote_start(),
            "blockquote" => b.quote_end(),
            "hr" if open => b.rule(),
            "img" if open => {
                if let Some(url) = tag.attr("src").and_then(web_address)
                    && !tiny(&tag)
                {
                    b.image(url, None);
                }
            }
            "video" if open => {
                let mut v = VideoParts {
                    poster: tag.attr("poster").and_then(web_address),
                    looping: tag.has("loop") && (tag.has("autoplay") || tag.has("muted")),
                    ..Default::default()
                };
                v.add(tag.attr("src"), None);
                video = Some(v);
            }
            "source" if open => {
                if let Some(v) = &mut video {
                    v.add(tag.attr("src"), tag.attr("type"));
                }
            }
            "video" => {
                if let Some(v) = video.take() {
                    b.video(v.webm, v.mp4, v.poster, v.looping);
                }
            }
            "iframe" if open => {
                if let Some((picture, page)) = tag
                    .attr("src")
                    .and_then(web_address)
                    .as_deref()
                    .and_then(youtube_embed)
                    .and_then(youtube)
                {
                    b.image(picture, Some(page));
                }
            }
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
            _ => {}
        }
    }
    if let Some(v) = video.take() {
        b.video(v.webm, v.mp4, v.poster, v.looping);
    }
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> Span {
        Span {
            text: text.into(),
            ..Default::default()
        }
    }

    fn para(spans: &[Span]) -> Block {
        Block::Paragraph {
            spans: spans.to_vec(),
        }
    }

    #[test]
    fn paragraphs_styles_and_links() {
        let html = "<p class=\"bb_paragraph\" >Play  free.\n <strong>No pay-to-win. </strong></p>\
            <p>A <i>god-like </i>game &amp; <a href=\"https://steamcommunity.com/linkfilter/?u=https%3A%2F%2Fdiscord.gg%2Fx%3Fa%3D1\">our Discord</a>.<br>Next line.</p>";
        let blocks = blocks_from_html(html);
        assert_eq!(
            blocks,
            [
                para(&[
                    span("Play free. "),
                    Span {
                        text: "No pay-to-win.".into(),
                        bold: true,
                        ..Default::default()
                    }
                ]),
                para(&[
                    span("A "),
                    Span {
                        text: "god-like ".into(),
                        italic: true,
                        ..Default::default()
                    },
                    span("game & "),
                    Span {
                        text: "our Discord".into(),
                        link: Some("https://discord.gg/x?a=1".into()),
                        ..Default::default()
                    },
                    span(".\nNext line."),
                ]),
            ]
        );
    }

    #[test]
    fn headings_lists_rules_and_tables() {
        let html = "<h2 class=\"bb_tag\"><strong>A Living  World</strong></h2>\
            <ul class=\"bb_ul\"><li><p>One</p></li><li>Two<ul><li>Two and a half</li></ul></li></ul>\
            <ol><li>First</li></ol><hr><hr><blockquote>Said.</blockquote>\
            <table><tr><th>OS</th><td>Linux</td></tr><tr><td>RAM</td><td>8 GB</td></tr></table><h4>Small</h4>";
        assert_eq!(
            blocks_from_html(html),
            [
                Block::Heading {
                    text: "A Living World".into(),
                    level: 2
                },
                Block::List {
                    items: vec![
                        vec![span("One")],
                        vec![span("Two")],
                        vec![span("Two and a half")]
                    ],
                    ordered: false
                },
                Block::List {
                    items: vec![vec![span("First")]],
                    ordered: true
                },
                Block::Rule,
                Block::Quote {
                    spans: vec![span("Said.")]
                },
                para(&[span("OS · Linux")]),
                para(&[span("RAM · 8 GB")]),
                Block::Heading {
                    text: "Small".into(),
                    level: 3
                },
            ]
        );
    }

    #[test]
    fn pictures_and_videos_in_order() {
        let html = "<p>Before<a href=\"https://www.gog.com/game/x\"><img src=\"https://items.gog.com/a.png\"></a>after</p>\
            <video autoplay=\"autoplay\" loop=\"\" muted=\"\" poster=\"//cdn/p.jpg\"><source src=\"https://cdn/v.webm?t=1\" type=\"video/webm; codecs=vp9\"><source src=\"https://cdn/v.mp4\" type=\"video/mp4\"></video>\
            <img src=\"javascript:alert(1)\"><img src=\"https://t/pixel.gif\" width=1 height=1>\
            <iframe src=\"https://www.youtube.com/embed/dQw4w9WgXcQ?rel=0\"></iframe>";
        assert_eq!(
            blocks_from_html(html),
            [
                para(&[span("Before")]),
                Block::Image {
                    url: "https://items.gog.com/a.png".into(),
                    link: Some("https://www.gog.com/game/x".into())
                },
                para(&[span("after")]),
                Block::Video {
                    webm: Some("https://cdn/v.webm?t=1".into()),
                    mp4: Some("https://cdn/v.mp4".into()),
                    poster: Some("https://cdn/p.jpg".into()),
                    looping: true
                },
                Block::Image {
                    url: "https://img.youtube.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into(),
                    link: Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ".into())
                },
            ]
        );
    }

    #[test]
    fn broken_markup_is_read_anyway() {
        let html = "<p>a < b and <3 <!-- note --><script>var x = '<p>';</script><style>p{}</style>c</p><p>unclosed <b>bold";
        assert_eq!(
            blocks_from_html(html),
            [
                para(&[span("a < b and <3 c")]),
                para(&[
                    span("unclosed "),
                    Span {
                        text: "bold".into(),
                        bold: true,
                        ..Default::default()
                    }
                ]),
            ]
        );
        // GOG's spacing: breaks in pairs are paragraphs, &nbsp; alone is nothing
        let gog = "<p>\n&nbsp;\n</p>\nOne.&nbsp;<br>\n<br>\nTwo.<br><br><br>Three.";
        assert_eq!(
            blocks_from_html(gog),
            [
                para(&[span("One.")]),
                para(&[span("Two.")]),
                para(&[span("Three.")])
            ]
        );
    }

    #[test]
    fn only_web_addresses() {
        assert_eq!(
            web_address(" https://a.b/c d "),
            Some("https://a.b/c%20d".into())
        );
        assert_eq!(web_address("//a.b/c"), Some("https://a.b/c".into()));
        assert_eq!(web_address("mailto:x@y"), None);
        assert_eq!(web_address("https://"), None);
        assert_eq!(web_address("steam://run/1"), None);
        assert_eq!(
            web_address("https://steamcommunity.com/linkfilter/?url=https://x.y/%C3%A9"),
            Some("https://x.y/é".into())
        );
        // a filtered address that isn't a web one
        assert_eq!(
            web_address("https://steamcommunity.com/linkfilter/?u=javascript%3Ax"),
            None
        );
        assert_eq!(youtube("bad id!"), None);
    }

    #[test]
    fn blocks_as_json_and_plain_text() {
        let blocks = vec![
            Block::Heading {
                text: "News".into(),
                level: 1,
            },
            para(&[span("Hello.")]),
            Block::List {
                items: vec![vec![span("a")], vec![span("b")]],
                ordered: false,
            },
            Block::Rule,
        ];
        let json = serde_json::to_value(&blocks).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                {"type": "heading", "text": "News", "level": 1},
                {"type": "paragraph", "spans": [{"text": "Hello."}]},
                {"type": "list", "items": [[{"text": "a"}], [{"text": "b"}]], "ordered": false},
                {"type": "rule"}
            ])
        );
        let back: Vec<Block> = serde_json::from_value(json).unwrap();
        assert_eq!(back, blocks);
        assert_eq!(plain_text(&blocks), "News\n\nHello.\n\n• a\n• b");
    }

    #[test]
    fn tags_and_attributes() {
        let t = tokens(
            "<link rel=\"shortcut icon\" href=/f.png sizes='32x32'/><IMG SRC=\"a&amp;b\" alt>",
        );
        let Token::Tag(link) = &t[0] else { panic!() };
        assert_eq!(link.name, "link");
        assert_eq!(link.attr("rel"), Some("shortcut icon"));
        assert_eq!(link.attr("href"), Some("/f.png"));
        assert_eq!(link.attr("sizes"), Some("32x32"));
        let Token::Tag(img) = &t[1] else { panic!() };
        assert_eq!(img.attr("src"), Some("a&b"));
        assert!(img.has("alt"));
    }
}
