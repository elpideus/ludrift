//! A video inside the window: a trailer with its controls, or a store page's short clip that loops
//! without sound (what used to be a GIF). [`ludrift_video`] decodes it with GStreamer; this view
//! draws its frames.
//!
//! The view fills its parent, on black, the picture in its own shape (laid out by its aspect, not
//! its pixel size: a stream changes size as it changes quality). The poster shows until the video
//! plays; a round play mark while it's paused (a click plays or pauses it); a small spinner while
//! it loads; one quiet line when it fails. With controls: play/pause, the seek bar, the time, the
//! sound, shown while the pointer is over it or the video is paused.
//!
//! The host listens to [`VideoEvent`]s: [`VideoEvent::Playing`] (a carousel stops moving on while
//! a video plays), [`VideoEvent::Aspect`] (the frame's shape), [`VideoEvent::Ended`] and
//! [`VideoEvent::Failed`]. Without GStreamer ([`supported`] is false) the view shows the poster and
//! what's missing, so the host can offer the video in the browser instead.
//!
//! Frames: the player wakes the view from GStreamer's threads (through a channel, never waiting);
//! the view then draws the newest frame. Nothing runs while it's paused. Dropping the view stops the
//! video.

use crate::i18n::{t, tf};
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ElementExt as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, Bounds, Context, DragMoveEvent, ElementId, EntityId, EventEmitter,
    FontFeatures, ImageSource, IntoElement, MouseButton, MouseDownEvent, ObjectFit, ParentElement,
    Pixels, Render, RenderImage, Rgba, Window, div, img, linear_color_stop, linear_gradient,
    prelude::*, px, relative,
};
use ludrift_video::{Options, Player};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How a video starts and what it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    /// Plays as soon as it can. Otherwise nothing loads until it's played (a click, or
    /// [`VideoView::play`]): a trailer in a carousel costs nothing until it's wanted.
    pub autoplay: bool,
    /// Starts again at the end.
    pub looping: bool,
    /// Starts with the sound off (the sound button turns it on).
    pub muted: bool,
    /// No sound at all: no sound output is opened (store clips, tests).
    pub silent: bool,
    /// Play/pause, the seek bar, the time and the sound, over the picture's bottom edge.
    pub controls: bool,
    /// A picture shown until the video plays (a trailer's thumbnail), and instead of it when
    /// videos can't play here.
    pub poster: Option<PathBuf>,
    /// Bigger videos are scaled down to this width (0: their own size). Every frame is copied to
    /// the graphics card, so a smaller one is lighter.
    pub max_width: u32,
}

impl Setup {
    /// A store page's short clip, as its GIF was: plays at once, round and round, no sound, no
    /// controls.
    pub fn clip() -> Setup {
        Setup {
            autoplay: true,
            looping: true,
            muted: true,
            silent: true,
            controls: false,
            poster: None,
            max_width: 1280,
        }
    }

    /// A trailer: starts on a click, with sound and controls.
    pub fn trailer() -> Setup {
        Setup {
            autoplay: false,
            looping: false,
            muted: false,
            silent: false,
            controls: true,
            poster: None,
            max_width: 1280,
        }
    }

    /// The same, with this poster.
    pub fn with_poster(mut self, poster: impl Into<PathBuf>) -> Setup {
        self.poster = Some(poster.into());
        self
    }
}

impl Default for Setup {
    fn default() -> Setup {
        Setup::trailer()
    }
}

/// What a video tells its host.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoEvent {
    /// It started (true) or stopped (false): paused, ended or failed.
    Playing(bool),
    /// It played to its end (never when looping).
    Ended,
    /// Its shape (width over height), once known and whenever it changes.
    Aspect(f32),
    /// It can't play, in plain words. Playing it again tries again.
    Failed(String),
}

/// Whether videos can play here (GStreamer and its plugins are installed). When not, a host offers
/// the video in the browser.
pub fn supported() -> bool {
    ludrift_video::available()
}

