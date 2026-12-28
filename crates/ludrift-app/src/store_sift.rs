//! The order a list of the Store's games is in and what's left out of it (a whole row, a category,
//! a search), with the buttons that change it and the chips that say so. Only the games the list
//! has are sorted and narrowed, not Steam's whole store.

use crate::controls::{self, menu_choice};
use crate::data;
use crate::finding::Name;
use crate::i18n::{t, tf};
use crate::sift::{self, InUse, Way};
use crate::store::StorePage;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    Anchor, AnyElement, IntoElement, ParentElement, SharedString, Styled, WeakEntity, div,
};
use ludrift_core::StoreItem;
use std::cmp::Ordering;

/// The price limits where ten, twenty and forty are round sums people think in.
const ROUND_LIMITS: [&str; 7] = ["EUR", "USD", "GBP", "CHF", "CAD", "AUD", "NZD"];

/// What a list is sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// As Steam gives it.
    #[default]
    Given,
    Name,
    Price,
    Discount,
    Released,
}

impl Order {
    /// The way it goes first: names A to Z and the cheapest first, the largest discount and the
    /// newest first.
    fn first_way(self) -> Way {
        match self {
            Order::Discount | Order::Released => Way::Down,
            _ => Way::Up,
        }
    }

    /// Its name. A search's own order is by how well a game matches.
    fn words(self, search: bool) -> &'static str {
        match self {
            Order::Given if search => t("store-order-relevance"),
            Order::Given => t("store-order-featured"),
            Order::Name => t("store-order-name"),
            Order::Price => t("store-order-price"),
            Order::Discount => t("store-order-discount"),
            Order::Released => t("store-order-released"),
        }
    }
}

/// How a list is shown: its order, and what's left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sift {
    pub order: Order,
    pub way: Way,
    pub hide_owned: bool,
    pub on_sale: bool,
    pub free: bool,
    /// Only games with a version for Linux.
    pub linux: bool,
    /// The highest price shown, in the prices' currency.
    pub at_most: Option<u32>,
}

impl Sift {
    /// Sorts by `order`, the way it goes first.
    pub fn by(&mut self, order: Order) {
        self.order = order;
        self.way = order.first_way();
    }

    /// Whether games can be missing from the list.
    pub fn narrows(&self) -> bool {
        self.hide_owned || self.on_sale || self.free || self.linux || self.at_most.is_some()
    }

    /// Shows every game again, in the same order.
    pub fn clear(&mut self) {
        *self = Sift {
            order: self.order,
            way: self.way,
            ..Sift::default()
        };
    }

    /// The games of `items` that stay, in order. `owned`: whether the library has one.
    pub fn apply(&self, items: &[StoreItem], owned: impl Fn(&StoreItem) -> bool) -> Vec<StoreItem> {
        let mut list: Vec<StoreItem> = items
            .iter()
            .filter(|i| !(self.hide_owned && owned(i)))
            .filter(|i| !self.on_sale || i.discount > 0)
            .filter(|i| !self.free || i.free)
            .filter(|i| !self.linux || i.linux)
            .filter(|i| {
                self.at_most
                    .is_none_or(|most| price(i).is_some_and(|p| p <= f64::from(most)))
            })
            .cloned()
            .collect();
        // games that compare the same keep Steam's order
        match self.order {
            Order::Given => list,
            Order::Name => {
                let mut named: Vec<(String, StoreItem)> = (list.into_iter())
                    .map(|i| (Name::of(&i.name).order, i))
                    .collect();
                named.sort_by(|a, b| self.way.apply(a.0.cmp(&b.0)));
                named.into_iter().map(|(_, i)| i).collect()
            }
            _ => {
                list.sort_by(|a, b| self.compare(a, b));
                list
            }
        }
    }

    fn compare(&self, a: &StoreItem, b: &StoreItem) -> Ordering {
        match self.order {
            Order::Given | Order::Name => Ordering::Equal,
            Order::Price => known_first(price(a), price(b), |a, b| self.way.apply(a.total_cmp(&b))),
            Order::Discount => self.way.apply(a.discount.cmp(&b.discount)),
            Order::Released => {
                known_first(a.released, b.released, |a, b| self.way.apply(a.cmp(&b)))
            }
        }
    }
}

/// What a game costs to sort and limit by; none: not known (not sold yet).
fn price(i: &StoreItem) -> Option<f64> {
    if i.free { Some(0.) } else { i.price }
}

