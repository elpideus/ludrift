//! What the Downloads window shows. On top, what goes on now, large: the game's picture, how fast it
//! comes (now, at most, and over the last minute and a half), how much is there, how long it takes.
//! Under it what waits its turn, the updates there are, and what's finished. Both kinds of work are
//! here alike: the stores' and Ludrift's own on games and Proton builds ([`crate::jobs`]), and links
//! and torrents ([`crate::downloads`]).

use crate::data::{self, Library};
use crate::downloads::{self, Link, act, left};
use crate::float;
use crate::goto::{self, Goto};
use crate::help;
use crate::i18n::{t, tf};
use crate::jobs::{self, Job, Jobs, Trace};
use crate::panels;
use crate::shell::{Panel, Shell};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, FontWeight, IntoElement, ObjectFit, PathBuilder,
    Pixels, Rgba, SharedString, Window, canvas, div, img, point, prelude::*, px, relative,
};
use ludrift_core::Engine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a download stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It goes on.
    Running,
    /// Its turn comes, or its time.
    Waiting,
    /// The user stopped it for now, or a game that runs did.
    Paused,
    /// Sending a finished torrent on.
    Sending,
    Failed,
    Done,
}

/// Whose work it is.
#[derive(Clone, Debug, PartialEq)]
enum From {
    /// A store's or Ludrift's, by its name; what it does ([`Job::doing`]).
    Job(&'static str),
    Link(u64),
}

/// One download, of either kind.
#[derive(Clone, Debug)]
struct Item {
    name: String,
    from: From,
    state: State,
    /// "Updating", "Paused", "Looking for it…"
    doing: SharedString,
    /// Why it waits, or what went wrong.
    why: Option<String>,
    done: u64,
    total: u64,
    /// `done` and `total` are bytes; else only how much of the whole is done is worth telling.
    bytes: bool,
    /// Bytes a second, when it's known.
    speed: Option<f32>,
    trace: Trace,
    /// The game it's for, with its pictures: the wide one and its cover.
    game: Option<i64>,
    wide: Option<String>,
    cover: Option<String>,
    /// Without a picture.
    icon: Lucide,
    /// A finished one's file.
    file: Option<String>,
    /// An installer's music ([`Job::muted`]).
    muted: Option<bool>,
}

impl Item {
    /// A piece of work on a game, a Proton build, Ludrift itself.
    fn of_job(j: &Job, jobs: &Jobs, library: &Library) -> Item {
        let game = library.games.iter().find(|g| g.name == j.name);
        let trace = jobs.trace(&j.name).cloned().unwrap_or_default();
        let state = match j.doing() {
            "wait" => State::Waiting,
            "paused" => State::Paused,
            _ => State::Running,
        };
        Item {
            name: j.name.clone(),
            from: From::Job(j.doing()),
            state,
            doing: jobs::label(j.doing()).into(),
            why: Some(j.why_words()).filter(|w| !w.is_empty()),
            done: j.done,
            total: j.total,
            bytes: j.moves_bytes() || (state == State::Paused && j.total >= 1 << 20),
            speed: trace.speed().filter(|_| state == State::Running),
            trace,
            game: game.map(|g| g.id),
            wide: game.and_then(|g| g.art.hero.clone()),
            cover: game.and_then(|g| g.art.cover.clone()),
            icon: match j.doing() {
                "art" => Lucide::Image,
                "download" if j.name.starts_with("Ludrift ") => Lucide::Download,
                // a Proton or Wine build
                "download" => Lucide::Layers,
                _ => Lucide::Gamepad2,
            },
            file: None,
            muted: j.muted,
        }
    }

