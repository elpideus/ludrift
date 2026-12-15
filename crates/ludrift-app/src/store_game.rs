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
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ObjectFit, ParentElement, Rgba,
    SharedString, WeakEntity, Window, div, img, prelude::*, px,
};
use ludrift_core::{Critics, GameDetails, Players, PriceHistory, Score, StoreItem, Video};
use std::path::PathBuf;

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
    let reviews = library.reviews.get(&id).cloned().unwrap_or_default();
    let review_query = library.review_query.clone();
    let has_reviews = library.has_reviews.contains(&id);
    let more_reviews = library.review_cursor.contains_key(&id);
    let review_error = library.review_error.get(&id).cloned();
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

    // the room the left column has (less the right column and the paddings)
    let main_width =
        f32::from(window.viewport_size().width) - theme::RAIL_WIDTH - 16. - 300. - 16. - 32.;
    let lib = shell.library.downgrade();
    let stuck = f32::from(shell.store_scroll.offset().y) < -pages::HERO_HEIGHT;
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
    let news_cards = pages::news_section(id, &news, main_width, lib.clone(), cx);
    let game_ref = (data::reference(id), item.name.clone());

    let main = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_4()
        .children(pages::media(
            &items,
            shot,
            ratio,
            lib.clone(),
            (id, shell.trailer.as_ref(), cx.entity().downgrade()),
        ))
        .children(history_card(history.as_ref(), item))
        .children(videos_card(
            videos.as_ref(),
            video_kind.as_deref(),
            &shell.library.read(cx).fetched,
            main_width,
            lib.clone(),
        ))
        .children(about)
        .children(pages::requirements(d.as_ref()))
        .children(pages::reviews_card(
            id,
            &reviews,
            &review_query,
            has_reviews,
            more_reviews,
            review_error,
            lib.clone(),
        ))
        .children(news_cards);
    let side = div()
        .w(px(300.))
        .flex_none()
        .flex()
        .flex_col()
        .gap_4()
        .children(pages::verdict_card(verdict.as_ref(), game_ref))
        .children(pages::prices_card(prices.as_ref()))
        .children(scores_card(critics.as_ref(), d.as_ref(), cx))
        .children(players_card(players.as_ref(), recent_players, lib.clone()))
        .child(facts_card(item, d.as_ref(), cx));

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
                            main_width + 300. + 16. + 32.,
                            d.as_ref().and_then(|d| d.logo_spot.as_ref()),
                        ))
                        .child(main_bar)
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_4()
                                .px_4()
                                .pb_4()
                                .child(main)
                                .child(side),
                        ),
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

/// A card as the game page's: its title, then its parts.
fn card(title: &'static str, icon: Lucide) -> gpui_kit::Div {
    div()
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
                .items_center()
                .gap_2()
                .child(Icon::new(icon).small().text_color(theme::text_dim()))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                ),
        )
}

fn note(text: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(theme::text_dim())
        .child(text.into())
}

/// A source's line at a card's foot: where the numbers come from, a click away.
fn source(id: &'static str, words: String, url: Option<String>) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(theme::text_dim())
        .when_some(url, |d, url| {
            d.cursor_pointer()
                .hover(|d| d.text_color(theme::accent()))
                .on_click(move |_, _, _| pages::open(&url))
                .child(Icon::new(IconName::ExternalLink).xsmall())
        })
        .child(words)
        .into_any_element()
}

/// One price per day for a chart: the cheapest official store and the cheapest key shop, each
/// holding until its next change.
#[derive(Clone)]
struct PriceDay {
    label: String,
    official: f64,
    keys: f64,
}

