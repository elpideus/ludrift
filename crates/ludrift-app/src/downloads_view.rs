//! What the Downloads window shows, laid out as Steam's page is. On top, the one that downloads: the
//! game's picture, how fast it comes over the last minute and a half, how far it is, Pause. Under it
//! the others in the order they'll come, which the user changes by dragging; what else Ludrift does
//! at the same time; the updates there are; what's completed. Both kinds of downloads are here alike:
//! the stores' and Ludrift's own work on games ([`crate::jobs`]), and links and torrents
//! ([`crate::downloads`]). A right click on any of them offers what its buttons do, and more.

use crate::controls;
use crate::data::{self, GameInfo, Library};
use crate::downloads::{self, Link, act, left};
use crate::fade;
use crate::float;
use crate::goto::{self, Goto};
use crate::help;
use crate::i18n::{t, tf};
use crate::jobs::{self, Finished, Job, Jobs, Trace};
use crate::menus;
use crate::notices;
use crate::open::Open;
use crate::pages;
use crate::panels;
use crate::shell::{Panel, Shell, still};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FontFeatures, FontWeight, HighlightStyle,
    IntoElement, PathBuilder, Pixels, Render, Rgba, SharedString, StyledText, WeakEntity, Window,
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, relative,
};
use ludrift_core::{Caller, Engine};
use serde_json::{Value, json};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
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
    /// Why it waits, as the engine names it (`{"kind": "game"}`); null: for its turn.
    wait: Value,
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
    /// The game to show, as the engine takes it: `#5`, `gog:1207660973`.
    show: Option<String>,
    /// Of a link: the folder it goes into, and the address it comes from.
    folder: Option<String>,
    url: Option<String>,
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
            wait: j.wait.clone(),
            done: j.done,
            total: j.total,
            bytes: j.moves_bytes() || (state != State::Running && j.total >= 1 << 20),
            speed: trace.speed().filter(|_| state == State::Running),
            trace,
            drive: matches!(j.doing(), "setup" | "move"),
            place: place.map(|p| p.item.clone()),
            aside: matches!(j.of.as_str(), "move" | "uninstall"),
            game: game.map(|g| g.id),
            show: game.map(|g| format!("#{}", g.id)),
            folder: None,
            url: None,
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
            wait: Value::Null,
            done: l.done,
            total: l.total,
            bytes: true,
            speed: Some(l.speed as f32).filter(|s| state == State::Running && *s >= 1.),
            trace: trace.cloned().unwrap_or_default(),
            drive: false,
            place: (!over).then(|| format!("link:{}", l.id)),
            aside: false,
            game: None,
            show: l.game.clone(),
            folder: Some(l.folder.clone()).filter(|f| !f.is_empty()),
            url: l.from.url.clone(),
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

    /// What [`Item::line`] starts with: its state, or what it waits to do.
    fn lead(&self) -> &str {
        match (self.state, self.kind) {
            (State::Waiting, Some(kind)) => kind,
            _ => &self.doing,
        }
    }

    /// [`Item::line`] with its state in its colour and its figures heavier.
    fn said(&self) -> Said {
        let mut said = Said::new(self.line());
        // a finished one starts with its size
        if self.state != State::Done {
            said = said.state(self.lead(), state_color(self.state));
        }
        let speed = self.speed.filter(|_| self.state == State::Running);
        let whole = (self.bytes && self.total > 0).then(|| data::size(self.total));
        let figures = [
            self.percent(),
            speed.map(per_second),
            self.time_left(),
            whole,
        ];
        said.figures(&figures.into_iter().flatten().collect::<Vec<_>>())
    }

    /// What its state means and what happens next, for a tip. `held`: it's the paused one the
    /// others wait for.
    fn tip(&self, held: bool) -> Option<SharedString> {
        let words = |id: &'static str| Some(SharedString::from(t(id)));
        let link = matches!(self.from, From::Link(_));
        match self.state {
            State::Done => None,
            State::Failed => self
                .why
                .as_ref()
                .map(|why| format!("{why}\n{}", advice(why)).into()),
            State::Sending => words("downloads-tip-seeding"),
            State::Paused if held => words("downloads-tip-held"),
            State::Paused => words("downloads-tip-paused"),
            // a link that waits says what for; one without has lost its connection
            State::Waiting if link && self.kind.is_none() => words("downloads-tip-offline"),
            State::Waiting if self.aside => words("downloads-tip-store"),
            State::Waiting => match self.wait["kind"].as_str() {
                Some("game") => words("downloads-tip-game"),
                Some("until") => {
                    let at = self.wait["at"].as_str().unwrap_or_default();
                    Some(tf("downloads-tip-hours", &[("time", at.into())]).into())
                }
                _ => words("downloads-tip-turn"),
            },
            State::Running => match self.from {
                From::Link(_) if self.total == 0 => words("downloads-tip-looking"),
                // its Continue button says it
                From::Job("installer") => None,
                From::Job("move") => words("downloads-tip-moving"),
                _ if self.place.is_none() => words("downloads-tip-beside"),
                _ => words("downloads-tip-running"),
            },
        }
    }

    /// A name for its elements, its own.
    fn id(&self, part: &str) -> SharedString {
        match &self.from {
            From::Job(_) => format!("{part}-{}", self.name).into(),
            From::Link(id) => format!("{part}-{id}").into(),
        }
    }
}

/// The colour of a state's word: the accent while it goes on, a warning where it needs the user.
fn state_color(s: State) -> Rgba {
    match s {
        State::Running | State::Sending => theme::accent(),
        State::Paused => theme::warning(),
        State::Failed => theme::danger(),
        State::Waiting | State::Done => theme::text_soft(),
    }
}

