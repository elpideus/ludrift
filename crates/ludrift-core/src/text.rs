//! Small text helpers shared by modules.

/// Turns store HTML (descriptions, requirements) into plain text: paragraphs and line breaks are
/// kept, list items get a "• ", tags are dropped, entities are decoded, and runs of blank lines
/// shrink to one.
pub fn plain_from_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        let closing = tag.starts_with('/');
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" => {
                out.push_str("\n\n")
            }
            "li" if !closing => out.push_str("\n• "),
            _ => {}
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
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
    use super::{plain_from_html, words};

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
    fn unknown_entities_and_stray_brackets_survive() {
        assert_eq!(plain_from_html("A &unknown; B < C"), "A &unknown; B < C");
    }
}
