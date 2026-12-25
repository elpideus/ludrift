//! How a game was played, in its settings (`playtime.*`): the total time, how often it was launched,
//! when first and last, and its sessions by month. Each can be edited; what was recorded is kept, and
//! one click goes back to it. A row's buttons and its right-click menu do the same.

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::menus;
use crate::sift;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use ludrift_core::local;
use serde::Deserialize;
use serde_json::{Value, json};

/// The sessions listed at first.
const FEW: usize = 5;

/// How a game was played (`playtime.show`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct Played {
    #[serde(flatten)]
    now: Record,
    /// The numbers that were edited: `total`, `launches`, `first`, `last`.
    edited: Vec<String>,
    recorded: Record,
    /// The newest first.
    sessions: Vec<Session>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct Record {
    minutes: u64,
    launches: u64,
    first_played: Option<i64>,
    last_played: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct Session {
    /// None: another computer recorded it, and it's changed there.
    session: Option<i64>,
    store: Option<String>,
    started: i64,
    ended: Option<i64>,
    minutes: u64,
    running: bool,
    by_hand: bool,
    removed: bool,
    was_started: Option<i64>,
    was_ended: Option<i64>,
}

/// One of the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Number {
    Total,
    Launches,
    First,
    Last,
}

impl Number {
    const ALL: [Number; 4] = [Number::Total, Number::Launches, Number::First, Number::Last];

    /// As the actions name it.
    fn key(self) -> &'static str {
        match self {
            Number::Total => "total",
            Number::Launches => "launches",
            Number::First => "first",
            Number::Last => "last",
        }
    }

    fn label(self) -> &'static str {
        t(match self {
            Number::Total => "play-times-total",
            Number::Launches => "play-times-launches",
            Number::First => "play-times-first",
            Number::Last => "play-times-last",
        })
    }

    /// The number of a record; none: it wasn't recorded.
    fn known(self, r: &Record) -> Option<String> {
        match self {
            Number::Total => Some(span(r.minutes)),
            // Steam's games: played, and no start of theirs is known
            Number::Launches if r.launches == 0 && r.minutes > 0 => None,
            Number::Launches => Some(r.launches.to_string()),
            Number::First => r.first_played.map(data::when),
            Number::Last => r.last_played.map(data::when),
        }
    }

    /// The same, in words.
    fn words(self, r: &Record) -> String {
        let unknown = || t("play-times-unknown").into();
        self.known(r).unwrap_or_else(unknown)
    }
}

/// What can be done with a number or a session: its buttons and its right-click menu offer these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Edit,
    /// Back to what was recorded.
    AsRecorded,
    /// A removed session counts again.
    PutBack,
    Remove,
}

impl Do {
    fn words(self) -> &'static str {
        t(match self {
            Do::Edit => "play-times-edit",
            Do::AsRecorded => "play-times-undo",
            Do::PutBack => "play-times-put-back",
            Do::Remove => "play-times-remove",
        })
    }

    fn icon(self) -> Icon {
        match self {
            Do::Edit => Icon::new(Lucide::Pencil),
            Do::AsRecorded | Do::PutBack => Icon::new(IconName::Undo2),
            Do::Remove => Icon::new(Lucide::Trash),
        }
    }
}

/// What a session offers, in the order of its buttons. One another computer recorded, or that runs
/// now, offers nothing.
fn session_dos(s: &Session) -> Vec<Do> {
    if s.session.is_none() || s.running {
        return Vec::new();
    }
    if s.removed {
        return vec![Do::PutBack];
    }
    let back = s.was_started.map(|_| Do::AsRecorded);
    back.into_iter().chain([Do::Edit, Do::Remove]).collect()
}

/// Whose computer's sessions show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Computer {
    #[default]
    All,
    This,
    Other,
}

impl Computer {
    const ALL: [Computer; 3] = [Computer::All, Computer::This, Computer::Other];