/// What to do about a download that failed, going by what went wrong (`ludrift-downloads`' words).
fn advice(why: &str) -> &'static str {
    const KNOWN: [(&str, &str); 7] = [
        ("doesn't have this file", "downloads-advice-missing"),
        ("no room", "downloads-advice-room"),
        ("can't write", "downloads-advice-write"),
        ("sign-in", "downloads-advice-sign-in"),
        ("damaged", "downloads-advice-damaged"),
        ("torrent can't be read", "downloads-advice-torrent"),
        ("refused", "downloads-advice-refused"),
    ];
    let why = why.to_lowercase();
    let known = KNOWN.iter().find(|(part, _)| why.contains(part));
    t(known.map_or("downloads-advice-retry", |(_, id)| id))
}

/// A line of words with some of them marked: a state in its colour, figures heavier.
struct Said {
    text: String,
    marks: Vec<(Range<usize>, HighlightStyle)>,
}

impl Said {
    fn new(text: impl Into<String>) -> Said {
        Said {
            text: text.into(),
            marks: Vec::new(),
        }
    }

    /// The first words, in `color`.
    fn state(mut self, words: &str, color: Rgba) -> Said {
        if !words.is_empty() && self.text.starts_with(words) {
            let style = HighlightStyle {
                color: Some(color.into()),
                ..Default::default()
            };
            self.marks.push((0..words.len(), style));
        }
        self
    }

    /// Each of `figures` where it comes, in their order.
    fn figures(mut self, figures: &[String]) -> Said {
        for f in figures.iter().filter(|f| !f.is_empty()) {
            let from = self.marks.last().map_or(0, |(r, _)| r.end);
            if let Some(at) = self.text[from..].find(f.as_str()) {
                let style = HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(theme::text_soft().into()),
                    ..Default::default()
                };
                self.marks.push((from + at..from + at + f.len(), style));
            }
        }
        self
    }

    /// More after it, as it comes.
    fn then(mut self, more: &str) -> Said {
        self.text.push_str(" · ");
        self.text.push_str(more);
        self
    }

    fn draw(self) -> StyledText {
        StyledText::new(self.text).with_highlights(self.marks)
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
    let own = links.items.iter().map(|l| {
        let mut i = Item::of_link(l, links.trace(l.id));
        // the links wait as a whole, for one reason
        if l.state == "waiting" {
            i.wait = links.wait.clone();
        }
        i
    });
    sort(work.chain(own).collect(), &jobs.line)
}

/// Where one stands among those that wait, and where the others do.
struct Spot {
    n: usize,
    places: Vec<Option<String>>,
}

/// The ways the one at `n` can move among those that wait, and what it goes before then (`None`:
/// behind all of them).
fn reorder(n: usize, places: &[Option<String>]) -> Vec<(&'static str, Option<String>)> {
    let at = |n: usize| places.get(n).cloned().flatten();
    let mut out = Vec::new();
    // (for the second one, "up" says it)
    if n > 1 && at(0).is_some() {
        out.push(("front", at(0)));
    }
    if n > 0 && at(n - 1).is_some() {
        out.push(("up", at(n - 1)));
    }
    if n + 1 < places.len() {
        out.push(("down", at(n + 2)));
    }
    out
}

impl Sorted {
    fn spot(&self, n: usize) -> Spot {
        Spot {
            n,
            places: self.next.iter().map(|i| i.place.clone()).collect(),
        }
    }

    /// The one that's meant, whether it's the one on top, and where it stands among those that wait.
    fn find(&self, meant: impl Fn(&Item) -> bool) -> Option<(&Item, bool, Option<Spot>)> {
        if let Some(i) = self.first.as_ref().filter(|i| meant(i)) {
            return Some((i, true, None));
        }
        if let Some(n) = self.next.iter().position(&meant) {
            return Some((&self.next[n], false, Some(self.spot(n))));
        }
        let rest = self.beside.iter().chain(&self.failed).chain(&self.done);
        rest.into_iter()
            .find(|i| meant(i))
            .map(|i| (i, false, None))
    }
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
            Some(f) => fade::picture("picture", Some(f.clone()))
                .rounded_md()
                .or(tile())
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

/// What the buttons and the menus act on.
#[derive(Clone)]
struct Hands {
    library: Entity<Library>,
    jobs: Entity<Jobs>,
    links: Entity<downloads::Links>,
    engine: Arc<Engine>,
}

/// The same, held weakly, for a menu: it's made when it opens, of what there is then.
#[derive(Clone)]
struct Later {
    library: WeakEntity<Library>,
    jobs: WeakEntity<Jobs>,
    links: WeakEntity<downloads::Links>,
    engine: Arc<Engine>,
}

impl Later {
    fn hands(&self) -> Option<Hands> {
        Some(Hands {
            library: self.library.upgrade()?,
            jobs: self.jobs.upgrade()?,
            links: self.links.upgrade()?,
            engine: self.engine.clone(),
        })
    }
}

/// What a row stands for: its menu finds it again when it opens.
#[derive(Clone)]
enum Which {
    /// A piece of work, by its name.
    Job(String),
    Link(u64),
    /// A game that has an update.
    Update(i64),
    /// Work that's done, by its name.
    Finished(String),
    /// No row: the list itself.
    All,
}

impl Which {
    fn of(i: &Item) -> Which {
        match i.from {
            From::Job(_) => Which::Job(i.name.clone()),
            From::Link(id) => Which::Link(id),
        }
    }
}

/// The part of a menu something is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Go,
    Open,
    Away,
}

/// What a deed does.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// Something that can be done with a row. Its buttons and its right-click menu are drawn from the
/// same list, so they say and do the same.
struct Deed {
    id: &'static str,
    part: Part,
    icon: Lucide,
    words: SharedString,
    /// The row has a button for it too.
    button: bool,
    run: Run,
}

