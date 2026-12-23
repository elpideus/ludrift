//! How a game's page (the library's and the Store's) lays its cards out at the window's width.
//!
//! - Narrow: one column. The media, then the facts (the right column's cards), then the rest.
//! - Most windows: the cards, and the facts in a column on the right.
//! - Very wide (an ultrawide screen): the media across the top, two columns of cards under it, and
//!   the facts on the right. Lines of text stay short enough to read.
//!
//! The page stops growing at [`WIDEST`], in the middle of the window.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, div, px};

/// Between columns and cards.
pub const GAP: f32 = 16.;
/// The room beside the rail in a window `viewport` wide: less the window's edges and the gap after
/// the rail.
pub fn beside_rail(viewport: f32) -> f32 {
    viewport - crate::theme::RAIL_WIDTH - 3. * 8.
}

/// The widest the cards get, all columns together.
pub const WIDEST: f32 = 3200.;
/// Narrower than this, one column.
const ONE_UNDER: f32 = 820.;
/// From this wide, the media goes across and two columns of cards go under it.
const THREE_FROM: f32 = 1900.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    One,
    Two,
    Three,
}

/// The widths of a page's parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub shape: Shape,
    /// All the cards together.
    pub body: f32,
    /// The media: across every column but the facts'.
    pub lead: f32,
    /// The cards' column (in [`Shape::Three`], the left of the two).
    pub first: f32,
    /// The second column of cards ([`Shape::Three`]); else the same as `first`.
    pub second: f32,
    /// The facts' column ([`Shape::One`]: the page's width).
    pub side: f32,
}

/// The columns for a page `area` wide (the page's own width, its margins included).
pub fn columns(area: f32) -> Columns {
    let body = (area - 2. * GAP).clamp(0., WIDEST);
    if body < ONE_UNDER {
        return Columns {
            shape: Shape::One,
            body,
            lead: body,
            first: body,
            second: body,
            side: body,
        };
    }
    let side = if body >= 1700. { 340. } else { 300. };
    let left = body - side - GAP;
    if body < THREE_FROM {
        return Columns {
            shape: Shape::Two,
            body,
            lead: left,
            first: left,
            second: left,
            side,
        };
    }
    let half = ((left - GAP) / 2.).floor();
    Columns {
        shape: Shape::Three,
        body,
        lead: left,
        first: half,
        second: half,
        side,
    }
}

/// How tall the background picture at the top of a page `width` wide is: a little taller on
/// wide windows, where the art would show only a thin strip.
pub fn hero_height(width: f32) -> f32 {
    (width / 7.).clamp(240., 380.)
}

/// The least a game's page keeps beside the library's list of games.
const GAME_LEAST: f32 = 420.;

/// How wide the library's list of games is when it and a game's page share `page`: its `share` of
/// it (chosen by dragging its edge), so both grow and shrink with the window. The game's page keeps
/// 420, and the list its narrowest.
pub fn list_width(share: f32, page: f32) -> f32 {
    let least = crate::theme::LIBRARY_MIN;
    (share * page).clamp(least, (page - 8. - GAME_LEAST).max(least))
}

/// The share of `page` a list dragged to `width` has: what [`list_width`] gives back at this size.
pub fn list_share(width: f32, page: f32) -> f32 {
    let page = page.max(1.);
    list_width(width / page, page) / page
}

/// Where a card goes when there are two columns of cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The left one: the game itself (its description, requirements, prices over time).
    First,
    /// The right one: what others say and show (videos, reviews, news).
    Second,
}

