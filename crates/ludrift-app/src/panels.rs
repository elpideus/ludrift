//! The simple floating panels (Stats, Downloads): they open over the page instead of replacing it
//! (your round 1 answer). Downloads lists what's downloading, from the jobs model.

use crate::jobs::Jobs;
use crate::shell::Panel;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{AnyElement, App, ClickEvent, FontWeight, IntoElement, Window, div, prelude::*, px};

fn title(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => "Stats",
        Panel::Notifications => "Notifications",
        Panel::Downloads => "Downloads",
        Panel::Settings => "Settings",
        Panel::Game => "Game settings",
    }
}

fn body(panel: Panel, jobs: &Jobs) -> AnyElement {
    match panel {
        Panel::Downloads => downloads(jobs),
        Panel::Stats => note("Playtime charts, achievements. Not built yet."),
        Panel::Settings | Panel::Game | Panel::Notifications => note(""),
    }
}

fn note(text: &'static str) -> AnyElement {
    div()
        .text_sm()
        .text_color(theme::text_dim())
        .child(text)
        .into_any_element()
}

/// What's downloading (games, Proton builds), each with its progress, then what finished.
fn downloads(jobs: &Jobs) -> AnyElement {
    if jobs.running.is_empty() && jobs.finished.is_empty() {
        return note("Nothing downloading.");
    }
    let running = jobs.running.iter().map(|j| {
        let pct = (j.fraction() * 100.0).round();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .text_sm()
                    .child(div().flex_1().min_w_0().truncate().child(j.name.clone()))
                    .child(div().text_color(theme::text_dim()).child(if j.total == 0 {
                        "Starting…".to_string()
                    } else {
                        format!("{pct}%")
                    })),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(theme::control())
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(theme::accent())
                            .w(gpui_kit::relative(j.fraction())),
                    ),
            )
    });
    let finished = jobs.finished.iter().map(|n| {
        div()
            .text_xs()
            .text_color(theme::text_dim())
            .child(format!("Done: {n}"))
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .children(running)
        .children(finished)
        .into_any_element()
}

/// A floating panel. `on_close` runs when its close button is clicked.
pub fn floating(
    panel: Panel,
    jobs: &Jobs,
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
                    Button::new("panel-close")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip("Close")
                        .on_click(on_close),
                ),
        )
        .child(body(panel, jobs))
}
