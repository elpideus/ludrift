//! Floating panels: they open over the page instead of replacing it (your round 1 answer). Dragging
//! and resizing come with milestone 1; for now a panel sits at the top right.

use crate::shell::Panel;
use crate::theme;
use gpui_kit::{App, ClickEvent, FontWeight, IntoElement, Window, div, prelude::*, px};

fn title(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => "Stats",
        Panel::Downloads => "Downloads",
        Panel::Settings => "Settings",
        Panel::Game => "Game settings",
    }
}

fn body(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => "Playtime charts, achievements. Not built yet.",
        Panel::Downloads => "All downloads, Steam's included. Not built yet (milestone 4).",
        Panel::Settings => "",
        Panel::Game => "",
    }
}

/// A floating panel. `on_close` runs when its close button is clicked.
pub fn floating(
    panel: Panel,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .absolute()
        .top(px(16.))
        .right(px(16.))
        .w(px(theme::PANEL_WIDTH))
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_2xl()
        .bg(theme::flyout())
        .border_1()
        .border_color(theme::edge())
        .shadow_lg()
        .occlude()
        .child(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child(title(panel)),
                )
                .child(
                    div()
                        .id("panel-close")
                        .px_2()
                        .rounded_md()
                        .cursor_pointer()
                        .text_color(theme::text_dim())
                        .hover(|s| s.bg(theme::hover()).text_color(theme::text()))
                        .child("Close")
                        .on_click(on_close),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme::text_dim())
                .child(body(panel)),
        )
}
