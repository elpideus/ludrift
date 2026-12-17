//! Small text helpers shared by modules.

/// Elements whose inside is never text to read: code, styles, the page's head, menus to pick from.
const UNREAD: &[&str] = &[
    "script", "style", "head", "title", "noscript", "template", "svg", "select",
];

/// Turns store HTML (descriptions, requirements, whole pages) into plain text: paragraphs and line
/// breaks are kept, list items get a "• ", tags and comments are dropped, scripts, styles and the
/// page's head are left out, entities are decoded, and runs of blank lines shrink to one.
pub fn plain_from_html(html: &str) -> String {
    // the same byte offsets as `html`: ASCII lowercase keeps every length
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(start) = html[at..].find('<').map(|s| at + s) {
        out.push_str(&html[at..start]);
        if lower[start..].starts_with("<!--") {
            at = lower[start..]
                .find("-->")
                .map_or(html.len(), |e| start + e + 3);
            continue;
        }
        let Some(end) = html[start..].find('>').map(|e| start + e) else {
            at = start;
            break;
        };
        let tag = lower[start + 1..end].trim();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let closing = tag.starts_with('/');
        at = end + 1;
        if !closing && !tag.ends_with('/') && UNREAD.contains(&name.as_str()) {
            // to the end of its closing tag; with none, only the tag itself goes
            if let Some(close) = tag_at(&lower, at, &format!("</{name}")) {
                at = lower[close..]
                    .find('>')
                    .map_or(html.len(), |e| close + e + 1);
            }
            continue;
        }
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" => {
                out.push_str("\n\n")
            }
            "li" if !closing => out.push_str("\n• "),
            _ => {}
        }
    }
    out.push_str(&html[at..]);
    let decoded = decode_entities(&out);
    // tidy whitespace: trim each line, at most one blank line in a row
    let mut text = String::new();
    let mut blank = 0;
    let mut last_was_bullet = false;
    // a bullet whose text the HTML put in a paragraph of its own (<li><p>…</p></li>)
    let mut lone_bullet = false;
    for line in decoded.lines() {
        let mut line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if line == "•" {
            lone_bullet = true;
            continue;
        }
        if std::mem::take(&mut lone_bullet) {
            line = format!("• {line}");
            if last_was_bullet {
                blank = 0;
            }
        }
        let bullet = line.starts_with('•');
        if !text.is_empty() {
            // list items stay together even when the HTML put line breaks inside them
            let new_paragraph = blank > 0 && !(bullet && last_was_bullet);
            text.push_str(if new_paragraph { "\n\n" } else { "\n" });
        }
        blank = 0;
        last_was_bullet = bullet;
        text.push_str(&line);
    }
    text
}

/// Where `start` (`<div`, `</div`, lowercase) next begins a tag in `lower`, from `from` on: only
/// where the name ends there (`<div` is not `<divider`).
fn tag_at(lower: &str, from: usize, start: &str) -> Option<usize> {
    let mut from = from;
    while let Some(at) = lower[from..].find(start).map(|a| from + a) {
        let next = lower[at + start.len()..].chars().next();
        if next.is_none_or(|c| !c.is_ascii_alphanumeric()) {
            return Some(at);
        }
        from = at + start.len();
    }
    None
}

/// The inside of the element whose id is `id` (its HTML, tags kept), as when a page holds its text
/// in one place among menus and scripts. None when no element has that id.
pub fn inner_html_by_id<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let attr = [format!("id=\"{id}\""), format!("id='{id}'")];
    // an `id` attribute of its own, not the end of `data-id`
    let found = attr
        .iter()
        .flat_map(|a| html.match_indices(a.as_str()).map(|(i, _)| i))
        .filter(|&i| html[..i].ends_with(|c: char| c.is_ascii_whitespace()))
        .min()?;
    let open = html[..found].rfind('<')?;
    let inside = found + html[found..].find('>')? + 1;
    let name: String = lower[open + 1..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if name.is_empty() || html[open..inside].trim_end_matches('>').ends_with('/') {
        return None;
    }
    // to its own closing tag: the same elements inside it open and close first
    let (opening, closing) = (format!("<{name}"), format!("</{name}"));
    let (mut depth, mut at) = (1, inside);
    loop {
        let next_open = tag_at(&lower, at, &opening);
        let Some(close) = tag_at(&lower, at, &closing) else {
            return Some(&html[inside..]);
        };
        match next_open.filter(|&o| o < close) {
            Some(o) => {
                let self_closing = lower[o..]
                    .find('>')
                    .is_some_and(|e| lower[o..o + e].ends_with('/'));
                if !self_closing {
                    depth += 1;
                }
                at = o + opening.len();
            }
            None => {
                depth -= 1;
                if depth == 0 {
                    return Some(&html[inside..close]);
                }
                at = close + closing.len();
            }
        }
    }
}

