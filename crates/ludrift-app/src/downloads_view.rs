//! What the Downloads window shows, laid out as Steam's page is. On top, the one that downloads: the
//! game's picture, how fast it comes over the last minute and a half, how far it is, Pause. Under it
//! the others in the order they'll come, which the user changes by dragging; what else Ludrift does
//! at the same time; the updates there are; what's completed. Both kinds of downloads are here alike:
//! the stores' and Ludrift's own work on games ([`crate::jobs`]), and links and torrents
//! ([`crate::downloads`]).

use crate::controls;
use crate::data::{self, Library};
use crate::downloads::{self, Link, act, left};
use crate::float;
use crate::goto::{self, Goto};
use crate::help;
use crate::i18n::{t, tf};
use crate::jobs::{self, Finished, Job, Jobs, Trace};
use crate::notices;
use crate::panels;
use crate::shell::{Panel, Shell};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FontFeatures, FontWeight, IntoElement,
    ObjectFit, PathBuilder, Pixels, Render, Rgba, SharedString, Window, canvas, div, img,
    linear_color_stop, linear_gradient, point, prelude::*, px, relative,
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
    /// The user stopped it for now.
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
    /// What it will do once it's its turn: "Install".
    kind: Option<&'static str>,
    /// Why it waits, or what went wrong.
    why: Option<String>,
    done: u64,
    total: u64,
    /// `done` and `total` are bytes; else only how much of the whole is done is worth telling.
    bytes: bool,
    /// Bytes a second, when it's known.
    speed: Option<f32>,
    trace: Trace,
    /// Its speed is the drive's: an installer that unpacks, a game that moves.
    drive: bool,
    /// Its place in the line ([`jobs::Line`]): `game:5`. None: it doesn't stand there.
    place: Option<String>,
    /// It never does: a move or an uninstall that waits for its store.
    aside: bool,
    /// The game it's for, with its pictures: the wide one and its cover.
    game: Option<i64>,
    wide: Option<String>,
    cover: Option<String>,
    /// Without a picture.
    icon: Lucide,
    /// A finished one's file.
    file: Option<String>,
    /// When it was finished (Unix seconds).
    at: Option<u64>,
    /// An installer's music ([`Job::muted`]).
    muted: Option<bool>,
}

