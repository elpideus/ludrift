//! A Store game's page, drawn as a library game's page is (its banner, media, description,
//! requirements, reviews, news, "Will it run here?"), with what helps decide on buying it in place
//! of what playing it needs: what it costs and has cost, every store's price, how many play it,
//! what players and critics think, and videos about it.

use crate::data::{self, Library};
use crate::i18n::{t, tf};
use crate::pages;
use crate::shell::Shell;
use crate::store::StorePage;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement, Rgba, SharedString,
    WeakEntity, Window, div, prelude::*, px,
};
use ludrift_core::{GameDetails, PriceHistory, StoreItem};

/// The page of the Store's game `item` (its stand-in id is `id`), under the Store's header.
pub fn page(
    shell: &Shell,
    store: &Entity<StorePage>,
    item: &StoreItem,
    id: i64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let header = store.update(cx, |s, cx| s.header(cx));
    let (opening, steam_error) = store.read(cx).steam_state();
    let owned = store.read(cx).owned(&item.name, cx);
    let library = shell.library.read(cx);
    let details = library.details.get(&id).cloned();
    let d = details.clone().flatten();
    let reviews = pages::ReviewsShown::of(library, id);
    let prices = library.prices.get(&id).cloned();
    let verdict = library.verdicts.get(&id).cloned();
    let news = library.news.get(&id).cloned().unwrap_or_default();
    let players = library.buying.players.get(&id).cloned();
    let videos = library.buying.videos.get(&id).cloned();
    let critics = library.buying.critics.get(&id).cloned();
    let history = library.buying.history.get(&id).cloned();
    let recent_players = library.buying.recent_players;
    let video_kind = library.buying.video_kind.clone();
    let shot = library.screenshot;

    // the pictures: fetched into the cache first
    let hero_url = item.hero.clone().or_else(|| item.capsule.clone());
    let logo_url = d.as_ref().and_then(|d| d.logo.clone());
    let items = d.as_ref().map(pages::media_items).unwrap_or_default();
    let video_thumbs: Vec<String> = videos
        .as_ref()
        .and_then(|v| v.as_ref())
        .and_then(|v| v.as_ref().ok())
        .map(|v| v.iter().map(|v| v.thumbnail.clone()).collect())
        .unwrap_or_default();
    let wanted: Vec<String> = [&hero_url, &logo_url]
        .into_iter()
        .flatten()
        .cloned()
        .chain(items.iter().filter_map(|i| i.picture().cloned()))
        .chain(video_thumbs)
        .chain(
            game_cards::dlc_shown(library, id)
                .0
                .into_iter()
                .filter_map(|d| d.picture),
        )
        .filter(|u| u.starts_with("https://"))
        .filter(|u| !library.fetched.contains_key(u))
        .collect();
    let fetched = library.fetched.clone();
    let local = move |url: &Option<String>| url.as_ref().and_then(|u| fetched.get(u).cloned());
    let hero = local(&hero_url);
    let logo = local(&logo_url);
    if !wanted.is_empty() {
        shell.library.update(cx, |l, cx| l.want_art(wanted, cx));
    }
    let shape = items
        .get(shot.min(items.len().saturating_sub(1)))
        .and_then(|i| i.picture())
        .filter(|p| !p.starts_with("https://"))
        .cloned();
    let ratio = shape.as_ref().and_then(|p| {
        if !shell.library.read(cx).sizes.contains_key(p) {
            let p = p.clone();
            shell.library.update(cx, |l, cx| l.want_size(p, cx));
        }
        shell.library.read(cx).sizes.get(p).copied().flatten()
    });
    // the page takes the colour at the bottom of its background picture
    let tint = hero.as_ref().and_then(|p| {
        if !shell.library.read(cx).tints.contains_key(p) {
            let p = p.clone();
            shell.library.update(cx, |l, cx| l.want_tint(p, cx));
        }
        shell.library.read(cx).tints.get(p).copied().flatten()
    });
    let ground = crate::tint::page(theme::island(), tint, theme::is_light());

    // the page's width, and its columns
    let wide = f32::from(window.viewport_size().width) - theme::RAIL_WIDTH - 16.;
    let columns = crate::layout::columns(wide);
    let lib = shell.library.downgrade();
    let stuck = f32::from(shell.store_scroll.offset().y) < -crate::layout::hero_height(wide);
    let store_weak = store.downgrade();
    let bar = |sticky: bool, cx: &mut Context<Shell>| {
        buy_bar(
            item,
            owned,
            (opening, if sticky { None } else { steam_error.clone() }),
            history
                .as_ref()
                .and_then(|h| h.as_ref())
                .and_then(|h| h.as_ref().ok()),
            store_weak.clone(),
            cx,
        )
    };
    let top_bar = stuck.then(|| bar(true, cx));
    let main_bar = bar(false, cx);
    let about = pages::about(shell, id, details.as_ref(), lib.clone(), cx);
    let news_cards = pages::news_section(id, &news, columns.second, lib.clone(), cx);
    let game_ref = (data::reference(id), item.name.clone());
    let media = pages::media(
        &items,
        shot,
        ratio,
        lib.clone(),
        (id, shell.trailer.as_ref(), cx.entity().downgrade()),
        columns.lead,
    );
    let history_span = shell.library.read(cx).buying.history_span;
    use crate::layout::Place::{First, Second};
    let cards: Vec<(crate::layout::Place, AnyElement)> = [
        history_card(history.as_ref(), item, history_span, lib.clone()).map(|c| (First, c)),
        game_cards::videos_card(
            videos.as_ref(),
            (video_kind.as_deref(), "before_you_buy"),
            &shell.library.read(cx).fetched,
            columns.second,
            lib.clone(),
        )
        .map(|c| (Second, c)),
        about.map(|c| (First, c.into_any_element())),
        pages::requirements(d.as_ref()).map(|c| (First, c.into_any_element())),
        pages::reviews_card(reviews, columns.second, lib.clone())
            .map(|c| (Second, c.into_any_element())),
        news_cards.map(|c| (Second, c.into_any_element())),
    ]
    .into_iter()
    .flatten()
    .collect();
    let side: Vec<AnyElement> = [
        pages::verdict_card(verdict.as_ref(), game_ref).map(|c| c.into_any_element()),
        pages::prices_card(prices.as_ref()).map(|c| c.into_any_element()),
        game_cards::scores_card(critics.as_ref(), d.as_ref(), cx),
        game_cards::players_card(players.as_ref(), recent_players, lib.clone()),
        Some(facts_card(item, d.as_ref(), cx)),
        game_cards::dlc_card(
            shell.library.read(cx),
            id,
            &shell.library.read(cx).fetched,
            lib.clone(),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();

    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .rounded_2xl()
        .overflow_hidden()
        .bg(ground)
        .child(header)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id(SharedString::from(format!("store-game-{}", item.app_id)))
                        .size_full()
                        .track_scroll(&shell.store_scroll)
                        .overflow_y_scrollbar()
                        // whether the buy bar sticks changes as it scrolls
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .child(pages::hero_of(
                            hero.as_deref(),
                            logo.as_deref(),
                            &item.name,
                            ground,
                            wide,
                            d.as_ref().and_then(|d| d.logo_spot.as_ref()),
                        ))
                        .child(main_bar)
                        .child(div().px_4().pb_4().child(crate::layout::arrange(
                            &columns,
                            media.map(|c| c.into_any_element()),
                            cards,
                            side,
                        ))),
                )
                .children(top_bar.map(|b| {
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .pt_3()
                        .bg(ground)
                        .border_b_1()
                        .border_color(theme::edge())
                        .child(b)
                })),
        )
        .into_any_element()
}