/// HTML entities (`&amp;`, `&#8211;`, `&nbsp;`…) as the characters they stand for; unknown ones stay.
pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &after[..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "trade" => Some('™'),
                "reg" => Some('®'),
                "copy" => Some('©'),
                "lsquo" => Some('‘'),
                "rsquo" => Some('’'),
                "ldquo" => Some('“'),
                "rdquo" => Some('”'),
                "laquo" => Some('«'),
                "raquo" => Some('»'),
                "bull" => Some('•'),
                "middot" => Some('·'),
                "euro" => Some('€'),
                "pound" => Some('£'),
                "times" => Some('×'),
                "deg" => Some('°'),
                _ => name
                    .strip_prefix("#x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &after[e + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Splits arguments as Windows programs get them, and as people type them: at spaces, but not inside
/// double quotes. Backslashes are part of a path.
pub fn words(s: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{inner_html_by_id, plain_from_html, words};

    #[test]
    fn arguments_as_people_type_them() {
        assert_eq!(words("-a  \"b c\" -p C:\\x"), ["-a", "b c", "-p", "C:\\x"]);
        assert_eq!(words("--name=\"a b\" \"\""), ["--name=a b", ""]);
        assert!(words("  ").is_empty());
    }

    #[test]
    fn keeps_structure_and_drops_tags() {
        let html = "<h2 class=\"x\">About</h2><p>Kate Walker &amp; the <strong>Syberia</strong>&nbsp;trains.<br>Next line.</p><ul><li>One</li><li>Two &#8211; three</li></ul>";
        assert_eq!(
            plain_from_html(html),
            "About\n\nKate Walker & the Syberia trains.\nNext line.\n\n• One\n• Two – three"
        );
    }

    #[test]
    fn list_items_with_breaks_stay_together() {
        let html = "<p>Features</p><ul class=\"bb_ul\"><li><p class=\"bb_paragraph\">Classic action.</p></li><li><p>Tight controls.</p></li></ul><p>After.</p>";
        assert_eq!(
            plain_from_html(html),
            "Features\n\n• Classic action.\n• Tight controls.\n\nAfter."
        );
        let html = "<ul><li><strong>OS:</strong> Windows XP<br></li><li><strong>Memory:</strong> 512 MB<br></li></ul>";
        assert_eq!(plain_from_html(html), "• OS: Windows XP\n• Memory: 512 MB");
    }

    #[test]
    fn whole_pages_leave_out_code_styles_and_head() {
        let html = "<!DOCTYPE html><html><head><title>Tab</title><script>var a = '<p>x</p>';</script>\
            <STYLE>p { color: red }</STYLE></head><body><!-- a > b --><header>Top</header>\
            <p>Text.</p><noscript>Turn on JavaScript.</noscript><select><option>English</option></select>\
            <svg><title>icon</title><path d=\"M0\"/></svg><script src=\"x.js\"></script></body></html>";
        assert_eq!(plain_from_html(html), "Top\n\nText.");
        // a tag that only starts like one left out is kept
        assert_eq!(plain_from_html("<p>A</p><scripted>B</scripted>"), "A\n\nB");
        // with no closing tag, only the tag goes
        assert_eq!(plain_from_html("<style>A"), "A");
    }

    #[test]
    fn the_inside_of_one_element() {
        let html = "<div id=\"menu\">Menu</div><div data-id=\"text\">No</div>\
            <div class=\"x\" id=\"text\">A<div>B<br/></div><divider>C</divider><div/>D</div>E</div>";
        assert_eq!(
            inner_html_by_id(html, "text"),
            Some("A<div>B<br/></div><divider>C</divider><div/>D")
        );
        assert_eq!(inner_html_by_id("<p id='t'>One</p>", "t"), Some("One"));
        assert_eq!(inner_html_by_id("<p id=\"t\">Open", "t"), Some("Open"));
        assert_eq!(inner_html_by_id(html, "none"), None);
        assert_eq!(inner_html_by_id("<br id=\"t\"/>x", "t"), None);
    }

    #[test]
    fn unknown_entities_and_stray_brackets_survive() {
        assert_eq!(plain_from_html("A &unknown; B < C"), "A &unknown; B < C");
    }
}
