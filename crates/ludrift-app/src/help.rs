//! Explanations and the rows they sit on. A setting that needs explaining shows a styled tip while
//! the pointer rests on it (gone once the pointer leaves), and an (i) button that pins the same tip
//! open until it's clicked again. Rows sit on cards, a thin line between them.

use crate::controls;
use crate::theme;
use gpui_kit::component::{Icon, button::Button};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement, Render, RenderOnce,
    SharedString, Window, anchored, deferred, div, point, prelude::*, px, relative,
};

/// The tip: a small card of text. Its first line says what it is; each line after it (when to use it,
/// what it costs) stands apart, quieter.
fn tip(text: SharedString, window: &Window) -> gpui_kit::Div {
    let width = tip_width(&text, window);
    let mut parts = text.lines().map(str::trim).filter(|p| !p.is_empty());
    let first = parts.next().unwrap_or_default().to_string();
    div()
        .w(width)
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_1p5()
        .rounded_lg()
        .bg(theme::flyout())
        .border_1()
        .border_color(theme::edge())
        .shadow_lg()
        .font_family(theme::ui_font())
        .text_size(TIP_TEXT)
        .line_height(relative(1.45))
        .text_color(theme::text())
        .child(first)
        .children(
            parts
                .map(|p| div().text_color(theme::text_soft()).child(p.to_string()))
                .collect::<Vec<_>>(),
        )
}

/// A tip's letters.
const TIP_TEXT: gpui_kit::Pixels = px(13.);
/// The widest a tip gets: longer lines wrap.
const TIP_WIDEST: gpui_kit::Pixels = px(340.);

/// As wide as its longest line, up to the widest. It's set, not left to the layout: gpui lays a
/// hover tooltip out with no room given, and a line that then has to wrap keeps the height of one.
fn tip_width(text: &str, window: &Window) -> gpui_kit::Pixels {
    let run = |line: &str| gpui_kit::TextRun {
        len: line.len(),
        font: gpui_kit::font(theme::ui_font()),
        color: theme::text().into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let longest = text
        .lines()
        .map(str::trim)
        .map(|line| {
            window
                .text_system()
                .shape_line(line.to_string().into(), TIP_TEXT, &[run(line)], None)
                .width
        })
        .fold(px(0.), |a, b| a.max(b));
    // the sides (px_3) and the border, and what rounding takes
    (longest.ceil() + px(28.)).min(TIP_WIDEST)
}

/// The tip as a view, for gpui's hover tooltips.
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl IntoElement {
        // not over a menu that opened meanwhile
        match crate::menus::open() {
            true => div(),
            false => tip(self.0.clone(), window),
        }
    }
}

/// Shows `text` as a tip while the pointer rests on `el`.
pub fn hover<E: StatefulInteractiveElement>(el: E, text: impl Into<SharedString>) -> E {
    let text = text.into();
    el.tooltip(move |_, cx| cx.new(|_| Tip(text.clone())).into())
}

/// A setting's name, an (i) when it has an explanation, and a line under it (where it stands, not
/// what it is). Resting on it shows the explanation; the (i) pins it open.
#[derive(IntoElement)]
pub struct Label {
    id: SharedString,
    title: SharedString,
    detail: Option<SharedString>,
    help: Option<SharedString>,
    dim: bool,
    badge: Option<(SharedString, bool)>,
    maker: Option<Maker>,
}

/// A maker of graphics cards, whose logo marks what only does something on its cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Nvidia,
    Amd,
}

impl Maker {
    /// By name ("nvidia"), as settings say it, or by PCI vendor id ("10de"), as cards do.
    pub fn of(name: &str) -> Option<Maker> {
        match name {
            "nvidia" | "10de" => Some(Maker::Nvidia),
            "amd" | "1002" => Some(Maker::Amd),
            _ => None,
        }
    }

    /// Its logo, in its own colour: NVIDIA's green, AMD's red.
    pub fn logo(self) -> AnyElement {
        let (path, width, height, color) = match self {
            Maker::Nvidia => (crate::assets::NVIDIA, 18., 12., 0x76b900),
            Maker::Amd => (crate::assets::AMD, 32., 8., 0xed1c24),
        };
        gpui_kit::svg()
            .path(path)
            .flex_none()
            .w(px(width))
            .h(px(height))
            .text_color(gpui_kit::rgb(color))
            .into_any_element()
    }

    fn only(self) -> &'static str {
        crate::i18n::t(match self {
            Maker::Nvidia => "help-only-nvidia",
            Maker::Amd => "help-only-amd",
        })
    }
}

impl Label {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Label {
        Label {
            id: id.into(),
            title: title.into(),
            detail: None,
            help: None,
            dim: false,
            badge: None,
            maker: None,
        }
    }

