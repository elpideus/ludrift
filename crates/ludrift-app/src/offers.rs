//! A price list: the cheapest offer large (and the cheapest official one, when a key shop is
//! cheaper), then every seller with its site's icon, cheapest first. Official stores carry a badge
//! and can be shown alone; a seller's edition, region and code are under its name (a click on the
//! code copies it). A row opens its offer in the browser; a right click offers that, its link and
//! its code. Used on a game's page and in the Store.

use crate::controls;
use crate::data;
use crate::fade;
use crate::help;
use crate::i18n::{t, tf};
use crate::menus;
use crate::remote;
use crate::theme;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::ContextMenu;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, FontWeight, IntoElement, ObjectFit, ParentElement,
    RenderOnce, SharedString, Styled, Window, div, prelude::*, px,
};
use ludrift_core::{Offer, Prices};

#[derive(IntoElement)]
pub struct Offers {
    /// Makes the list's ids and its remembered choices unique on the page.
    key: SharedString,
    prices: Prices,
    /// How many rows before "All n".
    max: usize,
}

impl Offers {
    pub fn new(key: impl Into<SharedString>, prices: &Prices, max: usize) -> Offers {
        Offers {
            key: key.into(),
            prices: prices.clone(),
            max,
        }
    }
}

impl RenderOnce for Offers {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = self.key.clone();
        let official_only = window.use_keyed_state(format!("{key}-official"), cx, |_, _| false);
        let all = window.use_keyed_state(format!("{key}-all"), cx, |_, _| false);
        let p = &self.prices;
        let officials = p.offers.iter().filter(|o| o.official).count();
        let only = *official_only.read(cx) && officials > 0;
        let shown: Vec<&Offer> = p.offers.iter().filter(|o| !only || o.official).collect();
        let count = shown.len();
        let take = if *all.read(cx) { count } else { self.max };

        let best_offer = shown.first().map(|o| best(o, &p.currency, cx));
        // a key shop is cheapest: the cheapest official store too
        let official_offer = shown
            .first()
            .filter(|o| !o.official)
            .and_then(|_| shown.iter().find(|o| o.official))
            .map(|o| official(o, &p.currency, cx));
        let rows: Vec<AnyElement> = shown
            .iter()
            .take(take)
            .enumerate()
            .map(|(i, o)| row(&key, i, o, &p.currency, cx))
            .collect();

        // All / Official, when there's a choice
        let pills = (officials > 0 && officials < p.offers.len()).then(|| {
            let pill = |id: &str, label: String, on: bool, to: bool| {
                let state = official_only.clone();
                div()
                    .id(SharedString::from(format!("{key}-{id}")))
                    .px_2()
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .border_color(if on { theme::accent() } else { theme::edge() })
                    .text_color(if on {
                        theme::accent()
                    } else {
                        theme::text_dim()
                    })
                    .hover(|s| s.bg(theme::hover()))
                    .child(label)
                    .on_click(move |_, _, cx| {
                        state.update(cx, |v, cx| {
                            *v = to;
                            cx.notify();
                        })
                    })
            };
            div()
                .flex()
                .gap_1p5()
                .child(pill(
                    "every",
                    tf("offers-every", &[("count", p.offers.len().into())]),
                    !only,
                    false,
                ))
                .child(pill(
                    "officials",
                    tf("offers-officials", &[("count", officials.into())]),
                    only,
                    true,
                ))
        });