/// Compares what both have; a game without it comes last, whichever way the list goes.
fn known_first<T>(a: Option<T>, b: Option<T>, compare: impl Fn(T, T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => compare(a, b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// What a list has to sort and narrow by: what none of its games has isn't offered.
pub struct Has {
    owned: bool,
    sale: bool,
    free: bool,
    linux: bool,
    released: bool,
    /// The prices' currency, when a game has a price.
    currency: Option<String>,
    /// The price limits to choose from.
    limits: Vec<u32>,
}

impl Has {
    pub fn of(items: &[StoreItem], owned: impl Fn(&StoreItem) -> bool) -> Has {
        let currency = items.iter().find_map(|i| i.price.and(i.currency.clone()));
        Has {
            owned: items.iter().any(owned),
            sale: items.iter().any(|i| i.discount > 0),
            // all free: nothing to leave out
            free: items.iter().any(|i| i.free) && !items.iter().all(|i| i.free),
            linux: items.iter().any(|i| i.linux) && !items.iter().all(|i| i.linux),
            released: items.iter().any(|i| i.released.is_some()),
            limits: currency
                .as_deref()
                .map_or_else(Vec::new, |c| limits(items, c)),
            currency,
        }
    }

    pub fn currency(&self) -> &str {
        self.currency.as_deref().unwrap_or_default()
    }

    /// Whether there's anything to leave out.
    fn filters(&self, sift: &Sift) -> bool {
        self.owned
            || self.sale
            || self.free
            || self.linux
            || !self.limits.is_empty()
            || sift.narrows()
    }
}

/// Three price limits in `currency`: round sums, else ones around the middle of the list's prices.
fn limits(items: &[StoreItem], currency: &str) -> Vec<u32> {
    if ROUND_LIMITS.contains(&currency) {
        return vec![10, 20, 40];
    }
    let mut prices: Vec<f64> = items.iter().filter_map(|i| i.price).collect();
    prices.sort_by(f64::total_cmp);
    let Some(middle) = prices.get(prices.len() / 2) else {
        return Vec::new();
    };
    let mut limits: Vec<u32> = [middle / 2., *middle, middle * 2.].map(round).to_vec();
    limits.dedup();
    limits
}

/// The nearest sum that starts with 1, 2 or 5.
fn round(x: f64) -> u32 {
    let ten = 10f64.powf(x.max(1.).log10().floor());
    let first = match x / ten {
        f if f < 1.5 => 1.,
        f if f < 3.5 => 2.,
        f if f < 7.5 => 5.,
        _ => 10.,
    };
    (first * ten) as u32
}

/// "Up to €10".
fn limit_words(limit: u32, currency: &str) -> SharedString {
    let sum = data::money(f64::from(limit), currency).replace(".00", "");
    tf("store-filter-up-to", &[("price", sum.into())]).into()
}

/// The filters in use, as chips; none: nothing.
pub fn chips(
    page: &WeakEntity<StorePage>,
    key: &str,
    sift: Sift,
    currency: &str,
) -> Option<AnyElement> {
    let chip = |words: SharedString, take: fn(&mut Sift)| {
        let (page, key) = (page.clone(), key.to_string());
        InUse::new(words, move |_, cx| {
            page.update(cx, |p, cx| p.sift(&key, take, cx)).ok();
        })
    };
    let mut in_use = Vec::new();
    if sift.hide_owned {
        in_use.push(chip(t("store-filter-not-owned").into(), |s| {
            s.hide_owned = false
        }));
    }
    if sift.on_sale {
        in_use.push(chip(t("store-filter-sale").into(), |s| s.on_sale = false));
    }
    if sift.free {
        in_use.push(chip(t("store-filter-free").into(), |s| s.free = false));
    }
    if sift.linux {
        in_use.push(chip(t("pages-native-linux").into(), |s| s.linux = false));
    }
    if let Some(limit) = sift.at_most {
        in_use.push(chip(limit_words(limit, currency), |s| s.at_most = None));
    }
    let (page, key) = (page.clone(), key.to_string());
    sift::bar("store-sift", in_use, move |_, cx| {
        page.update(cx, |p, cx| p.sift(&key, Sift::clear, cx)).ok();
    })
}

/// "Filter" and "Sort", at the end of a list's title.
pub fn buttons(
    page: &WeakEntity<StorePage>,
    key: &str,
    sift: Sift,
    has: Has,
    search: bool,
) -> AnyElement {
    // a menu item that changes the list's sift
    let choice = {
        let (page, key) = (page.clone(), key.to_string());
        move |words: SharedString, on: bool, change: Box<dyn Fn(&mut Sift)>| {
            let (page, key) = (page.clone(), key.clone());
            menu_choice(words, on).on_click(move |_, _, cx| {
                page.update(cx, |p, cx| p.sift(&key, |s| change(s), cx))
                    .ok();
            })
        }
    };
    let filter = has.filters(&sift).then(|| {
        let choice = choice.clone();
        let limits = has.limits.clone();
        let (owned, sale, free, linux) = (has.owned, has.sale, has.free, has.linux);
        let currency = has.currency().to_string();
        controls::button("store-filter")
            .ghost()
            .small()
            .icon(Icon::new(Lucide::Funnel))
            .label(t("store-filter"))
            .dropdown_caret(true)
            .tooltip(t("store-filter-tip"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
                let mut menu = menu;
                if owned || sift.hide_owned {
                    menu = menu.item(choice(
                        t("store-filter-hide-owned").into(),
                        sift.hide_owned,
                        Box::new(|s| s.hide_owned = !s.hide_owned),
                    ));
                }
                if sale || sift.on_sale {
                    menu = menu.item(choice(
                        t("store-filter-sale").into(),
                        sift.on_sale,
                        Box::new(|s| s.on_sale = !s.on_sale),
                    ));
                }
                if free || sift.free {
                    menu = menu.item(choice(
                        t("store-filter-free").into(),
                        sift.free,
                        Box::new(|s| s.free = !s.free),
                    ));
                }
                if linux || sift.linux {
                    menu = menu.item(choice(
                        t("pages-native-linux").into(),
                        sift.linux,
                        Box::new(|s| s.linux = !s.linux),
                    ));
                }
                if limits.is_empty() {
                    return menu;
                }
                menu = menu
                    .item(PopupMenuItem::separator())
                    .item(PopupMenuItem::label(t("store-filter-price")))
                    .item(choice(
                        t("store-filter-any-price").into(),
                        sift.at_most.is_none(),
                        Box::new(|s| s.at_most = None),
                    ));
                for &limit in &limits {
                    menu = menu.item(choice(
                        limit_words(limit, &currency),
                        sift.at_most == Some(limit),
                        Box::new(move |s| s.at_most = Some(limit)),
                    ));
                }
                menu
            })
    });
    let ways_page = (page.clone(), key.to_string());
    let sort = controls::button("store-sort")
        .ghost()
        .small()
        .icon(match sift.order {
            Order::Given => Icon::new(IconName::ChevronsUpDown),
            _ => sift.way.icon(),
        })
        .label(tf(
            "store-sort",
            &[("order", sift.order.words(search).into())],
        ))
        .dropdown_caret(true)
        .tooltip(t("store-sort-tip"))
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
            let mut orders = vec![Order::Given, Order::Name];
            if has.currency.is_some() {
                orders.push(Order::Price);
            }
            if has.sale {
                orders.push(Order::Discount);
            }
            if has.released {
                orders.push(Order::Released);
            }
            let mut menu = menu;
            for order in orders {
                menu = menu.item(choice(
                    order.words(search).into(),
                    sift.order == order,
                    Box::new(move |s| s.by(order)),
                ));
            }
            // Steam's order has one way only
            if sift.order == Order::Given {
                return menu;
            }
            let (page, key) = ways_page.clone();
            let [up, down] = sift::ways(sift.way, move |way, _, cx| {
                page.update(cx, |p, cx| p.sift(&key, |s| s.way = way, cx))
                    .ok();
            });
            menu.item(PopupMenuItem::separator()).item(up).item(down)
        });
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .children(filter)
        .child(sort)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, price: Option<f64>, discount: u8, released: Option<i64>) -> StoreItem {
        StoreItem {
            name: name.into(),
            app_id: name.into(),
            price,
            discount,
            released,
            currency: price.map(|_| "EUR".into()),
            ..Default::default()
        }
    }

    fn games() -> Vec<StoreItem> {
        let free = StoreItem {
            free: true,
            ..game("delta", None, 0, Some(20))
        };
        vec![
            game("Charlie", Some(40.), 0, Some(30)),
            game("alpha", Some(9.99), 50, Some(10)),
            // coming: no price, no date
            game("Bravo", None, 0, None),
            free,
        ]
    }

    fn names(sift: Sift, owned: &str) -> Vec<String> {
        let list = sift.apply(&games(), |i| i.name == owned);
        list.into_iter().map(|i| i.name).collect()
    }

    fn by(order: Order, way: Way) -> Sift {
        let mut sift = Sift::default();
        sift.by(order);
        sift.way = way;
        sift
    }

    #[test]
    fn steams_order_is_kept_until_another_is_chosen() {
        assert_eq!(
            names(Sift::default(), ""),
            ["Charlie", "alpha", "Bravo", "delta"]
        );
        assert_eq!(
            names(by(Order::Name, Way::Up), ""),
            ["alpha", "Bravo", "Charlie", "delta"]
        );
        // what isn't known comes last both ways; free is the cheapest
        assert_eq!(
            names(by(Order::Price, Way::Up), ""),
            ["delta", "alpha", "Charlie", "Bravo"]
        );
        assert_eq!(
            names(by(Order::Price, Way::Down), ""),
            ["Charlie", "alpha", "delta", "Bravo"]
        );
        assert_eq!(
            names(by(Order::Released, Way::Down), ""),
            ["Charlie", "delta", "alpha", "Bravo"]
        );
        // equal ones keep Steam's order
        assert_eq!(
            names(by(Order::Discount, Way::Down), ""),
            ["alpha", "Charlie", "Bravo", "delta"]
        );
    }

    #[test]
    fn names_go_as_in_the_library() {
        let list = ["The Witcher 3", "Zoo", "Élan", "Doom 10", "Doom 2", "Fez"];
        let list = list.map(|n| game(n, None, 0, None));
        let names = |way| -> Vec<String> {
            let sorted = by(Order::Name, way).apply(&list, |_| false);
            sorted.into_iter().map(|i| i.name).collect()
        };
        let up = ["Doom 2", "Doom 10", "Élan", "Fez", "The Witcher 3", "Zoo"];
        assert_eq!(names(Way::Up), up);
        assert!(names(Way::Down).iter().rev().eq(up.iter()));
    }

    #[test]
    fn filters_leave_games_out_and_clear_keeps_the_order() {
        let mut sift = by(Order::Name, Way::Up);
        sift.hide_owned = true;
        assert_eq!(names(sift, "alpha"), ["Bravo", "Charlie", "delta"]);
        sift.at_most = Some(10);
        // an unknown price is over no limit
        assert_eq!(names(sift, "alpha"), ["delta"]);
        sift.hide_owned = false;
        sift.on_sale = true;
        assert_eq!(names(sift, ""), ["alpha"]);
        assert!(sift.narrows());
        sift.clear();
        assert!(!sift.narrows());
        assert_eq!(sift.order, Order::Name);
        let free = Sift {
            free: true,
            ..Sift::default()
        };
        assert_eq!(names(free, ""), ["delta"]);
        // a Linux version, not a good word from Proton or the Steam Deck
        let mut list = games();
        list[1].linux = true;
        list[2].deck = Some("Verified".into());
        let linux = Sift {
            linux: true,
            ..Sift::default()
        };
        assert!(linux.narrows());
        let left = linux.apply(&list, |_| false);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "alpha");
        assert!(Has::of(&list, |_| false).linux && !Has::of(&left, |_| false).linux);
    }

    #[test]
    fn price_limits_fit_the_money() {
        assert_eq!(limits(&games(), "EUR"), [10, 20, 40]);
        let yen = [1980., 2980., 7980.].map(|p| game("x", Some(p), 0, None));
        assert_eq!(limits(&yen, "JPY"), [1000, 2000, 5000]);
        assert!(limits(&[], "JPY").is_empty());
    }

    #[test]
    fn only_what_a_list_has_is_offered() {
        let has = Has::of(&games(), |_| false);
        assert!(has.sale && has.free && has.released && !has.owned);
        assert_eq!(has.currency(), "EUR");
        let free = StoreItem {
            free: true,
            ..game("x", None, 0, None)
        };
        let has = Has::of(&[free], |_| false);
        assert!(!has.free && !has.sale && !has.released && has.currency.is_none());
        assert!(!has.filters(&Sift::default()));
    }
}