    /// A link, a torrent, an installer.
    fn of_link(l: &Link, trace: Option<&Trace>) -> Item {
        let (state, doing) = match l.state.as_str() {
            "running" if l.total == 0 => (State::Running, t("downloads-looking")),
            "running" => (State::Running, jobs::label("")),
            "offline" => (State::Waiting, t("downloads-offline")),
            "waiting" => (State::Waiting, jobs::label("wait")),
            "seeding" => (State::Sending, t("downloads-seeding")),
            "done" => (State::Done, t("downloads-done")),
            "failed" => (State::Failed, t("downloads-failed")),
            _ => (State::Paused, jobs::label("paused")),
        };
        Item {
            name: l.name.clone(),
            from: From::Link(l.id),
            state,
            doing: doing.into(),
            why: l.why.clone().filter(|_| state == State::Failed),
            done: l.done,
            total: l.total,
            bytes: true,
            speed: Some(l.speed as f32).filter(|s| state == State::Running && *s >= 1.),
            trace: trace.cloned().unwrap_or_default(),
            game: None,
            wide: None,
            cover: None,
            icon: Lucide::FileDown,
            file: l.file.clone(),
            muted: None,
        }
    }

    fn fraction(&self) -> f32 {
        match self.total {
            0 => 0.,
            t => (self.done as f64 / t as f64).min(1.) as f32,
        }
    }

    /// `42%`; none while the whole isn't known.
    fn percent(&self) -> Option<String> {
        (self.total > 0).then(|| format!("{}%", (self.fraction() * 100.).floor()))
    }

    /// `340 of 795 MB`; none while it isn't known, or isn't told in bytes.
    fn amount(&self) -> Option<String> {
        (self.bytes && self.total > 0).then(|| {
            tf(
                "downloads-amount",
                &[
                    ("done", data::size(self.done).into()),
                    ("total", data::size(self.total).into()),
                ],
            )
        })
    }

    /// `3 min`: how long it still takes, at this speed.
    fn time_left(&self) -> Option<String> {
        let speed = self.speed?;
        Some(left(
            (self.total.saturating_sub(self.done) as f32 / speed) as u64,
        ))
    }

    /// The line under a row's name: `Downloading · 42% · 41 MB/s · 3 min`.
    fn line(&self) -> String {
        let mut parts = vec![self.doing.to_string()];
        match self.state {
            State::Done => parts = vec![data::size(self.total)],
            State::Failed | State::Sending => {}
            _ => {
                parts.extend(self.percent());
                parts.extend(self.speed.map(per_second));
                parts.extend(self.time_left());
            }
        }
        parts.join(" · ")
    }

    /// A name for its elements, its own.
    fn id(&self, part: &str) -> SharedString {
        match &self.from {
            From::Job(_) => format!("{part}-{}", self.name).into(),
            From::Link(id) => format!("{part}-{id}").into(),
        }
    }
}

/// `41 MB/s`, with a digit after the point under 10.
pub fn per_second(rate: f32) -> String {
    const MB: f32 = 1024. * 1024.;
    let amount = match rate {
        r if (MB..10. * MB).contains(&r) => format!("{:.1} MB", r / MB),
        r => data::size(r as u64),
    };
    tf("downloads-per-second", &[("amount", amount.into())])
}

/// Everything that goes on or waits, what goes on first; then what's over.
fn items(jobs: &Jobs, links: &downloads::Links, library: &Library) -> (Vec<Item>, Vec<Item>) {
    let work = jobs.running.iter().map(|j| Item::of_job(j, jobs, library));
    let own = links
        .items
        .iter()
        .map(|l| Item::of_link(l, links.trace(l.id)));
    let (mut on, over): (Vec<Item>, Vec<Item>) = work
        .chain(own)
        .partition(|i| !matches!(i.state, State::Done | State::Failed | State::Sending));
    on.sort_by_key(|i| match i.state {
        // one that tells its speed has more to show
        State::Running if i.bytes => 0,
        State::Running => 1,
        State::Paused => 2,
        _ => 3,
    });
    (on, over)
}

/// What downloads now, all together, for the rail and the window's title bar.
pub struct Now {
    /// Bytes a second.
    pub speed: Option<f32>,
    /// How much of what goes on is done; none while it isn't known.
    pub far: Option<f32>,
}

/// What downloads now. `None`: nothing does.
pub fn now(jobs: &Jobs, links: &downloads::Links) -> Option<Now> {
    let mut speeds = Vec::new();
    let mut far: Option<f32> = None;
    let mut any = false;
    for j in &jobs.running {
        if matches!(j.doing(), "wait" | "paused") {
            continue;
        }
        any = true;
        speeds.extend(jobs.trace(&j.name).and_then(Trace::speed));
        far = far.or((j.total > 0).then(|| j.fraction()));
    }
    for l in links.items.iter().filter(|l| l.state == "running") {
        any = true;
        speeds.push(l.speed as f32);
        far = far.or((l.total > 0).then(|| l.fraction()));
    }
    let speed: f32 = speeds.iter().sum();
    any.then_some(Now {
        speed: Some(speed).filter(|s| *s >= 1.),
        far,
    })
}

/// A thin bar, filled as far as it is.
pub fn bar(far: f32, height: f32, color: Rgba) -> gpui_kit::Div {
    div()
        .h(px(height))
        .w_full()
        .flex_none()
        .rounded_full()
        .bg(theme::control())
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(color)
                .w(relative(far.clamp(0., 1.))),
        )
}

