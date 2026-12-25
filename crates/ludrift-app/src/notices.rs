//! Ludrift's own notifications, drawn by Ludrift as Steam draws its own (event `notification.new`:
//! Steam's, told as Ludrift's). Each shows as a toast in the bottom-right corner of the screen, above
//! a fullscreen game (on Wayland a layer-shell surface on the overlay layer; on X11 a pop-up window),
//! and stays in the Alerts panel of the window, under the day it came. Nothing goes through the
//! desktop's notification service: its Do Not Disturb doesn't hide them, and they look like Ludrift.

use crate::controls::{self, menu_item};
use crate::data;
use crate::downloads_view;
use crate::goto;
use crate::help;
use crate::i18n::{t, tf};
use crate::menus;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, FontWeight,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    prelude::*, px, size,
};
use ludrift_core::Notification;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a toast stays (it waits while the pointer is on it, up to `TOAST_HELD`).
const TOAST_TIME: Duration = Duration::from_secs(6);
const TOAST_HELD: Duration = Duration::from_secs(30);
/// How many the panel keeps.
const KEEP: usize = 100;
/// From how many on the panel offers to show one kind only.
const LONG: usize = 8;
/// How many lines of one the panel shows.
const LINES: usize = 5;
/// A conversation's message joins its notice when that one is this recent (seconds).
const JOIN_WITHIN: u64 = 10 * 60;
const TOAST_W: f32 = 380.;
const TOAST_H: f32 = 92.;
/// Between the toast and the screen's edges.
const TOAST_MARGIN: f32 = 16.;

/// One notification, as the panel keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// The game it's about (a store's reference, `steam:268910`): clicking opens its page.
    #[serde(default)]
    pub game: Option<String>,
    /// Its conversation (a friend's messages).
    #[serde(default)]
    pub group: Option<String>,
    /// How many it stands for (a friend's messages in a row).
    pub count: u32,
    /// When (Unix seconds).
    pub at: u64,
    #[serde(default)]
    pub read: bool,
    /// Only a toast: gone with it, never kept ("Starting…").
    #[serde(skip)]
    pub passing: bool,
}

impl Notice {
    /// "Ana (3 messages)".
    pub fn heading(&self) -> String {
        if self.count > 1 {
            tf(
                "notices-heading",
                &[
                    ("title", (&self.title).into()),
                    ("count", self.count.into()),
                ],
            )
        } else {
            self.title.clone()
        }
    }
}

/// What a notice is about, for the panel's filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A friend's or a group's messages.
    Message,
    /// About a game.
    Game,
    Other,
}

impl Kind {
    fn words(kind: Option<Kind>) -> &'static str {
        t(match kind {
            None => "notices-all",
            Some(Kind::Message) => "notices-messages",
            Some(Kind::Game) => "notices-games",
            Some(Kind::Other) => "notices-other",
        })
    }
}

impl Notice {
    /// The setting or sign-in it asks for, when it does.
    fn fix(&self) -> Option<goto::Goto> {
        goto::fix_for(&format!("{} {}", self.title, self.body))
    }

    pub fn kind(&self) -> Kind {
        let chat = |g: &str| g.starts_with("steam:chat:") || g.starts_with("steam:group:");
        match &self.group {
            Some(group) if chat(group) => Kind::Message,
            _ if self.game.is_some() => Kind::Game,
            _ => Kind::Other,
        }
    }
}

/// Adds `note` to `list` (newest first). A conversation's message updates its recent notice (the
/// newest text, one more in its count) and moves it to the top. Gives the notice's id.
pub fn add(list: &mut Vec<Notice>, note: &Notification, now: u64, last_id: &mut u64) -> u64 {
    if let Some(group) = &note.group
        && let Some(i) = list.iter().position(|n| {
            n.group.as_ref() == Some(group) && now.saturating_sub(n.at) <= JOIN_WITHIN
        })
    {
        let mut n = list.remove(i);
        n.count += 1;
        n.title = note.title.clone();
        n.body = note.body.clone();
        n.at = now;
        n.read = false;
        let id = n.id;
        list.insert(0, n);
        return id;
    }
    *last_id += 1;
    list.insert(
        0,
        Notice {
            id: *last_id,
            title: note.title.clone(),
            body: note.body.clone(),
            game: note.game.clone(),
            group: note.group.clone(),
            count: 1,
            at: now,
            read: false,
            passing: false,
        },
    );
    list.truncate(KEEP);
    *last_id
}

