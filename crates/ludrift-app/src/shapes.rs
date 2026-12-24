//! The shapes of a game page's cards while they load: each has its card's title and stands about as
//! tall, so the page keeps still as they fill in.

use crate::fade::{bone, lines, swap};
use crate::game_cards;
use crate::i18n::t;
use crate::pages;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::{AnyElement, ElementId, IntoElement, div, prelude::*, px, relative};

/// A card that loads: its shape while `loading`, then the card fading in over it. `None`: there is
/// no such card.
pub fn arriving(
    id: impl Into<ElementId>,
    loading: bool,
    card: Option<AnyElement>,
    shape: impl FnOnce() -> AnyElement + 'static,
) -> Option<AnyElement> {
    if loading {
        return Some(swap(id, None, shape).into_any_element());
    }
    card.map(|c| swap(id, Some(c), shape).into_any_element())
}

/// A small picture with two lines beside it.
fn row(wide: f32, high: f32) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(bone().w(px(wide)).h(px(high)).flex_none())
        .child(lines(&[0.8, 0.45]))
        .into_any_element()
}

/// The library's games: covers in rows of `per_row`, `width` wide.
pub fn covers(per_row: usize, width: f32) -> AnyElement {
    div()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap_4()
        .children((0..6).map(|_| {
            div()
                .flex()
                .gap(px(crate::theme::cover_gap()))
                .children((0..per_row).map(|_| {
                    bone()
                        .w(px(width))
                        .h(px(width * 1.5))
                        .flex_none()
                        .rounded_lg()
                }))
        }))
        .into_any_element()
}

/// The library's games, one to a line.
pub fn games() -> AnyElement {
    div()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap_3()
        .px_2()
        .children((0..14).map(|_| row(32., 32.)))
        .into_any_element()
}

/// A whole game page: its banner, its bar, its first cards.
pub fn page(wide: f32) -> AnyElement {
    let c = crate::layout::columns(wide);
    div()
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            bone()
                .w_full()
                .h(px(crate::layout::hero_height(wide)))
                .rounded_none(),
        )
        .child(div().px_4().child(bone().w_full().h(px(50.)).rounded_xl()))
        .child(div().px_4().child(crate::layout::arrange(
            &c,
            Some(media(c.lead)),
            vec![(crate::layout::Place::First, about())],
            vec![verdict(), prices()],
        )))
        .into_any_element()
}

pub fn about() -> AnyElement {
    pages::card(t("pages-about"))
        .child(lines(&[1., 0.94, 0.98, 0.9, 0.96, 0.55]))
        .into_any_element()
}

pub fn requirements() -> AnyElement {
    let side = || {
        div()
            .flex_1()
            .min_w_0()
            .child(lines(&[0.3, 0.8, 0.9, 0.7, 0.85]))
    };
    pages::card(t("pages-requirements"))
        .child(div().flex().gap_4().child(side()).child(side()))
        .into_any_element()
}

/// The media in a card `width` wide: the shown one, and thumbnails beside or under it.
pub fn media(width: f32) -> AnyElement {
    let room = width - 34.;
    let body = match pages::mosaic(room, 12) {
        Some((high, columns)) => {
            let wide = high * 16. / 9.;
            let tile = ((high - 8.) / 2.).floor();
            let column = || {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(bone().w_full().h(px(tile)))
                    .child(bone().w_full().h(px(tile)))
            };
            div()
                .flex()
                .gap_2()
                .overflow_hidden()
                .child(bone().w(px(wide)).h(px(high)).flex_none().rounded_lg())
                .children((0..columns).map(|_| column()))
        }
        None => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(bone().w_full().aspect_ratio(16. / 9.).rounded_lg())
            .child(
                div()
                    .flex()
                    .gap_2()
                    .overflow_hidden()
                    .children((0..6).map(|_| bone().w(px(112.)).h(px(63.)).flex_none())),
            ),
    };
    pages::card(t("pages-media")).child(body).into_any_element()
}

