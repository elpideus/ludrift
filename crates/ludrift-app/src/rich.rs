//! Rich text, as stores and news write it: headings, paragraphs with bold, italic and links, lists,
//! quotes, pictures in their own shape, and video clips. The host draws the clips (it keeps their
//! players); until it does, or when it can't, a clip is its still picture.

use crate::remote::{self, Picture};
use crate::theme;
use crate::video::{Setup, VideoView};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, App, AppContext as _, ElementId, FontStyle, FontWeight, HighlightStyle,
    InteractiveText, IntoElement, ObjectFit, ParentElement, SharedString, Styled, StyledText,
    UnderlineStyle, div, prelude::*, px, relative,
};
use ludrift_core::{Block, Span};
use std::ops::Range;

/// The video of a clip block: its address (mp4 first: it starts sooner), whether it loops, its
/// still.
pub fn clip_parts(block: &Block) -> Option<(&String, bool, Option<&String>)> {
    match block {
        Block::Video {
            webm,
            mp4,
            poster,
            looping,
        } => Some((mp4.as_ref().or(webm.as_ref())?, *looping, poster.as_ref())),
        _ => None,
    }
}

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
                    .text_color(theme::text_soft())
                    .child(words(id, spans))
                    .into_any_element(),
                Block::Image { url, link } => {
                    let link = link.as_deref().and_then(ludrift_core::rich::web_address);
                    picture(id, Some(url), link, false, cx)
                }
                Block::Video { poster, .. } => videos(i, block, cx)
                    .unwrap_or_else(|| picture(id, poster.as_ref(), None, true, cx)),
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

/// A picture in its own shape, never wider than it is (16:9 until it's here; it's fetched once it's
/// near the view). A clip's still has the film mark.
fn picture(
    id: ElementId,
    url: Option<&String>,
    link: Option<String>,
    clip: bool,
    cx: &mut App,
) -> AnyElement {
    let pic = url.and_then(|u| remote::known(u, cx));
    let ratio = pic.as_ref().and_then(Picture::ratio).unwrap_or(16. / 9.);
    let width = pic.as_ref().and_then(|p| p.size).map(|(w, _)| w as f32);
    let shape = div()
        .id(id)
        .relative()
        .w_full()
        .aspect_ratio(ratio)
        .rounded_md()
        .child(
            crate::fade::picture("picture", url.cloned())
                .fit(ObjectFit::Contain)
                .rounded_md(),
        )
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
        });
    no_wider(width, shape)
}

/// The widest a text's picture or clip gets, on a wide page or before its size is known.
const WIDEST: f32 = 800.;

/// A shaped box, never wider than `width` nor [`WIDEST`]. Two boxes: one that keeps the shape and
/// also has a maximum width is laid out as tall as it would be at full width, leaving empty space
/// under it.
fn no_wider(width: Option<f32>, shape: impl IntoElement) -> AnyElement {
    div()
        .w_full()
        .max_w(px(width.map_or(WIDEST, |w| w.min(WIDEST))))
        .child(shape)
        .into_any_element()
}

/// The players of a page's clips, by address, and whether this drawing used them: after it, those
/// it didn't use are dropped ([`Clips::sweep`]), which stops them.
#[derive(Default)]
pub struct Clips {
    players: std::collections::HashMap<String, (gpui_kit::Entity<VideoView>, bool)>,
    /// A dialog stands over what's drawn now: its clips wait.
    pub covered: bool,
}

impl Clips {
    /// A clip block drawn playing (`None` when videos can't play here: its still instead).
    pub fn element(
        &mut self,
        key: &str,
        i: usize,
        block: &Block,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !crate::video::supported() {
            return None;
        }
        let (url, looping, still) = clip_parts(block)?;
        let still = still.and_then(|p| remote::picture(p, cx));
        let view = self.player(url, still.as_ref(), looping, cx);
        Some(clip(
            ElementId::from(SharedString::from(format!("{key}-{i}"))),
            view,
            still.as_ref(),
            looping.then_some(!self.covered),
        ))
    }