/// Starts GStreamer and looks for its plugins on another thread, so that the first video (or the
/// first [`supported`]) doesn't hold the window up while it does. Call once, early.
pub fn warm_up() {
    std::thread::Builder::new()
        .name("ludrift-video-check".into())
        .spawn(|| {
            supported();
        })
        .ok();
}

/// What's missing for videos, in a line for the window; `None` when nothing is.
pub fn missing_note() -> Option<String> {
    let missing = ludrift_video::missing();
    if missing.is_empty() {
        None
    } else if missing == ["GStreamer"] {
        Some(t("video-no-gstreamer").to_string())
    } else {
        Some(tf(
            "video-missing",
            &[("missing", missing.join(", ").into())],
        ))
    }
}

/// One video, playing in the window.
pub struct VideoView {
    url: String,
    setup: Setup,
    /// None until it's played when it doesn't autoplay, and when videos can't play here.
    player: Option<Player>,
    /// Why there's no player: GStreamer couldn't be used.
    unusable: Option<String>,
    /// The frame on screen, and its number.
    image: Option<Arc<RenderImage>>,
    seq: u64,
    /// It was played (or moved in): its frames show instead of the poster.
    pub(crate) started: bool,
    hovered: bool,
    /// A bar being dragged, and where it is (0 to 1).
    scrub: Option<(Bar, f32)>,
    /// When the last seek of a drag went to the player.
    last_seek: Option<Instant>,
    /// The bars' places on screen, from the last time they were drawn.
    seek_bar: Rc<Cell<Option<Bounds<Pixels>>>>,
    volume_bar: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// What the host was last told.
    told: Told,
}

#[derive(Default)]
struct Told {
    playing: bool,
    ended: bool,
    aspect: Option<f32>,
    error: Option<String>,
}

/// The two bars that can be clicked and dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bar {
    Seek,
    Volume,
}

/// What a bar's drag carries: whose bar it is.
#[derive(Clone, Copy, Debug)]
struct BarDrag {
    view: EntityId,
    bar: Bar,
}

/// What follows the pointer during a bar's drag: nothing.
struct NoPreview;

impl Render for NoPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// How often a dragged seek bar moves the video: each seek costs the player a new start there.
const SEEK_EVERY: Duration = Duration::from_millis(120);

impl EventEmitter<VideoEvent> for VideoView {}

impl VideoView {
    /// A video at `url` (`https://`, `file://` or a file's path: an HLS stream, an mp4 or a
    /// webm). It starts loading now when it autoplays, else when it's played.
    pub fn new(url: impl Into<String>, setup: Setup, cx: &mut Context<Self>) -> VideoView {
        // the last frame leaves the graphics card with the view
        cx.on_release(|v: &mut VideoView, cx: &mut App| {
            if let Some(image) = v.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        let mut view = VideoView {
            url: url.into(),
            setup,
            player: None,
            unusable: None,
            image: None,
            seq: 0,
            started: false,
            hovered: false,
            scrub: None,
            last_seek: None,
            seek_bar: Rc::default(),
            volume_bar: Rc::default(),
            told: Told::default(),
        };
        if view.setup.autoplay {
            view.started = true;
            view.open(true, cx);
        }
        view
    }

    /// The video's address.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Plays it: from the start when it ended, again after an error.
    pub fn play(&mut self, cx: &mut Context<Self>) {
        self.started = true;
        match &self.player {
            Some(p) => p.play(),
            None => self.open(true, cx),
        }
        self.tell(cx);
        cx.notify();
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.player {
            p.pause();
        }
        self.tell(cx);
        cx.notify();
    }

    /// Plays it when it's paused, pauses it when it plays.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.is_playing() {
            self.pause(cx)
        } else {
            self.play(cx)
        }
    }