impl Deed {
    fn new(
        id: &'static str,
        part: Part,
        icon: Lucide,
        words: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Deed {
        Deed {
            id,
            part,
            icon,
            words: words.into(),
            button: false,
            run: Rc::new(run),
        }
    }

    fn button(mut self, button: bool) -> Deed {
        self.button = button;
        self
    }

    /// Its button: an icon that says itself on resting on it, or words where a row has room for them
    /// (Continue; Pause and Resume of the one on top).
    fn draw(&self, id: SharedString, large: bool) -> AnyElement {
        let run = self.run.clone();
        let button = controls::button(id).on_click(move |_, window, cx| run(window, cx));
        let words = self.words.clone();
        match self.id {
            "continue" => button
                .outline()
                .label(words)
                .tooltip(t("panels-continue-hint")),
            "pause" if large => button
                .outline()
                .icon(IconName::Pause)
                .label(words)
                .tooltip(t("downloads-pause-tip")),
            "resume" if large => button.primary().icon(IconName::Play).label(words),
            "mute" => button
                .ghost()
                .small()
                .icon(Icon::new(self.icon))
                .tooltip(words),
            _ => button.ghost().icon(Icon::new(self.icon)).tooltip(words),
        }
        .into_any_element()
    }
}

/// The deeds as a menu's lines, a line between its parts.
fn with_deeds(mut menu: PopupMenu, deeds: Vec<Deed>) -> PopupMenu {
    let mut last = None;
    for d in deeds {
        if last.is_some_and(|p| p != d.part) {
            menu = menu.item(PopupMenuItem::separator());
        }
        last = Some(d.part);
        let (run, away) = (d.run, d.part == Part::Away);
        menu = menu.item(
            controls::menu_item(Icon::new(d.icon), d.words, away)
                .on_click(move |_, window, cx| run(window, cx)),
        );
    }
    menu
}

/// Opens the folder a game is installed in: asked for then, the list doesn't have it.
fn open_game_folder(engine: &Arc<Engine>, id: i64, cx: &mut App) {
    let engine = engine.clone();
    cx.background_executor()
        .spawn(async move {
            let game = json!({ "game": format!("#{id}") });
            let info = engine
                .call(Caller::Window, "game.info", game)
                .map_err(|e| e.to_string())
                .and_then(|v| serde_json::from_value::<GameInfo>(v).map_err(|e| e.to_string()));
            match info {
                Ok(info) => {
                    if let Some(folder) = info.folder() {
                        menus::open_folder(folder);
                    }
                }
                Err(e) => log::warn!("game.info: {e}"),
            }
        })
        .detach();
}

/// Shows a game's page in Ludrift's window, brought forward: what asks may be in a window of its
/// own.
fn show_game(game: String, window: &mut Window, cx: &mut App) {
    let at = Open::game(Some(game));
    if cx.has_global::<crate::app::LudriftApp>() {
        // after this click: it may be in that very window
        cx.defer(move |cx| crate::app::show_window(at, cx));
    } else if let Some(shell) = goto::shell(cx) {
        shell.update(cx, |s, cx| s.open_at(at, window, cx)).ok();
    }
}

/// A finished file the desktop shows rather than runs: a program isn't started from here
/// ("Add a game" runs installers, in their own Windows folder).
fn opens(file: &str) -> bool {
    let kind = Path::new(file).extension().and_then(|e| e.to_str());
    kind.is_some_and(|k| {
        let programs = [
            "exe", "msi", "bat", "cmd", "sh", "run", "bin", "appimage", "desktop",
        ];
        !programs.iter().any(|p| k.eq_ignore_ascii_case(p))
    })
}

/// The games with an update that nothing works on.
fn updates<'a>(jobs: &Jobs, library: &'a Library) -> Vec<&'a data::Game> {
    library
        .games
        .iter()
        .filter(|g| g.installed && g.update.is_some())
        .filter(|g| {
            jobs.get(&g.name).is_none() && library.play.of(g.id, None) == crate::play::State::Idle
        })
        .collect()
}

impl Hands {
    fn later(&self) -> Later {
        Later {
            library: self.library.downgrade(),
            jobs: self.jobs.downgrade(),
            links: self.links.downgrade(),
            engine: self.engine.clone(),
        }
    }

    /// Does something to one of the line: `downloads.pause`, `downloads.resume`.
    fn line_action(
        &self,
        action: &'static str,
        i: &Item,
    ) -> impl Fn(&mut Window, &mut App) + use<> {
        let engine = self.engine.clone();
        let input = match (&i.from, &i.place) {
            // a link that failed stands in no line
            (From::Link(id), _) => json!({ "id": id }),
            (_, place) => json!({ "item": place }),
        };
        move |_, cx| act(&engine, action, input.clone(), cx)
    }

    /// Does something to a game in the library.
    fn game_action(
        &self,
        id: i64,
        what: fn(&mut Library, i64, &mut Context<Library>),
    ) -> impl Fn(&mut Window, &mut App) + use<> {
        let library = self.library.clone();
        move |_, cx| library.update(cx, |l, cx| what(l, id, cx))
    }

    fn folder_deed(&self, id: i64) -> Deed {
        let engine = self.engine.clone();
        Deed::new(
            "place",
            Part::Open,
            Lucide::FolderOpen,
            t("downloads-open-folder"),
            move |_, cx| open_game_folder(&engine, id, cx),
        )
    }

    fn show_deed(game: String) -> Deed {
        Deed::new(
            "show",
            Part::Open,
            Lucide::Library,
            t("downloads-show-game"),
            move |window, cx| show_game(game.clone(), window, cx),
        )
    }