/// The colour of a bar: the accent while it goes on, grey while it waits.
fn bar_color(i: &Item) -> Rgba {
    match i.state {
        State::Running => theme::accent(),
        _ => theme::text_dim(),
    }
}

/// The speed over the last minute and a half, newest on the right: a line, filled under it.
fn graph(rates: Vec<f32>, peak: f32) -> impl IntoElement {
    let top = peak.max(1.) * 1.12;
    canvas(
        |_, _, _| {},
        move |at: Bounds<Pixels>, _, window, _| {
            let (w, h) = (f32::from(at.size.width), f32::from(at.size.height));
            // where it's half as fast, and the ground
            for part in [0.5, 1.] {
                window.paint_quad(gpui_kit::fill(
                    Bounds::new(
                        point(at.left(), at.top() + px((h * part - 1.).max(0.))),
                        gpui_kit::size(at.size.width, px(1.)),
                    ),
                    theme::edge(),
                ));
            }
            if rates.len() < 2 {
                return;
            }
            let step = w / (Trace::SECONDS - 1) as f32;
            let spot = |i: usize| {
                point(
                    at.right() - px(step * (rates.len() - 1 - i) as f32),
                    at.top() + px(h - (rates[i] / top) * (h - 2.) - 1.),
                )
            };
            let mut under = PathBuilder::fill();
            under.move_to(point(spot(0).x, at.bottom()));
            for i in 0..rates.len() {
                under.line_to(spot(i));
            }
            under.line_to(point(at.right(), at.bottom()));
            under.close();
            if let Ok(path) = under.build() {
                window.paint_path(
                    path,
                    Rgba {
                        a: 0.16,
                        ..theme::accent()
                    },
                );
            }
            let mut line = PathBuilder::stroke(px(1.5));
            line.move_to(spot(0));
            for i in 1..rates.len() {
                line.line_to(spot(i));
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, theme::accent());
            }
        },
    )
    .size_full()
}

/// A game's picture, or an icon on a tile.
fn picture(file: Option<&String>, icon: Lucide, width: f32, height: f32) -> AnyElement {
    let tile = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::control())
            .child(
                Icon::new(icon)
                    .size(px((width * 0.4).clamp(16., 30.)))
                    .text_color(theme::text_dim()),
            )
            .into_any_element()
    };
    div()
        .w(px(width))
        .h(px(height))
        .flex_none()
        .rounded_md()
        .overflow_hidden()
        .child(match file {
            Some(f) => img(PathBuf::from(f))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(tile)
                .into_any_element(),
            None => tile(),
        })
        .into_any_element()
}