    /// It only does something on this maker's cards: its logo, after the name.
    pub fn maker(mut self, maker: Option<Maker>) -> Label {
        self.maker = maker;
        self
    }

    /// A small tag after the name (where its value comes from); `strong` tints it.
    pub fn badge(mut self, badge: Option<impl Into<SharedString>>, strong: bool) -> Label {
        self.badge = badge.map(|b| (b.into(), strong));
        self
    }

    /// The line under the name (where it stands: a folder, a count).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Label {
        let d = detail.into();
        self.detail = (!d.is_empty()).then_some(d);
        self
    }

    /// What it is, for the tip and the (i).
    pub fn help(mut self, help: impl Into<SharedString>) -> Label {
        let h = help.into();
        self.help = (!h.is_empty()).then_some(h);
        self
    }

    /// Greyed out (this PC hasn't got it, or it doesn't apply).
    pub fn dim(mut self, dim: bool) -> Label {
        self.dim = dim;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pinned = window.use_keyed_state(
            ElementId::from(SharedString::from(format!("{}-pinned", self.id))),
            cx,
            |_, _| false,
        );
        let open = *pinned.read(cx);
        let info = self.help.clone().map(|help| {
            div()
                .relative()
                .flex_none()
                .child(
                    div()
                        .id(ElementId::from(SharedString::from(format!(
                            "{}-info",
                            self.id
                        ))))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .text_color(if open {
                            theme::accent()
                        } else {
                            theme::text_dim()
                        })
                        .hover(|s| s.bg(theme::hover()).text_color(theme::text()))
                        .child(
                            Icon::new(gpui_kit::assets::IconName::Info)
                                .size(px(13.))
                                .text_color(if open {
                                    theme::accent()
                                } else {
                                    theme::text_dim()
                                }),
                        )
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            pinned.update(cx, |p, cx| {
                                *p = !*p;
                                cx.notify();
                            });
                        }),
                )
                .when(open, |d| {
                    d.child(
                        deferred(
                            anchored()
                                .offset(point(px(-4.), px(22.)))
                                .snap_to_window_with_margin(px(8.))
                                .child(tip(help, window).occlude()),
                        )
                        .with_priority(2),
                    )
                })
        });
        let maker = self.maker.map(|m| {
            hover(
                div()
                    .id(ElementId::from(SharedString::from(format!(
                        "{}-maker",
                        self.id
                    ))))
                    .flex_none()
                    .ml_1()
                    .child(m.logo()),
                m.only(),
            )
        });
        let body = div()
            .id(ElementId::from(SharedString::from(format!(
                "{}-label",
                self.id
            ))))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_0p5()
            .when(self.dim, |d| d.opacity(0.55))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().min_w_0().text_sm().child(self.title))
                    .children(maker)
                    .children(info)
                    .children(self.badge.map(|(b, strong)| tag(b, strong).ml_1())),
            )
            .children(self.detail.map(|d| {
                let path = d.starts_with('/');
                let line = controls::line("detail", d)
                    .text_xs()
                    .text_color(theme::text_dim());
                // a path keeps both its ends
                if path { line.path() } else { line }
            }));
        // the pinned tip is open: no second one while resting on the name
        match self.help.filter(|_| !open) {
            Some(help) => hover(body, help).into_any_element(),
            None => body.into_any_element(),
        }
    }
}

/// One setting on a card: its label, then its control on the right.
pub fn row(label: Label, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(48.))
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(label)
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .child(control),
        )
        .into_any_element()
}

/// A row with no control: a line of text on the card (a note, an error, where something stands).
pub fn note(text: impl Into<SharedString>, color: gpui_kit::Rgba) -> AnyElement {
    div()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .text_xs()
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

/// What an advice row's button does.
type Take = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// Advice under the setting it's about: what else to do now that it's on, or what suits this PC. Said
/// only while it holds. `take`: the button that does it.
pub fn advice(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    take: Option<(SharedString, Take)>,
) -> AnyElement {
    use gpui_kit::component::Sizable as _;
    let id = id.into();
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .bg(gpui_kit::Rgba {
            a: 0.08,
            ..theme::accent()
        })
        .child(
            Icon::new(gpui_kit::assets::IconName::Lightbulb)
                .size(px(14.))
                .flex_none()
                .text_color(theme::accent()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .line_height(relative(1.45))
                .text_color(theme::text_soft())
                .child(text.into()),
        )
        .children(take.map(|(label, act)| {
            controls::button(id)
                .small()
                .label(label)
                .on_click(move |_, window, cx| act(window, cx))
        }))
        .into_any_element()
}

/// A row holding anything (a button, a bar), on the card's padding.
pub fn plain(child: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(child)
        .into_any_element()
}

/// A question under the row it's about: what would happen, the button that leaves it, and the one
/// that does it.
pub fn question(text: impl Into<SharedString>, no: Button, yes: Button) -> AnyElement {
    use gpui_kit::component::{Sizable as _, button::ButtonVariants as _};
    plain(
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w(px(180.)).text_sm().child(text.into()))
            .child(no.ghost().small())
            .child(controls::danger(yes).small()),
    )
}

/// The card the rows sit on. Each row draws a line above itself; the card hides the first one.
pub fn card() -> gpui_kit::Div {
    div()
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .overflow_hidden()
        .flex()
        .flex_col()
}

/// The rows of `card`, moved up one pixel so the first row's line falls under the card's edge.
pub fn rows() -> gpui_kit::Div {
    div().mt(px(-1.)).flex().flex_col()
}

/// A group of settings: a heading over its card.
pub fn group(title: impl Into<SharedString>, rows: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .px_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(card().child(rows))
        .into_any_element()
}

/// How a settings window lays itself out at its width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Too narrow for the tabs' names: their icons only, the search box over the settings.
    pub narrow: bool,
    /// What the settings get, beside the tabs.
    pub body: f32,
}