    /// Whether it plays, or will as soon as it has loaded enough.
    pub fn is_playing(&self) -> bool {
        self.player.as_ref().is_some_and(Player::is_playing)
    }

    /// Its shape (width over height), once a frame is in.
    pub fn aspect(&self) -> Option<f32> {
        self.player.as_ref().and_then(Player::aspect)
    }

    /// Where it is, in seconds.
    pub fn position(&self) -> Option<f64> {
        self.player.as_ref().and_then(Player::position)
    }

    /// Why it can't play, in plain words.
    pub fn error(&self) -> Option<String> {
        self.unusable
            .clone()
            .or_else(|| self.player.as_ref().and_then(Player::error))
            .or_else(missing_note)
    }

    /// Opens the player, and wakes the view with each of its changes.
    fn open(&mut self, autoplay: bool, cx: &mut Context<Self>) {
        if self.player.is_some() || self.unusable.is_some() {
            return;
        }
        if !supported() {
            if let Some(note) = missing_note() {
                cx.emit(VideoEvent::Failed(note));
            }
            return;
        }
        // pictures and tests of the window never make a sound
        let silent = self.setup.silent || std::env::var_os("LUDRIFT_SILENT").is_some();
        let opts = Options {
            muted: self.setup.muted || silent,
            silent,
            looping: self.setup.looping,
            autoplay,
            max_width: self.setup.max_width,
        };
        let player = match Player::open(&self.url, opts) {
            Ok(p) => p,
            Err(e) => {
                self.unusable = Some(e.clone());
                cx.emit(VideoEvent::Failed(e));
                return;
            }
        };
        // GStreamer's threads only send; one wake-up waits at a time, however many frames came
        let (wake, mut woken) = futures::channel::mpsc::unbounded::<()>();
        let waiting = Arc::new(AtomicBool::new(false));
        let flag = waiting.clone();
        player.on_change(move || {
            if !flag.swap(true, Ordering::AcqRel) {
                let _ = wake.unbounded_send(());
            }
        });
        // ends when the player goes (it drops the sender) or the view does
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while woken.next().await.is_some() {
                waiting.store(false, Ordering::Release);
                if this.update(cx, |v, cx| v.changed(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        self.player = Some(player);
    }

    /// Something new from the player: a frame, the end, an error, loading.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.tell(cx);
        cx.notify();
    }

    /// Tells the host what changed since it was last told.
    fn tell(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.player else {
            return;
        };
        let (playing, ended, aspect, error) = (p.is_playing(), p.ended(), p.aspect(), p.error());
        if playing != self.told.playing {
            self.told.playing = playing;
            cx.emit(VideoEvent::Playing(playing));
        }
        if ended && !self.told.ended {
            cx.emit(VideoEvent::Ended);
        }
        self.told.ended = ended;
        if let Some(a) = aspect
            && self.told.aspect.is_none_or(|old| (old - a).abs() > 0.001)
        {
            self.told.aspect = Some(a);
            cx.emit(VideoEvent::Aspect(a));
        }
        if error != self.told.error {
            if let Some(e) = &error {
                cx.emit(VideoEvent::Failed(e.clone()));
            }
            self.told.error = error;
        }
    }

    /// Takes the player's newest frame, if there's one, in place of the one on screen.
    fn take_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = self.player.as_ref().and_then(|p| p.frame_since(self.seq)) else {
            return;
        };
        self.seq = frame.seq;
        // BGRA already, as the window wants it
        let Some(pixels) =
            image::RgbaImage::from_raw(frame.width, frame.height, frame.data.to_vec())
        else {
            return;
        };
        let new = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
        // the old frame leaves the graphics card's memory, else it fills up
        if let Some(old) = self.image.replace(new) {
            cx.drop_image(old, Some(window));
        }
    }

    /// A click or a drag on a bar, at `at` (0 to 1). The caller draws it again.
    fn bar_to(&mut self, bar: Bar, at: f32, dragging: bool) {
        let Some(p) = &self.player else {
            return;
        };
        match bar {
            Bar::Seek => {
                let Some(length) = p.duration() else {
                    return;
                };
                let due = self.last_seek.is_none_or(|t| t.elapsed() >= SEEK_EVERY);
                if !dragging || due {
                    p.seek(at as f64 * length);
                    self.last_seek = Some(Instant::now());
                    self.started = true;
                }
            }
            Bar::Volume => {
                p.set_volume(volume_from(at));
                if p.is_muted() {
                    p.set_muted(false);
                }
            }
        }
        self.scrub = dragging.then_some((bar, at));
    }

    /// The drag let go: the video goes where the bar was left. The caller draws it again.
    fn bar_released(&mut self) {
        if let Some((bar, at)) = self.scrub.take() {
            self.last_seek = None;
            self.bar_to(bar, at, false);
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.scrub.is_some() {
            self.bar_released();
            cx.notify();
        }
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.player {
            p.set_muted(!p.is_muted());
            // unmuted at no volume: some volume
            if !p.is_muted() && p.volume() < 0.01 {
                p.set_volume(volume_from(0.6));
            }
        }
        cx.notify();
    }

    /// The controls show while the pointer is over the video, while it's paused, and while a bar
    /// is dragged; never before it was played.
    fn controls_shown(&self) -> bool {
        self.setup.controls
            && self.player.is_some()
            && (self.hovered || !self.is_playing() || self.scrub.is_some())
    }

    /// A seek or volume bar: `at` is how full it is (0 to 1).
    fn bar(&self, bar: Bar, at: f32, dim: bool, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity_id();
        let bounds = match bar {
            Bar::Seek => self.seek_bar.clone(),
            Bar::Volume => self.volume_bar.clone(),
        };
        let at = at.clamp(0., 1.);
        let fill = if dim { ink(0.5) } else { theme::accent() };
        let id = match bar {
            Bar::Seek => "video-seek",
            Bar::Volume => "video-volume",
        };
        let clicked = bounds.clone();
        div()
            .id(id)
            .relative()
            .h(px(18.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_prepaint(move |b, _, _| bounds.set(Some(b)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                    if let Some(b) = clicked.get() {
                        v.bar_to(bar, fraction(e.position.x, b), false);
                        cx.notify();
                    }
                }),
            )
            .on_drag(BarDrag { view, bar }, |_, _, _, cx| cx.new(|_| NoPreview))
            .on_drag_move(cx.listener(move |v, e: &DragMoveEvent<BarDrag>, _, cx| {
                let d = e.drag(cx);
                if d.view == view && d.bar == bar {
                    v.bar_to(bar, fraction(e.event.position.x, e.bounds), true);
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.let_go(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.let_go(cx)))
            .child(
                div()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(ink(0.3))
                    .child(div().h_full().w(relative(at)).rounded_full().bg(fill)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(relative(at))
                    .ml(px(-6.))
                    .size(px(12.))
                    .rounded_full()
                    .bg(ink(1.)),
            )
            .into_any_element()
    }

    /// A round button in the controls; `words` say what it does, as its tip.
    fn button(
        &self,
        id: &'static str,
        (icon, words): (Lucide, &'static str),
        on_click: impl Fn(&mut VideoView, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(ink(0.15)))
            .on_click(cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                on_click(v, cx)
            }))
            .child(Icon::new(icon).size(px(16.)).text_color(ink(1.)))
            .map(|d| crate::help::hover(d, words))
            .into_any_element()
    }

    /// Play/pause, the seek bar, the time, the sound.
    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = &self.player else {
            return div().into_any_element();
        };
        let length = p.duration();
        let at = match (self.scrub, length) {
            (Some((Bar::Seek, f)), Some(l)) => Some(f as f64 * l),
            _ => p.position(),
        };
        let playing = p.is_playing();
        let time = match length {
            Some(l) => tf(
                "video-time",
                &[
                    ("at", clock(at.unwrap_or(0.)).into()),
                    ("length", clock(l).into()),
                ],
            ),
            None => clock(at.unwrap_or(0.)),
        };
        let volume = match self.scrub {
            Some((Bar::Volume, f)) => f,
            _ => volume_shown(p.volume()),
        };
        let muted = p.is_muted();
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.button(
                "video-play",
                match playing {
                    true => (Lucide::Pause, t("video-pause")),
                    false => (Lucide::Play, t("video-play")),
                },
                |v, cx| v.toggle(cx),
                cx,
            ))
            .child(match length {
                Some(l) if l > 0. => div()
                    .flex_1()
                    .min_w_0()
                    .child(self.bar(Bar::Seek, (at.unwrap_or(0.) / l) as f32, false, cx))
                    .into_any_element(),
                _ => div().flex_1().into_any_element(),
            })
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .whitespace_nowrap()
                    .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
                    .text_color(ink(0.85))
                    .child(time),
            )
            .when(!self.setup.silent, |d| {
                d.child(self.button(
                    "video-mute",
                    match muted {
                        true => (Lucide::VolumeX, t("video-unmute")),
                        false => (Lucide::Volume2, t("video-mute")),
                    },
                    |v, cx| v.toggle_mute(cx),
                    cx,
                ))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .child(self.bar(Bar::Volume, volume, muted, cx)),
                )
            });
        div()
            .id("video-controls")
            .px_3()
            .pt_6()
            .pb_2()
            .bg(linear_gradient(
                0.,
                linear_color_stop(scrim(0.75), 0.),
                linear_color_stop(scrim(0.), 1.),
            ))
            // a press on the controls isn't a click on the picture
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(row)
            .into_any_element()
    }
}

impl Render for VideoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_frame(window, cx);
        // a drag that ended where no bar heard it
        if self.scrub.is_some() && !cx.has_active_drag() {
            self.bar_released();
        }
        let supported = self.unusable.is_none() && supported();
        let playing = self.is_playing();
        let error = self.error();
        // the frames once it's played (or when there's no poster), else the poster
        let picture: Option<ImageSource> = match (&self.image, &self.setup.poster) {
            (Some(image), poster) if self.started || poster.is_none() => {
                Some(ImageSource::Render(image.clone()))
            }
            (_, Some(poster)) => Some(poster.clone().into()),
            _ => None,
        };
        let loading = supported
            && error.is_none()
            && self.player.as_ref().is_some_and(|p| {
                p.buffering().is_some() || (p.is_playing() && self.image.is_none())
            });
        let controls = self.controls_shown();
        let line = error.map(|e| {
            div()
                .max_w_full()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(scrim(0.6))
                .text_xs()
                .text_color(ink(0.8))
                .child(e)
        });
        div()
            .id(ElementId::from(("ludrift-video", cx.entity_id())))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(gpui_kit::rgb(0x000000))
            .when(supported, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(|v, _, _, cx| v.toggle(cx)))
            })
            .on_hover(cx.listener(|v, on: &bool, _, cx| {
                if v.hovered != *on {
                    v.hovered = *on;
                    cx.notify();
                }
            }))
            .children(picture.map(|src| {
                img(src)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain)
            }))
            .when(supported && !playing, |d| d.child(play_mark(56.)))
            .when(loading, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .right(px(10.))
                        .size(px(28.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(scrim(0.6))
                        .child(Spinner::new().small().color(ink(0.9).into())),
                )
            })
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .flex()
                    .flex_col()
                    .children(
                        line.map(|l| div().flex().px_3().when(!controls, |d| d.pb_3()).child(l)),
                    )
                    .when(controls, |d| d.child(self.controls(cx))),
            )
    }
}