/// What the buttons act on.
#[derive(Clone)]
struct Hands {
    library: Entity<Library>,
    jobs: Entity<Jobs>,
    engine: Arc<Engine>,
}

impl Hands {
    /// A download's buttons: pause and go on, its folder, stop or remove.
    fn buttons(&self, i: &Item) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let button = |part: &str, icon: Icon, tip: &'static str| {
            Button::new(i.id(part))
                .ghost()
                .small()
                .icon(icon)
                .tooltip(tip)
        };
        match i.from {
            From::Job(doing) => {
                let press = |what: fn(&mut Library, i64, &mut Context<Library>)| {
                    let (library, game) = (self.library.clone(), i.game);
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                        if let Some(id) = game {
                            library.update(cx, |l, cx| what(l, id, cx));
                        }
                    }
                };
                if i.game.is_none() {
                    return out;
                }
                if doing == "installer" {
                    out.push(
                        Button::new(i.id("continue"))
                            .outline()
                            .small()
                            .label(t("panels-continue"))
                            .tooltip(t("panels-continue-hint"))
                            .on_click(press(Library::installer_done))
                            .into_any_element(),
                    );
                }
                if let Some(muted) = i.muted {
                    out.push(
                        jobs::mute_button(i.id("mute"), muted, &self.jobs, &self.engine)
                            .into_any_element(),
                    );
                }
                if Job::stoppable(doing) {
                    out.push(
                        button("stop", Icon::new(IconName::Close), Job::stop_hint(doing))
                            .on_click(press(Library::cancel))
                            .into_any_element(),
                    );
                }
            }
            From::Link(id) => {
                let does = |action: &'static str| {
                    let engine = self.engine.clone();
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                        act(&engine, action, json!({ "id": id }), cx)
                    }
                };
                // a finished one's folder
                if let Some(file) = i
                    .file
                    .clone()
                    .filter(|_| matches!(i.state, State::Done | State::Sending))
                {
                    out.push(
                        button(
                            "place",
                            Icon::new(IconName::FolderOpen),
                            t("downloads-open-folder"),
                        )
                        .on_click(move |_, _, _| {
                            let folder = Path::new(&file).parent().unwrap_or(Path::new("/"));
                            crate::pages::open(&folder.display().to_string())
                        })
                        .into_any_element(),
                    );
                }
                let first = match i.state {
                    State::Running | State::Waiting => Some((
                        "pause",
                        Icon::new(IconName::Pause),
                        t("downloads-pause"),
                        "downloads.pause",
                    )),
                    State::Paused => Some((
                        "resume",
                        Icon::new(IconName::Play),
                        t("downloads-resume"),
                        "downloads.resume",
                    )),
                    State::Failed => Some((
                        "retry",
                        Icon::new(Lucide::RotateCw),
                        t("downloads-retry"),
                        "downloads.resume",
                    )),
                    State::Sending => Some((
                        "stop",
                        Icon::new(IconName::Pause),
                        t("downloads-stop-sending"),
                        "downloads.pause",
                    )),
                    State::Done => None,
                };
                out.extend(first.map(|(part, icon, tip, action)| {
                    button(part, icon, tip)
                        .on_click(does(action))
                        .into_any_element()
                }));
                let over = matches!(i.state, State::Done | State::Failed | State::Sending);
                out.push(
                    button(
                        "remove",
                        Icon::new(IconName::Close),
                        if over {
                            t("downloads-remove")
                        } else {
                            t("downloads-cancel")
                        },
                    )
                    .on_click(does("downloads.remove"))
                    .into_any_element(),
                );
            }
        }
        out
    }

    /// The one that goes on now, large.
    fn large(&self, i: &Item, width: f32) -> AnyElement {
        let small = width < 560.;
        let (cover_w, cover_h) = if small { (54., 81.) } else { (84., 126.) };
        let figure = |name: &'static str, value: String| {
            div()
                .flex()
                .flex_col()
                .min_w(px(76.))
                .child(div().text_xs().text_color(theme::text_dim()).child(t(name)))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .child(value),
                )
        };
        let running = i.state == State::Running;
        let none = || "–".to_string();
        // the figures of a download: only what is told of it
        let mut figures = Vec::new();
        if i.bytes && running {
            figures.push(figure(
                "downloads-figure-speed",
                i.speed.map_or_else(none, per_second),
            ));
            figures.push(figure(
                "downloads-figure-peak",
                match i.trace.peak {
                    p if p >= 1. => per_second(p),
                    _ => none(),
                },
            ));
        }
        figures.extend(i.amount().map(|a| figure("downloads-figure-amount", a)));
        if i.bytes && running {
            figures.push(figure(
                "downloads-figure-left",
                i.time_left().unwrap_or_else(none),
            ));
        }
        let graphed = i.bytes && running;
        div()
            .flex_none()
            .relative()
            .rounded_xl()
            .overflow_hidden()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            // the game's wide picture behind it, faint
            .children(i.wide.as_ref().map(|w| {
                div().absolute().inset_0().opacity(0.14).child(
                    img(PathBuf::from(w))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            }))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(picture(i.cover.as_ref(), i.icon, cover_w, cover_h))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .text_lg()
                                                            .font_weight(FontWeight::BOLD)
                                                            .truncate()
                                                            .child(i.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(if running {
                                                                theme::accent()
                                                            } else {
                                                                theme::text_dim()
                                                            })
                                                            .child(i.doing.clone()),
                                                    )
                                                    .children(i.why.clone().map(|w| {
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme::text_dim())
                                                            .child(w)
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .children(self.buttons(i)),
                                            ),
                                    )
                                    .when(graphed, |d| {
                                        d.child(
                                            div()
                                                .flex_1()
                                                .min_h(px(if small { 34. } else { 60. }))
                                                .child(graph(
                                                    i.trace.rates.iter().copied().collect(),
                                                    i.trace
                                                        .rates
                                                        .iter()
                                                        .copied()
                                                        .fold(0., f32::max),
                                                )),
                                        )
                                    }),
                            ),
                    )
                    .when(!figures.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(px(if small { 18. } else { 32. }))
                                .gap_y_2()
                                .children(figures),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().flex_1().min_w_0().child(bar(
                                i.fraction(),
                                8.,
                                bar_color(i),
                            )))
                            .children(i.percent().map(|p| {
                                div()
                                    .flex_none()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(p)
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Any other, on a line.
    fn row(&self, i: &Item) -> AnyElement {
        let started = i.total > 0 && !matches!(i.state, State::Done | State::Sending);
        line(
            i.id("row"),
            picture(i.cover.as_ref(), i.icon, 36., 48.),
            i.name.clone(),
            (i.line(), theme::text_dim()),
            i.why.clone().map(|w| {
                let color = match i.state {
                    State::Failed => theme::danger(),
                    _ => theme::text_dim(),
                };
                (w, color)
            }),
            started.then(|| bar(i.fraction(), 4., bar_color(i))),
            self.buttons(i),
        )
    }
}

/// A line of a list: a picture, a name with what's said under it, its bar, its buttons.
fn line(
    id: SharedString,
    picture: AnyElement,
    name: String,
    under: (String, Rgba),
    why: Option<(String, Rgba)>,
    bar: Option<gpui_kit::Div>,
    buttons: Vec<AnyElement>,
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(theme::edge())
        .child(picture)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_sm().truncate().child(name))
                .child(
                    div()
                        .text_xs()
                        .text_color(under.1)
                        .truncate()
                        .child(under.0),
                )
                .children(why.map(|(w, color)| div().text_xs().text_color(color).child(w)))
                .children(bar.map(|b| b.mt_1())),
        )
        .child(div().flex_none().flex().items_center().children(buttons))
        .into_any_element()
}

