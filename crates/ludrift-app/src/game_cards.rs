//! Cards both game pages show (the library's and the Store's): what players and critics think,
//! how many play it, and videos about it.

use crate::controls;
use crate::data::{self, DlcShown, DlcSort, Library};
use crate::fade;
use crate::help;
use crate::i18n::{t, tf};
use crate::menus;
use crate::page_menus;
use crate::pages;
use crate::sift::{self, Way};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::chart::AreaChart;
use gpui_kit::component::input::InputState;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ObjectFit, ParentElement, RenderOnce, Rgba,
    SharedString, WeakEntity, Window, div, prelude::*, px,
};
use ludrift_core::{Critics, Dlc, GameDetails, Players, Score, Video};
use std::cmp::Ordering;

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
    width: f32,
    library: WeakEntity<Library>,
) -> Option<AnyElement> {
    let all = match videos? {
        None | Some(Err(_)) => return None,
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
                .hover(|s| s.bg(theme::hover()))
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
            let meta: Vec<String> = [
                v.views.map(|n| {
                    tf("store-game-views", &[("count", data::count(n).into())]).to_string()
                }),
                v.published.clone(),
            ]
            .into_iter()
            .flatten()
            .collect();
            let (video, of) = (v.clone(), v.clone());
            let tile = div()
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
                        // (keyed by its video: another kind puts others in its place)
                        .child(fade::picture(
                            SharedString::from(v.url.clone()),
                            Some(v.thumbnail.clone()),
                        ))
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
                        .child(controls::line("channel", v.channel.clone()))
                        .when(v.channel_verified, |d| {
                            d.child(Icon::new(Lucide::BadgeCheck).xsmall().flex_none())
                        }),
                )
                .when(!meta.is_empty(), |d| d.child(note(meta.join(" · "))));
            menus::context(tile, move |menu, _, _| page_menus::video(menu, &of))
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

/// A score's number out of 100, in its colour (none yet: a dash).
pub(crate) fn score_number(score: Option<u32>) -> gpui_kit::Div {
    div()
        .flex()
        .items_baseline()
        .gap_0p5()
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .text_color(score.map_or(theme::text_dim(), score_tint))
                .child(score.map_or("–".into(), |s| s.to_string())),
        )
        .child(div().text_xs().text_color(theme::text_dim()).child("/100"))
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
        .child(score_number(Some(score)))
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

/// The Scores card.
pub(crate) fn scores_card() -> gpui_kit::Div {
    card(t("store-game-scores"), Lucide::ThumbsUp)
}

/// What players and critics think, every score out of 100: Steam's players (all time and
/// lately), Metacritic's critics and users. A click opens the source.
pub(crate) fn scores(
    critics: Option<&data::Asked<Critics>>,
    details: Option<&GameDetails>,
    cx: &mut App,
) -> Option<AnyElement> {
    let c = match critics? {
        None | Some(Err(_)) => return None,
        Some(Ok(c)) => c,
    };
    // none from the scores' sources: the store's own rating, if it has one
    if c.scores.is_empty() {
        let r = details?.player_rating.as_ref()?;
        let score = hundred(r.stars as f64, 5.)?;
        return Some(
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_1p5()
                .child(score_mark(score, 60.))
                .child(note(match &r.summary {
                    Some(s) => format!("{s} · {}", data::count(r.reviews)),
                    None => data::count(r.reviews),
                }))
                .into_any_element(),
        );
    }
    let rows = c.scores.iter().enumerate().filter_map(|(i, s)| {
        let score = hundred(s.score, s.out_of)?;
        Some(score_row(i, s, score, cx))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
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
    let there = url.clone();
    let row = div()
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
                        .children(icon.map(|p| {
                            fade::picture("favicon", Some(p))
                                .plain()
                                .fit(ObjectFit::Contain)
                                .size(px(12.))
                                .rounded_sm()
                        }))
                        .child(who),
                )
                .when(!what.is_empty(), |d| d.child(note(what.join(" · ")))),
        );
    menus::context(row, move |menu, _, _| match &there {
        Some(url) => menus::link_items(menu, url.clone()),
        None => menu,
    })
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
        None | Some(Err(_)) => return None,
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

/// How many DLC the card shows before "Show all"; with more, they can be sorted.
const DLC_FIRST: usize = 6;
/// From how many on they can be searched.
const DLC_SEARCHED: usize = 12;

/// When a DLC came out, from the store's words ("3 Sep, 2019", "Oct 2015"): year, month, day.
fn released(words: &str) -> Option<(u32, usize, u32)> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let words = words.to_lowercase();
    let parts: Vec<&str> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    let numbers = || parts.iter().filter_map(|p| p.parse::<u32>().ok());
    let year = numbers().find(|n| (1970..3000).contains(n))?;
    let month = parts
        .iter()
        .find_map(|p| MONTHS.iter().position(|m| p.starts_with(m)));
    let day = numbers().find(|n| (1..=31).contains(n));
    Some((year, month.map_or(0, |m| m + 1), day.unwrap_or(0)))
}

/// The DLC a list shows: by its filter and what's searched, in its order. One without a price or a
/// date comes after those that have it, whichever way they're sorted.
fn dlc_kept(all: &[Dlc], which: DlcShown, query: &str, (sort, way): (DlcSort, Way)) -> Vec<Dlc> {
    /// Those that say it, in their order; then the others.
    fn known<T: PartialOrd>(a: Option<T>, b: Option<T>, way: Way) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) => way.apply(a.partial_cmp(&b).unwrap_or(Ordering::Equal)),
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }
    let price = |d: &Dlc| if d.free { Some(0.) } else { d.price };
    let date = |d: &Dlc| d.release.as_deref().and_then(released);
    let mut kept: Vec<Dlc> = all
        .iter()
        .filter(|d| match which {
            DlcShown::All => true,
            DlcShown::Owned => d.owned == Some(true),
            DlcShown::ToGet => d.owned == Some(false),
        })
        .filter(|d| help::matches(query, &d.name))
        .cloned()
        .collect();
    match sort {
        DlcSort::Store => {}
        DlcSort::Name => {
            kept.sort_by(|a, b| way.apply(a.name.to_lowercase().cmp(&b.name.to_lowercase())))
        }
        DlcSort::Price => kept.sort_by(|a, b| known(price(a), price(b), way)),
        DlcSort::Released => kept.sort_by(|a, b| known(date(a), date(b), way)),
    }
    kept
}