/// The cards in their columns: `lead` (the media) first, `cards` in their order, `side` (the
/// facts) on the right.
pub fn arrange(
    c: &Columns,
    lead: Option<AnyElement>,
    cards: Vec<(Place, AnyElement)>,
    side: Vec<AnyElement>,
) -> gpui_kit::Div {
    let column = |w: Option<f32>| {
        let d = div().flex().flex_col().gap(px(GAP));
        match w {
            Some(w) => d.w(px(w)).flex_none(),
            None => d.flex_1().min_w_0(),
        }
    };
    let body = div()
        .w(px(c.body))
        .mx_auto()
        .flex()
        .items_start()
        .gap(px(GAP));
    match c.shape {
        Shape::One => body.child(
            column(None)
                .children(lead)
                .children(side)
                .children(cards.into_iter().map(|(_, card)| card)),
        ),
        Shape::Two => body
            .child(
                column(None)
                    .children(lead)
                    .children(cards.into_iter().map(|(_, card)| card)),
            )
            .child(column(Some(c.side)).children(side)),
        Shape::Three => {
            let (first, second): (Vec<_>, Vec<_>) =
                cards.into_iter().partition(|(p, _)| *p == Place::First);
            // a column only with cards in it: one alone takes the whole width
            let columns = [first, second]
                .into_iter()
                .filter(|cards| !cards.is_empty())
                .map(|cards| column(None).children(cards.into_iter().map(|(_, c)| c)));
            body.child(
                column(None)
                    .children(lead)
                    .child(div().flex().items_start().gap(px(GAP)).children(columns)),
            )
            .child(column(Some(c.side)).children(side))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_takes_the_columns_its_width_allows() {
        // a small window: one column
        assert_eq!(columns(700.).shape, Shape::One);
        // most windows: the cards and the facts
        let c = columns(1400.);
        assert_eq!(c.shape, Shape::Two);
        assert_eq!(c.side, 300.);
        assert_eq!(c.lead + c.side + GAP, c.body);
        // an ultrawide screen: two columns of cards beside the facts
        let c = columns(3100.);
        assert_eq!(c.shape, Shape::Three);
        assert_eq!(c.side, 340.);
        assert!(c.first + c.second + GAP <= c.lead);
        // and no wider than the widest
        assert_eq!(columns(6000.).body, WIDEST);
    }

    #[test]
    fn the_banner_grows_a_little_with_the_window() {
        assert_eq!(hero_height(900.), 240.);
        assert!(hero_height(2000.) > 240.);
        assert_eq!(hero_height(5000.), 380.);
    }

    #[test]
    fn the_list_keeps_its_share_of_the_window() {
        use crate::theme::{LIBRARY_MIN, LIBRARY_SHARE, covers_per_row};
        // five covers to a row in a big window, three in the one Ludrift opens with
        let covers = |page: f32| covers_per_row(list_width(LIBRARY_SHARE, page) - 28.);
        assert_eq!(covers(2105.), 5);
        assert_eq!(covers(crate::WINDOW_SIZE.0 - 100.), 3);
        assert_eq!(covers(3340.), 8);
        // dragged at one size, it has the same share at another
        let share = list_share(600., 1200.);
        assert_eq!(list_width(share, 1200.), 600.);
        assert_eq!(list_width(share, 2400.), 1200.);
        // a narrow window: the game's page keeps its room, the list its narrowest
        assert_eq!(list_width(0.5, 700.), 272.);
        assert_eq!(list_width(LIBRARY_SHARE, 700.), LIBRARY_MIN);
        assert_eq!(list_width(0.5, 400.), LIBRARY_MIN);
        // dragged past what fits: the most that does
        assert_eq!(list_width(list_share(5000., 1220.), 1220.), 792.);
    }

    #[test]
    fn a_rows_covers_fill_it() {
        use crate::theme::{cover_gap, cover_width, covers_per_row};
        for room in [212., 289., 400., 519., 840., 2100.] {
            let n = covers_per_row(room);
            let w = cover_width(room, n);
            let used = w * n as f32 + cover_gap() * (n - 1) as f32;
            assert!(used <= room && room - used < n as f32, "{room}: {n} of {w}");
            assert!((75. ..125.).contains(&w), "{room}: {n} of {w}");
        }
    }
}
