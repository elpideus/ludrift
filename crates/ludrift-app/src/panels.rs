//! What the simple windows over the page (Stats, Alerts) are made of, the dialogs over everything,
//! and small parts they share. The windows' frame is [`crate::float`]'s; what Downloads shows is
//! [`crate::downloads_view`]'s.

use crate::i18n::t;
use crate::shell::Panel;
use crate::theme;
use gpui_kit::component::Icon;
use gpui_kit::{AnyElement, FontWeight, IntoElement, div, prelude::*, px};

/// The name of what a window over the page holds.
pub fn title(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => t("panels-stats"),
        Panel::Notifications => t("panels-notifications"),
        Panel::Downloads => t("panels-downloads"),
        Panel::Settings => t("panels-settings"),
        Panel::Game => t("panels-game"),
    }
}

/// A dialog over everything, its window darkened: a title, what it's about, its buttons. Over a window
/// with round corners, what darkens it takes them too: see [`modal_over`].
pub fn modal(
    width: f32,
    title: impl Into<gpui_kit::SharedString>,
    body: Vec<AnyElement>,
    buttons: AnyElement,
) -> AnyElement {
    modal_over(false, width, title, body, buttons)
}

/// The same over a whole window, or over one of those inside it (`inside`).
pub fn modal_over(
    inside: bool,
    width: f32,
    title: impl Into<gpui_kit::SharedString>,
    body: Vec<AnyElement>,
    buttons: AnyElement,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        // within the window's edge
        .when(inside, |d| d.rounded(px(15.)))
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::rgba(0x000000aa))
        .occlude()
        .child(
            div()
                .w(px(width))
                .flex()
                .flex_col()
                .gap_3()
                .p_5()
                .rounded_2xl()
                .bg(theme::flyout())
                .border_1()
                .border_color(theme::edge())
                .shadow_lg()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child(title.into()),
                )
                .children(body)
                .child(buttons),
        )
        .into_any_element()
}

/// The dot of a choice in a list: filled when it's the one.
pub fn radio(on: bool) -> gpui_kit::Div {
    div()
        .flex_none()
        .size(px(10.))
        .rounded_full()
        .border_1()
        .border_color(if on {
            theme::accent()
        } else {
            theme::text_dim()
        })
        .when(on, |d| d.bg(theme::accent()))
}

/// A line where a window has nothing to show: an icon over it, in the middle.
pub fn nothing(icon: gpui_kit::assets::IconName, text: &'static str) -> AnyElement {
    div()
        .flex_1()
        .min_h(px(120.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .p_4()
        .child(Icon::new(icon).size(px(28.)).text_color(gpui_kit::Rgba {
            a: 0.6,
            ..theme::text_dim()
        }))
        .child(
            div()
                .text_sm()
                .text_color(theme::text_soft())
                .text_center()
                .child(text),
        )
        .into_any_element()
}