/// Under the banner: what it costs, and where to get it (Ludrift's Steam), or the library's copy.
fn buy_bar(
    item: &StoreItem,
    owned: Option<(i64, bool)>,
    (opening, error): (bool, Option<String>),
    history: Option<&PriceHistory>,
    store: WeakEntity<StorePage>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let app_id = item.app_id.clone();
    let steam = move |b: Button| {
        let app_id = app_id.clone();
        let store = store.clone();
        b.loading(opening)
            .disabled(opening)
            .tooltip(t("store-open-in-steam-tip"))
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.open_in_steam(&app_id, cx)).ok();
            })
    };
    let first = match owned {
        // it's in the library: there, rather than buying it again
        Some((id, installed)) => Button::new("store-show-in-library")
            .primary()
            .large()
            .icon(Icon::new(Lucide::Library))
            .label(if installed {
                t("store-game-installed")
            } else {
                t("store-game-in-library")
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show_in_library(id, cx)))
            .into_any_element(),
        None => steam(
            Button::new("store-buy")
                .primary()
                .large()
                .icon(Icon::new(Lucide::ShoppingCart))
                .label(if item.free {
                    t("store-game-get")
                } else {
                    t("store-game-buy")
                }),
        )
        .into_any_element(),
    };
    let second = owned.is_some().then(|| {
        steam(
            Button::new("store-open-steam")
                .ghost()
                .icon(Icon::new(Lucide::AppWindow))
                .label(t("store-open-in-steam")),
        )
    });
    // the lowest it has been, beside what it costs now
    let lowest = history
        .and_then(|h| h.lowest_official.clone().map(|p| (p, h)))
        // beside a price in the same money only
        .filter(|(_, h)| !item.free && item.currency.as_deref() == Some(h.currency.as_str()))
        .map(|(p, h)| {
            let price = data::money(p.price, &h.currency);
            match p.shop.as_deref().filter(|s| !s.is_empty()) {
                Some(shop) => tf(
                    "store-game-lowest",
                    &[
                        ("price", price.into()),
                        ("shop", shop.to_string().into()),
                        ("when", data::date(p.at).into()),
                    ],
                ),
                None => tf(
                    "store-game-lowest-when",
                    &[("price", price.into()), ("when", data::date(p.at).into())],
                ),
            }
        });
    div()
        .mx_4()
        .mb_4()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .p_2()
        .rounded_xl()
        .bg(theme::card())
        .border_1()
        .border_color(theme::edge())
        .child(first)
        .children(second)
        .child(div().pl_1().child(crate::store::price_tag(item)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(theme::text_dim())
                .truncate()
                .children(lowest),
        )
        .children(error.map(|e| {
            div()
                .max_w(px(320.))
                .text_sm()
                .truncate()
                .text_color(theme::danger())
                .child(e)
        }))
        .into_any_element()
}