    fn words(self) -> &'static str {
        t(match self {
            Computer::All => "play-times-computer-all",
            Computer::This => "play-times-computer-this",
            Computer::Other => "play-times-computer-other",
        })
    }

    /// Only one this computer recorded has a number to change it by.
    fn takes(self, s: &Session) -> bool {
        match self {
            Computer::All => true,
            Computer::This => s.session.is_some(),
            Computer::Other => s.session.is_none(),
        }
    }
}

/// What a month's sessions come to: how many count, and their minutes.
fn totals<'a>(sessions: impl Iterator<Item = &'a Session>) -> (usize, u64) {
    let counted = sessions.filter(|s| !s.removed);
    counted.fold((0, 0), |(n, m), s| (n + 1, m + s.minutes))
}

/// The month a session began in, by the clock here: its year and number.
fn month_of(s: &Session) -> (i32, i32) {
    let at = local::of(s.started);
    (at.year, at.month)
}

/// What's being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Number(Number),
    /// A session, by its number.
    Session(i64),
    NewSession,
}

/// An edit at work: its boxes (hours and minutes; a number; a date; a start and an end).
struct Edit {
    of: Of,
    boxes: Vec<Entity<InputState>>,
    error: Option<String>,
    _subs: Vec<Subscription>,
}

pub struct PlayTimes {
    about: Entity<About>,
    played: Option<Played>,
    edit: Option<Edit>,
    /// Every session is listed, not only the last few.
    all: bool,
    /// The removed ones too.
    removed: bool,
    computer: Computer,
    error: Option<String>,
    busy: bool,
}

/// A time span to the minute: "45 min", "12 h", "12 h 5 min".
fn span(minutes: u64) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    match (h, m) {
        (0, m) => tf("play-times-minutes", &[("minutes", m.into())]),
        (h, 0) => tf("play-times-hours", &[("hours", h.into())]),
        (h, m) => tf(
            "play-times-both",
            &[("hours", h.into()), ("minutes", m.into())],
        ),
    }
}

/// The minutes typed as hours and minutes; an empty box counts as none.
fn minutes_of(hours: &str, minutes: &str) -> Option<u64> {
    let number = |s: &str| match s.trim() {
        "" => Some(0),
        s => s.parse::<u32>().ok().map(u64::from),
    };
    let all = number(hours)? * 60 + number(minutes)?;
    u32::try_from(all).ok().map(u64::from)
}

/// The end of a session as it's told beside its start: only the time of day on the same day.
fn until(started: i64, ended: i64) -> String {
    let (from, to) = (local::of(started), local::of(ended));
    match (from.year, from.month, from.day) == (to.year, to.month, to.day) {
        true => format!("{:02}:{:02}", to.hour, to.minute),
        false => data::when(ended),
    }
}