    /// The finished ones go from the list.
    fn clear(&self) -> impl Fn(&mut Window, &mut App) + use<> {
        let (engine, jobs) = (self.engine.clone(), self.jobs.clone());
        move |_, cx| {
            act(&engine, "downloads.clear", Value::Null, cx);
            jobs.update(cx, |j, cx| {
                j.forget(None);
                cx.notify();
            });
        }
    }

    /// What can be done with a download now. `large`: it's the one on top; `spot`: where it stands
    /// among those that wait.
    fn deeds(&self, i: &Item, large: bool, spot: Option<&Spot>, library: &Library) -> Vec<Deed> {
        let mut out = Vec::new();
        // what moves it on
        if let (From::Job("installer"), Some(id)) = (&i.from, i.game) {
            let go = self.game_action(id, Library::installer_done);
            let words = t("panels-continue");
            out.push(Deed::new("continue", Part::Go, Lucide::Check, words, go).button(true));
        }
        if let Some(muted) = i.muted {
            let (jobs, engine) = (self.jobs.clone(), self.engine.clone());
            let icon = if muted {
                Lucide::VolumeX
            } else {
                Lucide::Volume2
            };
            let words = t(jobs::mute_words(muted));
            let run = move |_: &mut Window, cx: &mut App| jobs::mute(!muted, &jobs, &engine, cx);
            out.push(Deed::new("mute", Part::Go, icon, words, run).button(true));
        }
        if i.place.is_some() {
            match i.state {
                State::Paused => {
                    let run = self.line_action("downloads.resume", i);
                    let words = t("downloads-resume");
                    let deed = Deed::new("resume", Part::Go, Lucide::Play, words, run);
                    out.push(deed.button(true));
                }
                State::Waiting if !large => {
                    let run = self.line_action("downloads.resume", i);
                    let words = t("downloads-now");
                    let icon = Lucide::ArrowUpToLine;
                    out.push(Deed::new("now", Part::Go, icon, words, run).button(true));
                }
                _ => {}
            }
            // only the one on top has a button: a row's menu and a drag do for the others
            if matches!(i.state, State::Running | State::Waiting) {
                let run = self.line_action("downloads.pause", i);
                let words = t("downloads-pause");
                out.push(Deed::new("pause", Part::Go, Lucide::Pause, words, run).button(large));
            }
        }
        match i.state {
            State::Failed => {
                let run = self.line_action("downloads.resume", i);
                let words = t("downloads-retry");
                out.push(Deed::new("retry", Part::Go, Lucide::RotateCw, words, run).button(true));
            }
            State::Sending => {
                let run = self.line_action("downloads.pause", i);
                let words = t("downloads-stop-sending");
                let deed = Deed::new("stop-sending", Part::Go, Lucide::Pause, words, run);
                out.push(deed.button(true));
            }
            _ => {}
        }
        if let (Some(spot), Some(item)) = (spot, &i.place) {
            for (way, before) in reorder(spot.n, &spot.places) {
                let (icon, words) = match way {
                    "front" => (Lucide::ListStart, "downloads-make-next"),
                    "up" => (Lucide::ArrowUp, "downloads-move-up"),
                    _ => (Lucide::ArrowDown, "downloads-move-down"),
                };
                let mut input = json!({ "item": item });
                if let Some(before) = before {
                    input["before"] = before.into();
                }
                let engine = self.engine.clone();
                out.push(Deed::new(way, Part::Go, icon, t(words), move |_, cx| {
                    act(&engine, "downloads.place", input.clone(), cx)
                }));
            }
        }

        // what opens and copies
        out.extend(i.show.clone().map(Hands::show_deed));
        match &i.from {
            From::Link(_) => {
                let complete = matches!(i.state, State::Done | State::Sending);
                if let Some(file) = i.file.clone().filter(|f| complete && opens(f)) {
                    let words = t("downloads-open-file");
                    let run = move |_: &mut Window, _: &mut App| pages::open(&file);
                    let icon = Lucide::ExternalLink;
                    out.push(Deed::new("open", Part::Open, icon, words, run));
                }
                // a finished one's file, else where it's going
                let made = i.file.clone().filter(|_| complete);
                if let Some(at) = made.clone().or_else(|| i.folder.clone()) {
                    let words = t("downloads-open-folder");
                    let run = move |_: &mut Window, _: &mut App| menus::open_folder(&at);
                    let deed = Deed::new("place", Part::Open, Lucide::FolderOpen, words, run);
                    out.push(deed.button(made.is_some()));
                }
                if let Some(url) = i.url.clone() {
                    // a browser has nothing to do with a magnet link
                    if url.starts_with("http") {
                        let (there, words) = (url.clone(), t("menus-open-in-browser"));
                        let run = move |_: &mut Window, _: &mut App| pages::open(&there);
                        let icon = Lucide::ExternalLink;
                        out.push(Deed::new("web", Part::Open, icon, words, run));
                    }
                    let words = t("menus-copy-link");
                    let run = move |_: &mut Window, cx: &mut App| menus::copy(url.clone(), cx);
                    out.push(Deed::new("link", Part::Open, Lucide::Copy, words, run));
                }
            }
            From::Job(_) => {
                let there = |id| library.games.iter().any(|g| g.id == id && g.installed);
                out.extend(
                    i.game
                        .filter(|id| there(*id))
                        .map(|id| self.folder_deed(id)),
                );
                // a Proton or Wine build (as its picture says): where the builds are
                if i.game.is_none() && i.icon == Lucide::Layers {
                    let to = Goto::Compatibility;
                    let run = move |window: &mut Window, cx: &mut App| goto::open(to, window, cx);
                    let icon = Lucide::Settings;
                    out.push(Deed::new("builds", Part::Open, icon, to.label(), run));
                }
            }
        }
        if let (State::Failed, Some(why)) = (i.state, i.why.clone()) {
            let words = t("downloads-copy-error");
            let run = move |_: &mut Window, cx: &mut App| menus::copy(why.clone(), cx);
            out.push(Deed::new("error", Part::Open, Lucide::Copy, words, run));
        }

        // what takes it away; its words say what becomes of what there is
        let away = match i.from {
            From::Job(doing) => i.game.filter(|_| Job::stoppable(doing)).map(|id| {
                let stop = self.game_action(id, Library::cancel);
                Deed::new("stop", Part::Away, Lucide::X, Job::stop_hint(doing), stop)
            }),
            From::Link(_) => {
                let words = match i.state {
                    State::Done | State::Failed | State::Sending => t("downloads-remove"),
                    _ => t("downloads-cancel"),
                };
                let remove = self.line_action("downloads.remove", i);
                Some(Deed::new("stop", Part::Away, Lucide::X, words, remove))
            }
        };
        out.extend(away.map(|d| d.button(true)));
        out
    }

