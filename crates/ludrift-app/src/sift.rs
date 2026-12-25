//! Finding things in a list: the filters in use as chips over it (each taken away with a click, all
//! with "Clear"), the choices over a list, and the order it's in. A list that hides something always
//! says so.

use crate::controls;
use crate::help;
use crate::i18n::t;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Rgba, SharedString, Stateful,
    Styled, Window, div, prelude::*, px,
};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

/// What a click does.
type Act = Rc<dyn Fn(&mut Window, &mut App)>;

/// A filter in use: its words, and what takes it away.
pub struct InUse {
    label: SharedString,
    remove: Act,
}

impl InUse {
    pub fn new(
        label: impl Into<SharedString>,
        remove: impl Fn(&mut Window, &mut App) + 'static,
    ) -> InUse {
        InUse {
            label: label.into(),
            remove: Rc::new(remove),
        }
    }
}

/// The filters in use, as chips on lines of their own; `None` when there are none. `clear` takes them
/// all away (offered from two on).
pub fn bar(
    id: &'static str,
    in_use: Vec<InUse>,
    clear: impl Fn(&mut Window, &mut App) + 'static,
) -> Option<AnyElement> {
    if in_use.is_empty() {
        return None;
    }
    let several = in_use.len() > 1;
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(in_use.into_iter().enumerate().map(|(n, f)| {
                let remove = f.remove;
                help::hover(
                    div()
                        .id(ElementId::from((id, n)))
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(24.))
                        .pl_2()
                        .pr_1p5()
                        .rounded_full()
                        .bg(theme::control())
                        .border_1()
                        .border_color(theme::edge())
                        .text_xs()
                        .text_color(theme::text())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::hover()))
                        .child(f.label)
                        .child(
                            Icon::new(IconName::Close)
                                .xsmall()
                                .text_color(theme::text_dim()),
                        )
                        .on_click(move |_, window, cx| remove(window, cx)),
                    t("sift-remove-tip"),
                )
            }))
            .when(several, |d| {
                d.child(help::hover(
                    div()
                        .id(id)
                        .px_1p5()
                        .text_xs()
                        .text_color(theme::accent())
                        .cursor_pointer()
                        .hover(|s| s.text_color(theme::accent_hover()))
                        .child(t("sift-clear"))
                        .on_click(move |_, window, cx| clear(window, cx)),
                    t("sift-clear-tip"),
                ))
            })
            .into_any_element(),
    )
}

/// How a choice looks: the one in use is filled with a little of the accent.
fn chosen<E: Styled>(d: E, on: bool) -> E {
    match on {
        true => {
            let accent = theme::accent();
            d.bg(Rgba { a: 0.12, ..accent }).text_color(accent)
        }
        false => d.text_color(theme::text_soft()),
    }
}

/// A choice over a list, as a chip ("Trailers 6"). `mark`: an icon before its words; `count`: how
/// many it shows.
pub fn choice(
    id: impl Into<ElementId>,
    mark: Option<Icon>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    let chip = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_2p5()
        .py(px(3.))
        .rounded_full()
        .bg(theme::control())
        .border_1()
        .border_color(if on { theme::accent() } else { theme::edge() })
        .text_xs()
        .cursor_pointer();
    chosen(chip, on)
        .when(!on, |d| {
            d.hover(|s| s.bg(theme::hover()).text_color(theme::text()))
        })
        .children(mark.map(|icon| icon.size(px(12.)).flex_none()))
        .child(label.into())
        .children(count.map(|n| {
            div()
                .when(!on, |d| d.text_color(theme::text_dim()))
                .child(n.to_string())
        }))
}

/// A filter that's on or off by itself, as a chip: ticked while it's on.
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    on: bool,
) -> Stateful<Div> {
    choice(id, on.then(|| Icon::new(IconName::Check)), label, count, on)
}

/// One of a few side by side ("Months", "30 days"): its id, its words, whether it's in use, and
/// what picking it does.
pub type Side<F> = (&'static str, &'static str, bool, F);

/// A choice among a few, side by side in one frame.
pub fn sides<F: Fn(&mut App) + 'static>(all: impl IntoIterator<Item = Side<F>>) -> Div {
    div()
        .flex()
        .flex_none()
        .p(px(1.))
        .gap(px(1.))
        .rounded_lg()
        .border_1()
        .border_color(theme::edge())
        .children(all.into_iter().map(|(id, words, on, pick)| {
            let side = div()
                .id(id)
                .px_2()
                .py(px(2.))
                .rounded_md()
                .text_xs()
                .cursor_pointer();
            chosen(side, on)
                .when(!on, |d| d.hover(|d| d.text_color(theme::text())))
                .child(words)
                .on_click(move |_, _, cx| pick(cx))
        }))
}

/// Which way a list is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Way {
    /// A to Z, oldest first, smallest first.
    #[default]
    Up,
    /// Z to A, newest first, largest first.
    Down,
}

impl Way {
    pub const ALL: [Way; 2] = [Way::Up, Way::Down];

    pub fn label(self) -> &'static str {
        match self {
            Way::Up => t("sift-ascending"),
            Way::Down => t("sift-descending"),
        }
    }

    /// Its arrow, for the button that says how a list is sorted.
    pub fn icon(self) -> Icon {
        Icon::new(match self {
            Way::Up => Lucide::ArrowUp,
            Way::Down => Lucide::ArrowDown,
        })
    }

    /// `order`, as an ascending comparison gave it, this way round.
    pub fn apply(self, order: std::cmp::Ordering) -> std::cmp::Ordering {
        match self {
            Way::Up => order,
            Way::Down => order.reverse(),
        }
    }
}

/// The two ways, for the end of a sort menu.
pub fn ways(now: Way, pick: impl Fn(Way, &mut Window, &mut App) + 'static) -> [PopupMenuItem; 2] {
    let pick = Rc::new(pick);
    Way::ALL.map(|way| {
        let pick = pick.clone();
        controls::menu_choice(way.label(), way == now)
            .on_click(move |_, window, cx| pick(way, window, cx))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_turns_the_order_around() {
        let mut n = [2, 3, 1];
        n.sort_by(|a, b| Way::Down.apply(a.cmp(b)));
        assert_eq!(n, [3, 2, 1]);
        n.sort_by(|a, b| Way::Up.apply(a.cmp(b)));
        assert_eq!(n, [1, 2, 3]);
    }
}