/// The round play mark over a paused video (as on a trailer's picture in the game page).
fn play_mark(size: f32) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(px(size))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(scrim(0.65))
                .child(
                    Icon::new(Lucide::Play)
                        .size(px(size * 0.45))
                        .text_color(ink(1.)),
                ),
        )
}

/// White at this opacity: the controls' ink, on any video.
fn ink(a: f32) -> Rgba {
    Rgba {
        a,
        ..gpui_kit::rgb(0xffffff)
    }
}

/// Black at this opacity: behind the controls and lines over the picture.
fn scrim(a: f32) -> Rgba {
    Rgba {
        a,
        ..gpui_kit::rgb(0x000000)
    }
}

/// Seconds as a clock: 0:05, 3:45, 1:02:03.
pub fn clock(secs: f64) -> String {
    let secs = if secs.is_finite() && secs > 0. {
        secs.floor() as u64
    } else {
        0
    };
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Where `x` falls along a bar, from 0 (its left end) to 1 (its right end).
fn fraction(x: Pixels, bar: Bounds<Pixels>) -> f32 {
    let width = f32::from(bar.size.width);
    if width <= 0. {
        return 0.;
    }
    ((f32::from(x) - f32::from(bar.origin.x)) / width).clamp(0., 1.)
}

/// The sound's volume (0 to 1, as recorded) for a volume bar at `at`: cubed, so the bar's middle
/// sounds like the middle.
fn volume_from(at: f32) -> f64 {
    (at.clamp(0., 1.) as f64).powi(3)
}

/// How full the volume bar is for a volume.
fn volume_shown(volume: f64) -> f32 {
    volume.clamp(0., 1.).cbrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, size};

    #[test]
    fn times_read_as_clocks() {
        assert_eq!(clock(0.), "0:00");
        assert_eq!(clock(5.9), "0:05");
        assert_eq!(clock(83.), "1:23");
        assert_eq!(clock(225.), "3:45");
        assert_eq!(clock(600.), "10:00");
        assert_eq!(clock(3723.), "1:02:03");
        assert_eq!(clock(-3.), "0:00");
        assert_eq!(clock(f64::NAN), "0:00");
        assert_eq!(clock(f64::INFINITY), "0:00");
    }

    #[test]
    fn a_bar_maps_the_pointer_to_where_it_is() {
        let bar = Bounds {
            origin: point(px(100.), px(40.)),
            size: size(px(200.), px(18.)),
        };
        assert_eq!(fraction(px(100.), bar), 0.);
        assert_eq!(fraction(px(150.), bar), 0.25);
        assert_eq!(fraction(px(300.), bar), 1.);
        // past either end: the end
        assert_eq!(fraction(px(20.), bar), 0.);
        assert_eq!(fraction(px(900.), bar), 1.);
        // not drawn yet
        assert_eq!(fraction(px(150.), Bounds::default()), 0.);
    }

    #[test]
    fn the_volume_bar_is_cubic() {
        assert_eq!(volume_from(0.), 0.);
        assert_eq!(volume_from(1.), 1.);
        assert!((volume_from(0.5) - 0.125).abs() < 1e-9);
        assert_eq!(volume_from(2.), 1.);
        for at in [0., 0.2, 0.5, 0.8, 1.] {
            assert!((volume_shown(volume_from(at)) - at).abs() < 1e-5);
        }
    }

    #[test]
    fn clips_and_trailers_start_as_they_should() {
        let clip = Setup::clip();
        assert!(clip.autoplay && clip.looping && clip.silent && !clip.controls);
        let trailer = Setup::trailer().with_poster("/tmp/poster.jpg");
        assert!(!trailer.autoplay && !trailer.silent && trailer.controls);
        assert_eq!(trailer.poster, Some(PathBuf::from("/tmp/poster.jpg")));
    }

    #[test]
    fn the_missing_parts_are_named() {
        // a line only when something is missing
        assert_eq!(missing_note().is_none(), supported());
    }
}