impl Item {
    /// A piece of work on a game, a Proton build, Ludrift itself.
    fn of_job(j: &Job, jobs: &Jobs, library: &Library) -> Item {
        let game = library.games.iter().find(|g| g.name == j.name);
        let trace = jobs.trace(&j.name).cloned().unwrap_or_default();
        let state = match j.doing() {
            "wait" | "later" => State::Waiting,
            "paused" => State::Paused,
            _ => State::Running,
        };
        let place = jobs.line.items.iter().find(|i| i.name == j.name);
        Item {
            name: j.name.clone(),
            from: From::Job(j.doing()),
            state,
            doing: jobs::label(j.doing()).into(),
            kind: jobs::kind(&j.of),
            why: Some(j.why_words()).filter(|w| !w.is_empty()),
            done: j.done,
            total: j.total,
            bytes: j.moves_bytes() || (state != State::Running && j.total >= 1 << 20),
            speed: trace.speed().filter(|_| state == State::Running),
            trace,
            drive: matches!(j.doing(), "setup" | "move"),
            place: place.map(|p| p.item.clone()),
            aside: matches!(j.of.as_str(), "move" | "uninstall"),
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
            at: None,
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
        let over = matches!(state, State::Done | State::Failed | State::Sending);
        Item {
            name: l.name.clone(),
            from: From::Link(l.id),
            state,
            doing: doing.into(),
            kind: (l.state == "waiting").then(|| t("downloads-kind-link")),
            why: l.why.clone().filter(|_| state == State::Failed),
            done: l.done,
            total: l.total,
            bytes: true,
            speed: Some(l.speed as f32).filter(|s| state == State::Running && *s >= 1.),
            trace: trace.cloned().unwrap_or_default(),
            drive: false,
            place: (!over).then(|| format!("link:{}", l.id)),
            aside: false,
            game: None,
            wide: None,
            cover: None,
            icon: Lucide::FileDown,
            file: l.file.clone(),
            at: l.finished,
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

    /// `340 MB of 795 MB`; none while it isn't known, or isn't told in bytes.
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

    /// `3 min`: how long it still takes, at the speed of the last seconds.
    fn time_left(&self) -> Option<String> {
        self.speed?;
        let speed = self.trace.lately().or(self.speed)?;
        Some(left(
            (self.total.saturating_sub(self.done) as f32 / speed) as u64,
        ))
    }

    /// The line under a row's name: `Downloading · 42% · 41 MB/s · 3 min`, `Install · 34 GB`,
    /// `Paused · 12% of 34 GB`.
    fn line(&self) -> String {
        let whole = (self.bytes && self.total > 0).then(|| data::size(self.total));
        let mut parts = vec![self.doing.to_string()];
        match self.state {
            State::Done => {
                parts = Vec::new();
                parts.extend(whole);
                parts.extend(self.at.map(|at| notices::ago(at, notices::now())));
            }
            State::Failed | State::Sending => {}
            State::Waiting | State::Paused => {
                if let (State::Waiting, Some(kind)) = (self.state, self.kind) {
                    parts = vec![kind.to_string()];
                    if self.aside {
                        parts.push(self.doing.to_string());
                    }
                }
                parts.extend(match (self.percent(), whole) {
                    (_, whole) if self.done == 0 => whole,
                    (Some(percent), Some(whole)) => Some(tf(
                        "downloads-percent-of",
                        &[("percent", percent.into()), ("total", whole.into())],
                    )),
                    (percent, _) => percent,
                });
            }
            State::Running => {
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

/// Everything there is, as the page shows it.
#[derive(Default)]
struct Sorted {
    /// The one that's shown large: whose turn it is, or what the user paused.
    first: Option<Item>,
    /// The others in the line, in their order.
    next: Vec<Item>,
    /// What doesn't stand in the line and goes on beside it: an installer, a move, a Proton build.
    beside: Vec<Item>,
    failed: Vec<Item>,
    /// Links that are complete, the latest first.
    done: Vec<Item>,
}

fn sorted(jobs: &Jobs, links: &downloads::Links, library: &Library) -> Sorted {
    let work = jobs.running.iter().map(|j| Item::of_job(j, jobs, library));
    let own = links
        .items
        .iter()
        .map(|l| Item::of_link(l, links.trace(l.id)));
    sort(work.chain(own).collect(), &jobs.line)
}

fn sort(all: Vec<Item>, line: &jobs::Line) -> Sorted {
    let mut out = Sorted::default();
    let at = |i: &Item| {
        let place = i.place.as_ref()?;
        line.items.iter().position(|p| p.item == *place)
    };
    for i in all {
        match i.state {
            State::Failed => out.failed.push(i),
            State::Done | State::Sending => out.done.push(i),
            // (one just asked for has its place a moment later)
            _ if i.place.is_some() || (i.state != State::Running && !i.aside) => out.next.push(i),
            _ => out.beside.push(i),
        }
    }
    out.next.sort_by_key(|i| at(i).unwrap_or(usize::MAX));
    out.done.sort_by_key(|i| std::cmp::Reverse(i.at));
    let first = line.first();
    let place = out
        .next
        .iter()
        .position(|i| i.place.is_some() && i.place.as_deref() == first);
    out.first = match place {
        Some(i) => Some(out.next.remove(i)),
        None => {
            // an uninstall has nothing to show large
            let shows = |i: &Item| !i.aside && !matches!(i.from, From::Job("uninstall"));
            match out.beside.iter().position(shows) {
                Some(i) => Some(out.beside.remove(i)),
                None if !out.next.is_empty() => Some(out.next.remove(0)),
                None => None,
            }
        }
    };
    // held, though it isn't the one that was paused: that one is gone
    if let Some(i) = out.first.as_mut().filter(|i| i.place.is_some())
        && line.held
    {
        i.state = State::Paused;
        i.doing = jobs::label("paused").into();
    }
    out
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
        if matches!(j.doing(), "wait" | "later" | "paused") {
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
        .bg(theme::edge())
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

/// Figures keep their width while they count.
fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// A colour, let through.
fn faint(a: f32, color: Rgba) -> Rgba {
    Rgba { a, ..color }
}

/// The speed over the last minute and a half, a bar a second, newest on the right and the oldest
/// fading away; what goes to the drive is a line over them.
fn graph(rates: Vec<f32>, disk: Vec<f32>, color: Rgba, line_color: Rgba) -> impl IntoElement {
    let top = rates.iter().chain(&disk).copied().fold(1., f32::max);
    canvas(
        |_, _, _| {},
        move |at: Bounds<Pixels>, _, window, _| {
            let (w, h) = (f32::from(at.size.width), f32::from(at.size.height));
            let step = w / Trace::SECONDS as f32;
            let wide = (step * 0.62).clamp(1.5, 7.);
            // how far from the right, as a part of the whole
            let age = |back: usize| 1. - back as f32 / Trace::SECONDS as f32;
            // the seconds there's nothing of yet are there too, as the ground they'll stand on
            let ground = std::iter::repeat_n(None, Trace::SECONDS.saturating_sub(rates.len()));
            let all = rates.iter().rev().map(|r| Some(*r)).chain(ground);
            for (back, rate) in all.enumerate() {
                let high = (rate.unwrap_or_default() / top * h).max(2.);
                let color = match rate {
                    Some(_) => faint(0.12 + 0.78 * age(back).powi(2), color),
                    None => faint(0.3, theme::text_dim()),
                };
                window.paint_quad(
                    gpui_kit::fill(
                        Bounds::new(
                            point(
                                at.right() - px(step * back as f32 + wide),
                                at.bottom() - px(high),
                            ),
                            gpui_kit::size(px(wide), px(high)),
                        ),
                        color,
                    )
                    .corner_radii(px((wide / 2.).min(2.))),
                );
            }
            let spot = |back: usize, rate: f32| {
                point(
                    at.right() - px(step * back as f32 + wide / 2.),
                    at.bottom() - px((rate / top * (h - 2.)).max(1.)),
                )
            };
            // in pieces, so it fades with the bars
            let disk: Vec<f32> = disk.iter().rev().copied().collect();
            for (n, piece) in disk.windows(2).enumerate() {
                let mut line = PathBuilder::stroke(px(1.5));
                line.move_to(spot(n, piece[0]));
                line.line_to(spot(n + 1, piece[1]));
                if let Ok(path) = line.build() {
                    window.paint_path(path, faint(line_color.a * age(n), line_color));
                }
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
            .rounded_md()
            .bg(theme::hover())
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
                .rounded_md()
                .with_fallback(tile)
                .into_any_element(),
            None => tile(),
        })
        .into_any_element()
}

/// A download on its way to another place in the line.
#[derive(Clone)]
struct Moving {
    item: String,
    name: String,
    /// Where it was, among those that wait.
    from: usize,
}

/// What follows the pointer meanwhile.
impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(320.))
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(theme::control())
            .border_1()
            .border_color(theme::accent())
            .shadow_lg()
            .text_sm()
            .text_color(theme::text())
            .truncate()
            .child(self.name.clone())
    }
}

/// What the buttons act on.
#[derive(Clone)]
struct Hands {
    library: Entity<Library>,
    jobs: Entity<Jobs>,
    engine: Arc<Engine>,
}

impl Hands {
    /// Does something to one of the line: `downloads.pause`, `downloads.resume`.
    fn line_action(
        &self,
        action: &'static str,
        i: &Item,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let engine = self.engine.clone();
        let input = match (&i.from, &i.place) {
            // a link that failed stands in no line
            (From::Link(id), _) => json!({ "id": id }),
            (_, place) => json!({ "item": place }),
        };
        move |_, _, cx| act(&engine, action, input.clone(), cx)
    }

    /// Does something to its game.
    fn game_action(
        &self,
        i: &Item,
        what: fn(&mut Library, i64, &mut Context<Library>),
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (library, game) = (self.library.clone(), i.game);
        move |_, _, cx| {
            if let Some(id) = game {
                library.update(cx, |l, cx| what(l, id, cx));
            }
        }
    }

    /// An installer's own buttons: Continue, and its music.
    fn installer(&self, i: &Item, doing: &str) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if i.game.is_some() && doing == "installer" {
            out.push(
                controls::button(i.id("continue"))
                    .outline()
                    .label(t("panels-continue"))
                    .tooltip(t("panels-continue-hint"))
                    .on_click(self.game_action(i, Library::installer_done))
                    .into_any_element(),
            );
        }
        if let Some(muted) = i.muted {
            out.push(
                jobs::mute_button(i.id("mute"), muted, &self.jobs, &self.engine).into_any_element(),
            );
        }
        out
    }

    /// Stops it for good: what becomes of what there is, its hint says.
    fn stop(&self, i: &Item) -> Option<AnyElement> {
        let button = |tip: &'static str| {
            controls::button(i.id("stop"))
                .ghost()
                .icon(IconName::Close)
                .tooltip(tip)
        };
        match i.from {
            From::Job(doing) => (i.game.is_some() && Job::stoppable(doing)).then(|| {
                button(Job::stop_hint(doing))
                    .on_click(self.game_action(i, Library::cancel))
                    .into_any_element()
            }),
            From::Link(_) => Some(
                button(match i.state {
                    State::Done | State::Failed | State::Sending => t("downloads-remove"),
                    _ => t("downloads-cancel"),
                })
                .on_click(self.line_action("downloads.remove", i))
                .into_any_element(),
            ),
        }
    }

    /// The buttons of the one that's shown large: Pause or Resume in words.
    fn first_buttons(&self, i: &Item) -> Vec<AnyElement> {
        let mut out = match i.from {
            From::Job(doing) => self.installer(i, doing),
            From::Link(_) => Vec::new(),
        };
        if i.place.is_some() {
            out.push(match i.state {
                State::Paused => controls::button(i.id("resume"))
                    .primary()
                    .icon(IconName::Play)
                    .label(t("downloads-resume"))
                    .on_click(self.line_action("downloads.resume", i))
                    .into_any_element(),
                _ => controls::button(i.id("pause"))
                    .outline()
                    .icon(IconName::Pause)
                    .label(t("downloads-pause"))
                    .tooltip(t("downloads-pause-tip"))
                    .on_click(self.line_action("downloads.pause", i))
                    .into_any_element(),
            });
        }
        out.extend(self.stop(i));
        out
    }

    /// The buttons of one on a line.
    fn row_buttons(&self, i: &Item) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let button = |part: &str, icon: Icon, tip: &'static str| {
            controls::button(i.id(part)).ghost().icon(icon).tooltip(tip)
        };
        if let From::Job(doing) = i.from {
            out.extend(self.installer(i, doing));
        }
        // a finished one's folder
        if let (Some(file), State::Done | State::Sending) = (i.file.clone(), i.state) {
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
            State::Waiting if i.place.is_some() => Some((
                "now",
                Icon::new(Lucide::ArrowUpToLine),
                t("downloads-now"),
                "downloads.resume",
            )),
            State::Paused if i.place.is_some() => Some((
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
                "stop-sending",
                Icon::new(IconName::Pause),
                t("downloads-stop-sending"),
                "downloads.pause",
            )),
            _ => None,
        };
        out.extend(first.map(|(part, icon, tip, action)| {
            button(part, icon, tip)
                .on_click(self.line_action(action, i))
                .into_any_element()
        }));
        out.extend(self.stop(i));
        out
    }

    /// How fast it goes, over the game's picture: the picture fades to the right, where the newest
    /// speed is.
    fn stage(&self, i: &Item, small: bool) -> AnyElement {
        const ROUND: f32 = 11.;
        let running = i.state == State::Running;
        let rests = matches!(i.state, State::Paused | State::Waiting);
        let color = match (running, i.drive) {
            (false, _) => theme::text_dim(),
            (_, true) => theme::text(),
            _ => theme::accent(),
        };
        let card = theme::card();
        let figure = |name: &'static str, mark: Option<Rgba>, value: String| {
            div()
                .flex()
                .flex_col()
                .items_end()
                .min_w(px(if small { 72. } else { 88. }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .children(mark.map(|c| div().size(px(7.)).rounded_xs().bg(c)))
                        .child(div().text_xs().text_color(theme::text_dim()).child(t(name))),
                )
                .child(
                    div()
                        .text_size(px(if small { 15. } else { 18. }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(tabular())
                        .whitespace_nowrap()
                        .child(value),
                )
        };
        // the figures there are: what isn't told isn't shown
        let mut figures = Vec::new();
        if running && i.bytes {
            let now = per_second(i.speed.unwrap_or_default());
            if i.drive {
                figures.push(figure("downloads-figure-disk", Some(color), now));
            } else {
                figures.push(figure("downloads-figure-network", Some(color), now));
                figures.push(figure(
                    "downloads-figure-peak",
                    None,
                    per_second(i.trace.peak),
                ));
                figures.extend(i.trace.disk.back().map(|d| {
                    let line = theme::text();
                    figure("downloads-figure-disk", Some(line), per_second(*d))
                }));
            }
        }
        let picture = match &i.wide {
            Some(wide) => div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(relative(0.72))
                .overflow_hidden()
                .when(rests, |d| d.opacity(0.45))
                .child(
                    img(PathBuf::from(wide))
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded_tl(px(ROUND)),
                ),
            // nothing to show of a file: its kind, large and quiet
            None => div()
                .absolute()
                .left(px(24.))
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .child(
                    Icon::new(i.icon)
                        .size(px(if small { 40. } else { 56. }))
                        .text_color(faint(0.35, theme::text_dim())),
                ),
        };
        let shade = |angle: f32, from: f32| {
            div()
                .absolute()
                .inset_0()
                .rounded_t(px(ROUND))
                .bg(linear_gradient(
                    angle,
                    linear_color_stop(faint(0., card), from),
                    linear_color_stop(card, 1.),
                ))
        };
        div()
            .relative()
            .h(px(if small { 132. } else { 188. }))
            .flex_none()
            .child(picture)
            .when(i.wide.is_some(), |d| {
                d.child(
                    // the picture ends before the card does
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(0.725))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(faint(0., card), if small { 0. } else { 0.25 }),
                            linear_color_stop(card, if small { 0.75 } else { 0.95 }),
                        )),
                )
                .child(shade(180., 0.45))
            })
            .child(
                div()
                    .absolute()
                    .left(px(16.))
                    .right(px(16.))
                    .bottom_0()
                    .h(px(if small { 66. } else { 104. }))
                    .child(graph(
                        i.trace.rates.iter().copied().collect(),
                        i.trace.disk.iter().copied().collect(),
                        color,
                        faint(if running { 0.85 } else { 0.35 }, theme::text()),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top(px(14.))
                    .right(px(16.))
                    .flex()
                    .gap(px(if small { 12. } else { 24. }))
                    .children(figures),
            )
            .into_any_element()
    }

    /// The one that downloads, large.
    fn first(&self, i: &Item, width: f32) -> AnyElement {
        let small = width < 560.;
        let running = i.state == State::Running;
        let far = div()
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .font_features(tabular())
            .text_color(theme::text_dim())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(i.amount().or_else(|| i.percent())),
            )
            .children(i.time_left().map(|l| {
                div()
                    .flex_none()
                    .child(tf("downloads-left", &[("time", l.into())]))
            }))
            .children(i.amount().and(i.percent()).map(|p| {
                div()
                    .flex_none()
                    .min_w(px(36.))
                    .text_right()
                    .text_color(theme::text())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(p)
            }));
        div()
            .id("downloads-first")
            .flex_none()
            .flex()
            .flex_col()
            .rounded_xl()
            .overflow_hidden()
            .bg(theme::card())
            .border_1()
            .border_color(theme::edge())
            .child(self.stage(i, small))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .pt_4()
                    .pb_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(i.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .truncate()
                                            .text_color(if running {
                                                theme::accent()
                                            } else {
                                                theme::text_dim()
                                            })
                                            .child(match &i.why {
                                                Some(why) => format!("{} · {why}", i.doing),
                                                None => i.doing.to_string(),
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    // the last one's cross ends where the bar does
                                    .mr(px(-8.))
                                    .children(self.first_buttons(i)),
                            ),
                    )
                    .child(bar(i.fraction(), 8., bar_color(i)))
                    .child(far),
            )
            .into_any_element()
    }

    /// Any other, on a line.
    fn row(&self, i: &Item) -> Row {
        let shows = match i.state {
            State::Running | State::Paused => i.total > 0,
            State::Waiting | State::Failed => i.done > 0,
            State::Done | State::Sending => false,
        };
        Row {
            id: i.id("row"),
            picture: picture(i.cover.as_ref(), i.icon, 36., 48.),
            name: i.name.clone(),
            under: match (i.state, &i.why) {
                // that it failed, the heading says
                (State::Failed, Some(why)) => (why.clone(), theme::danger()),
                (_, Some(why)) => (format!("{} · {why}", i.line()), theme::text_dim()),
                _ => (i.line(), theme::text_dim()),
            },
            bar: shows.then(|| bar(i.fraction(), 4., bar_color(i))),
            buttons: self.row_buttons(i),
        }
    }

    /// Those that wait for their turn: each can be dragged to another place.
    fn queue(&self, next: &[Item]) -> Vec<AnyElement> {
        let many = next.len() > 1;
        let rows = next.iter().enumerate().map(|(n, i)| {
            let row = self.row(i);
            let Some(item) = i.place.clone().filter(|_| many) else {
                return row.draw().into_any_element();
            };
            let moving = Moving {
                item: item.clone(),
                name: i.name.clone(),
                from: n,
            };
            let after = next.get(n + 1).and_then(|i| i.place.clone());
            let engine = self.engine.clone();
            row.draw()
                .relative()
                .group("queued")
                .cursor_grab()
                // it can be taken hold of
                .child(
                    div()
                        .absolute()
                        .left(px(-1.))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .opacity(0.)
                        .group_hover("queued", |s| s.opacity(1.))
                        .child(
                            Icon::new(Lucide::GripVertical)
                                .size(px(14.))
                                .text_color(theme::text_dim()),
                        ),
                )
                .on_drag(moving, |m, _, _, cx| cx.new(|_| m.clone()))
                // the line it would come to: over this one, or from above under it
                .drag_over::<Moving>(move |s, m, _, _| {
                    let s = s.bg(theme::hover());
                    match m.from.cmp(&n) {
                        std::cmp::Ordering::Equal => s,
                        std::cmp::Ordering::Greater => s.border_t_2().border_color(theme::accent()),
                        std::cmp::Ordering::Less => s.border_b_2().border_color(theme::accent()),
                    }
                })
                .on_drop::<Moving>(move |m, _, cx| {
                    if m.from == n {
                        return;
                    }
                    let before = match m.from < n {
                        true => after.clone(),
                        false => Some(item.clone()),
                    };
                    let mut input = json!({ "item": m.item });
                    if let Some(before) = before {
                        input["before"] = before.into();
                    }
                    act(&engine, "downloads.place", input, cx);
                })
                .into_any_element()
        });
        rows.collect()
    }
}

/// A line of a list: a picture, a name with what's said under it, its bar, its buttons.
struct Row {
    id: SharedString,
    picture: AnyElement,
    name: String,
    under: (String, Rgba),
    bar: Option<gpui_kit::Div>,
    buttons: Vec<AnyElement>,
}

impl Row {
    fn draw(self) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap_3()
            .pl_3()
            .pr_2()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .hover(|s| s.bg(faint(0.5, theme::hover())))
            .child(self.picture)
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
                            .truncate()
                            .child(self.name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_features(tabular())
                            .text_color(self.under.1)
                            .truncate()
                            .child(self.under.0),
                    )
                    .children(self.bar.map(|b| b.mt_1())),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .children(self.buttons),
            )
    }
}

/// A list under its heading and how many it has, with a button beside it.
fn list(title: &'static str, button: Option<Button>, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .h(px(28.))
                .px_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t(title)),
                )
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(rows.len().to_string()),
                )
                .children(button),
        )
        .child(help::card().child(help::rows().children(rows)))
        .into_any_element()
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
        let mut all = sorted(jobs, links, library);
        // why a link waits, the whole list says; a game's work says it itself
        if let Some(first) = all
            .first
            .as_mut()
            .filter(|i| matches!(i.from, From::Link(_)) && i.state == State::Waiting)
        {
            first.why = jobs::wait_words(&links.wait).or_else(|| links.waits.clone());
        }
        let mut body: Vec<AnyElement> = Vec::new();
        body.extend(all.first.as_ref().map(|i| hands.first(i, width)));
        let rows = |items: &[Item]| -> Vec<AnyElement> {
            let row = |i: &Item| hands.row(i).draw().into_any_element();
            items.iter().map(row).collect()
        };
        if !all.next.is_empty() {
            body.push(list("downloads-next", None, hands.queue(&all.next)));
        }
        if !all.beside.is_empty() {
            body.push(list("downloads-beside", None, rows(&all.beside)));
        }
        if !all.failed.is_empty() {
            body.push(list("downloads-failed", None, rows(&all.failed)));
        }
        body.extend(self.updates_list(&hands, jobs, library));
        // the work done since Ludrift started, and the links: the latest first
        let mut finished: Vec<(u64, AnyElement)> = all
            .done
            .iter()
            .map(|i| {
                let row = hands.row(i).draw().into_any_element();
                (i.at.unwrap_or_default(), row)
            })
            .chain(jobs.finished.iter().map(|f| {
                let row = finished_job(f, library, &hands).draw();
                (f.at, row.into_any_element())
            }))
            .collect();
        finished.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        if !finished.is_empty() {
            let clear = hands.clone();
            let jobs = self.jobs.clone();
            let button = controls::button("links-clear")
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
                "downloads-finished",
                Some(button),
                finished.into_iter().map(|(_, row)| row).collect(),
            ));
        }
        if body.is_empty() {
            body.push(panels::nothing(
                Lucide::Download,
                t("panels-nothing-downloading"),
            ));
        }
        let bar = float::Bar::new(
            Panel::Downloads,
            Lucide::Download,
            panels::title(Panel::Downloads),
            popped,
        )
        .extra([
            controls::button("add-download")
                .ghost()
                .small()
                .icon(IconName::Plus)
                .tooltip(t("shell-add-download"))
                .on_click(cx.listener(|this, _, window, cx| this.add_download(window, cx)))
                .into_any_element(),
            controls::button("downloads-settings")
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
                .gap_5()
                .p_4()
                .children(body),
        )
        .into_any_element()
    }

    /// The installed games that have an update: each on its own, or all. They join the line.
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
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                model.update(cx, |l, cx| ids.iter().for_each(|id| l.update(*id, cx)))
            }
        };
        let all: Vec<i64> = waiting.iter().map(|g| g.id).collect();
        let rows = waiting
            .iter()
            .map(|g| {
                let row = Row {
                    id: format!("update-row-{}", g.id).into(),
                    picture: picture(g.art.cover.as_ref(), Lucide::Gamepad2, 36., 48.),
                    name: g.name.clone(),
                    under: (t("downloads-update-there").into(), theme::text_dim()),
                    bar: None,
                    buttons: vec![
                        controls::button(("update", g.id as usize))
                            .outline()
                            .small()
                            .label(t("shell-update"))
                            .on_click(update(vec![g.id]))
                            .into_any_element(),
                    ],
                };
                row.draw().into_any_element()
            })
            .collect();
        let button = (all.len() > 1).then(|| {
            controls::button("update-all")
                .outline()
                .small()
                .label(t("shell-update-all"))
                .on_click(update(all.clone()))
        });
        Some(list("shell-updates", button, rows))
    }
}