/// "now", "5 min ago", "3 h ago", "yesterday", "4 days ago".
pub fn ago(at: u64, now: u64) -> String {
    let s = now.saturating_sub(at);
    match s {
        0..60 => t("notices-now").into(),
        60..3600 => tf("notices-minutes-ago", &[("minutes", (s / 60).into())]),
        3600..86_400 => tf("notices-hours-ago", &[("hours", (s / 3600).into())]),
        86_400..172_800 => t("notices-yesterday").into(),
        _ => tf("notices-days-ago", &[("days", (s / 86_400).into())]),
    }
}

/// The heading a notice stands under: "Today", "Yesterday", else its date, without the year while
/// it's this one.
pub fn day(at: u64, now: u64) -> String {
    let of = |secs: u64| ludrift_core::local::of(secs as i64);
    let date = |secs: u64| {
        let d = of(secs);
        (d.year, d.month, d.day)
    };
    let today = of(now);
    // noon, so a day back is the day before whatever the clocks did
    let noon = now.saturating_sub(today.hour as u64 * 3600 + today.minute as u64 * 60) + 12 * 3600;
    if date(at) == date(now) {
        return t("notices-today").into();
    }
    if date(at) == date(noon.saturating_sub(86_400)) {
        return t("notices-day-before").into();
    }
    let words = data::day(at as i64);
    match words.strip_suffix(&format!(" {}", today.year)) {
        Some(short) => short.to_string(),
        None => words,
    }
}