    /// What can be done with a game that has an update; `all`: every one that has.
    fn update_deeds(&self, id: i64, all: &[i64]) -> Vec<Deed> {
        let update = |ids: Vec<i64>| {
            let library = self.library.clone();
            move |_: &mut Window, cx: &mut App| {
                library.update(cx, |l, cx| ids.iter().for_each(|id| l.update(*id, cx)))
            }
        };
        let words = t("shell-update");
        let one = Deed::new(
            "update",
            Part::Go,
            Lucide::Download,
            words,
            update(vec![id]),
        );
        let mut out = vec![one.button(true)];
        if all.len() > 1 {
            let words = t("shell-update-all");
            let run = update(all.to_vec());
            out.push(Deed::new("all", Part::Go, Lucide::Layers, words, run));
        }
        out.push(Hands::show_deed(format!("#{id}")));
        out.push(self.folder_deed(id));
        out
    }

    /// What can be done with work that's done.
    fn finished_deeds(&self, f: &Finished, library: &Library) -> Vec<Deed> {
        let mut out = Vec::new();
        let game = library.games.iter().find(|g| g.name == f.name);
        let there = game.filter(|g| g.installed && f.what != "uninstall");
        if let Some(g) = there.filter(|g| library.play.of(g.id, None) == crate::play::State::Idle) {
            let play = self.game_action(g.id, Library::launch);
            let words = t("pages-play");
            out.push(Deed::new("play", Part::Go, Lucide::Play, words, play).button(true));
        }
        out.extend(game.map(|g| Hands::show_deed(format!("#{}", g.id))));
        out.extend(there.map(|g| self.folder_deed(g.id)));
        let (jobs, name) = (self.jobs.clone(), f.name.clone());
        let words = t("downloads-forget");
        let forget = move |_: &mut Window, cx: &mut App| {
            jobs.update(cx, |j, cx| {
                j.forget(Some(&name));
                cx.notify();
            })
        };
        out.push(Deed::new("forget", Part::Away, Lucide::X, words, forget));
        out
    }

