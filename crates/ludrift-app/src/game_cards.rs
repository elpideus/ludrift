//! Cards both game pages show (the library's and the Store's): what players and critics think,
//! how many play it, and videos about it.

use crate::data::{self, Library};
use crate::i18n::{t, tf};
use crate::pages;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ObjectFit, ParentElement, Rgba, SharedString,
    WeakEntity, div, img, prelude::*, px,
};
use ludrift_core::{Critics, Dlc, GameDetails, Players, Score, Video};
use std::path::PathBuf;

/// A card as the game page's: its title, then its parts.
pub(crate) fn card(title: &'static str, icon: Lucide) -> gpui_kit::Div {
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

pub(crate) fn note(text: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .text_xs()
        .text_color(theme::text_dim())
        .child(text.into())
}

/// A source's line at a card's foot: where the numbers come from, a click away.
pub(crate) fn source(id: &'static str, words: String, url: Option<String>) -> AnyElement {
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

/// Videos about the game on YouTube, by kind: "before you buy" ones, trailers, gameplay and
/// reviews; a click plays one in Ludrift. `default`: the kind shown until another is picked (the Store: "before_you_buy", the
/// library: "trailer"), when there are any.
pub(crate) fn videos_card(
    videos: Option<&data::Asked<Vec<Video>>>,
    (kind, default): (Option<&str>, &str),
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
    let there = |k: &str| kinds.iter().any(|(kk, _, _)| *kk == k);
    let shown = kind
        .filter(|k| there(k))
        .or(Some(default).filter(|k| there(k)))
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
            let video = v.clone();
            div()
                .id(("video", i))
                .w(px(tile))
                .flex()
                .flex_col()
                .gap_1p5()
                .cursor_pointer()
                .group("video")
                .on_click(move |_, _, cx| crate::watch::open(video.clone(), cx))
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

/// A score out of 100, whatever its source's scale: Steam's share of positive reviews (87 %),
/// Metacritic's critics (out of 100) and users (out of 10), a store's stars (out of 5).
pub(crate) fn hundred(score: f64, out_of: f64) -> Option<u32> {
    (out_of > 0. && score.is_finite())
        .then(|| (score / out_of * 100.).round().clamp(0., 100.) as u32)
}

/// A score's colour: good, middling, poor.
pub(crate) fn score_tint(score: u32) -> Rgba {
    if score >= 75 {
        theme::accent()
    } else if score >= 50 {
        theme::warning()
    } else {
        theme::danger()
    }
}

/// A score as every card shows it: the number out of 100 in its colour, and a bar.
pub(crate) fn score_mark(score: u32, wide: f32) -> gpui_kit::Div {
    let tint = score_tint(score);
    div()
        .w(px(wide))
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_0p5()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(tint)
                        .child(score.to_string()),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::text_dim())
                        .child("/100"),
                ),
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
                        .w(gpui_kit::relative(score as f32 / 100.))
                        .rounded_full()
                        .bg(tint),
                ),
        )
}

/// What players and critics think, every score out of 100: Steam's players (all time and
/// lately), Metacritic's critics and users. A click opens the source.
pub(crate) fn scores_card(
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
        let score = hundred(r.stars as f64, 5.)?;
        return Some(
            card(t("store-game-scores"), Lucide::ThumbsUp)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(score_mark(score, 60.))
                        .child(note(match &r.summary {
                            Some(s) => format!("{s} · {}", data::count(r.reviews)),
                            None => data::count(r.reviews),
                        })),
                )
                .into_any_element(),
        );
    }
    let rows = c.scores.iter().enumerate().filter_map(|(i, s)| {
        let score = hundred(s.score, s.out_of)?;
        Some(score_row(i, s, score, cx))
    });
    Some(
        card(t("store-game-scores"), Lucide::ThumbsUp)
            .child(div().flex().flex_col().gap_1().children(rows))
            .child(note(t("store-game-scores-scale")))
            .into_any_element(),
    )
}

/// One source's score: its mark, who gave it, and in what words.
fn score_row(i: usize, s: &Score, score: u32, cx: &mut App) -> AnyElement {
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
        .p_1p5()
        .rounded_lg()
        .when_some(url, |d, url| {
            d.cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .on_click(move |_, _, _| pages::open(&url))
        })
        .child(score_mark(score, 60.))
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
                        .children(icon.map(|p| img(PathBuf::from(p)).size(px(12.)).rounded_sm()))
                        .child(who),
                )
                .when(!what.is_empty(), |d| d.child(note(what.join(" · ")))),
        )
        .into_any_element()
}