pub fn videos(width: f32) -> AnyElement {
    let room = width - 32. - 14.;
    let per_row = ((room + 12.) / (240. + 12.)).floor().max(1.);
    let tile = ((room - 12. * (per_row - 1.)) / per_row).floor();
    game_cards::card(t("store-game-videos"), Lucide::MonitorPlay)
        .child(
            div()
                .flex()
                .gap_1p5()
                .children([84., 96., 80.].map(|w: f32| bone().w(px(w)).h(px(26.)).rounded_full())),
        )
        .child(
            div()
                .flex()
                .gap_3()
                .children((0..per_row as usize).map(|_| {
                    div()
                        .w(px(tile))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(bone().w_full().h(px(tile * 9. / 16.)).rounded_lg())
                        .child(lines(&[0.9, 0.5]))
                })),
        )
        .into_any_element()
}

pub fn news(width: f32) -> AnyElement {
    let columns = (((width + 12.) / (220. + 12.)).floor() as usize).clamp(1, 3);
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(t("pages-news")),
        )
        .child(div().flex().gap_3().children((0..columns).map(|_| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .pb_3()
                .rounded_xl()
                .bg(crate::theme::card())
                .border_1()
                .border_color(crate::theme::edge())
                .child(bone().w_full().aspect_ratio(16. / 9.).rounded_t_xl())
                .child(div().px_3p5().child(lines(&[0.4, 0.95, 0.8, 0.6])))
        })))
        .into_any_element()
}

pub fn reviews() -> AnyElement {
    pages::card(t("pages-reviews"))
        .child(
            div()
                .flex()
                .gap_2()
                .child(bone().w(px(190.)).h(px(28.)).rounded_lg())
                .child(bone().w(px(150.)).h(px(28.)).rounded_lg()),
        )
        .children((0..3).map(|_| {
            div()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(crate::theme::edge())
                .child(lines(&[0.25, 1., 0.95, 0.7]))
        }))
        .into_any_element()
}

pub fn scores() -> AnyElement {
    game_cards::scores_card()
        .child(score_rows())
        .into_any_element()
}

/// The sources' scores, without their card.
pub fn score_rows() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .children((0..3).map(|_| row(60., 34.)))
        .into_any_element()
}

pub fn players() -> AnyElement {
    game_cards::card(t("store-game-players"), Lucide::UsersRound)
        .child(bone().w(px(120.)).h(px(24.)))
        .child(lines(&[0.6]))
        .child(bone().w_full().h(px(120.)))
        .into_any_element()
}

/// One seller's line.
fn price_row() -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(bone().size(px(18.)).flex_none())
        .child(bone().h(px(11.)).w(relative(0.5)).rounded_sm())
        .child(div().flex_1())
        .child(bone().h(px(11.)).w(px(46.)).rounded_sm())
}

pub fn prices() -> AnyElement {
    pages::card(t("pages-prices"))
        .children((0..4).map(|_| price_row()))
        .into_any_element()
}

/// A price list on its own (the Store's): the cheapest large, then the others.
pub fn offers() -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(bone().w_full().h(px(54.)).rounded_lg())
        .children((0..4).map(|_| price_row().py(px(3.))))
        .into_any_element()
}

pub fn dlc() -> AnyElement {
    game_cards::card(t("game-cards-dlc"), Lucide::Puzzle)
        .children((0..3).map(|_| row(72., 34.)))
        .into_any_element()
}

pub fn verdict() -> AnyElement {
    pages::card(t("pages-will-it-run"))
        .child(bone().w_full().h(px(38.)).rounded_lg())
        .children((0..4).map(|_| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(bone().size(px(16.)).flex_none().rounded_full())
                .child(bone().h(px(11.)).w(px(84.)).flex_none().rounded_sm())
                .child(bone().h(px(11.)).w(relative(0.4)).rounded_sm())
        }))
        .into_any_element()
}

/// The price over time (the Store).
pub fn history() -> AnyElement {
    game_cards::card(t("store-game-history"), Lucide::ChartLine)
        .child(bone().w_full().h(px(160.)))
        .into_any_element()
}
