//! Rich text, as stores and news write it: headings, paragraphs with bold, italic and links, lists,
//! quotes, pictures in their own shape, and video clips. The host draws the clips (it keeps their
//! players); until it does, or when it can't, a clip is its still picture.

use crate::remote::{self, Picture};
use crate::theme;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, App, ElementId, FontStyle, FontWeight, HighlightStyle, InteractiveText,
    IntoElement, ObjectFit, ParentElement, SharedString, Styled, StyledText, UnderlineStyle, div,
    img, prelude::*, px, relative,
};
use ludrift_core::{Block, Span};
use std::ops::Range;
use std::path::PathBuf;

/// Draws a video block (by its index among the blocks); `None`: its still picture instead.
pub type Videos<'a> = &'a mut dyn FnMut(usize, &Block, &mut App) -> Option<AnyElement>;

/// The pictures blocks show (to ask for them ahead).
pub fn pictures(blocks: &[Block]) -> impl Iterator<Item = &String> {
    blocks.iter().filter_map(|b| match b {
        Block::Image { url, .. } => Some(url),
        Block::Video { poster, .. } => poster.as_ref(),
        _ => None,
    })
}

/// How many blocks show before "Read more": about a screen's worth (a picture or a clip counts
/// as three paragraphs). All of them when that's nearly all.
pub fn fold(blocks: &[Block]) -> usize {
    let weight = |b: &Block| match b {
        Block::Image { .. } | Block::Video { .. } => 3.,
        Block::Paragraph { spans } | Block::Quote { spans } => {
            1. + spans.iter().map(|s| s.text.len()).sum::<usize>() as f32 / 500.
        }
        Block::List { items, .. } => 0.5 + items.len() as f32 * 0.4,
        Block::Heading { .. } | Block::Rule => 0.5,
    };
    let total: f32 = blocks.iter().map(weight).sum();
    if total <= 12. {
        return blocks.len();
    }
    let mut sum = 0.;
    for (i, b) in blocks.iter().enumerate() {
        sum += weight(b);
        if sum > 8. {
            return i.max(1);
        }
    }
    blocks.len()
}

/// The blocks, one element each. `key` makes their ids unique on the page.
pub fn render(key: &str, blocks: &[Block], videos: Videos, cx: &mut App) -> Vec<AnyElement> {
    blocks
        .iter()
        .enumerate()
        .map(|(i, block)| {
            let id = ElementId::from(SharedString::from(format!("{key}-{i}")));
            match block {
                Block::Heading { text, level } => heading(text, *level),
                Block::Paragraph { spans } => div()
                    .text_sm()
                    .line_height(relative(1.55))
                    .text_color(theme::text())
                    .child(words(id, spans))
                    .into_any_element(),
                Block::List { items, ordered } => list(id, items, *ordered),
                Block::Quote { spans } => div()
                    .pl_3()
                    .border_l_2()
                    .border_color(theme::accent())
                    .text_sm()
                    .italic()
                    .line_height(relative(1.55))
                    .text_color(theme::text_dim())
                    .child(words(id, spans))
                    .into_any_element(),
                Block::Image { url, link } => {
                    let pic = remote::picture(url, cx);
                    let link = link.as_deref().and_then(ludrift_core::rich::web_address);
                    picture(id, pic, link, false)
                }
                Block::Video { poster, .. } => videos(i, block, cx).unwrap_or_else(|| {
                    let pic = poster.as_ref().and_then(|p| remote::picture(p, cx));
                    picture(id, pic, None, true)
                }),
                Block::Rule => div().h(px(1.)).bg(theme::edge()).into_any_element(),
            }
        })
        .collect()
}

fn heading(text: &str, level: u8) -> AnyElement {
    let d = div().pt_2().text_color(theme::text());
    match level {
        1 => d.text_xl().font_weight(FontWeight::BOLD),
        2 => d.text_lg().font_weight(FontWeight::SEMIBOLD),
        _ => d.text_base().font_weight(FontWeight::SEMIBOLD),
    }
    .child(text.to_string())
    .into_any_element()
}

