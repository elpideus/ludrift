//! The simple floating panels (Stats, Downloads): they open over the page instead of replacing it
//! (your round 1 answer). Downloads lists what's downloading, from the jobs model.

use crate::i18n::{t, tf};
use crate::jobs::Jobs;
use crate::shell::Panel;
use crate::theme;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{AnyElement, App, ClickEvent, FontWeight, IntoElement, Window, div, prelude::*, px};

/// What a button beside a game's work does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Stop,
    /// Its installer's own window is done with: the install goes on.
    Continue,
}

/// Does one of them to the work on a game, by its name.
pub type OnJob = std::rc::Rc<dyn Fn(&str, Press, &mut App)>;

pub fn title(panel: Panel) -> &'static str {
    match panel {
        Panel::Stats => t("panels-stats"),
        Panel::Notifications => t("panels-notifications"),
        Panel::Downloads => t("panels-downloads"),
        Panel::Settings => t("panels-settings"),
        Panel::Game => t("panels-game"),
    }
}

/// What a panel holds; `alone`: there's nothing under it.
fn body(panel: Panel, jobs: &Jobs, alone: bool, press: OnJob) -> Option<AnyElement> {
    let nothing = jobs.running.is_empty() && jobs.finished.is_empty();
    Some(match panel {
        Panel::Downloads if nothing && !alone => return None,
        Panel::Downloads => downloads(jobs, press),
        Panel::Stats => note(t("panels-stats-soon")),
        Panel::Settings | Panel::Game | Panel::Notifications => note(""),
    })
}

fn note(text: &'static str) -> AnyElement {
    div()
        .text_sm()
        .text_color(theme::text_dim())
        .child(text)
        .into_any_element()
}

/// A dialog over everything, its window darkened: a title, what it's about, its buttons.
pub fn modal(
    width: f32,
    title: impl Into<gpui_kit::SharedString>,
    body: Vec<AnyElement>,
    buttons: AnyElement,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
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

/// What's downloading (games, Proton builds), each with its progress, then what finished.
fn downloads(jobs: &Jobs, press: OnJob) -> AnyElement {
    if jobs.running.is_empty() && jobs.finished.is_empty() {
        return note(t("panels-nothing-downloading"));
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
                    .items_center()
                    .text_sm()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(j.name.clone()))
                    .child(div().text_color(theme::text_dim()).child(if j.total == 0 {
                        format!("{}…", crate::jobs::label(j.doing()))
                    } else {
                        format!("{} {pct}%", crate::jobs::label(j.doing()))
                    }))
                    .when(j.doing() == "installer", |d| {
                        let (press, name) = (press.clone(), j.name.clone());
                        d.child(
                            Button::new(gpui_kit::SharedString::from(format!("continue-{name}")))
                                .outline()
                                .xsmall()
                                .label(t("panels-continue"))
                                .tooltip(t("panels-continue-hint"))
                                .on_click(move |_, _, cx| press(&name, Press::Continue, cx)),
                        )
                    })
                    .when(j.can_stop(), |d| {
                        let (press, name) = (press.clone(), j.name.clone());
                        d.child(
                            Button::new(gpui_kit::SharedString::from(format!("stop-{name}")))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip(crate::jobs::Job::stop_hint(j.doing()))
                                .on_click(move |_, _, cx| press(&name, Press::Stop, cx)),
                        )
                    }),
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
            .when(!j.why.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(j.why_words()),
                )
            })
    });
    let finished = jobs.finished.iter().map(|n| {
        div()
            .text_xs()
            .text_color(theme::text_dim())
            .child(tf("panels-finished", &[("name", n.into())]))
    });
    div()
        .flex()
        .flex_col()
        .gap_3()
        .children(running)
        .children(finished)
        .into_any_element()
}

/// A floating panel's frame: at the top right of Ludrift's window, or (`popped`) filling a window of
/// its own.
pub fn frame(popped: bool) -> gpui_kit::Div {
    div()
        .map(|d| match popped {
            true => d.size_full(),
            false => d
                .absolute()
                .top(px(16.))
                .right(px(16.))
                .w(px(theme::PANEL_WIDTH))
                .max_h(px(560.))
                .rounded_2xl()
                .border_1()
                .border_color(theme::edge())
                .shadow_lg(),
        })
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .bg(theme::flyout())
        .font_family(theme::ui_font())
        .text_color(theme::text())
        .occlude()
}

/// A panel's header buttons: into a window of its own (`pop`, when it isn't in one), and close
/// (a window of its own closes with it).
pub fn header_buttons(
    popped: bool,
    pop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if !popped {
        out.push(
            Button::new("panel-pop-out")
                .ghost()
                .small()
                .icon(gpui_kit::component::Icon::new(
                    gpui_kit::assets::IconName::ExternalLink,
                ))
                .tooltip(t("prefs-panel-pop-out"))
                .on_click(pop)
                .into_any_element(),
        );
    }
    out.push(
        Button::new("panel-close")
            .ghost()
            .small()
            .icon(IconName::Close)
            .tooltip(t("panels-close"))
            .on_click(move |e, window, cx| {
                if popped {
                    window.remove_window();
                } else {
                    on_close(e, window, cx);
                }
            })
            .into_any_element(),
    );
    out
}

/// A floating panel (Downloads, Stats): its title, `button` and the header's buttons, then what it
/// shows; `more` below that.
#[allow(clippy::too_many_arguments)]
pub fn floating(
    panel: Panel,
    jobs: &Jobs,
    button: Option<Button>,
    more: Vec<AnyElement>,
    press: OnJob,
    popped: bool,
    pop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    frame(popped)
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
                .children(button)
                .children(header_buttons(popped, pop, on_close)),
        )
        .children(body(panel, jobs, more.is_empty(), press))
        .children(more)
}