/// The history's two lines as `count` days from its start to `now` (none: too little to draw).
fn price_days(h: &PriceHistory, now: i64, count: usize) -> Option<(Vec<PriceDay>, bool, bool)> {
    let official: Vec<_> = h.points.iter().filter(|p| p.official).collect();
    let keys: Vec<_> = h.points.iter().filter(|p| !p.official).collect();
    let start = match (official.first(), keys.first()) {
        (Some(o), Some(k)) => o.at.max(k.at),
        (Some(o), None) => o.at,
        (None, Some(k)) => k.at,
        (None, None) => return None,
    };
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
    let drawn = price_days(h, now, 120);
    if drawn.is_none() && h.lowest_official.is_none() && h.lowest_ever.is_none() {
        return None;
    }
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
            .when(!days.is_empty(), |d| {
                d.child(div().h(px(180.)).child(chart))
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

/// The kinds of video, in the order shown: (kind, words).
const VIDEO_KINDS: [(&str, &str); 4] = [
    ("before_you_buy", "store-game-videos-before"),
    ("trailer", "store-game-videos-trailers"),
    ("gameplay", "store-game-videos-gameplay"),
    ("review", "store-game-videos-reviews"),
];

/// A video's length: "12:05", "1:02:44".
fn length(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Videos about the game on YouTube, by kind: "before you buy" ones first, then trailers, gameplay
/// and reviews. A click opens one in the browser.
fn videos_card(
    videos: Option<&data::Asked<Vec<Video>>>,
    kind: Option<&str>,
    fetched: &std::collections::HashMap<String, String>,
    width: f32,
    library: WeakEntity<Library>,
) -> Option<AnyElement> {
    let all = match videos? {
        None => {
            return Some(
                card(t("store-game-videos"), Lucide::MonitorPlay)
                    .child(note(t("store-game-videos-loading")))
                    .into_any_element(),
            );
        }
        Some(Err(_)) => return None,
        Some(Ok(v)) if v.is_empty() => return None,
        Some(Ok(v)) => v,
    };
    let kinds: Vec<(&str, &str, usize)> = VIDEO_KINDS
        .iter()
        .map(|(k, words)| (*k, t(words), all.iter().filter(|v| v.kind == *k).count()))
        .filter(|(_, _, n)| *n > 0)
        .collect();
    let shown = kind
        .filter(|k| kinds.iter().any(|(kk, _, _)| kk == k))
        .or(kinds.first().map(|(k, _, _)| *k))?;
    let tabs = div()
        .flex()
        .flex_wrap()
        .gap_1p5()
        .children(kinds.iter().map(|&(k, words, n)| {
            let on = k == shown;
            let library = library.clone();
            let k = k.to_string();
            div()
                .id(SharedString::from(format!("videos-{k}")))
                .px_3()
                .py_1()
                .rounded_full()
                .border_1()
                .border_color(if on { theme::accent() } else { theme::edge() })
                .text_xs()
                .text_color(if on { theme::accent() } else { theme::text() })
                .cursor_pointer()
                .child(format!("{words} {n}"))
                .on_click(move |_, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            l.buying.video_kind = Some(k.clone());
                            cx.notify();
                        })
                        .ok();
                })
        }));
    // as many to a row as fit, about 240 wide (less the card's padding and a little slack)
    let room = width - 32. - 14.;
    let per_row = ((room + 12.) / (240. + 12.)).floor().max(1.);
    let tile = ((room - 12. * (per_row - 1.)) / per_row).floor();
    let tiles = all
        .iter()
        .filter(|v| v.kind == shown)
        .enumerate()
        .map(|(i, v)| {
            let url = v.url.clone();
            let thumb = fetched.get(&v.thumbnail).cloned();
            let meta: Vec<String> = [
                v.views.map(|n| {
                    tf("store-game-views", &[("count", data::count(n).into())]).to_string()
                }),
                v.published.clone(),
            ]
            .into_iter()
            .flatten()
            .collect();
            div()
                .id(("video", i))
                .w(px(tile))
                .flex()
                .flex_col()
                .gap_1p5()
                .cursor_pointer()
                .group("video")
                .on_click(move |_, _, _| pages::open(&url))
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(tile * 9. / 16.))
                        .rounded_lg()
                        .overflow_hidden()
                        .bg(theme::control())
                        .children(thumb.map(|p| {
                            img(PathBuf::from(p))
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                        }))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px(40.))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(gpui_kit::rgba(0x000000aa))
                                        .group_hover("video", |d| d.bg(theme::accent()))
                                        .child(
                                            Icon::new(IconName::Play).text_color(gpui_kit::white()),
                                        ),
                                ),
                        )
                        .children(v.length_secs.map(|s| {
                            div()
                                .absolute()
                                .right(px(6.))
                                .bottom(px(6.))
                                .px_1p5()
                                .rounded_md()
                                .bg(gpui_kit::rgba(0x000000cc))
                                .text_xs()
                                .text_color(gpui_kit::white())
                                .child(length(s))
                        })),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .group_hover("video", |d| d.text_color(theme::accent()))
                        .child(v.title.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(v.channel.clone())
                        .when(v.channel_verified, |d| {
                            d.child(Icon::new(Lucide::BadgeCheck).xsmall())
                        }),
                )
                .when(!meta.is_empty(), |d| d.child(note(meta.join(" · "))))
        });
    Some(
        card(t("store-game-videos"), Lucide::MonitorPlay)
            .child(tabs)
            .child(div().flex().flex_wrap().gap_3().children(tiles))
            .child(source(
                "videos-source",
                t("store-game-on-youtube").to_string(),
                None,
            ))
            .into_any_element(),
    )
}