fn list(id: ElementId, items: &[Vec<Span>], ordered: bool) -> AnyElement {
    let rows = items.iter().enumerate().map(|(n, spans)| {
        let mark = if ordered {
            format!("{}.", n + 1)
        } else {
            "•".to_string()
        };
        div()
            .flex()
            .gap_2()
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .text_color(theme::accent())
                    .child(mark),
            )
            .child(div().flex_1().min_w_0().child(words(
                ElementId::NamedChild(std::sync::Arc::new(id.clone()), n.to_string().into()),
                spans,
            )))
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_sm()
        .line_height(relative(1.5))
        .text_color(theme::text())
        .children(rows)
        .into_any_element()
}

/// Spans as one run of text: bold, italic, and links that open in the browser.
fn words(id: ElementId, spans: &[Span]) -> AnyElement {
    let (text, styles, links) = layout(spans);
    let styled = StyledText::new(text).with_highlights(styles);
    if links.is_empty() {
        return styled.into_any_element();
    }
    let (ranges, urls): (Vec<_>, Vec<_>) = links.into_iter().unzip();
    InteractiveText::new(id, styled)
        .on_click(ranges, move |i, _, _| {
            if let Some(url) = urls.get(i) {
                crate::pages::open(url)
            }
        })
        .into_any_element()
}

type Laid = (
    String,
    Vec<(Range<usize>, HighlightStyle)>,
    Vec<(Range<usize>, String)>,
);

/// The text of spans, the ranges each style covers, and the links' ranges.
fn layout(spans: &[Span]) -> Laid {
    let mut text = String::new();
    let mut styles = Vec::new();
    let mut links = Vec::new();
    for span in spans {
        let start = text.len();
        text.push_str(&span.text);
        let range = start..text.len();
        if range.is_empty() {
            continue;
        }
        let link = span
            .link
            .as_deref()
            .and_then(ludrift_core::rich::web_address);
        if !span.bold && !span.italic && link.is_none() {
            continue;
        }
        let mut style = HighlightStyle::default();
        if span.bold {
            style.font_weight = Some(FontWeight::SEMIBOLD);
        }
        if span.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if let Some(url) = link {
            style.color = Some(theme::accent().into());
            style.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(theme::accent().into()),
                wavy: false,
            });
            links.push((range.clone(), url));
        }
        styles.push((range, style));
    }
    (text, styles, links)
}

/// A picture in its own shape, never wider than it is (16:9 until it's here). A clip's still has
/// the film mark.
fn picture(id: ElementId, pic: Option<Picture>, link: Option<String>, clip: bool) -> AnyElement {
    let ratio = pic.as_ref().and_then(Picture::ratio).unwrap_or(16. / 9.);
    let width = pic.as_ref().and_then(|p| p.size).map(|(w, _)| w as f32);
    div()
        .id(id)
        .relative()
        .w_full()
        .when_some(width, |d, w| d.max_w(px(w)))
        .aspect_ratio(ratio)
        .rounded_md()
        .bg(theme::control())
        .children(pic.map(|p| {
            img(PathBuf::from(p.path))
                .size_full()
                .rounded_md()
                .object_fit(ObjectFit::Contain)
        }))
        .when(clip, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .left(px(8.))
                    .p_1()
                    .rounded_md()
                    .bg(gpui_kit::Rgba {
                        a: 0.6,
                        ..gpui_kit::rgb(0x000000)
                    })
                    .child(
                        Icon::new(IconName::Film)
                            .size(px(14.))
                            .text_color(gpui_kit::rgb(0xffffff)),
                    ),
            )
        })
        .when_some(link, |d, link| {
            d.cursor_pointer()
                .on_click(move |_, _, _| crate::pages::open(&link))
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, bold: bool, link: Option<&str>) -> Span {
        Span {
            text: text.into(),
            bold,
            italic: false,
            link: link.map(String::from),
        }
    }

    #[test]
    fn spans_become_one_text_with_styles_and_links() {
        let (text, styles, links) = layout(&[
            span("Play ", false, None),
            span("now", true, None),
            span(" at ", false, None),
            span("the site", false, Some("https://example.com/")),
        ]);
        assert_eq!(text, "Play now at the site");
        assert_eq!(styles.len(), 2);
        assert_eq!(styles[0].0, 5..8);
        assert_eq!(links, vec![(12..20, "https://example.com/".to_string())]);
    }

    #[test]
    fn long_texts_fold_after_their_start() {
        let para = || Block::Paragraph {
            spans: vec![span("words", false, None)],
        };
        let pic = || Block::Image {
            url: "https://x.org/a.png".into(),
            link: None,
        };
        assert_eq!(fold(&[para(), pic(), para()]), 3);
        let long: Vec<Block> = (0..10).flat_map(|_| [para(), pic()]).collect();
        let shown = fold(&long);
        assert!((2..6).contains(&shown), "{shown}");
    }

    #[test]
    fn links_that_arent_web_addresses_are_words() {
        let (_, styles, links) = layout(&[span("x", false, Some("javascript:alert(1)"))]);
        assert!(styles.is_empty() && links.is_empty());
    }
}