use crate::game_cards::{self, card, note, source};

/// One price per day for a chart: the cheapest official store and the cheapest key shop, each
/// holding until its next change.
#[derive(Clone)]
struct PriceDay {
    label: String,
    official: f64,
    keys: f64,
}

/// The history's two lines as `count` days from its start (or `since`, when later) to `now`
/// (none: too little to draw).
fn price_days(
    h: &PriceHistory,
    now: i64,
    count: usize,
    since: Option<i64>,
) -> Option<(Vec<PriceDay>, bool, bool)> {
    let official: Vec<_> = h.points.iter().filter(|p| p.official).collect();
    let keys: Vec<_> = h.points.iter().filter(|p| !p.official).collect();
    let start = match (official.first(), keys.first()) {
        (Some(o), Some(k)) => o.at.max(k.at),
        (Some(o), None) => o.at,
        (None, Some(k)) => k.at,
        (None, None) => return None,
    };
    // the price on a later start is the one it had then
    let start = since.map_or(start, |s| start.max(s));
    let end = now.max(start + 86_400);
    let at = |line: &[&ludrift_core::PricePoint], t: i64| {
        line.iter()
            .take_while(|p| p.at <= t)
            .last()
            .or(line.first())
            .map(|p| p.price)
    };
    let days: Vec<PriceDay> = (0..count)
        .map(|i| {
            let t = start + (end - start) * i as i64 / (count as i64 - 1).max(1);
            PriceDay {
                label: data::date(t),
                official: at(&official, t).unwrap_or(f64::NAN),
                keys: at(&keys, t).unwrap_or(f64::NAN),
            }
        })
        .collect();
    // two days with one label (a short history): one is enough
    let mut seen = std::collections::HashSet::new();
    let days: Vec<PriceDay> = days
        .into_iter()
        .filter(|d| seen.insert(d.label.clone()))
        .collect();
    (days.len() > 1).then_some((days, !official.is_empty(), !keys.is_empty()))
}

