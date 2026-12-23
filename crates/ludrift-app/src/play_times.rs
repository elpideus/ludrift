//! How a game was played, in its settings (`playtime.*`): the total time, how often it was launched,
//! when first and last, and its sessions. Each can be edited; what was recorded is kept, and one click
//! goes back to it.

use crate::controls::{self, Off as _};
use crate::data;
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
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

    /// The number of a record, in words.
    fn words(self, r: &Record) -> String {
        let date = |d: Option<i64>| d.map_or_else(|| t("play-times-unknown").into(), data::when);
        match self {
            Number::Total => span(r.minutes),
            // Steam's games: played, and no start of theirs is known
            Number::Launches if r.launches == 0 && r.minutes > 0 => t("play-times-unknown").into(),
            Number::Launches => r.launches.to_string(),
            Number::First => date(r.first_played),
            Number::Last => date(r.last_played),
        }
    }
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
                error: None,
                busy: false,
            };
            times.load(cx);
            times
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let p = this.read(cx);
        let sessions = p.played.as_ref().map_or(1, |played| p.listed(played).len());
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

    /// The sessions shown now.
    fn listed(&self, played: &Played) -> Vec<Session> {
        let there = played
            .sessions
            .iter()
            .filter(|s| self.removed || !s.removed)
            .cloned();
        there
            .take(if self.all { usize::MAX } else { FEW })
            .collect()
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
        let undo = edited.then(|| {
            self.icon(
                format!("play-times-undo-{}", n.key()),
                IconName::Undo2,
                t("play-times-undo"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let game = this.game(cx);
                let input = json!({ "game": game, "number": n.key() });
                this.act("playtime.as-recorded", input, cx)
            }))
        });
        let edit = self
            .icon(
                format!("play-times-edit-{}", n.key()),
                Lucide::Pencil,
                t("play-times-edit"),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.start(Of::Number(n), window, cx)),
            );
        help::row(
            Label::new(format!("play-times-{}", n.key()), n.label())
                .detail(recorded.unwrap_or_default())
                .help(help),
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().pr_1().text_sm().child(n.words(&played.now)))
                .children(undo)
                .child(edit),
        )
    }

    fn session(&self, n: usize, s: &Session, cx: &mut Context<Self>) -> AnyElement {
        if let Some(form) = s.session.and_then(|id| self.form_of(Of::Session(id), cx)) {
            return form;
        }
        let mut detail: Vec<String> = Vec::new();
        match s.ended {
            Some(e) => detail.push(tf(
                "play-times-until",
                &[
                    ("end", until(s.started, e).into()),
                    ("span", span(s.minutes).into()),
                ],
            )),
            None if s.running => detail.push(t("play-times-running").into()),
            None => detail.push(t("play-times-no-end").into()),
        }
        // which copy it was, when there are several
        let stores = self.about.read(cx).info.as_ref().map_or(0, |i| {
            i.copies.iter().filter(|c| c.store != "custom").count()
        });
        let store = s.store.as_deref().filter(|s| stores > 1 && *s != "custom");
        detail.extend(store.map(data::store_label));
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
            detail.push(tf("play-times-recorded", &[("what", was.into())]));
        }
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
        let buttons = s.session.filter(|_| !s.running).map(|id| {
            let back = (s.removed || s.was_started.is_some()).then(|| {
                let tip = match s.removed {
                    true => t("play-times-put-back"),
                    false => t("play-times-undo"),
                };
                self.icon(format!("play-times-back-{id}"), IconName::Undo2, tip)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act("playtime.put-back", json!({ "session": id }), cx)
                    }))
            });
            let edit = self
                .icon(
                    format!("play-times-change-{id}"),
                    Lucide::Pencil,
                    t("play-times-edit"),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.start(Of::Session(id), window, cx)),
                );
            let remove = self
                .icon(
                    format!("play-times-remove-{id}"),
                    IconName::Delete,
                    t("play-times-remove"),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.act("playtime.remove-session", json!({ "session": id }), cx)
                }));
            div()
                .flex()
                .gap_1()
                .children(back)
                .when(!s.removed, |d| d.child(edit).child(remove))
        });
        help::row(
            Label::new(format!("play-times-session-{n}"), data::when(s.started))
                .detail(detail.join(" · "))
                .badge(badge, false)
                .help(help)
                .dim(s.removed),
            div().children(buttons),
        )
    }

    /// The sessions: the last few, or all of them, and adding one.
    fn sessions(&self, played: &Played, cx: &mut Context<Self>) -> AnyElement {
        let listed = self.listed(played);
        let count = |removed: bool| {
            let of = played.sessions.iter();
            of.filter(|s| s.removed == removed).count()
        };
        let gone = count(true);
        let all = count(false) + if self.removed { gone } else { 0 };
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
        let end = self.form_of(Of::NewSession, cx).unwrap_or_else(|| {
            help::plain(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        controls::button("play-times-add")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label(t("play-times-add"))
                            .off(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start(Of::NewSession, window, cx)
                            })),
                    )
                    .children(more)
                    .children(removed),
            )
        });
        help::rows()
            .when(listed.is_empty(), |d| {
                d.child(help::note(t("play-times-no-sessions"), theme::text_dim()))
            })
            .children(
                listed
                    .iter()
                    .enumerate()
                    .map(|(n, s)| self.session(n, s, cx)),
            )
            .child(end)
            .into_any_element()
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