/// A row's time under its day: how long ago today, else the time of day.
fn when(at: u64, now: u64) -> String {
    let (then, today) = (
        ludrift_core::local::of(at as i64),
        ludrift_core::local::of(now as i64),
    );
    match (then.year, then.month, then.day) == (today.year, today.month, today.day) {
        true => ago(at, now),
        false => format!("{:02}:{:02}", then.hour, then.minute),
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// What a click on a notification asks of the window.
pub enum NoticeEvent {
    /// Come forward, at this game's page when there is one.
    Open(Option<String>),
}

/// Ludrift's notifications: the list, and the toast on screen.
pub struct Notices {
    /// Newest first.
    pub list: Vec<Notice>,
    last_id: u64,
    /// The one kind the panel shows, while the user asks for one.
    only: Option<Kind>,
    /// Those the user sees for the first time since the panel opened: marked as new in it.
    fresh: HashSet<u64>,
    /// Waiting for the toast, oldest first.
    queue: VecDeque<u64>,
    /// The notice the toast shows, and since when.
    showing: Option<(u64, Instant)>,
    /// The pointer is on the toast: it waits.
    held: bool,
    toast: Option<AnyWindowHandle>,
    opening: bool,
    ticking: bool,
    /// Where the list is kept between runs (none: not kept).
    file: Option<PathBuf>,
}

impl EventEmitter<NoticeEvent> for Notices {}

impl Notices {
    /// The list kept at `file` (none: start empty and keep nothing).
    pub fn new(file: Option<PathBuf>) -> Notices {
        let list: Vec<Notice> = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let last_id = list.iter().map(|n| n.id).max().unwrap_or(0);
        Notices {
            list,
            last_id,
            only: None,
            fresh: HashSet::new(),
            queue: VecDeque::new(),
            showing: None,
            held: false,
            toast: None,
            opening: false,
            ticking: false,
            file,
        }
    }

    pub fn unread(&self) -> usize {
        self.kept().filter(|n| !n.read).count()
    }

    /// The notifications the panel shows: all but a toast that only passes by.
    pub fn kept(&self) -> impl Iterator<Item = &Notice> {
        self.list.iter().filter(|n| !n.passing)
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string(&self.kept().collect::<Vec<_>>()) {
            let _ = std::fs::write(file, text);
        }
    }

    /// Something for this moment only: a toast, not kept in the list.
    pub fn say(&mut self, note: Notification, cx: &mut Context<Self>) {
        self.last_id += 1;
        let id = self.last_id;
        self.list.insert(
            0,
            Notice {
                id,
                title: note.title,
                body: note.body,
                game: note.game,
                group: None,
                count: 1,
                at: now(),
                read: true,
                passing: true,
            },
        );
        self.queue.push_back(id);
        self.next_toast(cx);
        cx.notify();
    }

    /// A new notification: into the list, and onto the screen.
    pub fn push(&mut self, note: Notification, cx: &mut Context<Self>) {
        let id = add(&mut self.list, &note, now(), &mut self.last_id);
        self.save();
        if self.showing.is_some_and(|(s, _)| s == id) {
            // the toast on screen is this conversation's: its newest message, its full time again
            self.showing = Some((id, Instant::now()));
        } else if !self.queue.contains(&id) {
            self.queue.push_back(id);
        }
        self.next_toast(cx);
        cx.notify();
    }

    /// The panel opens, on every kind: one filtered since the last time would hide what's new.
    pub fn opens(&mut self) {
        self.only = None;
        self.fresh.clear();
    }

    /// The panel was looked at: what it shows is read.
    pub fn mark_read(&mut self, cx: &mut Context<Self>) {
        if self.look() {
            self.save();
            cx.notify();
        }
    }

    /// Whether something was new.
    fn look(&mut self) -> bool {
        let only = self.only;
        let new = (self.list.iter_mut())
            .filter(|n| !n.passing && !n.read)
            .filter(|n| only.is_none_or(|k| n.kind() == k));
        let mut any = false;
        for n in new {
            n.read = true;
            self.fresh.insert(n.id);
            any = true;
        }
        any
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.list.clear();
        self.queue.clear();
        self.only = None;
        self.save();
        self.dismiss(cx);
    }

    /// One goes, from the panel and from the screen.
    pub fn remove(&mut self, id: u64, cx: &mut Context<Self>) {
        self.queue.retain(|q| *q != id);
        self.list.retain(|n| n.id != id);
        self.save();
        if self.showing.is_some_and(|(s, _)| s == id) {
            self.dismiss(cx);
        }
        cx.notify();
    }

    fn show_only(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        self.only = kind;
        cx.notify();
    }

    /// A click on a notice (its toast, or its line in the panel).
    pub fn open(&mut self, id: u64, cx: &mut Context<Self>) {
        let game = self.list.iter_mut().find(|n| n.id == id).and_then(|n| {
            n.read = true;
            n.game.clone()
        });
        self.save();
        if self.showing.is_some_and(|(s, _)| s == id) {
            self.dismiss(cx);
        }
        cx.emit(NoticeEvent::Open(game));
        cx.notify();
    }

    /// The toast goes; the next one waiting comes.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.showing {
            self.list.retain(|n| !(n.passing && n.id == id));
        }
        self.showing = None;
        self.held = false;
        self.next_toast(cx);
        cx.notify();
    }

    fn hold(&mut self, held: bool) {
        if self.held == held {
            return;
        }
        self.held = held;
        // its full time again once the pointer leaves
        if !held && let Some((id, _)) = self.showing {
            self.showing = Some((id, Instant::now()));
        }
    }

    /// The notice the toast shows.
    pub fn on_toast(&self) -> Option<&Notice> {
        let (id, _) = self.showing?;
        self.list.iter().find(|n| n.id == id)
    }

    fn next_toast(&mut self, cx: &mut Context<Self>) {
        if self.showing.is_some() {
            return;
        }
        // a notice cleared meanwhile is skipped
        while let Some(id) = self.queue.pop_front() {
            if self.list.iter().any(|n| n.id == id) {
                self.showing = Some((id, Instant::now()));
                self.open_toast(cx);
                self.tick_soon(cx);
                return;
            }
        }
        self.close_toast(cx);
    }

    /// Every quarter second while a toast is up: its time.
    fn tick_soon(&mut self, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let more = this.update(cx, |n, cx| {
                    if let Some((_, since)) = n.showing
                        && since.elapsed() >= if n.held { TOAST_HELD } else { TOAST_TIME }
                    {
                        n.dismiss(cx);
                    }
                    if n.showing.is_none() {
                        n.ticking = false;
                    }
                    n.ticking
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn open_toast(&mut self, cx: &mut Context<Self>) {
        if self.toast.is_some() || self.opening {
            return;
        }
        self.opening = true;
        let notices = cx.entity();
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let first = toast_window(&notices, wayland, cx);
        cx.spawn(async move |this, cx| {
            let mut opened = first.await;
            if opened.is_err() && wayland {
                // a compositor without layer-shell: a pop-up window instead
                if let Ok(task) = this.update(cx, |_, cx| toast_window(&cx.entity(), false, cx)) {
                    opened = task.await;
                }
            }
            let _ = this.update(cx, |n, cx| {
                n.opening = false;
                match opened {
                    Ok(window) => {
                        n.toast = Some(window);
                        // it went while the window was opening
                        if n.showing.is_none() {
                            n.close_toast(cx);
                        }
                    }
                    Err(e) => log::warn!("Ludrift's notification window: {e}"),
                }
            });
        })
        .detach();
    }

    fn close_toast(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.toast.take() {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

/// What can be done with one notice; its first item is what a click does.
fn row_menu(
    notices: &Entity<Notices>,
    id: u64,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
    let list = notices.downgrade();
    move |mut menu, _, cx| {
        let Some(list) = list.upgrade() else {
            return menu;
        };
        let Some(notice) = list.read(cx).kept().find(|n| n.id == id).cloned() else {
            return menu;
        };
        if notice.game.is_some() {
            let list = list.clone();
            menu = menu.item(
                menu_item(Icon::new(Lucide::Library), t("notices-show-game"), false)
                    .on_click(move |_, _, cx| list.update(cx, |n, cx| n.open(id, cx))),
            );
        }
        if let Some(to) = notice.fix() {
            menu = menu.item(
                menu_item(to.icon(), to.label(), false)
                    .on_click(move |_, window, cx| goto::open(to, window, cx)),
            );
        }
        let text = format!("{}\n{}", notice.heading(), notice.body);
        menu.item(menus::copy_item(t("notices-copy"), text.trim_end()))
            .item(PopupMenuItem::separator())
            .item(
                menu_item(Icon::new(Lucide::X), t("notices-remove"), true)
                    .on_click(move |_, _, cx| list.update(cx, |n, cx| n.remove(id, cx))),
            )
    }
}

/// One notice's line in the panel. `new`: it came since the panel was last open.
fn row(notices: &Entity<Notices>, n: &Notice, new: bool, now: u64) -> AnyElement {
    let id = n.id;
    let opener = notices.clone();
    let line = div()
        .id(("notice", id as usize))
        .flex()
        .flex_col()
        .gap_0p5()
        .p_2()
        .rounded_lg()
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover()))
        .on_click(move |_, _, cx| opener.update(cx, |list, cx| list.open(id, cx)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    controls::line("heading", n.heading())
                        .flex_1()
                        .text_sm()
                        .font_weight(match new {
                            true => FontWeight::SEMIBOLD,
                            false => FontWeight::MEDIUM,
                        }),
                )
                .children(new.then(|| {
                    let dot = div()
                        .id("new")
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .bg(theme::accent());
                    help::hover(dot, t("notices-new"))
                }))
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme::text_dim())
                        .child(when(n.at, now)),
                ),
        )
        .when(!n.body.is_empty(), |d| {
            let body = div()
                .id("body")
                .text_sm()
                .text_color(theme::text_soft())
                .line_clamp(LINES)
                .text_ellipsis()
                .child(n.body.clone());
            // one that may be cut off has the whole of it in a tip
            let long = n.body.len() > LINES * 40 || n.body.lines().count() > LINES;
            d.child(if long {
                help::hover(body, n.body.clone())
            } else {
                body
            })
        })
        // one that asks for a setting or a sign-in: a button that goes there
        .children(n.fix().map(|to| {
            div().flex().pt_1().child(goto::button(
                SharedString::from(format!("alert-fix-{id}")),
                to,
            ))
        }));
    menus::context(line, row_menu(notices, id)).into_any_element()
}

/// The kinds side by side, the one in use raised.
fn kinds(notices: &Entity<Notices>, there: &[Kind], only: Option<Kind>) -> AnyElement {
    let choices = std::iter::once(None).chain(there.iter().copied().map(Some));
    div()
        .flex()
        .flex_none()
        .gap_0p5()
        .p_0p5()
        .mb_1()
        .rounded_lg()
        .bg(theme::control())
        .children(choices.enumerate().map(|(i, kind)| {
            let list = notices.clone();
            let on = only == kind;
            div()
                .id(("notices-kind", i))
                .flex_1()
                .flex()
                .justify_center()
                .py_1()
                .rounded_md()
                .text_xs()
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(theme::card()).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |d| {
                    d.text_color(theme::text_soft())
                        .hover(|d| d.text_color(theme::text()))
                })
                .child(Kind::words(kind))
                .on_click(move |_, _, cx| list.update(cx, |n, cx| n.show_only(kind, cx)))
        }))
        .into_any_element()
}

/// What the Alerts panel holds: the notices under the days they came, newest first. A long list of
/// several kinds can show one of them only. A right click beside the rows clears them all.
/// `still`: the notices as they were, to be shown instead of those there now.
pub fn panel(notices: &Entity<Notices>, still: Option<&[Notice]>, cx: &App) -> AnyElement {
    let list = notices.read(cx);
    let all: Vec<&Notice> = match still {
        Some(still) => still.iter().collect(),
        None => list.kept().collect(),
    };
    if all.is_empty() {
        return downloads_view::empty(
            Lucide::Bell,
            t("notices-empty"),
            t("notices-empty-text"),
            None,
        );
    }
    let mut there = vec![Kind::Message, Kind::Game, Kind::Other];
    there.retain(|k| all.iter().any(|n| n.kind() == *k));
    let only = list.only;
    let filters = only.is_some() || (all.len() > LONG && there.len() > 1);
    let now = now();
    let mut rows: Vec<AnyElement> = Vec::new();
    if filters {
        rows.push(kinds(notices, &there, only));
    }
    let mut heading = String::new();
    for n in all.iter().filter(|n| only.is_none_or(|k| n.kind() == k)) {
        let day = day(n.at, now);
        if day != heading {
            rows.push(
                div()
                    .px_2()
                    .pt_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_soft())
                    .child(day.clone())
                    .into_any_element(),
            );
            heading = day;
        }
        let new = !n.read || list.fresh.contains(&n.id);
        rows.push(row(notices, n, new, now));
    }
    if heading.is_empty() {
        rows.push(
            div()
                .p_2()
                .text_sm()
                .text_color(theme::text_soft())
                .child(t("notices-none-of-kind"))
                .into_any_element(),
        );
    }
    let body = div()
        .id("notices")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .children(rows);
    let clearer = notices.clone();
    let whole = div()
        .id("notices-whole")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(body);
    menus::context(whole, move |menu, _, _| {
        let clearer = clearer.clone();
        menu.item(
            menu_item(Icon::new(Lucide::CircleMinus), t("notices-clear"), true)
                .on_click(move |_, _, cx| clearer.update(cx, |n, cx| n.clear(cx))),
        )
    })
    .into_any_element()
}