/// What it has cost: the cheapest official store and the cheapest key shop over time, and the
/// lowest prices ever.
fn history_card(
    history: Option<&data::Asked<PriceHistory>>,
    item: &StoreItem,
    span: data::Span,
    library: WeakEntity<Library>,
) -> Option<AnyElement> {
    if item.free {
        return None;
    }
    let h = match history? {
        None => {
            return Some(
                card(t("store-game-history"), Lucide::ChartLine)
                    .child(note(t("store-game-history-loading")))
                    .into_any_element(),
            );
        }
        Some(Err(_)) => return None,
        Some(Ok(h)) => h,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let drawn = price_days(h, now, 120, span.seconds().map(|s| now - s));
    if !price_days(h, now, 2, None).is_some()
        && h.lowest_official.is_none()
        && h.lowest_ever.is_none()
    {
        return None;
    }
    // whether there's a line to draw at all (in some span)
    let drawn_any = price_days(h, now, 2, None).is_some();
    let (has_official, has_keys) = drawn.as_ref().map_or((false, false), |(_, o, k)| (*o, *k));
    let currency = h.currency.clone();
    let money = move |p: f64| data::money(p, &currency);
    let stat = |label: &'static str, p: Option<&ludrift_core::PricePoint>, tint: Rgba| {
        p.map(|p| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .p_3()
                .rounded_lg()
                .bg(theme::control())
                .child(note(label))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(tint)
                        .child(money(p.price)),
                )
                .child(note(format!(
                    "{} · {}",
                    p.shop.clone().unwrap_or_default(),
                    data::date(p.at)
                )))
        })
    };
    let official_tint = theme::accent();
    let keys_tint = theme::warning();
    let days = drawn.map(|(d, _, _)| d).unwrap_or_default();
    // the axis from a little under the lowest price shown to a little over the highest
    let shown = days
        .iter()
        .flat_map(|d| [d.official, d.keys])
        .filter(|p| p.is_finite());
    let (low, high) = shown.fold((f64::MAX, 0f64), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let (low, high) = ((low * 0.85).floor().max(0.), (high * 1.05).ceil());
    let mut chart = AreaChart::new(days.clone())
        .id("price-history")
        .x(|d: &PriceDay| d.label.clone())
        .x_tick_count(4)
        .y_tick_count(4)
        .y_axis(true)
        .grid_dashed(true);
    if low < high {
        chart = chart.y_domain(low, high);
    }
    if has_official {
        chart = chart
            .y(|d: &PriceDay| d.official)
            .stroke(official_tint)
            .fill(Rgba {
                a: 0.10,
                ..official_tint
            })
            .step_after()
            .name(t("store-game-official"));
    }
    if has_keys {
        chart = chart
            .y(|d: &PriceDay| d.keys)
            .stroke(keys_tint)
            .fill(Rgba {
                a: 0.10,
                ..keys_tint
            })
            .step_after()
            .name(t("store-game-keys"));
    }
    let currency = h.currency.clone();
    let chart = chart
        .y_tick_format(move |v| {
            if v <= 0. {
                "0".to_string()
            } else {
                data::money(v, &currency)
            }
        })
        .tooltip_value({
            let currency = h.currency.clone();
            move |_, _, v| data::money(v, &currency).into()
        });
    let legend = |tint: Rgba, words: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(div().w(px(10.)).h(px(3.)).rounded_full().bg(tint))
            .child(note(words))
    };
    let spans = div()
        .flex()
        .items_center()
        .gap_1()
        .children(data::Span::ALL.map(|s| {
            let library = library.clone();
            let (id, words) = match s {
                data::Span::Month => ("history-month", t("store-game-span-month")),
                data::Span::HalfYear => ("history-half", t("store-game-span-half")),
                data::Span::Year => ("history-year", t("store-game-span-year")),
                data::Span::All => ("history-all", t("store-game-span-all")),
            };
            game_cards::toggle(id, words, s == span, move |cx| {
                library
                    .update(cx, |l, cx| {
                        l.buying.history_span = s;
                        cx.notify();
                    })
                    .ok();
            })
        }));
    Some(
        card(t("store-game-history"), Lucide::ChartLine)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .children(stat(
                        t("store-game-lowest-official"),
                        h.lowest_official.as_ref(),
                        official_tint,
                    ))
                    .children(stat(
                        t("store-game-lowest-ever"),
                        h.lowest_ever.as_ref(),
                        keys_tint,
                    )),
            )
            .when(drawn_any, |d| d.child(spans))
            .when(!days.is_empty(), |d| {
                d.child(div().h(px(180.)).child(chart))
            })
            .when(days.is_empty() && drawn_any, |d| {
                d.child(note(t("store-game-history-none")))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .when(has_official, |d| {
                        d.child(legend(official_tint, t("store-game-official")))
                    })
                    .when(has_keys, |d| {
                        d.child(legend(keys_tint, t("store-game-keys")))
                    })
                    .child(div().flex_1())
                    .when(!h.source.is_empty(), |d| {
                        d.child(source(
                            "history-source",
                            tf("store-game-from", &[("source", h.source.clone().into())]),
                            h.url.clone(),
                        ))
                    }),
            )
            .into_any_element(),
    )
}