/// Work that's done, on a line: a game that's there now can be played from here.
fn finished_job(f: &Finished, library: &Library, hands: &Hands) -> Row {
    let game = library.games.iter().find(|g| g.name == f.name);
    let what = match f.what {
        "install" | "setup" | "installer" => t("downloads-installed"),
        "update" => t("downloads-updated"),
        "repair" => t("downloads-checked"),
        "switch" => t("downloads-switched"),
        "move" => t("downloads-moved"),
        "uninstall" => t("downloads-uninstalled"),
        _ => t("downloads-done"),
    };
    let mut parts = vec![what.to_string()];
    parts.extend(f.bytes.map(data::size));
    parts.push(notices::ago(f.at, notices::now()));
    let play = game
        .filter(|g| {
            g.installed
                && f.what != "uninstall"
                && library.play.of(g.id, None) == crate::play::State::Idle
        })
        .map(|g| {
            let (library, id) = (hands.library.clone(), g.id);
            controls::button(("finished-play", g.id as usize))
                .outline()
                .small()
                .icon(IconName::Play)
                .label(t("pages-play"))
                .on_click(move |_, _, cx| library.update(cx, |l, cx| l.launch(id, cx)))
                .into_any_element()
        });
    Row {
        id: format!("finished-{}", f.name).into(),
        picture: picture(
            game.and_then(|g| g.art.cover.as_ref()),
            match game {
                Some(_) => Lucide::Gamepad2,
                None => Lucide::Layers,
            },
            36.,
            48.,
        ),
        name: f.name.clone(),
        under: (parts.join(" · "), theme::text_dim()),
        bar: None,
        buttons: play.into_iter().collect(),
    }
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
        assert_eq!(link("paused", 50, 0).line(), "Paused · 25% of 200 MB");
        assert_eq!(link("waiting", 0, 0).line(), "Download · 200 MB");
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
    #[test]
    fn the_page_follows_the_line() {
        let item = |id: u64, state: &str| {
            Item::of_link(
                &Link {
                    id,
                    name: id.to_string(),
                    state: state.into(),
                    finished: Some(id),
                    ..Link::default()
                },
                None,
            )
        };
        let line = |order: &[u64], held, now: Option<u64>| jobs::Line {
            items: order
                .iter()
                .map(|i| jobs::InLine {
                    item: format!("link:{i}"),
                    ..Default::default()
                })
                .collect(),
            held,
            now: now.map(|i| format!("link:{i}")),
        };
        let names = |items: &[Item]| items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        let all = || {
            vec![
                item(1, "waiting"),
                item(2, "done"),
                item(3, "running"),
                item(4, "paused"),
                item(5, "failed"),
                item(6, "done"),
            ]
        };
        let s = sort(all(), &line(&[3, 4, 1], false, Some(3)));
        assert_eq!(s.first.as_ref().unwrap().name, "3");
        assert_eq!(names(&s.next), ["4", "1"]);
        assert_eq!(
            (names(&s.done), names(&s.failed)),
            (vec!["6".into(), "2".into()], vec!["5".into()])
        );
        assert!(s.beside.is_empty());
        // paused by the user, and then taken out: the next one is held in its place
        let s = sort(vec![item(1, "waiting")], &line(&[1], true, None));
        assert_eq!(s.first.unwrap().state, State::Paused);
        // something beside the line is shown large when nothing is in it
        let mut other = item(7, "running");
        other.place = None;
        let s = sort(vec![other.clone()], &line(&[], false, None));
        assert_eq!(s.first.unwrap().name, "7");
        let s = sort(vec![other, item(3, "running")], &line(&[3], false, Some(3)));
        assert_eq!(
            (s.first.unwrap().name.as_str(), names(&s.beside)),
            ("3", vec!["7".into()])
        );
    }

    #[test]
    fn an_uninstall_that_waits_says_so_beside_the_line() {
        let engine = Arc::new(ludrift_core::Engine::builder().build().unwrap());
        let library = Library::empty(engine);
        let job = |what: &str, of: &str| {
            let job = Job {
                name: "Syberia".into(),
                what: what.into(),
                of: of.into(),
                ..Job::default()
            };
            Item::of_job(&job, &Jobs::default(), &library)
        };
        for (what, says) in [
            ("wait", "Uninstall · Waiting"),
            ("uninstall", "Uninstalling"),
        ] {
            let s = sort(vec![job(what, "uninstall")], &jobs::Line::default());
            assert!(s.first.is_none() && s.next.is_empty(), "{what}");
            assert_eq!(s.beside[0].line(), says);
        }
        // an install that waits is what's next
        let s = sort(vec![job("wait", "install")], &jobs::Line::default());
        assert_eq!(s.first.unwrap().line(), "Install");
    }
}