/// A list under its heading, with a button beside it.
fn list(title: String, button: Option<Button>, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .h(px(26.))
                .px_1()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children(button),
        )
        .child(help::card().child(help::rows().children(rows)))
        .into_any_element()
}

/// A heading with how many are under it.
fn counted(title: &'static str, n: usize) -> String {
    match n {
        0 | 1 => t(title).to_string(),
        n => format!("{} ({n})", t(title)),
    }
}

impl Shell {
    /// The Downloads window, or (`popped`) what fills one of its own.
    pub(crate) fn downloads_window(
        &mut self,
        popped: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // what the cards get: the window less its margins
        let width = float::room(Panel::Downloads, popped, window, cx).0 - 32.;
        let (jobs, links, library) = (
            self.jobs.read(cx),
            self.links.read(cx),
            self.library.read(cx),
        );
        let hands = Hands {
            library: self.library.clone(),
            jobs: self.jobs.clone(),
            engine: library.engine().clone(),
        };
        let (on, over) = items(jobs, links, library);
        let mut body: Vec<AnyElement> = Vec::new();
        // why all the links wait
        let waits = jobs::wait_words(&links.wait).or_else(|| links.waits.clone());
        body.extend(
            waits
                .filter(|_| on.iter().any(|i| matches!(i.from, From::Link(_))))
                .map(|w| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(Icon::new(Lucide::Clock).size(px(14.)))
                        .child(w)
                        .into_any_element()
                }),
        );
        let mut on = on.into_iter();
        if let Some(first) = on.next() {
            body.push(hands.large(&first, width));
        }
        let next: Vec<Item> = on.collect();
        if !next.is_empty() {
            body.push(list(
                counted("downloads-next", next.len()),
                None,
                next.iter().map(|i| hands.row(i)).collect(),
            ));
        }
        body.extend(self.updates_list(&hands, jobs, library));
        // links that ended, then the work done since Ludrift started
        let finished = over
            .iter()
            .map(|i| hands.row(i))
            .chain(jobs.finished.iter().map(|name| finished_job(name, library)));
        let finished: Vec<AnyElement> = finished.collect();
        if !finished.is_empty() {
            let clear = hands.clone();
            let jobs = self.jobs.clone();
            let button = Button::new("links-clear")
                .ghost()
                .small()
                .label(t("downloads-clear"))
                .tooltip(t("downloads-clear-tip"))
                .on_click(move |_, _, cx| {
                    act(&clear.engine, "downloads.clear", Value::Null, cx);
                    jobs.update(cx, |j, cx| {
                        j.finished.clear();
                        cx.notify();
                    });
                });
            body.push(list(
                counted("downloads-finished", finished.len()),
                Some(button),
                finished,
            ));
        }
        if body.is_empty() {
            body.push(panels::nothing(
                Lucide::Download,
                t("panels-nothing-downloading"),
            ));
        }
        let now = now(self.jobs.read(cx), self.links.read(cx));
        let mut bar = float::Bar::new(
            Panel::Downloads,
            Lucide::Download,
            panels::title(Panel::Downloads),
            popped,
        );
        if let Some(speed) = now.and_then(|n| n.speed) {
            bar = bar.under(per_second(speed));
        }
        let bar = bar
            .extra([
                Button::new("add-download")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip(t("shell-add-download"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_download(window, cx)))
                    .into_any_element(),
                Button::new("downloads-settings")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::SlidersHorizontal))
                    .tooltip(t("downloads-settings"))
                    .on_click(|_, window, cx| goto::open(Goto::Downloads, window, cx))
                    .into_any_element(),
            ])
            .draw(
                cx.listener(|this, _, _, cx| this.pop_out_panel(Panel::Downloads, cx)),
                cx.listener(|this, _, _, cx| this.close_panel(cx)),
                cx,
            );
        float::filled(
            bar,
            div()
                .id("downloads")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap_4()
                .p_4()
                .children(body),
        )
        .into_any_element()
    }

    /// The installed games that have an update: each on its own, or all.
    fn updates_list(&self, hands: &Hands, jobs: &Jobs, library: &Library) -> Option<AnyElement> {
        let waiting: Vec<&data::Game> = library
            .games
            .iter()
            .filter(|g| g.installed && g.update.is_some())
            .filter(|g| {
                jobs.get(&g.name).is_none()
                    && library.play.of(g.id, None) == crate::play::State::Idle
            })
            .collect();
        if waiting.is_empty() {
            return None;
        }
        let update = |ids: Vec<i64>| {
            let model = hands.library.clone();
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                model.update(cx, |l, cx| ids.iter().for_each(|id| l.update(*id, cx)))
            }
        };
        let all: Vec<i64> = waiting.iter().map(|g| g.id).collect();
        let rows = waiting
            .iter()
            .map(|g| {
                line(
                    format!("update-row-{}", g.id).into(),
                    picture(g.art.cover.as_ref(), Lucide::Gamepad2, 36., 48.),
                    g.name.clone(),
                    (t("downloads-update-there").into(), theme::text_dim()),
                    None,
                    None,
                    vec![
                        Button::new(("update", g.id as usize))
                            .outline()
                            .small()
                            .label(t("shell-update"))
                            .on_click(update(vec![g.id]))
                            .into_any_element(),
                    ],
                )
            })
            .collect();
        let button = (all.len() > 1).then(|| {
            Button::new("update-all")
                .outline()
                .small()
                .label(t("shell-update-all"))
                .on_click(update(all.clone()))
        });
        Some(list(counted("shell-updates", all.len()), button, rows))
    }
}