    /// A clip's player (made the first time), marked as used.
    pub fn player(
        &mut self,
        url: &str,
        still: Option<&Picture>,
        looping: bool,
        cx: &mut App,
    ) -> gpui_kit::Entity<VideoView> {
        if let Some((view, used)) = self.players.get_mut(url) {
            *used = true;
            return view.clone();
        }
        let mut setup = if looping {
            Setup {
                // it starts once it's in the window ([`clip`])
                autoplay: false,
                ..Setup::clip()
            }
        } else {
            // a video with sound: on a click, with its controls
            Setup::trailer()
        };
        if let Some(p) = still {
            setup = setup.with_poster(p.path.clone());
        }
        let address = url.to_string();
        let view = cx.new(|cx| VideoView::new(address, setup, cx));
        self.players.insert(url.to_string(), (view.clone(), true));
        view
    }

    /// Drops the players this drawing didn't use, and starts the next count.
    pub fn sweep(&mut self) {
        self.players.retain(|_, (_, used)| std::mem::take(used));
    }
}

/// A clip (a GIF on the store's page): its player in the shape of its still, never wider than the
/// still. `plays`: it plays by itself, while some of it is in the window, unless it's `false` (a
/// dialog is over it) or the window moves less; so clips out of sight cost nothing. `None`: a click
/// plays it.
fn clip(
    id: ElementId,
    view: gpui_kit::Entity<VideoView>,
    still: Option<&Picture>,
    plays: Option<bool>,
) -> AnyElement {
    let ratio = still.and_then(Picture::ratio).unwrap_or(16. / 9.);
    let width = still.and_then(|p| p.size).map(|(w, _)| w as f32);
    let watched = view.clone();
    let shape = div()
        .id(id)
        .relative()
        .w_full()
        .aspect_ratio(ratio)
        .rounded_md()
        .overflow_hidden()
        .bg(theme::control())
        .child(view)
        // a video with sound waits for a click; a clip plays while it's in sight
        .when_some(plays, |d, open| {
            d.child(
                gpui_kit::canvas(
                    move |bounds, window, cx| {
                        let window_area = gpui_kit::Bounds {
                            origin: gpui_kit::point(px(0.), px(0.)),
                            size: window.viewport_size(),
                        };
                        let seen = open && bounds.intersects(&window_area);
                        let v = watched.read(cx);
                        // one that failed stays as it is (playing it again would retry each frame)
                        let turn = match v.is_playing() {
                            true => !seen,
                            false => seen && !cx.reduce_motion() && v.error().is_none(),
                        };
                        if turn {
                            // after this frame: a view can't change while it's drawn
                            cx.defer(move |cx| watched.update(cx, |v, cx| v.toggle(cx)));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
        });
    no_wider(width, shape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Context, Entity, HeadlessAppContext, Render, Window};

    /// A window with a clip in it.
    struct Page {
        view: Entity<VideoView>,
        open: bool,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            clip("clip".into(), self.view.clone(), None, Some(self.open))
        }
    }

    #[test]
    fn a_clip_under_a_dialog_doesnt_play() {
        let started = |open: bool, still: bool| {
            let text = gpui_kit::platform::current_platform(true).text_system();
            let mut cx = HeadlessAppContext::new(text);
            cx.update(gpui_kit::init);
            cx.update(|cx| cx.set_reduce_motion(still));
            let setup = Setup {
                autoplay: false,
                ..Setup::clip()
            };
            let view = cx.update(|cx| cx.new(|cx| VideoView::new("file:///nowhere", setup, cx)));
            let shown = view.clone();
            cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, cx| {
                cx.new(|_| Page { view: shown, open })
            })
            .unwrap();
            cx.run_until_parked();
            view.read_with(&cx, |v, _| v.started)
        };
        // where GStreamer's parts are missing, as on GitHub's machines, none plays
        assert_eq!(started(true, false), crate::video::supported());
        assert!(!started(false, false));
        // the window moves less: a click plays it
        assert!(!started(true, true));
    }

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