    /// What can be done with the list as a whole.
    fn list_deeds(&self, sorted: &Sorted, jobs: &Jobs, library: &Library) -> Vec<Deed> {
        let line = |paused: bool| {
            let all = sorted.first.iter().chain(&sorted.next);
            all.chain(&sorted.beside)
                .any(|i| i.place.is_some() && (i.state == State::Paused) == paused)
        };
        let all = |action: &'static str| {
            let engine = self.engine.clone();
            move |_: &mut Window, cx: &mut App| act(&engine, action, json!({}), cx)
        };
        let add = |window: &mut Window, cx: &mut App| {
            if let Some(shell) = goto::shell(cx) {
                shell.update(cx, |s, cx| s.add_download(window, cx)).ok();
            }
        };
        let words = t("shell-add-download");
        let mut out = vec![Deed::new("add", Part::Go, Lucide::Plus, words, add)];
        if line(false) {
            let words = t("downloads-pause-all");
            let run = all("downloads.pause");
            out.push(Deed::new("pause-all", Part::Go, Lucide::Pause, words, run));
        }
        if line(true) {
            let words = t("downloads-resume-all");
            let run = all("downloads.resume");
            out.push(Deed::new("resume-all", Part::Go, Lucide::Play, words, run));
        }
        let waiting: Vec<i64> = updates(jobs, library).iter().map(|g| g.id).collect();
        if waiting.len() > 1 {
            let library = self.library.clone();
            let words = t("shell-update-all");
            let run = move |_: &mut Window, cx: &mut App| {
                library.update(cx, |l, cx| waiting.iter().for_each(|id| l.update(*id, cx)))
            };
            out.push(Deed::new(
                "update-all",
                Part::Go,
                Lucide::Layers,
                words,
                run,
            ));
        }
        let settings = |window: &mut Window, cx: &mut App| goto::open(Goto::Downloads, window, cx);
        let words = t("downloads-settings");
        out.push(Deed::new(
            "settings",
            Part::Open,
            Lucide::SlidersHorizontal,
            words,
            settings,
        ));
        if !sorted.done.is_empty() || !jobs.finished.is_empty() {
            let words = t("downloads-clear");
            let icon = Lucide::CircleMinus;
            out.push(Deed::new("clear", Part::Away, icon, words, self.clear()));
        }
        out
    }

    /// What there is to do now with what a menu was opened on.
    fn find(&self, which: &Which, cx: &App) -> Vec<Deed> {
        let (jobs, links, library) = (
            self.jobs.read(cx),
            self.links.read(cx),
            self.library.read(cx),
        );
        let all = sorted(jobs, links, library);
        let item = |meant: &dyn Fn(&Item) -> bool| {
            all.find(meant)
                .map(|(i, large, spot)| self.deeds(i, large, spot.as_ref(), library))
                .unwrap_or_default()
        };
        match which {
            Which::Job(name) => {
                item(&|i| matches!(i.from, From::Job(_)) && i.name == name.as_str())
            }
            Which::Link(id) => item(&|i| i.from == From::Link(*id)),
            Which::Update(id) => {
                let waiting: Vec<i64> = updates(jobs, library).iter().map(|g| g.id).collect();
                match waiting.contains(id) {
                    true => self.update_deeds(*id, &waiting),
                    false => Vec::new(),
                }
            }
            Which::Finished(name) => jobs
                .finished
                .iter()
                .find(|f| f.name == *name)
                .map(|f| self.finished_deeds(f, library))
                .unwrap_or_default(),
            Which::All => self.list_deeds(&all, jobs, library),
        }
    }

    /// The right-click menu of what `which` names.
    fn menu(
        &self,
        which: Which,
    ) -> impl Fn(PopupMenu, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu + use<>
    {
        let later = self.later();
        move |menu, _, cx| match later.hands() {
            Some(hands) => with_deeds(menu, hands.find(&which, cx)),
            None => menu,
        }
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
        let seconds = |id| tf(id, &[("seconds", Trace::SECONDS.into())]);
        let figure = |name: &'static str, mark: Option<Rgba>, value: String, tip: String| {
            let figure = div()
                .id(name)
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
                );
            help::hover(figure, tip)
        };
        // the figures there are: what isn't told isn't shown
        let mut figures = Vec::new();
        if running && i.bytes {
            let now = per_second(i.speed.unwrap_or_default());
            if i.drive {
                let tip = seconds("downloads-tip-drive");
                figures.push(figure("downloads-figure-disk", Some(color), now, tip));
            } else {
                let tip = seconds("downloads-tip-network");
                figures.push(figure("downloads-figure-network", Some(color), now, tip));
                figures.push(figure(
                    "downloads-figure-peak",
                    None,
                    per_second(i.trace.peak),
                    t("downloads-tip-peak").into(),
                ));
                figures.extend(i.trace.disk.back().map(|d| {
                    let line = theme::text();
                    let tip = t("downloads-tip-disk").into();
                    figure("downloads-figure-disk", Some(line), per_second(*d), tip)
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
                    fade::picture("wide", Some(wide.clone()))
                        .rounded_tl(px(ROUND))
                        // (the card shows through where it can't be read)
                        .or(div()),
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

    /// The one that downloads, large. `held`: it's paused and the others wait for it.
    fn first(&self, i: &Item, width: f32, held: bool, library: &Library) -> AnyElement {
        let small = width < 560.;
        let sizes = [data::size(i.done), data::size(i.total)];
        let far = div()
            .flex()
            .items_center()
            .gap_3()
            .text_sm()
            .font_features(tabular())
            .text_color(theme::text_dim())
            .child(
                div().flex_1().min_w_0().truncate().children(
                    i.amount()
                        .or_else(|| i.percent())
                        .map(|a| Said::new(a).figures(&sizes).draw()),
                ),
            )
            .children(i.time_left().map(|l| {
                let said = Said::new(tf("downloads-left", &[("time", l.clone().into())]));
                div().flex_none().child(said.figures(&[l]).draw())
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
        let mut state = Said::new(i.doing.to_string()).state(&i.doing, state_color(i.state));
        if let Some(why) = &i.why {
            state = state.then(why);
        }
        let state = div()
            .id("downloads-state")
            .min_w_0()
            .text_sm()
            .text_color(theme::text_soft())
            .child(state.draw());
        let buttons = self
            .deeds(i, true, None, library)
            .iter()
            .filter(|d| d.button)
            .map(|d| d.draw(i.id(d.id), true))
            .collect::<Vec<_>>();
        let card = div()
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
                                        controls::line("name", i.name.clone())
                                            .text_lg()
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(said(state, i.tip(held))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    // the last one's cross ends where the bar does
                                    .mr(px(-8.))
                                    .children(buttons),
                            ),
                    )
                    .child(bar(i.fraction(), 8., bar_color(i)))
                    .child(far),
            );
        menus::context(card, self.menu(Which::of(i))).into_any_element()
    }

    /// Any other, on a line.
    fn row(&self, i: &Item, spot: Option<&Spot>, library: &Library) -> Row {
        let shows = match i.state {
            State::Running | State::Paused => i.total > 0,
            State::Waiting | State::Failed => i.done > 0,
            State::Done | State::Sending => false,
        };
        let under = match (i.state, &i.why) {
            // that it failed, the heading says
            (State::Failed, Some(why)) => Said::new(why.clone()),
            (_, Some(why)) => i.said().then(why),
            _ => i.said(),
        };
        let color = match (i.state, &i.why) {
            (State::Failed, Some(_)) => theme::danger(),
            _ => theme::text_dim(),
        };
        let deeds = self.deeds(i, false, spot, library);
        Row {
            id: i.id("row"),
            lead: None,
            picture: picture(i.cover.as_ref(), i.icon, 36., 48.),
            name: i.name.clone(),
            under,
            color,
            tip: i.tip(false),
            bar: shows.then(|| bar(i.fraction(), 4., bar_color(i))),
            buttons: deeds
                .iter()
                .filter(|d| d.button)
                .map(|d| d.draw(i.id(d.id), false))
                .collect(),
        }
    }

    /// Those that wait for their turn: each can be dragged to another place.
    fn queue(&self, all: &Sorted, library: &Library) -> Vec<AnyElement> {
        let next = &all.next;
        let many = next.len() > 1;
        let rows = next.iter().enumerate().map(|(n, i)| {
            let mut row = self.row(i, Some(&all.spot(n)), library);
            let menu = self.menu(Which::of(i));
            let Some(item) = i.place.clone().filter(|_| many) else {
                return menus::context(row.draw(), menu).into_any_element();
            };
            let moving = Moving {
                item: item.clone(),
                name: i.name.clone(),
                from: n,
            };
            let after = next.get(n + 1).and_then(|i| i.place.clone());
            let engine = self.engine.clone();
            row.lead = Some(turn(n));
            let row = row
                .draw()
                .group("queued")
                .cursor_grab()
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
                });
            menus::context(row, menu).into_any_element()
        });
        rows.collect()
    }
}

/// A waiting one's turn: its number, and in its place a handle while the pointer is on the row.
fn turn(n: usize) -> AnyElement {
    let number = (n + 1).to_string();
    let shown = div()
        .text_xs()
        .font_features(tabular())
        .text_color(theme::text_dim())
        .group_hover("queued", |s| s.opacity(0.))
        .child(number.clone());
    let handle = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .opacity(0.)
        .group_hover("queued", |s| s.opacity(1.))
        .child(
            Icon::new(Lucide::GripVertical)
                .size(px(14.))
                .text_color(theme::text_dim()),
        );
    let slot = div()
        .id(("turn", n))
        .relative()
        .flex_none()
        .w(px(16.))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .child(shown)
        .child(handle);
    help::hover(slot, tf("downloads-turn", &[("number", number.into())])).into_any_element()
}

/// What's said under a name, with its tip on the words only: beside them a right click opens the
/// row's menu with nothing over it.
fn said(words: gpui_kit::Stateful<gpui_kit::Div>, tip: Option<SharedString>) -> gpui_kit::Div {
    let words = match tip {
        Some(tip) => help::hover(words, tip),
        None => words,
    };
    div().flex().min_w_0().child(words)
}

/// A line of a list: a picture, a name with what's said under it, its bar, its buttons.
struct Row {
    id: SharedString,
    /// Before the picture: a waiting one's turn.
    lead: Option<AnyElement>,
    picture: AnyElement,
    name: String,
    under: Said,
    color: Rgba,
    /// What its state means.
    tip: Option<SharedString>,
    bar: Option<gpui_kit::Div>,
    buttons: Vec<AnyElement>,
}

impl Row {
    fn draw(self) -> gpui_kit::Stateful<gpui_kit::Div> {
        let under = div()
            .id(SharedString::from(format!("{}-state", self.id)))
            .min_w_0()
            .text_xs()
            .font_features(tabular())
            .text_color(self.color)
            .child(self.under.draw());
        let under = said(under, self.tip);
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap_3()
            .pl_3()
            .when(self.lead.is_some(), |d| d.pl_2().gap_2())
            .pr_2()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .hover(|s| s.bg(faint(0.5, theme::hover())))
            .children(self.lead)
            .child(self.picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        controls::line("name", self.name)
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(under)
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

/// A list under its heading and how many it has, with a button beside it; `tip`: what the list is.
fn list(
    title: &'static str,
    tip: Option<&'static str>,
    button: Option<Button>,
    rows: Vec<AnyElement>,
) -> AnyElement {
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
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(rows.len().to_string()),
                )
                .children(tip.map(|tip| crate::store::info(title, t(tip))))
                .child(div().flex_1())
                .children(button),
        )
        .child(help::card().child(help::rows().children(rows)))
        .into_any_element()
}

/// A window or a page with nothing in it: what would be there, and how to get it there.
pub(crate) fn empty(
    icon: Lucide,
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    button: Option<Button>,
) -> AnyElement {
    let text = text.into();
    div()
        .flex_1()
        .min_h(px(160.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .child(Icon::new(icon).size(px(30.)).text_color(theme::text_dim()))
        .child(
            div()
                .text_sm()
                .text_center()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .when(!text.is_empty(), |d| {
            d.child(
                div()
                    .max_w(px(420.))
                    .text_sm()
                    .text_center()
                    .text_color(theme::text_soft())
                    .child(text),
            )
        })
        .children(button.map(|b| div().pt_1().child(b)))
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
        still(&mut self.still_downloads, || {
            (self.jobs.read(cx).clone(), self.links.read(cx).clone())
        });
        let (jobs, links) = match &self.still_downloads {
            Some((jobs, links)) => (jobs, links),
            None => (self.jobs.read(cx), self.links.read(cx)),
        };
        let library = self.library.read(cx);
        let hands = Hands {
            library: self.library.clone(),
            jobs: self.jobs.clone(),
            links: self.links.clone(),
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
        let held = jobs.line.held;
        body.extend(all.first.as_ref().map(|i| {
            let held = held && i.place.is_some();
            hands.first(i, width, held, library)
        }));
        let rows = |items: &[Item]| -> Vec<AnyElement> {
            let row = |i: &Item| {
                let row = hands.row(i, None, library).draw();
                menus::context(row, hands.menu(Which::of(i))).into_any_element()
            };
            items.iter().map(row).collect()
        };
        if !all.next.is_empty() {
            let queue = hands.queue(&all, library);
            let tip = Some("downloads-next-tip");
            body.push(list("downloads-next", tip, None, queue));
        }
        if !all.beside.is_empty() {
            let tip = Some("downloads-beside-tip");
            body.push(list("downloads-beside", tip, None, rows(&all.beside)));
        }
        if !all.failed.is_empty() {
            body.push(list("downloads-failed", None, None, rows(&all.failed)));
        }
        body.extend(self.updates_list(&hands, jobs, library));
        // the work done since Ludrift started, and the links: the latest first
        let mut finished: Vec<(u64, AnyElement)> = all
            .done
            .iter()
            .map(|i| {
                let row = rows(std::slice::from_ref(i)).remove(0);
                (i.at.unwrap_or_default(), row)
            })
            .chain(jobs.finished.iter().map(|f| {
                let row = finished_job(f, library, &hands).draw();
                let menu = hands.menu(Which::Finished(f.name.clone()));
                (f.at, menus::context(row, menu).into_any_element())
            }))
            .collect();
        finished.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        if !finished.is_empty() {
            let clear = hands.clear();
            let button = controls::button("links-clear")
                .ghost()
                .small()
                .label(t("downloads-clear"))
                .tooltip(t("downloads-clear-tip"))
                .on_click(move |_, window, cx| clear(window, cx));
            let rows = finished.into_iter().map(|(_, row)| row).collect();
            body.push(list("downloads-finished", None, Some(button), rows));
        }
        if body.is_empty() {
            let add = controls::button("downloads-empty-add")
                .small()
                .outline()
                .icon(IconName::Plus)
                .label(t("shell-add-download"))
                .on_click(cx.listener(|this, _, window, cx| this.add_download(window, cx)));
            body.push(empty(
                Lucide::Download,
                t("panels-nothing-downloading"),
                t("downloads-empty-text"),
                Some(add),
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
        let body = div()
            .id("downloads")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_5()
            .p_4()
            .children(body);
        // a right click beside the rows: what can be done with all of them
        let whole = div()
            .id("downloads-all")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(body);
        float::filled(popped, bar, menus::context(whole, hands.menu(Which::All))).into_any_element()
    }

    /// The installed games that have an update: each on its own, or all. They join the line.
    fn updates_list(&self, hands: &Hands, jobs: &Jobs, library: &Library) -> Option<AnyElement> {
        let waiting = updates(jobs, library);
        if waiting.is_empty() {
            return None;
        }
        let all: Vec<i64> = waiting.iter().map(|g| g.id).collect();
        let rows = waiting
            .iter()
            .map(|g| {
                let button = hands
                    .update_deeds(g.id, &all)
                    .into_iter()
                    .find(|d| d.button)
                    .map(|d| {
                        controls::button(("update", g.id as usize))
                            .outline()
                            .small()
                            .label(d.words)
                            .on_click(move |_, window, cx| (d.run)(window, cx))
                            .into_any_element()
                    });
                let row = Row {
                    id: format!("update-row-{}", g.id).into(),
                    lead: None,
                    picture: picture(g.art.cover.as_ref(), Lucide::Gamepad2, 36., 48.),
                    name: g.name.clone(),
                    under: Said::new(t("downloads-update-there")),
                    color: theme::text_soft(),
                    tip: None,
                    bar: None,
                    buttons: button.into_iter().collect(),
                };
                menus::context(row.draw(), hands.menu(Which::Update(g.id))).into_any_element()
            })
            .collect();
        let button = (all.len() > 1).then(|| {
            let library = hands.library.clone();
            let all = all.clone();
            controls::button("update-all")
                .outline()
                .small()
                .label(t("shell-update-all"))
                .on_click(move |_: &ClickEvent, _, cx| {
                    library.update(cx, |l, cx| all.iter().for_each(|id| l.update(*id, cx)))
                })
        });
        Some(list("shell-updates", None, button, rows))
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
        "ahead" => t("downloads-ahead"),
        "move" => t("downloads-moved"),
        "uninstall" => t("downloads-uninstalled"),
        _ => t("downloads-done"),
    };
    let size = f.bytes.map(data::size);
    let mut parts = vec![what.to_string()];
    parts.extend(size.clone());
    parts.push(notices::ago(f.at, notices::now()));
    let play = hands
        .finished_deeds(f, library)
        .into_iter()
        .find(|d| d.button)
        .map(|d| {
            controls::button(SharedString::from(format!("finished-play-{}", f.name)))
                .outline()
                .small()
                .icon(IconName::Play)
                .label(d.words)
                .on_click(move |_, window, cx| (d.run)(window, cx))
                .into_any_element()
        });
    Row {
        id: format!("finished-{}", f.name).into(),
        lead: None,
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
        under: Said::new(parts.join(" · "))
            .state(what, state_color(State::Done))
            .figures(size.as_slice()),
        color: theme::text_dim(),
        tip: None,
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
    fn states_and_figures_stand_out() {
        let said = link("paused", 50, 0).said();
        let marked: Vec<&str> = said
            .marks
            .iter()
            .map(|(r, _)| &said.text[r.clone()])
            .collect();
        assert_eq!(marked, ["Paused", "25%", "200 MB"]);
        let said = link("running", 50, 10).said();
        let marked: Vec<&str> = said
            .marks
            .iter()
            .map(|(r, _)| &said.text[r.clone()])
            .collect();
        assert_eq!(marked, ["Downloading", "25%", "10 MB/s", "15 s"]);
    }

    #[test]
    fn a_waiting_one_moves_a_place_or_to_the_front() {
        let places: Vec<Option<String>> = ["a", "b", "c"].map(|p| Some(p.into())).into();
        let to = |way, before: Option<&str>| (way, before.map(str::to_string));
        assert_eq!(reorder(0, &places), [to("down", Some("c"))]);
        assert_eq!(reorder(1, &places), [to("up", Some("a")), to("down", None)]);
        assert_eq!(
            reorder(2, &places),
            [to("front", Some("a")), to("up", Some("b"))]
        );
        assert!(reorder(0, &places[..1]).is_empty());
    }

    #[test]
    fn a_failed_one_says_what_to_do_and_programs_arent_opened() {
        assert_eq!(
            advice("The server doesn't have this file."),
            t("downloads-advice-missing")
        );
        assert_eq!(advice("No room on the drive."), t("downloads-advice-room"));
        assert_eq!(advice("It failed."), t("downloads-advice-retry"));
        assert!(opens("/x/A soundtrack.zip"));
        assert!(!opens("/x/setup.EXE") && !opens("/x/no-ending"));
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