/// Work that's done, on a line.
fn finished_job(name: &str, library: &Library) -> AnyElement {
    let game = library.games.iter().find(|g| g.name == name);
    line(
        format!("finished-{name}").into(),
        picture(
            game.and_then(|g| g.art.cover.as_ref()),
            match game {
                Some(_) => Lucide::Gamepad2,
                None => Lucide::Layers,
            },
            36.,
            48.,
        ),
        name.to_string(),
        (t("downloads-done").into(), theme::text_dim()),
        None,
        None,
        vec![
            div()
                .pr_2()
                .child(
                    Icon::new(IconName::Check)
                        .size(px(16.))
                        .text_color(theme::accent()),
                )
                .into_any_element(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(state: &str, done: u64, speed: u64) -> Item {
        let l = Link {
            state: state.into(),
            done: done << 20,
            total: 200 << 20,
            speed: speed << 20,
            ..Link::default()
        };
        Item::of_link(&l, None)
    }

    #[test]
    fn a_rows_words() {
        assert_eq!(
            link("running", 50, 10).line(),
            "Downloading · 25% · 10 MB/s · 15 s"
        );
        assert_eq!(link("running", 50, 0).line(), "Downloading · 25%");
        assert_eq!(link("paused", 50, 0).line(), "Paused · 25%");
        assert_eq!(link("done", 200, 0).line(), "200 MB");
        assert_eq!(link("failed", 3, 0).line(), "Failed");
        assert_eq!(link("running", 50, 10).amount().unwrap(), "50 MB of 200 MB");
        assert_eq!(per_second(2.5 * 1024. * 1024.), "2.5 MB/s");
        assert_eq!(per_second(800. * 1024.), "800 KB/s");
    }

    #[test]
    fn what_goes_on_adds_up() {
        let l = |state: &str, speed: u64, done: u64| Link {
            state: state.into(),
            speed,
            done,
            total: 100,
            ..Link::default()
        };
        let links = |items| downloads::Links {
            items,
            ..Default::default()
        };
        let jobs = Jobs::default();
        assert!(now(&jobs, &links(vec![l("paused", 0, 10), l("done", 0, 100)])).is_none());
        let n = now(
            &jobs,
            &links(vec![l("running", 3000, 25), l("running", 2000, 50)]),
        )
        .unwrap();
        assert_eq!((n.speed, n.far), (Some(5000.), Some(0.25)));
    }
}
