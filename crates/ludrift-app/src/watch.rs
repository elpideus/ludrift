//! A YouTube video about a game, over the window in Ludrift's own player, with sound and its
//! controls. Ludrift asks its own yt-dlp what to play (`videos.stream`); when YouTube then refuses
//! the addresses (they last a few hours and follow the connection), it asks once more for fresh
//! ones. Esc, the close button or a click outside closes it; the browser stays one click away.

use crate::controls;
use crate::data;
use crate::i18n::t;
use crate::shell::Shell;
use crate::theme;
use crate::video::{Setup, VideoEvent, VideoView};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement, Rgba, Subscription,
    div, prelude::*, px,
};
use ludrift_core::{Video, VideoStream};

/// The video being watched.
pub(crate) struct Watching {
    pub video: Video,
    pub state: State,
    /// Asked again for fresh addresses already.
    retried: bool,
}

pub(crate) enum State {
    /// Asking yt-dlp what to play.
    Asking,
    /// Its player, and what it tells (held while it plays).
    Playing {
        view: Entity<VideoView>,
        _events: Subscription,
    },
    Failed(String),
}

/// Watches a video in Ludrift (in the browser where videos can't play here).
pub fn open(video: Video, cx: &mut App) {
    if !crate::video::supported() {
        crate::pages::open(&video.url);
        return;
    }
    if let Some(shell) = crate::goto::shell(cx) {
        shell.update(cx, |s, cx| s.watch(video, cx)).ok();
    }
}

impl Shell {
    /// Shows a video over the window and asks what to play for it.
    pub(crate) fn watch(&mut self, video: Video, cx: &mut Context<Self>) {
        // one thing with sound at a time: a trailer in the media stops
        if self.trailer.take().is_some() {
            self.library.update(cx, |l, _| l.media_playing = false);
        }
        self.watching = Some(Watching {
            video,
            state: State::Asking,
            retried: false,
        });
        self.ask_stream(false, cx);
        cx.notify();
    }

    /// Asks Ludrift's yt-dlp what to play for the video watched (`fresh`: not from the cache).
    fn ask_stream(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(w) = &self.watching else { return };
        let url = w.video.url.clone();
        let engine = self.library.read(cx).engine().clone();
        let input = serde_json::json!({ "url": url, "fresh": fresh });
        data::call(
            &engine,
            "videos.stream",
            input,
            cx,
            move |this: &mut Shell, result: Result<VideoStream, String>, cx| {
                // closed, or another video, meanwhile
                if this.watching.as_ref().is_none_or(|w| w.video.url != url) {
                    return;
                }
                let state = match result {
                    Ok(stream) => this.play_stream(&stream, cx),
                    Err(e) => State::Failed(e),
                };
                if let Some(w) = &mut this.watching {
                    w.state = state;
                }
                cx.notify();
            },
        );
    }

    fn play_stream(&mut self, stream: &VideoStream, cx: &mut Context<Self>) -> State {
        let setup = Setup {
            autoplay: true,
            max_width: 1920,
            ..Setup::trailer()
        };
        let view = cx.new(|cx| VideoView::new(stream.url.clone(), setup, cx));
        view.update(cx, |v, cx| v.play(cx));
        let events = cx.subscribe(&view, |this, _, e: &VideoEvent, cx| {
            if let VideoEvent::Failed(why) = e {
                let Some(w) = &mut this.watching else { return };
                if w.retried {
                    w.state = State::Failed(why.clone());
                } else {
                    // YouTube's addresses ran out or follow another connection: fresh ones
                    w.retried = true;
                    w.state = State::Asking;
                    this.ask_stream(true, cx);
                }
                cx.notify();
            }
        });
        State::Playing {
            view,
            _events: events,
        }
    }

    /// Stops and closes the video watched.
    pub(crate) fn stop_watching(&mut self, cx: &mut Context<Self>) {
        if self.watching.take().is_some() {
            cx.notify();
        }
    }
}

/// The video watched, over the whole window.
pub fn overlay(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let w = shell.watching.as_ref()?;
    let url = w.video.url.clone();
    let body: AnyElement = match &w.state {
        State::Playing { view, .. } => view.clone().into_any_element(),
        State::Asking => message(t("watch-asking"), gpui_kit::rgb(0xb0b0b0)),
        State::Failed(why) => message(why.clone(), theme::danger()),
    };
    Some(
        div()
            .id("watch")
            .track_focus(&shell.lightbox_focus)
            .on_key_down(cx.listener(|this, e: &gpui_kit::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    this.stop_watching(cx);
                    cx.stop_propagation();
                }
            }))
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(Rgba {
                a: 0.94,
                ..gpui_kit::rgb(0x000000)
            })
            .text_color(gpui_kit::rgb(0xffffff))
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| this.stop_watching(cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(Icon::new(Lucide::MonitorPlay).small())
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(w.video.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(gpui_kit::rgb(0xb0b0b0))
                                    .child(w.video.channel.clone()),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        controls::button("watch-youtube")
                            .ghost()
                            .small()
                            .icon(Icon::new(Lucide::ExternalLink))
                            .label(t("watch-on-youtube"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                crate::pages::open(&url);
                            }),
                    )
                    .child(
                        controls::button("watch-close")
                            .ghost()
                            .icon(Icon::new(Lucide::X))
                            .tooltip(t("pages-close"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.stop_watching(cx);
                            })),
                    ),
            )
            .child(
                div().flex_1().min_h_0().px(px(48.)).pb_6().child(
                    div()
                        .id("watch-video")
                        .size_full()
                        .rounded_lg()
                        .overflow_hidden()
                        // a click on the video is the video's, not a close
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(body),
                ),
            )
            .into_any_element(),
    )
}

/// A line in the middle of the video's place: asking, or why it can't play.
fn message(text: impl Into<gpui_kit::SharedString>, tint: Rgba) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::rgb(0x000000))
        .text_sm()
        .text_color(tint)
        .child(text.into())
        .into_any_element()
}
