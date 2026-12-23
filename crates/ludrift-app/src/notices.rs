//! Ludrift's own notifications, drawn by Ludrift as Steam draws its own (event `notification.new`:
//! Steam's, told as Ludrift's). Each shows as a toast in the bottom-right corner of the screen, above
//! a fullscreen game (on Wayland a layer-shell surface on the overlay layer; on X11 a pop-up window),
//! and stays in the Notifications panel of the window. Nothing goes through the desktop's
//! notification service: its Do Not Disturb doesn't hide them, and they look like Ludrift.

use crate::controls;
use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement, Render, StatefulInteractiveElement as _, Styled, Subscription, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, prelude::*, px, size,
};
use ludrift_core::Notification;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a toast stays (it waits while the pointer is on it, up to `TOAST_HELD`).
const TOAST_TIME: Duration = Duration::from_secs(6);
const TOAST_HELD: Duration = Duration::from_secs(30);
/// How many the panel keeps.
const KEEP: usize = 100;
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

    /// The panel was looked at: all read.
    pub fn mark_read(&mut self, cx: &mut Context<Self>) {
        if self.unread() > 0 {
            self.list.iter_mut().for_each(|n| n.read = true);
            self.save();
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.list.clear();
        self.queue.clear();
        self.save();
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
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_ellipsis()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(notice.heading()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme::text_dim())
                                    .max_h(px(40.))
                                    .overflow_hidden()
                                    .child(notice.body.clone()),
                            ),
                    )
                    .child(
                        controls::button("toast-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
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
    fn times_read_short() {
        assert_eq!(ago(100, 130), "now");
        assert_eq!(ago(0, 300), "5 min ago");
        assert_eq!(ago(0, 7200), "2 h ago");
        assert_eq!(ago(0, 90_000), "yesterday");
        assert_eq!(ago(0, 4 * 86_400), "4 days ago");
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