impl PlayTimes {
    pub fn new(about: &Entity<About>, cx: &mut App) -> Entity<PlayTimes> {
        game_about::part(about, cx, |cx| {
            cx.subscribe(about, |this: &mut PlayTimes, _, _: &Fresh, cx| {
                this.load(cx)
            })
            .detach();
            let times = PlayTimes {
                about: about.clone(),
                played: None,
                edit: None,
                all: false,
                removed: false,
                computer: Computer::All,
                error: None,
                busy: false,
            };
            times.load(cx);
            times
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let p = this.read(cx);
        let sessions = p.played.as_ref().map_or(1, |played| {
            let listed = p.listed(played);
            let months: std::collections::BTreeSet<_> = listed.iter().map(month_of).collect();
            listed.len() + months.len()
        });
        Part::new(
            this.clone(),
            // its own heading, and the last row's buttons
            Number::ALL.len() + sessions + 2,
            &[
                t("play-times-title"),
                t("play-times-sessions"),
                t("play-times-find"),
                Number::Total.label(),
                Number::Launches.label(),
                Number::First.label(),
                Number::Last.label(),
            ],
        )
    }

    fn load(&self, cx: &mut Context<Self>) {
        game_about::ask(
            &self.about,
            "playtime.show",
            cx,
            |this: &mut PlayTimes, r: Result<Played, String>, _| match r {
                Ok(p) => {
                    this.played = Some(p);
                    this.error = None;
                }
                Err(e) => this.error = Some(e),
            },
        );
    }

    /// Runs one of the actions; each gives the record as it is then. What's wrong with an edit is
    /// said under it.
    fn act(&mut self, action: &'static str, input: Value, cx: &mut Context<Self>) {
        self.busy = true;
        self.error = None;
        let done = |this: &mut PlayTimes, r: Result<Played, String>, cx: &mut Context<Self>| {
            this.busy = false;
            match (r, &mut this.edit) {
                (Ok(p), _) => {
                    this.played = Some(p);
                    this.edit = None;
                    // the page and the list say it too
                    this.about.update(cx, |a, cx| a.load(cx));
                }
                (Err(e), Some(edit)) => edit.error = Some(e),
                (Err(e), None) => this.error = Some(e),
            }
        };
        let engine = self.about.read(cx).engine.clone();
        data::call(&engine, action, input, cx, done);
        cx.notify();
    }

    fn game(&self, cx: &App) -> String {
        data::reference(self.about.read(cx).id)
    }

    /// The sessions of the computer that's picked, removed ones too when they show.
    fn picked<'a>(&'a self, played: &'a Played) -> impl Iterator<Item = &'a Session> {
        let shows = |s: &&Session| (self.removed || !s.removed) && self.computer.takes(s);
        played.sessions.iter().filter(shows)
    }

    /// The sessions shown now.
    fn listed(&self, played: &Played) -> Vec<Session> {
        self.picked(played)
            .take(if self.all { usize::MAX } else { FEW })
            .cloned()
            .collect()
    }

    /// There are sessions of this computer and of others: which to show is worth asking.
    fn several_computers(played: &Played) -> bool {
        let has = |other: bool| played.sessions.iter().any(|s| s.session.is_none() == other);
        has(true) && has(false)
    }

    // ---- editing ----

    /// Opens an edit, its boxes with what's there now.
    fn start(&mut self, of: Of, window: &mut Window, cx: &mut Context<Self>) {
        let Some(played) = &self.played else { return };
        let typed = |at: i64| local::of(at).to_string();
        let now = crate::notices::now() as i64;
        let r = &played.now;
        // what's in each box, and what shows in it while it's empty
        let boxes: Vec<(String, String)> = match of {
            Of::Number(Number::Total) => vec![
                ((r.minutes / 60).to_string(), "0".into()),
                ((r.minutes % 60).to_string(), "0".into()),
            ],
            Of::Number(Number::Launches) => vec![(r.launches.to_string(), "0".into())],
            Of::Number(Number::First) => {
                vec![(r.first_played.map(typed).unwrap_or_default(), typed(now))]
            }
            Of::Number(Number::Last) => {
                vec![(r.last_played.map(typed).unwrap_or_default(), typed(now))]
            }
            Of::NewSession => vec![
                (String::new(), typed(now - 3600)),
                (String::new(), typed(now)),
            ],
            Of::Session(id) => {
                let Some(s) = played.sessions.iter().find(|s| s.session == Some(id)) else {
                    return;
                };
                vec![
                    (typed(s.started), typed(now - 3600)),
                    (s.ended.map(typed).unwrap_or_default(), typed(now)),
                ]
            }
        };
        let boxes: Vec<Entity<InputState>> = boxes
            .into_iter()
            .map(|(text, hint)| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(text)
                })
            })
            .collect();
        let _subs = boxes
            .iter()
            .map(|b| {
                cx.subscribe(b, |this, _, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        this.save(cx);
                    }
                })
            })
            .collect();
        boxes[0].update(cx, |b, cx| b.focus(window, cx));
        self.error = None;
        self.edit = Some(Edit {
            of,
            boxes,
            error: None,
            _subs,
        });
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some((edit, played)) = self.edit.as_ref().zip(self.played.as_ref()) else {
            return;
        };
        let typed: Vec<String> = edit
            .boxes
            .iter()
            .map(|b| b.read(cx).value().trim().to_string())
            .collect();
        let game = self.game(cx);
        let input = match edit.of {
            Of::Number(Number::Total) => minutes_of(&typed[0], &typed[1])
                .map(|m| ("playtime.set", json!({ "game": game, "minutes": m }))),
            Of::Number(Number::Launches) => typed[0]
                .parse::<u32>()
                .ok()
                .map(|n| ("playtime.set", json!({ "game": game, "launches": n }))),
            Of::Number(n) => Some(("playtime.set", json!({ "game": game, n.key(): typed[0] }))),
            Of::NewSession => Some((
                "playtime.add-session",
                json!({ "game": game, "started": typed[0], "ended": typed[1] }),
            )),
            Of::Session(id) => {
                // only what was changed: a time typed has no seconds
                let s = played.sessions.iter().find(|s| s.session == Some(id));
                let was = |at: Option<i64>| at.map(|a| local::of(a).to_string());
                let new = |text: &str, at: Option<i64>| {
                    (was(at).as_deref() != Some(text)).then(|| text.to_string())
                };
                Some((
                    "playtime.change-session",
                    json!({
                        "session": id,
                        "started": new(&typed[0], s.map(|s| s.started)),
                        "ended": new(&typed[1], s.and_then(|s| s.ended)),
                    }),
                ))
            }
        };
        match input {
            Some((action, input)) => self.act(action, input, cx),
            None => {
                if let Some(e) = &mut self.edit {
                    e.error = Some(t("play-times-not-a-number").into());
                }
                cx.notify();
            }
        }
    }

    /// The boxes of the edit at work, with Save and Cancel, and what's wrong with it.
    fn form(&self, edit: &Edit, cx: &mut Context<Self>) -> AnyElement {
        let words = |id: &'static str| div().text_sm().text_color(theme::text_dim()).child(t(id));
        let (width, before, after): (f32, [Option<&'static str>; 2], [Option<&'static str>; 2]) =
            match edit.of {
                Of::Number(Number::Total) => (
                    72.,
                    [None; 2],
                    [Some("play-times-h"), Some("play-times-min")],
                ),
                Of::Number(Number::Launches) => (90., [None; 2], [None; 2]),
                Of::Number(_) => (160., [None; 2], [None; 2]),
                Of::Session(_) | Of::NewSession => (
                    160.,
                    [Some("play-times-from"), Some("play-times-to")],
                    [None; 2],
                ),
            };
        let boxes = edit.boxes.iter().enumerate().map(|(n, b)| {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .children(before[n].map(words))
                .child(div().w(px(width)).child(Input::new(b).small()))
                .children(after[n].map(words))
        });
        let label = match edit.of {
            Of::Number(n) => n.label(),
            Of::Session(_) => t("play-times-session-change"),
            Of::NewSession => t("play-times-session-new"),
        };
        div()
            .flex()
            .flex_col()
            .justify_center()
            .gap_2()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_x_3()
                    .gap_y_2()
                    .child(div().flex_1().min_w(px(120.)).text_sm().child(label))
                    .children(boxes)
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                controls::button("play-times-cancel")
                                    .ghost()
                                    .small()
                                    .label(t("play-times-cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.edit = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                controls::button("play-times-save")
                                    .primary()
                                    .small()
                                    .label(t("play-times-save"))
                                    .loading(self.busy)
                                    .off(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            ),
                    ),
            )
            .children(
                edit.error
                    .clone()
                    .map(|e| div().text_xs().text_color(theme::danger()).child(e)),
            )
            .into_any_element()
    }

    /// The edit at work, when it's of this.
    fn form_of(&self, of: Of, cx: &mut Context<Self>) -> Option<AnyElement> {
        let edit = self.edit.as_ref().filter(|e| e.of == of)?;
        Some(self.form(edit, cx))
    }

    // ---- what it shows ----

    /// A small button of a row.
    fn icon(&self, id: String, icon: impl Into<Icon>, tip: &'static str) -> Button {
        controls::button(SharedString::from(id))
            .ghost()
            .small()
            .icon(icon)
            .tooltip(tip)
            .off(self.busy)
    }

    fn run_number(&mut self, what: Do, n: Number, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Edit => self.start(Of::Number(n), window, cx),
            _ => {
                let game = self.game(cx);
                let input = json!({ "game": game, "number": n.key() });
                self.act("playtime.as-recorded", input, cx)
            }
        }
    }

    fn run_session(&mut self, what: Do, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let session = json!({ "session": id });
        match what {
            Do::Edit => self.start(Of::Session(id), window, cx),
            Do::AsRecorded | Do::PutBack => self.act("playtime.put-back", session, cx),
            Do::Remove => self.act("playtime.remove-session", session, cx),
        }
    }

    fn number(&self, n: Number, played: &Played, cx: &mut Context<Self>) -> AnyElement {
        if let Some(form) = self.form_of(Of::Number(n), cx) {
            return form;
        }
        let edited = played.edited.iter().any(|e| e == n.key());
        let recorded = edited.then(|| {
            tf(
                "play-times-recorded",
                &[("what", n.words(&played.recorded).into())],
            )
        });
        let help = match n {
            Number::Total => t("play-times-total-help"),
            Number::Launches => t("play-times-launches-help"),
            Number::First | Number::Last => "",
        };
        let dos: Vec<Do> = edited
            .then_some(Do::AsRecorded)
            .into_iter()
            .chain([Do::Edit])
            .collect();
        let buttons = dos.iter().map(|&what| {
            let id = match what {
                Do::Edit => format!("play-times-edit-{}", n.key()),
                _ => format!("play-times-undo-{}", n.key()),
            };
            self.icon(id, what.icon(), what.words()).on_click(
                cx.listener(move |this, _, window, cx| this.run_number(what, n, window, cx)),
            )
        });
        let buttons: Vec<_> = buttons.collect();
        let words = n.words(&played.now);
        let row = help::row(
            Label::new(format!("play-times-{}", n.key()), n.label())
                .detail(recorded.unwrap_or_default())
                .help(help),
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .pr_1()
                        .text_sm()
                        .map(|d| match n.known(&played.now) {
                            Some(_) => d.font_weight(FontWeight::SEMIBOLD),
                            None => d.text_color(theme::text_dim()),
                        })
                        .child(words.clone()),
                )
                .children(buttons),
        );
        let this = cx.entity().downgrade();
        let copied = format!("{}: {words}", n.label());
        menus::context(
            div()
                .id(SharedString::from(format!("play-times-row-{}", n.key())))
                .child(row),
            move |menu, _, cx| number_menu(menu, &this, n, &dos, &copied, cx),
        )
        .into_any_element()
    }

    /// What a session's row says under when it started.
    fn said(&self, s: &Session, cx: &App) -> Vec<String> {
        let mut said = vec![match s.ended {
            Some(e) => tf("play-times-until", &[("end", until(s.started, e).into())]),
            None if s.running => t("play-times-running").into(),
            None => t("play-times-no-end").into(),
        }];
        // which copy it was, when there are several
        let stores = self.about.read(cx).info.as_ref().map_or(0, |i| {
            i.copies.iter().filter(|c| c.store != "custom").count()
        });
        let store = s.store.as_deref().filter(|s| stores > 1 && *s != "custom");
        said.extend(store.map(data::store_label));
        if let Some(from) = s.was_started {
            let was = match s.was_ended {
                Some(e) => tf(
                    "play-times-from-to",
                    &[
                        ("start", data::when(from).into()),
                        ("end", until(from, e).into()),
                    ],
                ),
                None => data::when(from),
            };
            said.push(tf("play-times-recorded", &[("what", was.into())]));
        }
        said
    }

    fn session(&self, n: usize, s: &Session, cx: &mut Context<Self>) -> AnyElement {
        if let Some(form) = s.session.and_then(|id| self.form_of(Of::Session(id), cx)) {
            return form;
        }
        let said = self.said(s, cx);
        let length = s.ended.map(|_| span(s.minutes));
        let badge = if s.removed {
            Some(t("play-times-removed"))
        } else if s.session.is_none() {
            Some(t("play-times-elsewhere"))
        } else {
            s.by_hand.then(|| t("play-times-by-hand"))
        };
        let help = match s.session {
            None => t("play-times-elsewhere-help"),
            Some(_) => "",
        };
        let dos = session_dos(s);
        let buttons = dos.iter().map(|&what| {
            let id = s.session.unwrap_or_default();
            let tag = match what {
                Do::Edit => "change",
                Do::Remove => "remove",
                Do::AsRecorded | Do::PutBack => "back",
            };
            self.icon(format!("play-times-{tag}-{id}"), what.icon(), what.words())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.run_session(what, id, window, cx)),
                )
        });
        let buttons: Vec<_> = buttons.collect();
        let row = help::row(
            Label::new(format!("play-times-session-{n}"), data::when(s.started))
                .detail(said.join(" · "))
                .badge(badge, false)
                .help(help)
                .dim(s.removed),
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(length.clone().map(|l| {
                    div()
                        .pr_1()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(l)
                }))
                .children(buttons),
        );
        let copied: Vec<String> = std::iter::once(data::when(s.started))
            .chain(said)
            .chain(length)
            .collect();
        let (this, id, copied) = (cx.entity().downgrade(), s.session, copied.join(" · "));
        menus::context(
            div()
                .id(ElementId::NamedInteger(
                    "play-times-session".into(),
                    n as u64,
                ))
                .child(row),
            move |menu, _, cx| session_menu(menu, &this, id, &dos, &copied, cx),
        )
        .into_any_element()
    }

    /// A month over its sessions: how many, and how long. `top`: the card begins with it.
    fn month(&self, month: (i32, i32), top: bool, played: &Played) -> AnyElement {
        let of = self.picked(played).filter(|s| month_of(s) == month);
        let (count, minutes) = totals(of);
        let name = tf(
            "play-times-month",
            &[
                ("month", month.1.into()),
                ("year", month.0.to_string().into()),
            ],
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_t_1()
            .border_color(theme::edge())
            .bg(theme::control())
            // the card's round corners don't cut what's in it
            .when(top, |d| d.rounded_t_lg())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(tf("play-times-month-count", &[("count", count.into())])),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(span(minutes)),
            )
            .into_any_element()
    }

    /// The button that picks whose computer's sessions show.
    fn computer_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let now = self.computer;
        controls::button("play-times-computer")
            .ghost()
            .small()
            .label(now.words())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for which in Computer::ALL {
                    let this = this.clone();
                    menu = menu.item(controls::menu_choice(which.words(), which == now).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.computer = which;
                                cx.notify();
                            })
                            .ok();
                        },
                    ));
                }
                menu
            })
    }

    /// The sessions by month: the last few, or all of them, and adding one.
    fn sessions(&self, played: &Played, cx: &mut Context<Self>) -> AnyElement {
        let listed = self.listed(played);
        let gone = played
            .sessions
            .iter()
            .filter(|s| s.removed && self.computer.takes(s))
            .count();
        let all = self.picked(played).count();
        let link =
            |id: &'static str, label: String| controls::button(id).ghost().small().label(label);
        let more = (all > FEW).then(|| {
            let label = match self.all {
                true => t("play-times-fewer").to_string(),
                false => tf("play-times-all", &[("count", all.into())]),
            };
            link("play-times-all", label).on_click(cx.listener(|this, _, _, cx| {
                this.all = !this.all;
                cx.notify();
            }))
        });
        let removed = (gone > 0).then(|| {
            let label = match self.removed {
                true => t("play-times-hide-removed").to_string(),
                false => tf("play-times-show-removed", &[("count", gone.into())]),
            };
            link("play-times-show-removed", label).on_click(cx.listener(|this, _, _, cx| {
                this.removed = !this.removed;
                cx.notify();
            }))
        });
        let computer = Self::several_computers(played).then(|| self.computer_button(cx));
        let end = self.form_of(Of::NewSession, cx).unwrap_or_else(|| {
            help::plain(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        controls::button("play-times-add")
                            // its own margin in the row's
                            .ml(px(-8.))
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label(t("play-times-add"))
                            .off(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start(Of::NewSession, window, cx)
                            })),
                    )
                    .children(computer)
                    .children(more)
                    .children(removed),
            )
        });
        let this = cx.entity().downgrade();
        let shown = (self.computer != Computer::All).then(|| {
            let back = this.clone();
            sift::InUse::new(self.computer.words(), move |_, cx| {
                back.update(cx, |p, cx| p.show_all_computers(cx)).ok();
            })
        });
        let chips = sift::bar(
            "play-times-in-use",
            shown.into_iter().collect(),
            move |_, cx| {
                this.update(cx, |p, cx| p.show_all_computers(cx)).ok();
            },
        );
        let empty = match self.computer {
            Computer::All => "play-times-no-sessions",
            Computer::This => "play-times-none-here",
            Computer::Other => "play-times-none-elsewhere",
        };
        let mut rows = Vec::new();
        let mut month = None;
        for (n, s) in listed.iter().enumerate() {
            let of = month_of(s);
            if month != Some(of) {
                month = Some(of);
                rows.push(self.month(of, chips.is_none() && rows.is_empty(), played));
            }
            rows.push(self.session(n, s, cx));
        }
        help::rows()
            .children(chips.map(help::plain))
            .when(listed.is_empty(), |d| {
                d.child(help::note(t(empty), theme::text_dim()))
            })
            .children(rows)
            .child(end)
            .into_any_element()
    }

    fn show_all_computers(&mut self, cx: &mut Context<Self>) {
        self.computer = Computer::All;
        cx.notify();
    }
}