/// A DLC's name without the game's in front of it: "Euro Truck Simulator 2 - Iceland" is "Iceland".
fn own_name<'a>(game: &str, dlc: &'a str) -> &'a str {
    dlc.strip_prefix(game)
        .and_then(|rest| rest.trim_start().strip_prefix(['-', '–', ':']))
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(dlc)
}

/// The orders a game's DLC can be in: by what their store tells.
fn dlc_sorts(all: &[Dlc]) -> Vec<(DlcSort, &'static str, Way)> {
    let dated = |d: &Dlc| d.release.as_deref().and_then(released).is_some();
    [
        (true, DlcSort::Store, "game-cards-dlc-by-store", Way::Up),
        (true, DlcSort::Name, "game-cards-dlc-by-name", Way::Up),
        (
            all.iter().any(|d| d.price.is_some()),
            DlcSort::Price,
            "game-cards-dlc-by-price",
            Way::Up,
        ),
        // the newest first, until it's turned around
        (
            all.iter().any(dated),
            DlcSort::Released,
            "game-cards-dlc-by-release",
            Way::Down,
        ),
    ]
    .into_iter()
    .filter(|(there, ..)| *there)
    .map(|(_, sort, words, way)| (sort, t(words), way))
    .collect()
}

/// A game's DLC: owned first, then what's still to get (its price, a discount, when it comes),
/// soundtracks among them. The first few, then "Show all". A click opens its store page. Many can be
/// searched and sorted.
pub(crate) fn dlc_card(l: &Library, game: i64, library: WeakEntity<Library>) -> Option<AnyElement> {
    let all = match l.buying.dlc.get(&game)? {
        None | Some(Err(_)) => return None,
        Some(Ok(v)) if v.is_empty() => return None,
        Some(Ok(v)) => v.clone(),
    };
    // (an order this game's DLC can't be in: the store's)
    let sorts = dlc_sorts(&all);
    let sort = match sorts.iter().any(|(s, ..)| *s == l.buying.dlc_sort.0) {
        true => l.buying.dlc_sort,
        false => Default::default(),
    };
    let card = DlcCard {
        game,
        name: l.current_name().unwrap_or_default(),
        which: l.buying.dlc_shown,
        sort,
        open: l.buying.dlc_all,
        all,
        library,
    };
    Some(card.into_any_element())
}