/// The toast's window: bottom right, above everything (a fullscreen game too), never taking the
/// keyboard. On Wayland a layer-shell surface on the overlay layer; elsewhere a pop-up window at the
/// primary screen's corner.
fn toast_window(
    notices: &Entity<Notices>,
    wayland: bool,
    cx: &mut App,
) -> gpui_kit::Task<gpui_kit::Result<AnyWindowHandle>> {
    let size = size(px(TOAST_W), px(TOAST_H));
    let (kind, bounds) = if wayland {
        use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        let m = px(TOAST_MARGIN);
        (
            WindowKind::LayerShell(LayerShellOptions {
                namespace: "ludrift-notification".into(),
                layer: Layer::Overlay,
                anchor: Anchor::BOTTOM | Anchor::RIGHT,
                margin: Some((px(0.), m, m, px(0.))),
                keyboard_interactivity: KeyboardInteractivity::None,
                ..Default::default()
            }),
            Bounds::new(gpui_kit::point(px(0.), px(0.)), size),
        )
    } else {
        let corner = cx
            .primary_display()
            .map(|d| d.bounds())
            .map(|b| {
                gpui_kit::point(
                    b.origin.x + b.size.width - size.width - px(TOAST_MARGIN),
                    b.origin.y + b.size.height - size.height - px(TOAST_MARGIN),
                )
            })
            .unwrap_or_default();
        (WindowKind::PopUp, Bounds::new(corner, size))
    };
    let notices = notices.clone();
    // the toast is its own root view: GPUI Kit's window root would add a shadow border around it
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            kind,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some("ludrift".into()),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| Toast::new(notices, cx)),
    );
    cx.spawn(async move |_| opening.await.map(Into::into))
}