impl Render for PlayTimes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let played = self.played.clone();
        // it couldn't be read: only why
        let failed = played.is_none() && self.error.is_some();
        let numbers = played.as_ref().map(|p| {
            help::rows()
                .children(Number::ALL.map(|n| self.number(n, p, cx)))
                .into_any_element()
        });
        let sessions = played.as_ref().map(|p| self.sessions(p, cx));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(help::group(
                t("play-times-title"),
                div()
                    .flex()
                    .flex_col()
                    .when(!failed, |d| {
                        d.child(fade::swap("play-times", numbers, || game_about::bones(4)))
                    })
                    .children(error_note(self.error.as_ref())),
            ))
            .when(!failed, |d| {
                d.child(help::group(
                    t("play-times-sessions"),
                    fade::swap("play-times-list", sessions, || game_about::bones(2)),
                ))
            })
    }
}

/// A menu's items for what a row offers: edits first, then copy, then what takes away.
fn row_items(
    menu: PopupMenu,
    dos: &[Do],
    busy: bool,
    copied: &str,
    run: impl Fn(Do, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let item = |what: Do| {
        let run = run.clone();
        controls::menu_item(what.icon(), what.words(), what == Do::Remove)
            .disabled(busy)
            .on_click(move |_, window, cx| run(what, window, cx))
    };
    let mut menu = menu;
    let mut first = dos.to_vec();
    first.sort_by_key(|d| *d != Do::Edit);
    for &what in first.iter().filter(|d| **d != Do::Remove) {
        menu = menu.item(item(what));
    }
    menu = menu.item(menus::copy_item(t("play-times-copy"), copied));
    match dos.contains(&Do::Remove) {
        true => menu.separator().item(item(Do::Remove)),
        false => menu,
    }
}

fn number_menu(
    menu: PopupMenu,
    this: &WeakEntity<PlayTimes>,
    n: Number,
    dos: &[Do],
    copied: &str,
    cx: &App,
) -> PopupMenu {
    let busy = this.upgrade().is_some_and(|t| t.read(cx).busy);
    let this = this.clone();
    row_items(menu, dos, busy, copied, move |what, window, cx| {
        this.update(cx, |t, cx| t.run_number(what, n, window, cx))
            .ok();
    })
}

fn session_menu(
    menu: PopupMenu,
    this: &WeakEntity<PlayTimes>,
    id: Option<i64>,
    dos: &[Do],
    copied: &str,
    cx: &App,
) -> PopupMenu {
    let busy = this.upgrade().is_some_and(|t| t.read(cx).busy);
    let this = this.clone();
    row_items(menu, dos, busy, copied, move |what, window, cx| {
        let Some(id) = id else { return };
        this.update(cx, |t, cx| t.run_session(what, id, window, cx))
            .ok();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_are_told_to_the_minute() {
        assert_eq!(span(0), "0 min");
        assert_eq!(span(45), "45 min");
        assert_eq!(span(120), "2 h");
        assert_eq!(span(725), "12 h 5 min");
    }

    #[test]
    fn hours_and_minutes_are_typed_as_one() {
        assert_eq!(minutes_of("2", "5"), Some(125));
        assert_eq!(minutes_of("", "90"), Some(90));
        assert_eq!(minutes_of(" 3 ", ""), Some(180));
        assert_eq!(minutes_of("-1", "0"), None);
        assert_eq!(minutes_of("two", "0"), None);
        assert_eq!(minutes_of("4000000000", "0"), None);
    }

    #[test]
    fn a_session_ends_at_a_time_or_on_another_day() {
        let start = local::parse("2026-12-22 23:12").unwrap();
        assert_eq!(until(start, start + 600), "23:22");
        assert_eq!(until(start, start + 3600), "23 Dec 2026, 00:12");
    }

    #[test]
    fn a_session_offers_what_can_be_done_with_it() {
        let s = Session {
            session: Some(1),
            ..Session::default()
        };
        assert_eq!(session_dos(&s), [Do::Edit, Do::Remove]);
        let changed = Session {
            was_started: Some(5),
            ..s.clone()
        };
        assert_eq!(
            session_dos(&changed),
            [Do::AsRecorded, Do::Edit, Do::Remove]
        );
        let removed = Session {
            removed: true,
            ..s.clone()
        };
        assert_eq!(session_dos(&removed), [Do::PutBack]);
        let running = Session { running: true, ..s };
        assert!(session_dos(&running).is_empty());
        assert!(session_dos(&Session::default()).is_empty());
    }

    #[test]
    fn a_months_sessions_add_up_without_the_removed() {
        let at = |text: &str, minutes, removed, session| Session {
            session,
            started: local::parse(text).unwrap(),
            minutes,
            removed,
            ..Session::default()
        };
        let all = [
            at("2026-12-20 10:00", 30, false, Some(1)),
            at("2026-12-02 10:00", 60, true, Some(2)),
            at("2026-12-01 10:00", 15, false, None),
            at("2026-11-30 23:59", 5, false, Some(3)),
        ];
        assert_eq!(month_of(&all[0]), (2026, 12));
        assert_eq!(month_of(&all[3]), (2026, 11));
        let december = all.iter().filter(|s| month_of(s) == (2026, 12));
        assert_eq!(totals(december), (2, 45));
        let this: Vec<_> = all.iter().filter(|s| Computer::This.takes(s)).collect();
        assert_eq!(this.len(), 3);
        let other: Vec<_> = all.iter().filter(|s| Computer::Other.takes(s)).collect();
        assert_eq!(other.len(), 1);
    }

    #[test]
    fn a_steam_games_launches_arent_known() {
        let played = |minutes, launches| Record {
            minutes,
            launches,
            ..Record::default()
        };
        assert_eq!(Number::Launches.words(&played(90, 0)), "Not recorded");
        assert_eq!(Number::Launches.words(&played(0, 0)), "0");
        assert_eq!(Number::Launches.words(&played(90, 3)), "3");
        assert_eq!(Number::First.words(&played(90, 0)), "Not recorded");
    }
}