#[derive(IntoElement)]
struct DlcCard {
    game: i64,
    /// The game's name: each DLC's starts with it, mostly.
    name: String,
    all: Vec<Dlc>,
    which: DlcShown,
    sort: (DlcSort, Way),
    /// All of them show, not only the first few.
    open: bool,
    library: WeakEntity<Library>,
}

impl DlcCard {
    /// "5 of 12 owned · 1 soundtrack".
    fn summary(&self) -> String {
        let extras = self.all.iter().filter(|d| !d.soundtrack);
        let count = extras.clone().count();
        let owned = extras.filter(|d| d.owned == Some(true)).count();
        let known = self.all.iter().any(|d| d.owned.is_some());
        let soundtracks = self.all.len() - count;
        let dlc = (count > 0).then(|| match known {
            true => tf(
                "game-cards-dlc-owned-of",
                &[("owned", owned.into()), ("count", count.into())],
            ),
            false => tf("game-cards-dlc-count", &[("count", count.into())]),
        });
        let music = (soundtracks > 0).then(|| {
            tf(
                "game-cards-dlc-soundtracks",
                &[("count", soundtracks.into())],
            )
        });
        dlc.into_iter().chain(music).collect::<Vec<_>>().join(" · ")
    }

    /// What `change` makes of what the page keeps of its DLC, on a click.
    fn change<F>(&self, change: F) -> impl Fn(&mut App) + use<F>
    where
        F: Fn(&mut data::Buying) + 'static,
    {
        let library = self.library.clone();
        move |cx| {
            library
                .update(cx, |l, cx| {
                    change(&mut l.buying);
                    cx.notify();
                })
                .ok();
        }
    }

    /// All, those owned, those to get: when some are and some aren't.
    fn filters(&self) -> Option<gpui_kit::Div> {
        let is = |owned: bool| self.all.iter().any(|d| d.owned == Some(owned));
        let choices = [
            (DlcShown::All, "dlc-all", t("game-cards-dlc-all")),
            (DlcShown::Owned, "dlc-owned", t("game-cards-dlc-owned")),
            (DlcShown::ToGet, "dlc-to-get", t("game-cards-dlc-to-get")),
        ];
        (is(true) && is(false)).then(|| {
            div()
                .flex()
                .gap_1()
                .children(choices.map(|(which, id, words)| {
                    let pick = self.change(move |b| {
                        b.dlc_shown = which;
                        b.dlc_all = false;
                    });
                    toggle(id, words, self.which == which, pick)
                }))
        })
    }

    /// The order they're in, and the others there are.
    fn sorting(&self) -> impl IntoElement + use<> {
        let sorts = dlc_sorts(&self.all);
        let (now, way) = self.sort;
        let words = sorts.iter().find(|(s, ..)| *s == now).map(|(_, w, _)| *w);
        let library = self.library.clone();
        controls::button("dlc-sort")
            .ghost()
            .small()
            .icon(match now {
                DlcSort::Store => Icon::new(IconName::ChevronsUpDown),
                _ => way.icon(),
            })
            .label(words.unwrap_or(t("game-cards-dlc-by-store")))
            .tooltip(t("game-cards-dlc-sort"))
            .dropdown_menu(move |menu, _, _| {
                let set = |sort: (DlcSort, Way)| {
                    let library = library.clone();
                    move |cx: &mut App| {
                        library
                            .update(cx, |l, cx| {
                                l.buying.dlc_sort = sort;
                                cx.notify();
                            })
                            .ok();
                    }
                };
                let menu = sorts.iter().fold(menu, |menu, &(sort, words, first)| {
                    let set = set((sort, first));
                    menu.item(
                        controls::menu_choice(words, sort == now).on_click(move |_, _, cx| set(cx)),
                    )
                });
                // (the store's has one way only)
                if now == DlcSort::Store {
                    return menu;
                }
                let library = library.clone();
                let ways = sift::ways(way, move |way, _, cx| {
                    library
                        .update(cx, |l, cx| {
                            l.buying.dlc_sort = (now, way);
                            cx.notify();
                        })
                        .ok();
                });
                ways.into_iter()
                    .fold(menu.separator(), |menu, item| menu.item(item))
            })
    }
}

