//! Finding things in a list: the filters in use as chips over it (each taken away with a click, all
//! with "Clear"), and the order it's in. A list that hides something always says so.

use crate::controls;
use crate::help;
use crate::i18n::t;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement, SharedString, Window, div, prelude::*,
    px,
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