/// The tabs' column, with their names and without.
const SIDEBAR: f32 = 196.;
const SIDEBAR_NARROW: f32 = 40.;
/// Around the tabs and the settings, and between them.
const PAD: f32 = 16.;
/// Two columns of settings from this wide.
const TWO_FROM: f32 = 940.;
/// The widest one column of settings gets: a name and its value stay close enough to read as one.
const WIDEST: f32 = 900.;

/// The shape for a window `width` wide.
pub fn shape(width: f32) -> Shape {
    let narrow = width < 700.;
    let side = if narrow { SIDEBAR_NARROW } else { SIDEBAR };
    Shape {
        narrow,
        body: (width - side - 3. * PAD).max(0.),
    }
}

/// A settings window under its title bar: the tabs, and what the tab holds, which scrolls. The
/// search box is over the tabs, or over the settings where the tabs are only icons.
pub fn window_body(
    id: &'static str,
    shape: Shape,
    search: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    tabs: Vec<AnyElement>,
    scroll: &gpui_kit::ScrollHandle,
    body: Vec<AnyElement>,
) -> AnyElement {
    use gpui_kit::component::scroll::ScrollableElement as _;
    let side = if shape.narrow {
        SIDEBAR_NARROW
    } else {
        SIDEBAR
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .gap(px(PAD))
        .pl(px(PAD))
        .pt_3()
        .child(
            div()
                .id(SharedString::from(format!("{id}-tabs")))
                .w(px(side))
                .flex_none()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_0p5()
                .pb_3()
                .when(!shape.narrow, |d| d.child(search_box(search)))
                .children(tabs),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .when(shape.narrow, |d| {
                    d.child(div().pr(px(PAD)).child(search_box(search)))
                })
                .child(
                    div()
                        .id(id)
                        .flex_1()
                        .min_h_0()
                        .track_scroll(scroll)
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .pr(px(PAD))
                        .pb_4()
                        .children(body),
                ),
        )
        .into_any_element()
}

/// In something a message sent the user to: once drawn, `scroll` shows it (once: `wanted` says it's
/// still to be done).
pub fn reveal(
    wanted: &std::rc::Rc<std::cell::Cell<bool>>,
    scroll: &gpui_kit::ScrollHandle,
) -> impl IntoElement + use<> {
    let (wanted, scroll) = (wanted.clone(), scroll.clone());
    gpui_kit::canvas(
        move |at, window, _| {
            if !wanted.get() || at.size.height <= px(0.) {
                return;
            }
            wanted.set(false);
            let view = scroll.bounds();
            if at.top() < view.top() || at.bottom() > view.bottom() {
                let mut offset = scroll.offset();
                offset.y -= at.top() - view.top() - px(8.);
                offset.y = offset.y.clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The heading over a tab's settings.
pub fn title(text: impl Into<SharedString>) -> AnyElement {
    div()
        .flex_none()
        .px_1()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .child(text.into())
        .into_any_element()
}

/// How many of the groups go in the left of two columns, by how long the groups are (their settings,
/// a heading counting as one): in order, the right column goes on where the left one ends, and the
/// longer of the two is as short as it can be.
fn split(lengths: &[usize]) -> usize {
    let long = |part: &[usize]| part.iter().map(|n| n + 1).sum::<usize>();
    (1..lengths.len())
        .min_by_key(|&n| long(&lengths[..n]).max(long(&lengths[n..])))
        .unwrap_or(lengths.len())
}

/// How wide a group of settings is in `width`: a column, or one of two.
pub fn column(width: f32) -> f32 {
    if width < TWO_FROM {
        width.min(WIDEST)
    } else {
        (width - PAD) / 2.
    }
}

/// Groups of settings, each with how many it holds: one under the other, or in two columns where
/// there's room.
pub fn flow(groups: Vec<(usize, AnyElement)>, width: f32) -> AnyElement {
    let column = || div().flex_1().min_w_0().flex().flex_col().gap_4();
    if width < TWO_FROM || groups.len() < 2 {
        return column()
            .max_w(px(WIDEST))
            .children(groups.into_iter().map(|(_, g)| g))
            .into_any_element();
    }
    let cut = split(&groups.iter().map(|(n, _)| *n).collect::<Vec<_>>());
    let mut left: Vec<AnyElement> = groups.into_iter().map(|(_, g)| g).collect();
    let right = left.split_off(cut);
    div()
        .flex()
        .items_start()
        .gap_4()
        .child(column().children(left))
        .child(column().children(right))
        .into_any_element()
}

/// A tab of a settings window: a bar when chosen, its icon, its name, and how many of its settings
/// are changed. `found`: a search found something in it (else it fades). `narrow`: its icon only,
/// the name shows on resting on it.
pub fn tab(
    id: impl Into<SharedString>,
    icon: gpui_kit::assets::IconName,
    label: impl Into<SharedString>,
    on: bool,
    found: bool,
    count: usize,
    narrow: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let label = label.into();
    let tab = div()
        .id(ElementId::from(id.into()))
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .h(px(34.))
        .pr_2()
        .rounded_md()
        .cursor_pointer()
        .when(on, |d| d.bg(theme::control()))
        .hover(|s| s.bg(theme::hover()))
        .when(!found, |d| d.opacity(0.4))
        .child(
            div()
                .w(px(3.))
                .h(px(16.))
                .flex_none()
                .rounded_full()
                .when(on, |d| d.bg(theme::accent())),
        )
        .child(Icon::new(icon).size(px(16.)).flex_none().text_color(if on {
            theme::accent()
        } else {
            theme::text_dim()
        }));
    if narrow {
        return hover(
            tab.when(count > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(theme::accent()),
                )
            }),
            label,
        );
    }
    tab.child(controls::line("label", label).flex_1().text_sm())
        .when(count > 0, |d| d.child(self::count(count)))
}

/// A word or two beside a name: what's true of it now. `strong`: it's what one looks for.
pub fn tag(words: impl Into<SharedString>, strong: bool) -> gpui_kit::Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded_md()
        .bg(theme::control())
        .border_1()
        .border_color(theme::edge())
        .text_xs()
        .text_color(match strong {
            true => theme::accent(),
            false => theme::text_dim(),
        })
        .child(words.into())
}

/// A small count at a tab's end.
pub fn count(n: usize) -> AnyElement {
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .bg(theme::control())
        .border_1()
        .border_color(theme::edge())
        .text_xs()
        .text_color(theme::accent())
        .child(n.to_string())
        .into_any_element()
}

/// The search box over a panel's tabs.
pub fn search_box(state: &gpui_kit::Entity<gpui_kit::component::input::InputState>) -> AnyElement {
    use gpui_kit::component::Sizable as _;
    div()
        .pb_2()
        .child(
            gpui_kit::component::input::Input::new(state)
                .small()
                .prefix(
                    Icon::new(gpui_kit::component::IconName::Search)
                        .size(px(14.))
                        .text_color(theme::text_dim()),
                )
                .cleanable(true),
        )
        .into_any_element()
}

/// Whether every word of `query` is somewhere in `words` (case ignored). An empty query matches.
pub fn matches(query: &str, words: &str) -> bool {
    let words = words.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|q| words.contains(q))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_shows_what_its_width_allows() {
        // the least a settings window gets: icons for tabs, and the settings keep their room
        let least = crate::float::least_size(crate::shell::Panel::Settings).0;
        let s = super::shape(least);
        assert!(s.narrow && s.body >= 380., "{s:?}");
        let first = crate::float::first_size(crate::shell::Panel::Settings).0;
        assert!(!super::shape(first).narrow);
    }

    #[test]
    fn groups_fill_two_columns_evenly() {
        // the long one has the left column to itself
        assert_eq!(super::split(&[8, 2, 3, 2]), 1);
        assert_eq!(super::split(&[3, 2, 5]), 2);
        assert_eq!(super::split(&[2, 1, 7]), 2);
        assert_eq!(super::split(&[3]), 1);
    }

    #[test]
    fn every_word_must_be_found() {
        assert!(super::matches("", "anything"));
        assert!(super::matches("down speed", "Downloads: speed limit"));
        assert!(!super::matches("down proton", "Downloads: speed limit"));
        assert!(super::matches("PROTON", "proton and wine"));
    }
}