impl RenderOnce for DlcCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // one for each game: another's starts empty
        let search = (self.all.len() >= DLC_SEARCHED).then(|| {
            window.use_keyed_state(("dlc-search", self.game as u64), cx, |window, cx| {
                InputState::new(window, cx).placeholder(t("game-cards-dlc-search"))
            })
        });
        let query = search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let kept = dlc_kept(&self.all, self.which, &query, self.sort);
        let total = kept.len();
        // what's searched for shows whole
        let shown = match self.open || !query.is_empty() {
            true => total,
            false => total.min(DLC_FIRST),
        };
        let more = (total > DLC_FIRST && query.is_empty()).then(|| {
            let open = self.open;
            let turn = self.change(move |b| b.dlc_all = !open);
            let (words, icon) = match open {
                true => (t("game-cards-dlc-fewer").into(), IconName::ChevronUp),
                false => (
                    tf("game-cards-dlc-show-all", &[("count", total.into())]),
                    IconName::ChevronDown,
                ),
            };
            div()
                .id("dlc-more")
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(theme::accent())
                .cursor_pointer()
                .hover(|d| d.underline())
                .child(words)
                .child(Icon::new(icon).xsmall())
                .on_click(move |_, _, cx| turn(cx))
        });
        // nothing found: said, with a way back
        let none = (total == 0).then(|| {
            let search = search.clone();
            let everything = self.change(|b| b.dlc_shown = DlcShown::All);
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(note(t("game-cards-dlc-none")))
                .child(
                    div()
                        .id("dlc-clear")
                        .text_xs()
                        .text_color(theme::accent())
                        .cursor_pointer()
                        .hover(|d| d.underline())
                        .child(t("game-cards-dlc-clear"))
                        .on_click(move |_, window, cx| {
                            if let Some(search) = &search {
                                search.update(cx, |s, cx| s.set_value("", window, cx));
                            }
                            everything(cx);
                        }),
                )
        });
        let dated = self.sort.0 == DlcSort::Released;
        let summary = self.summary();
        let filters = self.filters();
        let sorting = (self.all.len() > DLC_FIRST).then(|| self.sorting());
        card(t("game-cards-dlc"), Lucide::Puzzle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(note(summary))
                    .children(sorting),
            )
            .children(filters)
            .children(search.as_ref().map(help::search_box))
            .when(total > 0, |d| {
                d.child(
                    div().flex().flex_col().gap_1().children(
                        kept.iter()
                            .take(shown)
                            .enumerate()
                            .map(|(i, d)| dlc_row(i, d, own_name(&self.name, &d.name), dated)),
                    ),
                )
            })
            .children(none)
            .children(more)
    }
}