/// Who made it, when, what kind, how it runs here, and the game elsewhere.
fn facts_card(item: &StoreItem, d: Option<&GameDetails>, cx: &mut App) -> AnyElement {
    let mut rows: Vec<(&'static str, String)> = Vec::new();
    if let Some(r) = item
        .release
        .clone()
        .or_else(|| d.and_then(|d| d.release_date.clone()))
    {
        rows.push((t("pages-released"), r));
    }
    if let Some(d) = d {
        rows.push((t("pages-developer"), d.developers.join(", ")));
        rows.push((t("pages-publisher"), d.publishers.join(", ")));
        rows.push((t("pages-genres"), d.genres.join(", ")));
    }
    let systems: Vec<&str> = [
        item.windows.then_some("Windows"),
        item.linux.then_some("Linux"),
    ]
    .into_iter()
    .flatten()
    .collect();
    rows.push((t("store-game-systems"), systems.join(", ")));
    if let Some(deck) = &item.deck {
        rows.push(("Steam Deck", deck.clone()));
    }
    rows.retain(|(_, v)| !v.is_empty());
    let id = &item.app_id;
    let mut links: Vec<(&'static str, &'static str, String)> = vec![
        (
            "Steam",
            "Steam",
            format!("https://store.steampowered.com/app/{id}/"),
        ),
        (
            "PCGamingWiki",
            "PCGamingWiki",
            format!("https://www.pcgamingwiki.com/api/appid.php?appid={id}"),
        ),
        (
            "ProtonDB",
            "ProtonDB",
            format!("https://www.protondb.com/app/{id}"),
        ),
        (
            "SteamCharts",
            "SteamCharts",
            format!("https://steamcharts.com/app/{id}"),
        ),
    ];
    if let Some(site) = d.and_then(|d| d.website.clone()) {
        links.push(("Website", t("pages-website"), site));
    }
    pages::card(t("pages-info"))
        .children(rows.into_iter().map(|(label, value)| {
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(label),
                )
                .child(div().flex_1().min_w_0().text_xs().child(value))
        }))
        .children(pages::links_line(links, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::PricePoint;

    fn point(at: i64, price: f64, official: bool) -> PricePoint {
        PricePoint {
            at,
            price,
            shop: None,
            official,
        }
    }

    #[test]
    fn prices_hold_until_they_change() {
        let day = 86_400;
        let h = PriceHistory {
            points: vec![
                point(0, 30., true),
                point(day, 20., false),
                point(10 * day, 15., true),
            ],
            ..Default::default()
        };
        let (days, official, keys) = price_days(&h, 20 * day, 21, None).unwrap();
        assert!(official && keys);
        // from the first day both lines have a price
        assert_eq!(days[0].official, 30.);
        assert_eq!(days[0].keys, 20.);
        assert_eq!(days.last().unwrap().official, 15.);
        assert_eq!(days.last().unwrap().keys, 20.);
        assert!(price_days(&PriceHistory::default(), 0, 10, None).is_none());
        // the last five days: the prices then, from their start
        let (days, _, _) = price_days(&h, 20 * day, 6, Some(15 * day)).unwrap();
        assert_eq!(days[0].official, 15.);
        assert_eq!(days[0].keys, 20.);
    }
}