/// The toast: Ludrift's symbol, the notice's heading and text, a close button. A click opens it.
pub struct Toast {
    notices: Entity<Notices>,
    _watch: Subscription,
}

impl Toast {
    fn new(notices: Entity<Notices>, cx: &mut Context<Self>) -> Toast {
        let watch = cx.observe(&notices, |_, _, cx| cx.notify());
        Toast {
            notices,
            _watch: watch,
        }
    }
}

impl Render for Toast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(notice) = self.notices.read(cx).on_toast().cloned() else {
            return div().size_full().into_any_element();
        };
        let id = notice.id;
        let (open, close, hover) = (
            self.notices.clone(),
            self.notices.clone(),
            self.notices.clone(),
        );
        div()
            .size_full()
            .font_family(theme::ui_font())
            .text_color(theme::text())
            .child(
                div()
                    .id("ludrift-toast")
                    .size_full()
                    .flex()
                    .items_start()
                    .gap_3()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme::flyout())
                    .border_1()
                    .border_color(theme::edge())
                    .cursor_pointer()
                    // held once the pointer really moves on it (a new window counts its top-left
                    // corner as hovered until the pointer first comes), free when it leaves
                    .on_mouse_move({
                        let hover = hover.clone();
                        move |_, _, cx| {
                            hover.update(cx, |n, _| {
                                if !n.held {
                                    n.hold(true)
                                }
                            })
                        }
                    })
                    .on_hover(move |held, _, cx| {
                        if !*held {
                            hover.update(cx, |n, _| n.hold(false))
                        }
                    })
                    .on_click(move |_, _, cx| open.update(cx, |n, cx| n.open(id, cx)))
                    .child(
                        div().pt(px(2.)).child(
                            gpui_kit::svg()
                                .path(crate::assets::SYMBOL)
                                .size(px(28.))
                                .text_color(theme::accent()),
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
                                controls::line("heading", notice.heading())
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::text_soft())
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(notice.body.clone()),
                            ),
                    )
                    .child(
                        controls::button("toast-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip(t("notices-dismiss"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                close.update(cx, |n, cx| n.dismiss(cx));
                            }),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(title: &str, body: &str, group: Option<&str>) -> Notification {
        Notification {
            title: title.into(),
            body: body.into(),
            game: None,
            group: group.map(str::to_string),
        }
    }

    #[test]
    fn a_conversation_is_one_notice() {
        let (mut list, mut last) = (Vec::new(), 0);
        let a = add(
            &mut list,
            &note("Ana", "hi", Some("steam:chat:1")),
            1000,
            &mut last,
        );
        add(
            &mut list,
            &note("Cuphead", "Download complete.", None),
            1001,
            &mut last,
        );
        let again = add(
            &mut list,
            &note("Ana", "you there?", Some("steam:chat:1")),
            1010,
            &mut last,
        );
        assert_eq!(a, again);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].heading(), "Ana (2 messages)");
        assert_eq!(list[0].body, "you there?");
        // much later, or another friend: a notice of its own
        add(
            &mut list,
            &note("Ana", "back", Some("steam:chat:1")),
            1010 + JOIN_WITHIN + 1,
            &mut last,
        );
        add(
            &mut list,
            &note("Ben", "hey", Some("steam:chat:2")),
            5000,
            &mut last,
        );
        assert_eq!(list.len(), 4);
    }

    #[test]
    fn the_list_keeps_the_newest() {
        let (mut list, mut last) = (Vec::new(), 0);
        for i in 0..(KEEP as u64 + 5) {
            add(&mut list, &note(&format!("n{i}"), "", None), i, &mut last);
        }
        assert_eq!(list.len(), KEEP);
        assert_eq!(list[0].title, format!("n{}", KEEP + 4));
    }

    #[test]
    fn a_notice_is_a_message_a_games_or_another() {
        let (mut list, mut last) = (Vec::new(), 0);
        add(
            &mut list,
            &note("Ana", "hi", Some("steam:group:1:2")),
            1,
            &mut last,
        );
        let mut game = note("Cuphead", "Update ready.", Some("window:steam:268910"));
        game.game = Some("steam:268910".into());
        add(&mut list, &game, 2, &mut last);
        add(&mut list, &note("Ludrift", "Updated.", None), 3, &mut last);
        let kinds: Vec<Kind> = list.iter().map(Notice::kind).collect();
        assert_eq!(kinds, [Kind::Other, Kind::Game, Kind::Message]);
    }

    #[test]
    fn notices_stand_under_their_days() {
        // (January: no clocks change)
        let now = 1_800_000_000;
        assert_eq!(day(now, now), "Today");
        assert_eq!(day(now - 86_400, now), "Yesterday");
        let earlier = day(now - 5 * 86_400, now);
        assert!(earlier.ends_with(" Jan"), "{earlier}");
        assert!(day(now - 400 * 86_400, now).ends_with(" 2025"));
        assert_eq!(when(now - 30, now), "now");
        assert_eq!(when(now - 86_400, now).len(), "23:10".len());
    }

    #[test]
    fn times_read_short() {
        assert_eq!(ago(100, 130), "now");
        assert_eq!(ago(0, 300), "5 min ago");
        assert_eq!(ago(0, 7200), "2 h ago");
        assert_eq!(ago(0, 90_000), "yesterday");
        assert_eq!(ago(0, 4 * 86_400), "4 days ago");
    }

    #[test]
    fn the_panel_opens_on_every_kind_and_only_what_it_shows_is_read() {
        let mut n = Notices::new(None);
        add(
            &mut n.list,
            &note("Ana", "hi", Some("steam:chat:1")),
            1,
            &mut n.last_id,
        );
        n.only = Some(Kind::Other);
        assert!(!n.look());
        assert_eq!(n.unread(), 1);
        n.opens();
        assert!(n.look());
        assert_eq!(n.unread(), 0);
        // it stays marked as new while the panel is open
        assert!(n.fresh.contains(&1) && !n.look());
        n.opens();
        assert!(n.fresh.is_empty());
    }

    #[test]
    fn the_list_lasts_between_runs() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("notifications.json");
        let mut n = Notices::new(Some(file.clone()));
        add(
            &mut n.list,
            &note("Cuphead", "Download complete.", None),
            7,
            &mut n.last_id,
        );
        n.save();
        let again = Notices::new(Some(file));
        assert_eq!(again.list.len(), 1);
        assert_eq!(again.unread(), 1);
        assert_eq!(again.last_id, 1);
    }
}