/// A small switch among others ("Months", "30 days"): on, it's filled.
pub(crate) fn toggle(
    id: &'static str,
    words: &'static str,
    on: bool,
    pick: impl Fn(&mut App) + 'static,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .px_2()
        .py(px(2.))
        .rounded_full()
        .text_xs()
        .cursor_pointer()
        .when(on, |d| d.bg(theme::control()).text_color(theme::text()))
        .when(!on, |d| {
            d.text_color(theme::text_dim())
                .hover(|d| d.text_color(theme::text()))
        })
        .child(words)
        .on_click(move |_, _, cx| pick(cx))
}

/// How many play it: now, the day's peak, the record, and over time (months, or the last 30 days).
pub(crate) fn players_card(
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
        toggle(label, t(label), on, move |cx| {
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

/// How many DLC the card shows before "Show all".
const DLC_FIRST: usize = 6;

/// The DLC the card shows: by its filter, and the first few unless all are asked for. With
/// how many there are in all (after the filter).
pub(crate) fn dlc_shown(l: &Library, game: i64) -> (Vec<Dlc>, usize) {
    let Some(Some(Ok(all))) = l.buying.dlc.get(&game) else {
        return (Vec::new(), 0);
    };
    let kept: Vec<Dlc> = all
        .iter()
        .filter(|d| match l.buying.dlc_shown {
            data::DlcShown::All => true,
            data::DlcShown::Owned => d.owned == Some(true),
            data::DlcShown::ToGet => d.owned == Some(false),
        })
        .cloned()
        .collect();
    let total = kept.len();
    let shown = if l.buying.dlc_all {
        kept
    } else {
        kept.into_iter().take(DLC_FIRST).collect()
    };
    (shown, total)
}

/// A game's DLC: owned first, then what's still to get (its price, a discount, when it comes),
/// soundtracks among them. The first few, then "Show all". A click opens its store page.
pub(crate) fn dlc_card(
    l: &Library,
    game: i64,
    fetched: &std::collections::HashMap<String, String>,
    library: WeakEntity<Library>,
) -> Option<AnyElement> {
    let all = match l.buying.dlc.get(&game)? {
        None => {
            return Some(
                card(t("game-cards-dlc"), Lucide::Puzzle)
                    .child(note(t("game-cards-dlc-loading")))
                    .into_any_element(),
            );
        }
        Some(Err(_)) => return None,
        Some(Ok(v)) if v.is_empty() => return None,
        Some(Ok(v)) => v,
    };
    let (shown, total) = dlc_shown(l, game);
    let extras = all.iter().filter(|d| !d.soundtrack).count();
    let owned = all
        .iter()
        .filter(|d| !d.soundtrack && d.owned == Some(true))
        .count();
    let known = all.iter().any(|d| d.owned.is_some());
    let soundtracks = all.len() - extras;
    let mut words: Vec<String> = Vec::new();
    if known && extras > 0 {
        words.push(
            tf(
                "game-cards-dlc-owned-of",
                &[("owned", owned.into()), ("count", extras.into())],
            )
            .to_string(),
        );
    } else if extras > 0 {
        words.push(tf("game-cards-dlc-count", &[("count", extras.into())]).to_string());
    }
    if soundtracks > 0 {
        words.push(
            tf(
                "game-cards-dlc-soundtracks",
                &[("count", soundtracks.into())],
            )
            .to_string(),
        );
    }
    // the filters, when some are owned and some aren't
    let both =
        all.iter().any(|d| d.owned == Some(true)) && all.iter().any(|d| d.owned == Some(false));
    let filters = both.then(|| {
        let on = l.buying.dlc_shown;
        div().flex().gap_1().children(
            [
                (data::DlcShown::All, "dlc-all", t("game-cards-dlc-all")),
                (
                    data::DlcShown::Owned,
                    "dlc-owned",
                    t("game-cards-dlc-owned"),
                ),
                (
                    data::DlcShown::ToGet,
                    "dlc-to-get",
                    t("game-cards-dlc-to-get"),
                ),
            ]
            .map(|(which, id, words)| {
                let library = library.clone();
                toggle(id, words, on == which, move |cx| {
                    library
                        .update(cx, |l, cx| {
                            l.buying.dlc_shown = which;
                            l.buying.dlc_all = false;
                            cx.notify();
                        })
                        .ok();
                })
            }),
        )
    });
    let rows = shown
        .iter()
        .enumerate()
        .map(|(i, d)| dlc_row(i, d, fetched));
    let rest = total.saturating_sub(shown.len());
    let more = (rest > 0).then(|| {
        let library = library.clone();
        div()
            .id("dlc-more")
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(theme::accent())
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(tf("game-cards-dlc-show-all", &[("count", total.into())]))
            .child(Icon::new(IconName::ChevronDown).xsmall())
            .on_click(move |_, _, cx| {
                library
                    .update(cx, |l, cx| {
                        l.buying.dlc_all = true;
                        cx.notify();
                    })
                    .ok();
            })
    });
    Some(
        card(t("game-cards-dlc"), Lucide::Puzzle)
            .when(!words.is_empty(), |d| d.child(note(words.join(" · "))))
            .children(filters)
            .child(div().flex().flex_col().gap_1().children(rows))
            .children(more)
            .into_any_element(),
    )
}

/// One DLC: its picture, its name, and whether it's owned (installed), else what it costs.
fn dlc_row(
    i: usize,
    d: &Dlc,
    fetched: &std::collections::HashMap<String, String>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let picture = d.picture.as_ref().and_then(|u| fetched.get(u)).cloned();
    let url = d.url.clone();
    let money = |p: f64| match &d.currency {
        Some(c) => data::money(p, c),
        None => format!("{p:.2}"),
    };
    let tag = |words: String, tint: Rgba| {
        div()
            .flex_none()
            .px_1()
            .rounded_sm()
            .bg(Rgba { a: 0.15, ..tint })
            .text_color(tint)
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(words)
    };
    // what's said of it: owned (installed), or its price, or when it comes
    let mut state: Vec<AnyElement> = Vec::new();
    match d.owned {
        Some(true) => {
            state.push(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .text_color(theme::accent())
                    .child(Icon::new(IconName::Check).xsmall())
                    .child(t("game-cards-dlc-owned-one"))
                    .into_any_element(),
            );
            if d.installed == Some(true) {
                state.push(
                    div()
                        .child(t("game-cards-dlc-installed"))
                        .into_any_element(),
                );
            }
        }
        _ if d.coming_soon => {
            state.push(div().child(t("game-cards-dlc-coming")).into_any_element());
        }
        _ if d.free => state.push(div().child(t("game-cards-dlc-free")).into_any_element()),
        _ => {
            if d.discount > 0 {
                state.push(tag(format!("−{}%", d.discount), theme::accent()).into_any_element());
            }
            if let Some(p) = d.price {
                state.push(
                    div()
                        .text_color(theme::text())
                        .child(money(p))
                        .into_any_element(),
                );
            }
            if let Some(r) = d.regular.filter(|_| d.discount > 0) {
                state.push(div().line_through().child(money(r)).into_any_element());
            }
        }
    }
    if d.soundtrack {
        state
            .push(tag(t("game-cards-dlc-soundtrack").into(), theme::text_dim()).into_any_element());
    }
    div()
        .id(("dlc", i))
        .flex()
        .items_center()
        .gap_2()
        .p_1()
        .rounded_lg()
        .when_some(url, |d, url| {
            d.cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .on_click(move |_, _, _| pages::open(&url))
        })
        .child(
            div()
                .w(px(72.))
                .h(px(34.))
                .flex_none()
                .rounded_md()
                .overflow_hidden()
                .bg(theme::control())
                .when(d.owned == Some(false), |d| d.opacity(0.8))
                .children(picture.map(|p| {
                    img(PathBuf::from(p))
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                })),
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
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .child(d.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .children(state),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_score_reads_out_of_a_hundred() {
        // Steam's share, Metacritic's critics and users, a store's stars
        assert_eq!(hundred(94., 100.), Some(94));
        assert_eq!(hundred(7.8, 10.), Some(78));
        assert_eq!(hundred(4.5, 5.), Some(90));
        assert_eq!(hundred(3., 0.), None);
    }

    #[test]
    fn lengths_read_as_clocks() {
        assert_eq!(length(65), "1:05");
        assert_eq!(length(3725), "1:02:05");
    }
}