        // when a key shop is among them: what that is, beside the choice
        let kinds = (officials < p.offers.len()).then(|| {
            let mut words = t("offers-kinds-tip").to_string();
            if p.source == "AllKeyShop" {
                words.push('\n');
                words.push_str(t("offers-kinds-aks-tip"));
            }
            crate::store::info("offers-kinds", words)
        });
        let choice = (pills.is_some() || kinds.is_some()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(pills)
                .when(officials == 0, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(theme::text_soft())
                            .child(t("offers-only-keys")),
                    )
                })
                .children(kinds)
        });

        let more = (count > self.max).then(|| {
            let state = all.clone();
            let open = *all.read(cx);
            div()
                .id(SharedString::from(format!("{key}-more")))
                .py_1()
                .text_xs()
                .text_color(theme::accent())
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(if open {
                    t("offers-fewer").to_string()
                } else {
                    tf("offers-all", &[("count", count.into())])
                })
                .on_click(move |_, _, cx| {
                    state.update(cx, |v, cx| {
                        *v = !*v;
                        cx.notify();
                    })
                })
        });

        let source = match p.source.as_str() {
            "AllKeyShop" => t("pages-prices-from").to_string(),
            other => tf("pages-official-stores", &[("source", other.into())]),
        };
        let page = p.page.clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(best_offer)
            .children(official_offer)
            .children(choice)
            .child(div().flex().flex_col().children(rows))
            .children(more)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pt_1()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .children(p.lowest_ever.map(|l| {
                        let line = div()
                            .id(SharedString::from(format!("{key}-lowest")))
                            .flex_1()
                            .child(tf(
                                "pages-lowest-ever",
                                &[("price", data::money(l, &p.currency).into())],
                            ));
                        help::hover(
                            line,
                            tf("offers-lowest-tip", &[("source", p.source.clone().into())]),
                        )
                    }))
                    .child({
                        let link = div()
                            .id(SharedString::from(format!("{key}-source")))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::text()))
                            .on_click({
                                let page = page.clone();
                                move |_, _, _| crate::pages::open(&page)
                            })
                            .child(source)
                            .child(Icon::new(IconName::ExternalLink).xsmall());
                        menus::context(link, move |menu, _, _| {
                            menus::link_items(menu, page.clone())
                        })
                    }),
            )
    }
}

/// A seller's icon: its site's own, or a plain mark until it's here.
fn icon(o: &Offer, size: f32, cx: &mut App) -> AnyElement {
    let path = o
        .site
        .as_deref()
        .or(Some(o.url.as_str()))
        .and_then(|s| remote::favicon(s, cx));
    let frame = div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.25))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    match path {
        Some(p) => frame
            .child(
                fade::picture("icon", Some(p))
                    .fit(ObjectFit::Contain)
                    .rounded(px(size * 0.25))
                    .plain(),
            )
            .into_any_element(),
        None => frame
            .bg(theme::control())
            .text_color(theme::text_dim())
            .text_xs()
            .font_weight(FontWeight::BOLD)
            .child(o.seller.chars().next().unwrap_or('?').to_string())
            .into_any_element(),
    }
}

/// What a seller's offer is: its edition, its region.
fn kind(o: &Offer) -> Option<String> {
    let parts: Vec<&str> = [o.edition.as_deref(), o.region.as_deref()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn discount(o: &Offer) -> Option<u32> {
    let r = o.regular.filter(|r| *r > o.price && *r > 0.0)?;
    let d = ((1.0 - o.price / r) * 100.0).round() as u32;
    (d > 0).then_some(d)
}

/// What can be done with an offer: open it (as a click does), copy its link and its code.
fn menu(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    o: &Offer,
) -> ContextMenu<gpui_kit::Stateful<gpui_kit::Div>> {
    let url = o.url.clone();
    let code = o.coupon.clone().filter(|c| !c.is_empty());
    menus::context(el, move |menu, _, _| {
        let menu = menus::link_items(menu, url.clone());
        match &code {
            Some(code) => menu.item(menus::copy_item(t("offers-copy-code"), code.clone())),
            None => menu,
        }
    })
}

/// The cheapest offer, large.
fn best(o: &Offer, currency: &str, cx: &mut App) -> AnyElement {
    let url = o.url.clone();
    let kind = match o.official {
        true => t("offers-cheapest-official"),
        false => t("offers-cheapest-key"),
    };
    let card = div()
        .id("offers-best")
        .flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(theme::control())
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(move |_, _, _| crate::pages::open(&url))
        .child(icon(o, 28., cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_xs().text_color(theme::text_soft()).child(kind))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            controls::line("seller", o.seller.clone())
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .when(o.official, |d| d.child(badge())),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::accent())
                        .child(data::money(o.price, currency)),
                )
                .children(discount(o).map(|d| {
                    div()
                        .text_xs()
                        .text_color(theme::text_soft())
                        .child(format!("−{d}%"))
                })),
        );
    menu(card, o).into_any_element()
}

