//! A Store game's page, drawn as a library game's page is (its banner, media, description,
//! requirements, reviews, news, "Will it run here?"), with what helps decide on buying it in place
//! of what playing it needs: what it costs and has cost, every store's price, how many play it,
//! what players and critics think, and videos about it.

use crate::controls::{self, Off as _};
use crate::data::{self, Library, Part};
use crate::fade::bone;
use crate::help;
use crate::i18n::{t, tf};
use crate::pages;
use crate::shapes;
use crate::shell::Shell;
use crate::sift;
use crate::store::StorePage;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement, Rgba, SharedString,
    WeakEntity, Window, div, prelude::*, px, relative,
};
use ludrift_core::prefs::LogoPlace;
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
    let owned = store.read(cx).owned(item, cx);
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

    let hero = item.hero.clone().or_else(|| item.capsule.clone());
    let logo = d.as_ref().and_then(|d| d.logo.clone());
    let items = d.as_ref().map(pages::media_items).unwrap_or_default();
    let coming = |part: Part| library.coming.contains(&(id, part));
    let (details_come, news_come) = (coming(Part::Details), coming(Part::News));
    let ratio = pages::shown_size(&shell.library, &items, shot, cx);
    // the page takes the colour at the bottom of its background picture
    let tint = hero
        .as_ref()
        .and_then(|u| crate::remote::picture(u, cx))
        .and_then(|p| {
            let p = &p.path;
            if !shell.library.read(cx).tints.contains_key(p) {
                let p = p.clone();
                shell.library.update(cx, |l, cx| l.want_tint(p, cx));
            }
            shell.library.read(cx).tints.get(p).copied().flatten()
        });
    let ground = crate::tint::page(theme::island(), tint, theme::is_light());

    // the page's width, and its columns
    let wide = crate::layout::beside_rail(f32::from(window.viewport_size().width));
    let columns = crate::layout::columns(wide);
    let lib = shell.library.downgrade();
    let stuck = crate::pages::past_the_picture(&shell.store_scroll, wide);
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
    let about = pages::about(shell, id, d.as_ref(), lib.clone(), cx);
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
    let loads = |asked: Option<bool>| asked == Some(true);
    let second = columns.second;
    let cards: Vec<(crate::layout::Place, AnyElement)> = [
        shapes::arriving(
            "card-history",
            loads(history.as_ref().map(Option::is_none)) && !item.free,
            history_card(history.as_ref(), item, history_span, lib.clone()),
            shapes::history,
        )
        .map(|c| (First, c)),
        shapes::arriving(
            "card-videos",
            loads(videos.as_ref().map(Option::is_none)),
            game_cards::videos_card(
                videos.as_ref(),
                (video_kind.as_deref(), "before_you_buy"),
                second,
                lib.clone(),
            ),
            move || shapes::videos(second),
        )
        .map(|c| (Second, c)),
        shapes::arriving(
            "card-about",
            details_come,
            about.map(|c| c.into_any_element()),
            shapes::about,
        )
        .map(|c| (First, c)),
        shapes::arriving(
            "card-requirements",
            details_come,
            pages::requirements(d.as_ref()).map(|c| c.into_any_element()),
            shapes::requirements,
        )
        .map(|c| (First, c)),
        shapes::arriving(
            "card-reviews",
            reviews.first_come(),
            pages::reviews_card(reviews, second, lib.clone()).map(|c| c.into_any_element()),
            shapes::reviews,
        )
        .map(|c| (Second, c)),
        shapes::arriving(
            "card-news",
            news_come,
            news_cards.map(|c| c.into_any_element()),
            move || shapes::news(second),
        )
        .map(|c| (Second, c)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let side: Vec<AnyElement> = [
        shapes::arriving(
            "card-verdict",
            loads(verdict.as_ref().map(Option::is_none)),
            pages::verdict_card(verdict.as_ref(), game_ref),
            shapes::verdict,
        ),
        shapes::arriving(
            "card-prices",
            loads(prices.as_ref().map(Option::is_none)),
            pages::prices_card(prices.as_ref())
                // one from its maker costs nothing: no other shop is no news
                .filter(|_| item.direct.is_none() || sold(prices.as_ref()))
                .map(|c| c.into_any_element()),
            shapes::prices,
        ),
        shapes::arriving(
            "card-scores",
            loads(critics.as_ref().map(Option::is_none)),
            game_cards::scores(critics.as_ref(), d.as_ref(), cx)
                .map(|s| game_cards::scores_card().child(s).into_any_element()),
            shapes::scores,
        ),
        shapes::arriving(
            "card-players",
            loads(players.as_ref().map(Option::is_none)),
            game_cards::players_card(players.as_ref(), recent_players, lib.clone()),
            shapes::players,
        ),
        Some(facts_card(item, d.as_ref(), details_come, cx)),
        shapes::arriving(
            "card-dlc",
            loads(
                shell
                    .library
                    .read(cx)
                    .buying
                    .dlc
                    .get(&id)
                    .map(Option::is_none),
            ),
            game_cards::dlc_card(shell.library.read(cx), id, lib.clone()),
            shapes::dlc,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let lead = columns.lead;
    let media = shapes::arriving(
        "card-media",
        details_come,
        media.map(|c| c.into_any_element()),
        move || shapes::media(lead),
    );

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
                        .id(SharedString::from(format!(
                            "store-game-{}",
                            crate::store::key(item)
                        )))
                        .size_full()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&shell.store_scroll)
                        // whether the buy bar sticks changes as it scrolls
                        .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                        .child(
                            div()
                                .flex_none()
                                .child(crate::hero::draw(
                                    crate::hero::Hero {
                                        name: &item.name,
                                        art: hero.as_deref(),
                                        logo: logo.as_deref(),
                                        bare: false,
                                        place: shell.library.read(cx).logo_place,
                                        named: {
                                            let l = shell.library.read(cx);
                                            l.logo_place == LogoPlace::Center && l.name_with_logo
                                        },
                                        spot: d.as_ref().and_then(|d| d.logo_spot.as_ref()),
                                        coming: details_come,
                                    },
                                    ground,
                                    wide,
                                    &shell.library,
                                    cx,
                                ))
                                .child(main_bar)
                                .child(
                                    div().px_4().pb_4().child(crate::layout::arrange(
                                        &columns, media, cards, side,
                                    )),
                                ),
                        ),
                )
                .vertical_scrollbar(&shell.store_scroll)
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

/// Whether another shop has it.
fn sold(prices: Option<&Option<Result<ludrift_core::Prices, String>>>) -> bool {
    matches!(prices, Some(Some(Ok(p))) if !p.offers.is_empty())
}

/// Under the banner: what it costs, and where to get it (Ludrift's Steam, or its maker), or the
/// library's copy.
fn buy_bar(
    item: &StoreItem,
    owned: Option<(i64, bool)>,
    (opening, error): (bool, Option<String>),
    history: Option<&PriceHistory>,
    store: WeakEntity<StorePage>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let app_id = item.app_id.clone();
    let on_steam = item.direct.is_none();
    let weak = store.clone();
    let steam = move |b: Button| {
        let app_id = app_id.clone();
        let store = weak.clone();
        b.loading(opening)
            .off(opening)
            .tooltip(t("store-open-in-steam-tip"))
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.open_in_steam(&app_id, cx)).ok();
            })
    };
    let first = match owned {
        // it's in the library: there, rather than buying it again
        Some((id, installed)) => controls::button("store-show-in-library")
            .primary()
            .large()
            .icon(Icon::new(Lucide::Library))
            .label(if installed {
                t("store-game-installed")
            } else {
                t("store-game-in-library")
            })
            .tooltip(t("store-game-show-tip"))
            .on_click(cx.listener(move |this, _, _, cx| this.show_in_library(id, cx)))
            .into_any_element(),
        None if let Some(direct) = item.direct.clone() => controls::button("store-get")
            .primary()
            .large()
            .icon(Icon::new(Lucide::Download))
            .label(t("store-game-get-direct"))
            .tooltip(t("store-game-get-direct-tip"))
            .loading(opening)
            .off(opening)
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.get(&direct, cx)).ok();
            })
            .into_any_element(),
        None => steam(
            controls::button("store-buy")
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
    let second = (owned.is_some() && on_steam).then(|| {
        steam(
            controls::button("store-open-steam")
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
    // or where it comes from; an (i) says what the lowest counts
    let what = lowest
        .as_ref()
        .map(|_| crate::store::info("lowest-info", t("store-game-lowest-official-tip")));
    let beside = lowest.or_else(|| {
        let maker = item.direct.as_ref()?.maker.as_str();
        Some(tf("store-game-direct", &[("maker", maker.into())]))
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
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .text_color(theme::text_soft())
                .children(beside.map(|words| controls::line("lowest", words)))
                .children(what),
        )
        .children(error.map(|e| {
            controls::line("steam-error", e)
                .max_w(px(320.))
                .text_sm()
                .text_color(theme::danger())
        }))
        .into_any_element()
}

use crate::game_cards::{self, note, source};
use crate::pages::card;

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
        None => return None,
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
    let stat = |id: &'static str,
                label: &'static str,
                tip: &'static str,
                p: Option<&ludrift_core::PricePoint>,
                tint: Rgba| {
        p.map(|p| {
            let stat = div()
                .id(id)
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
                .child(note(match p.shop.as_deref().filter(|s| !s.is_empty()) {
                    Some(shop) => format!("{shop} · {}", data::date(p.at)),
                    None => data::date(p.at),
                }));
            help::hover(stat, tip)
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
    let spans = div().flex().child(sift::sides(data::Span::ALL.map(|s| {
        let library = library.clone();
        let (id, words) = match s {
            data::Span::Month => ("history-month", t("store-game-span-month")),
            data::Span::HalfYear => ("history-half", t("store-game-span-half")),
            data::Span::Year => ("history-year", t("store-game-span-year")),
            data::Span::All => ("history-all", t("store-game-span-all")),
        };
        let pick = move |cx: &mut App| {
            library
                .update(cx, |l, cx| {
                    l.buying.history_span = s;
                    cx.notify();
                })
                .ok();
        };
        (id, words, s == span, pick)
    })));
    Some(
        card(t("store-game-history"))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .children(stat(
                        "history-lowest-official",
                        t("store-game-lowest-official"),
                        t("store-game-lowest-official-tip"),
                        h.lowest_official.as_ref(),
                        official_tint,
                    ))
                    .children(stat(
                        "history-lowest-ever",
                        t("store-game-lowest-ever"),
                        t("store-game-lowest-ever-tip"),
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
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .child(legend(keys_tint, t("store-game-keys")))
                                .child(crate::store::info("history-keys", t("offers-kinds-tip"))),
                        )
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

/// The Steam Deck's name, the same in every language.
const DECK: &str = "Steam Deck";

/// Who made it, when, what kind, how it runs here, and the game elsewhere.
fn facts_card(item: &StoreItem, d: Option<&GameDetails>, coming: bool, cx: &mut App) -> AnyElement {
    // a value of `None` is still on its way
    let mut rows: Vec<(&'static str, Option<String>)> = Vec::new();
    if let Some(r) = item
        .release
        .clone()
        .or_else(|| d.and_then(|d| d.release_date.clone()))
    {
        rows.push((t("pages-released"), Some(r)));
    }
    for (label, names) in [
        (t("pages-developer"), d.map(|d| &d.developers)),
        (t("pages-publisher"), d.map(|d| &d.publishers)),
        (t("pages-genres"), d.map(|d| &d.genres)),
    ] {
        if names.is_some() || coming {
            rows.push((label, names.map(|n| n.join(", "))));
        }
    }
    let systems: Vec<&str> = [
        item.windows.then_some("Windows"),
        item.linux.then_some("Linux"),
    ]
    .into_iter()
    .flatten()
    .collect();
    rows.push((t("store-game-systems"), Some(systems.join(", "))));
    if let Some(deck) = &item.deck {
        rows.push((DECK, Some(deck.clone())));
    }
    rows.retain(|(_, v)| v.as_ref().is_none_or(|v| !v.is_empty()));
    let id = &item.app_id;
    let mut links: Vec<(gpui_kit::SharedString, gpui_kit::SharedString, String)> = [
        ("Steam", "https://store.steampowered.com/app/"),
        (
            "PCGamingWiki",
            "https://www.pcgamingwiki.com/api/appid.php?appid=",
        ),
        ("ProtonDB", "https://www.protondb.com/app/"),
        ("SteamCharts", "https://steamcharts.com/app/"),
    ]
    .into_iter()
    .filter(|_| !id.is_empty())
    .map(|(site, page)| (site.into(), site.into(), format!("{page}{id}")))
    .collect();
    if let Some(site) = d.and_then(|d| d.website.clone()) {
        links.push(("Website".into(), t("pages-website").into(), site));
    }
    pages::card(t("pages-info"))
        .children(rows.into_iter().map(|(label, value)| {
            let row = div()
                .id(label)
                .flex()
                .items_start()
                .gap_2()
                .child(pages::fact_name(label).line_height(relative(1.35)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .line_height(relative(1.35))
                        .child(match value {
                            Some(value) => value.into_any_element(),
                            // as tall as a line of it
                            None => div()
                                .h(px(19.))
                                .flex()
                                .items_center()
                                .child(bone().h(px(11.)).w(relative(0.6)).rounded_sm())
                                .into_any_element(),
                        }),
                );
            match label == DECK {
                true => help::hover(row, t("store-game-deck-tip")),
                false => row,
            }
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