/// A score's colour: good, middling, poor.
fn score_tint(s: &Score) -> Rgba {
    let share = if s.out_of > 0. {
        s.score / s.out_of
    } else {
        0.
    };
    if share >= 0.75 {
        theme::accent()
    } else if share >= 0.5 {
        theme::warning()
    } else {
        theme::danger()
    }
}

/// What players and critics think: Steam's players (all time and lately), Metacritic's critics and
/// users. A click opens the source.
fn scores_card(
    critics: Option<&data::Asked<Critics>>,
    details: Option<&GameDetails>,
    cx: &mut App,
) -> Option<AnyElement> {
    let c = match critics? {
        None => {
            return Some(
                card(t("store-game-scores"), Lucide::ThumbsUp)
                    .child(note(t("store-game-scores-loading")))
                    .into_any_element(),
            );
        }
        Some(Err(_)) => return None,
        Some(Ok(c)) => c,
    };
    // none from the scores' sources: the store's own rating, if it has one
    if c.scores.is_empty() {
        let r = details?.player_rating.as_ref()?;
        return Some(
            card(t("store-game-scores"), Lucide::ThumbsUp)
                .child(note(match &r.summary {
                    Some(s) => format!("{s} · {}", data::count(r.reviews)),
                    None => format!("{:.1} ★ · {}", r.stars, data::count(r.reviews)),
                }))
                .into_any_element(),
        );
    }
    let rows = c.scores.iter().enumerate().map(|(i, s)| {
        let tint = score_tint(s);
        let share = if s.out_of > 0. {
            (s.score / s.out_of) as f32
        } else {
            0.
        };
        let value = if s.out_of == 100. {
            if s.kind == "players" {
                format!("{:.0}%", s.score)
            } else {
                format!("{:.0}", s.score)
            }
        } else {
            format!("{:.1}", s.score)
        };
        let who = match (s.source.as_str(), s.kind.as_str(), s.recent) {
            (src, "players", true) => tf("store-game-score-recent", &[("source", src.into())]),
            (src, "players", false) => tf("store-game-score-players", &[("source", src.into())]),
            (src, _, _) => tf("store-game-score-critics", &[("source", src.into())]),
        };
        let what: Vec<String> = [
            s.label.clone(),
            s.count.map(|n| {
                tf(
                    "store-game-score-count",
                    &[("count", data::count(n).into())],
                )
                .to_string()
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let icon = s.url.as_ref().and_then(|u| crate::remote::favicon(u, cx));
        let url = s.url.clone();
        div()
            .id(("score", i))
            .flex()
            .items_center()
            .gap_3()
            .when_some(url, |d, url| {
                d.cursor_pointer()
                    .hover(|d| d.bg(theme::hover()))
                    .rounded_lg()
                    .on_click(move |_, _, _| pages::open(&url))
            })
            .child(
                div()
                    .w(px(52.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(tint)
                            .child(value),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(3.))
                            .rounded_full()
                            .bg(theme::control())
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui_kit::relative(share))
                                    .rounded_full()
                                    .bg(tint),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .children(
                                icon.map(|p| img(PathBuf::from(p)).size(px(12.)).rounded_sm()),
                            )
                            .child(who),
                    )
                    .when(!what.is_empty(), |d| d.child(note(what.join(" · ")))),
            )
    });
    Some(
        card(t("store-game-scores"), Lucide::ThumbsUp)
            .child(div().flex().flex_col().gap_2().children(rows))
            .into_any_element(),
    )
}

/// How many play it: now, the day's peak, the record, and over time (months, or the last 30 days).
fn players_card(
    players: Option<&data::Asked<Players>>,
    recent: bool,
    library: WeakEntity<Library>,
) -> Option<AnyElement> {
    let p = match players? {
        None => {
            return Some(
                card(t("store-game-players"), Lucide::UsersRound)
                    .child(note(t("store-game-players-loading")))
                    .into_any_element(),
            );
        }
        Some(Err(_)) => return None,
        Some(Ok(p)) if p.now.is_none() && p.history.is_empty() => return None,
        Some(Ok(p)) => p,
    };
    let now = p.now.map(|n| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().size(px(8.)).rounded_full().bg(theme::accent()))
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .child(data::count(n)),
            )
            .child(note(t("store-game-playing-now")))
    });
    let stat = |label: &'static str, n: Option<u64>| {
        n.map(|n| {
            div().flex_1().flex().flex_col().child(note(label)).child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(data::count(n)),
            )
        })
    };
    let points = if recent && !p.recent.is_empty() {
        &p.recent
    } else {
        &p.history
    };
    let monthly = !(recent && !p.recent.is_empty());
    let mut seen = std::collections::HashSet::new();
    let rows: Vec<(String, f64)> = points
        .iter()
        .map(|pt| {
            let label = if monthly {
                month(pt.at)
            } else {
                data::date(pt.at)
            };
            (label, pt.average as f64)
        })
        .filter(|(l, _)| seen.insert(l.clone()))
        .collect();
    let chart = (rows.len() > 1).then(|| {
        let tint = theme::accent();
        div().h(px(120.)).child(
            AreaChart::new(rows)
                .id(if monthly {
                    "players-months"
                } else {
                    "players-days"
                })
                .x(|r: &(String, f64)| r.0.clone())
                .y(|r: &(String, f64)| r.1)
                .stroke(tint)
                .fill(Rgba { a: 0.25, ..tint })
                .linear()
                .x_tick_count(3)
                .y_tick_count(3)
                .grid_dashed(true)
                .tooltip_value(|_, _, v| data::count(v.max(0.) as u64).into()),
        )
    });
    let toggle = |label: &'static str, on: bool, value: bool| {
        let library = library.clone();
        div()
            .id(label)
            .px_2()
            .py(px(2.))
            .rounded_full()
            .text_xs()
            .cursor_pointer()
            .when(on, |d| d.bg(theme::control()).text_color(theme::text()))
            .when(!on, |d| d.text_color(theme::text_dim()))
            .child(t(label))
            .on_click(move |_, _, cx| {
                library
                    .update(cx, |l, cx| {
                        l.buying.recent_players = value;
                        cx.notify();
                    })
                    .ok();
            })
    };
    Some(
        card(t("store-game-players"), Lucide::UsersRound)
            .children(now)
            .child(
                div()
                    .flex()
                    .gap_3()
                    .children(stat(t("store-game-peak-day"), p.peak_24h))
                    .children(stat(t("store-game-peak-ever"), p.all_time_peak)),
            )
            .when(chart.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(note(t("store-game-average-players")))
                        .child(div().flex_1())
                        .when(!p.recent.is_empty(), |d| {
                            d.child(toggle("store-game-span-months", monthly, false))
                                .child(toggle("store-game-span-days", !monthly, true))
                        }),
                )
            })
            .children(chart)
            .child(source(
                "players-source",
                tf("store-game-from", &[("source", "SteamCharts".into())]).to_string(),
                p.source_url.clone(),
            ))
            .into_any_element(),
    )
}

/// A month as a chart's label: "Mar 2024".
fn month(at: i64) -> String {
    // the day's date without its day ("13 Nov 2026" → "Nov 2026")
    let date = data::date(at);
    date.split_once(' ')
        .map_or(date.clone(), |(_, rest)| rest.to_string())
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
        let (days, official, keys) = price_days(&h, 20 * day, 21).unwrap();
        assert!(official && keys);
        // from the first day both lines have a price
        assert_eq!(days[0].official, 30.);
        assert_eq!(days[0].keys, 20.);
        assert_eq!(days.last().unwrap().official, 15.);
        assert_eq!(days.last().unwrap().keys, 20.);
        assert!(price_days(&PriceHistory::default(), 0, 10).is_none());
    }

    #[test]
    fn lengths_read_as_clocks() {
        assert_eq!(length(65), "1:05");
        assert_eq!(length(3725), "1:02:05");
    }
}
