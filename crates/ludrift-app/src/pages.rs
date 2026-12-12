//! What each page shows. Pages read everything through the engine's actions, like every front end.

use crate::theme;
use gpui_kit::{
    FontWeight, IntoElement, ParentElement, div, linear_color_stop, linear_gradient, prelude::*,
    px, rgb,
};
use ludrift_core::{Caller, Engine};
use serde_json::Value;

/// The Library page: the library column on the left, the selected game's details on the right
/// (the layout of the drawing in SPEC.md section 7). Until the library exists (milestone 1), the
/// details area shows what this Ludrift is built from.
pub fn library(engine: &Engine) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .gap_2()
        .child(library_column())
        .child(details(engine))
}

fn library_column() -> impl IntoElement {
    div()
        .w(px(theme::LIBRARY_WIDTH))
        .h_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_2xl()
        .bg(theme::island())
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(theme::control())
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child("Search games…"),
                )
                .child(pill("Filters"))
                .child(pill("View")),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("No games yet"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child("Your library appears here in milestone 1."),
                ),
        )
}

fn pill(label: &'static str) -> impl IntoElement {
    div()
        .px_3()
        .py_2()
        .rounded_lg()
        .bg(theme::control())
        .text_sm()
        .text_color(theme::text_dim())
        .child(label)
}

fn details(engine: &Engine) -> impl IntoElement + use<> {
    let modules = engine
        .call(Caller::Window, "modules.list", Value::Null)
        .unwrap_or_default();
    let action_count = engine
        .call(Caller::Window, "actions.list", Value::Null)
        .ok()
        .and_then(|v| v.as_array().map(Vec::len))
        .unwrap_or(0);

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .gap_4()
        .rounded_2xl()
        .overflow_hidden()
        .bg(theme::island())
        // the background: the game's art, blurred into the page (here a gradient stands in)
        .child(
            div()
                .w_full()
                .h(px(230.))
                .flex()
                .items_end()
                .p_6()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(rgb(0x2b4a5e), 0.),
                    linear_color_stop(theme::island(), 1.),
                ))
                .child(
                    div()
                        .text_3xl()
                        .font_weight(FontWeight::BOLD)
                        .child("LUDRIFT"),
                ),
        )
        // the Play bar
        .child(
            div()
                .mx_4()
                .flex()
                .items_center()
                .gap_3()
                .p_2()
                .rounded_xl()
                .bg(theme::card())
                .border_1()
                .border_color(theme::edge())
                .child(
                    div()
                        .px_5()
                        .py_2()
                        .rounded_lg()
                        .bg(theme::accent())
                        .text_color(theme::on_accent())
                        .font_weight(FontWeight::BOLD)
                        .child("Play"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child("Pick a game in the library to play it."),
                ),
        )
        // the bento
        .child(
            div()
                .flex_1()
                .flex()
                .gap_4()
                .px_4()
                .pb_4()
                .child(card("Built from these modules").children(module_rows(&modules)))
                .child(
                    card("Actions")
                        .child(
                            div()
                                .text_3xl()
                                .font_weight(FontWeight::BOLD)
                                .child(action_count.to_string()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme::text_dim())
                                .child("Everything Ludrift can do. The same list works in a terminal (ludrift actions) and for AI assistants (ludrift mcp)."),
                        ),
                ),
        )
}

fn card(title: &'static str) -> gpui_kit::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

fn module_rows(modules: &Value) -> Vec<gpui_kit::Div> {
    modules
        .as_array()
        .map(|list| {
            list.iter()
                .map(|m| {
                    let field =
                        |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().child(field("name")))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme::text_dim())
                                .child(field("summary")),
                        )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A page that comes later: its name and when.
pub fn later(title: &'static str, text: &'static str) -> impl IntoElement {
    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded_2xl()
        .bg(theme::island())
        .child(div().text_2xl().font_weight(FontWeight::BOLD).child(title))
        .child(div().text_sm().text_color(theme::text_dim()).child(text))
}