/// One DLC: its picture, its name, and whether it's owned (installed), else what it costs. `dated`:
/// and when it came out.
fn dlc_row(i: usize, d: &Dlc, name: &str, dated: bool) -> impl IntoElement + use<> {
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
            .text_xs()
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
                        .font_weight(FontWeight::SEMIBOLD)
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
    if let Some(when) = d.release.clone().filter(|_| dated && !d.coming_soon) {
        state.push(div().child(when).into_any_element());
    }
    let of = d.clone();
    let row = div()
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
                .when(d.owned == Some(false), |d| d.opacity(0.8))
                .map(|place| match &d.picture {
                    Some(p) => place.child(fade::picture(
                        SharedString::from(d.name.clone()),
                        Some(p.clone()),
                    )),
                    None => place.bg(theme::control()),
                }),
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
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(2)
                        .child(name.to_string()),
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
        );
    menus::context(row, move |menu, _, _| page_menus::dlc(menu, &of))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Context, Entity, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
        PlatformInput, Render, point,
    };
    use std::sync::Arc;

    /// A window with the DLC of a game that owns none of them, asked for the owned ones.
    struct NoneOwned(Entity<Library>);

    impl Render for NoneOwned {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            DlcCard {
                game: 1,
                name: "A game".into(),
                all: vec![dlc("Hats", Some(0.99), "Oct 2015", false)],
                which: self.0.read(cx).buying.dlc_shown,
                sort: Default::default(),
                open: false,
                library: self.0.downgrade(),
            }
        }
    }

    #[test]
    fn clearing_the_dlc_filters_shows_them_all() {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::new(text);
        cx.update(gpui_kit::init);
        let engine = Arc::new(ludrift_core::Engine::builder().build().unwrap());
        let library = cx.update(|cx| cx.new(|_| Library::empty(engine)));
        library.update(&mut cx, |l, _| l.buying.dlc_shown = DlcShown::Owned);
        let shown = library.clone();
        let window = cx
            .open_window(gpui_kit::size(px(400.), px(200.)), |_, cx| {
                cx.new(|_| NoneOwned(shown))
            })
            .unwrap();
        // the way back is the only thing on it that takes a click
        for at in (0..20 * 20).map(|n| point(px((n % 20 * 20) as f32), px((n / 20 * 10) as f32))) {
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            let down = MouseDownEvent {
                button,
                position: at,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            let up = MouseUpEvent {
                button,
                position: at,
                modifiers,
                click_count: 1,
            };
            for e in [PlatformInput::MouseDown(down), PlatformInput::MouseUp(up)] {
                cx.update_window(window.into(), |_, w, cx| w.dispatch_event(e, cx))
                    .unwrap();
                cx.run_until_parked();
            }
        }
        let now = library.read_with(&cx, |l, _| l.buying.dlc_shown);
        assert!(now == DlcShown::All);
    }

    #[test]
    fn every_score_reads_out_of_a_hundred() {
        // Steam's share, Metacritic's critics and users, a store's stars
        assert_eq!(hundred(94., 100.), Some(94));
        assert_eq!(hundred(7.8, 10.), Some(78));
        assert_eq!(hundred(4.5, 5.), Some(90));
        assert_eq!(hundred(3., 0.), None);
    }

    fn dlc(name: &str, price: Option<f64>, release: &str, owned: bool) -> Dlc {
        serde_json::from_value(
            serde_json::json!({ "store": "steam", "id": name, "name": name,
            "price": price, "release": release, "owned": owned }),
        )
        .unwrap()
    }

    #[test]
    fn dlc_are_found_and_sorted() {
        let all = [
            dlc("Old Hunters", None, "24 Nov, 2015", true),
            dlc("Artbook", Some(4.99), "Coming soon", false),
            dlc("Season Pass", Some(29.99), "3 Sep, 2019", false),
            dlc("Hats", Some(0.99), "Oct 2015", false),
        ];
        let names = |which, query: &str, sort| -> Vec<String> {
            let kept = dlc_kept(&all, which, query, sort);
            kept.into_iter().map(|d| d.name).collect()
        };
        let by_store = (DlcSort::Store, Way::Up);
        assert_eq!(names(DlcShown::All, "", by_store).len(), 4);
        assert_eq!(names(DlcShown::Owned, "", by_store), ["Old Hunters"]);
        assert_eq!(names(DlcShown::All, "pass sea", by_store), ["Season Pass"]);
        // what has no price, or no date, is last either way
        let cheapest = names(DlcShown::All, "", (DlcSort::Price, Way::Up));
        assert_eq!(cheapest, ["Hats", "Artbook", "Season Pass", "Old Hunters"]);
        let dearest = names(DlcShown::All, "", (DlcSort::Price, Way::Down));
        assert_eq!(dearest, ["Season Pass", "Artbook", "Hats", "Old Hunters"]);
        let newest = names(DlcShown::All, "", (DlcSort::Released, Way::Down));
        assert_eq!(newest, ["Season Pass", "Old Hunters", "Hats", "Artbook"]);
    }

    #[test]
    fn a_dlc_is_called_without_its_games_name() {
        let game = "Euro Truck Simulator 2";
        let short = |name| own_name(game, name);
        assert_eq!(short("Euro Truck Simulator 2 - Iceland"), "Iceland");
        assert_eq!(short("Euro Truck Simulator 2: Going East!"), "Going East!");
        // the name goes on
        let whole = "Euro Truck Simulator 2 Gold";
        assert_eq!(short(whole), whole);
    }

    #[test]
    fn a_stores_dates_are_read() {
        assert_eq!(released("12 Oct, 2015"), Some((2015, 10, 12)));
        assert_eq!(released("Q3 2026"), Some((2026, 0, 0)));
        assert_eq!(released("To be announced"), None);
    }

    #[test]
    fn lengths_read_as_clocks() {
        assert_eq!(length(65), "1:05");
        assert_eq!(length(3725), "1:02:05");
    }
}
