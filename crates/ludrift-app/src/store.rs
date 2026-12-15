//! The Store page: what any game costs in every store (`prices compare`). No store pages inside
//! Ludrift (SPEC §15): a row opens that offer in the browser.

use crate::data;
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, IntoElement, ParentElement, Render, Subscription,
    Window, div, prelude::*, px,
};
use ludrift_core::{Engine, Prices};
use serde_json::json;
use std::sync::Arc;

/// How many sellers the page lists; the source's page has the rest.
const MAX_OFFERS: usize = 30;

pub struct StorePage {
    engine: Arc<Engine>,
    search: Entity<InputState>,
    /// The name searched last.
    asked: Option<String>,
    /// Its answer; `None`: still asking.
    answer: Option<Result<Prices, String>>,
    _subscription: Subscription,
}

impl StorePage {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> StorePage {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("store-search-hint")));
        let subscription = cx.subscribe_in(&search, window, |this, state, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let name = state.read(cx).value().trim().to_string();
                this.compare(name, cx);
            }
        });
        StorePage {
            engine,
            search,
            asked: None,
            answer: None,
            _subscription: subscription,
        }
    }

    /// Puts a name in the search box and compares its prices.
    pub fn show(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |s, cx| s.set_value(name.clone(), window, cx));
        self.compare(name, cx);
    }

    /// Compares prices for a game, by name (a library game's name works too).
    pub fn compare(&mut self, name: String, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        self.asked = Some(name.clone());
        self.answer = None;
        data::call(
            &self.engine,
            "prices.compare",
            json!({ "game": name }),
            cx,
            move |this: &mut StorePage, result: Result<Prices, String>, cx| {
                // only the latest search counts
                if this.asked.as_deref() == Some(name.as_str()) {
                    this.answer = Some(result);
                    cx.notify();
                }
            },
        );
        cx.notify();
    }

    fn result(&self) -> AnyElement {
        let Some(asked) = &self.asked else {
            return message(t("store-compare"), t("store-compare-text"));
        };
        match &self.answer {
            None => message(t("store-looking"), ""),
            // the engine's words, as they come
            Some(Err(e)) => message(t("store-unread"), e),
            Some(Ok(p)) if p.offers.is_empty() => message(
                t("store-no-offers"),
                &tf("store-no-offers-text", &[("game", asked.as_str().into())]),
            ),
            Some(Ok(p)) => {
                let cheapest = &p.offers[0];
                let summary = tf(
                    "store-summary",
                    &[
                        ("count", p.offers.len().into()),
                        ("price", data::money(cheapest.price, &p.currency).into()),
                        ("seller", cheapest.seller.as_str().into()),
                    ],
                );
                div()
                    .id("store-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div().px_4().pb_4().child(
                            div()
                                .max_w(px(560.))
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
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_lg()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(p.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme::text_dim())
                                                .child(summary),
                                        ),
                                )
                                .child(crate::pages::offers(p, MAX_OFFERS)),
                        ),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for StorePage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .rounded_2xl()
            .overflow_hidden()
            .bg(theme::island())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_4()
                    .pt_4()
                    .pb_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("store-title")),
                    )
                    .child(
                        div().w(px(360.)).child(
                            Input::new(&self.search)
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    ),
            )
            .child(self.result())
    }
}

fn message(title: &str, text: &str) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .p_4()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(theme::text_dim())
                .child(text.to_string()),
        )
        .into_any_element()
}