/// The cheapest official store, under a cheaper key shop.
fn official(o: &Offer, currency: &str, cx: &mut App) -> AnyElement {
    let url = o.url.clone();
    let line = div()
        .id("offers-official")
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(theme::edge())
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(move |_, _, _| crate::pages::open(&url))
        .child(icon(o, 20., cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme::text_soft())
                        .child(t("offers-cheapest-official")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            controls::line("seller", o.seller.clone())
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(badge()),
                ),
        )
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(data::money(o.price, currency)),
        );
    menu(line, o).into_any_element()
}

fn badge() -> AnyElement {
    help::hover(
        div().id("official").flex_none().child(
            Icon::new(IconName::BadgeCheck)
                .size(px(13.))
                .text_color(theme::accent()),
        ),
        t("offers-official-tip"),
    )
    .into_any_element()
}

/// One seller: icon, name and what it sells; discount and price.
fn row(key: &str, i: usize, o: &Offer, currency: &str, cx: &mut App) -> AnyElement {
    let url = o.url.clone();
    let code = o.coupon.clone().filter(|c| !c.is_empty());
    let what = kind(o);
    let row = div()
        .id(ElementId::from(SharedString::from(format!(
            "{key}-offer-{i}"
        ))))
        .flex()
        .items_center()
        .gap_2p5()
        .mx(px(-8.))
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(move |_, _, _| crate::pages::open(&url))
        .child(icon(o, 20., cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            controls::line("seller", o.seller.clone())
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .when(o.official, |d| d.child(badge())),
                )
                .when(what.is_some() || code.is_some(), |d| {
                    // a code goes under what's sold where both don't fit: the region counts
                    d.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_1p5()
                            .gap_y_0p5()
                            .text_color(theme::text_soft())
                            .text_xs()
                            .children(what.map(|w| controls::line("kind", w)))
                            .children(code.map(|c| coupon(key, i, c))),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(i == 0, |d| d.text_color(theme::accent()))
                        .child(data::money(o.price, currency)),
                )
                .children(discount(o).map(|d| {
                    div()
                        .text_xs()
                        .text_color(theme::text_soft())
                        .child(format!("−{d}%"))
                })),
        );
    menu(row, o).into_any_element()
}

/// A code the price counts: a click copies it.
fn coupon(key: &str, i: usize, code: String) -> AnyElement {
    let copy = code.clone();
    let chip = div()
        .id(ElementId::from(SharedString::from(format!(
            "{key}-code-{i}"
        ))))
        .flex_none()
        .flex()
        .items_center()
        .gap_0p5()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(theme::edge())
        .cursor_pointer()
        .hover(|s| s.border_color(theme::accent()))
        .child(Icon::new(IconName::Copy).size(px(10.)))
        .child(code)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
        });
    help::hover(chip, t("offers-code-tip")).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discounts_round_and_need_a_higher_regular_price() {
        let o = |price, regular| Offer {
            seller: "S".into(),
            price,
            regular,
            ..Default::default()
        };
        assert_eq!(discount(&o(15.0, Some(60.0))), Some(75));
        assert_eq!(discount(&o(15.0, Some(15.0))), None);
        assert_eq!(discount(&o(15.0, None)), None);
    }

    #[test]
    fn what_is_sold_joins_edition_and_region() {
        let o = Offer {
            edition: Some("Deluxe".into()),
            region: Some("Steam Gift EU".into()),
            ..Default::default()
        };
        assert_eq!(kind(&o).as_deref(), Some("Deluxe · Steam Gift EU"));
        assert_eq!(kind(&Offer::default()), None);
    }
}
