//! Plays clips made on the spot in a window drawn without a screen (gpui's headless renderer), and
//! checks what it shows: the frames, the poster, the play mark, the events the host hears. Never
//! with sound. Skipped, with a note, where gst-launch-1.0, GStreamer's plugins or a usable renderer
//! are missing.

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size,
};
use image::RgbaImage;
use ludrift_app::video::{self, Setup, VideoEvent, VideoView};
use ludrift_app::{assets, theme};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The window's size, in logical pixels: 16:9 like the clips.
const W: f32 = 480.;
const H: f32 = 270.;

/// 3 seconds of plain green, 320×180, VP8 in a webm. None, with a note, where it can't be made or
/// played.
fn green_clip(dir: &Path) -> Option<PathBuf> {
    if !video::supported() {
        eprintln!("skipped: GStreamer lacks {:?}", ludrift_video::missing());
        return None;
    }
    let path = dir.join("green.webm");
    let pipeline = format!(
        "videotestsrc pattern=green num-buffers=90 \
         ! video/x-raw,width=320,height=180,framerate=30/1 \
         ! vp8enc deadline=1 ! webmmux ! filesink location={}",
        path.display()
    );
    let made = Command::new("gst-launch-1.0")
        .arg("-q")
        .args(pipeline.split_whitespace())
        .output()
        .is_ok_and(|o| o.status.success());
    if !made {
        eprintln!("skipped: gst-launch-1.0 couldn't make the clip");
    }
    made.then_some(path)
}

/// A plain red picture, as a trailer's poster.
fn red_poster(dir: &Path) -> PathBuf {
    let path = dir.join("poster.png");
    RgbaImage::from_pixel(32, 18, image::Rgba([255, 0, 0, 255]))
        .save(&path)
        .expect("a poster");
    path
}

/// A window holding one video.
struct Shown {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    video: Entity<VideoView>,
    events: Rc<RefCell<Vec<VideoEvent>>>,
}

impl Shown {
    /// Err: no usable renderer here.
    fn open(url: &Path, setup: Setup) -> Result<Shown, String> {
        let text_system = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text_system,
            Arc::new(assets::Assets),
            gpui_kit::platform::current_headless_renderer,
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::force(Some(false));
            theme::apply(cx);
        });
        let url = url.to_string_lossy().into_owned();
        let mut video = None;
        let events = Rc::new(RefCell::new(Vec::new()));
        let heard = events.clone();
        let window = cx
            .open_window(size(px(W), px(H)), |_, cx| {
                let v = cx.new(|cx| VideoView::new(url, setup, cx));
                cx.subscribe(&v, move |_, e: &VideoEvent, _| {
                    heard.borrow_mut().push(e.clone())
                })
                .detach();
                video = Some(v.clone());
                v
            })
            .map_err(|e| e.to_string())?;
        let mut shown = Shown {
            cx,
            window: window.into(),
            video: video.ok_or("no video")?,
            events,
        };
        shown.picture()?;
        Ok(shown)
    }

    /// Draws the window.
    fn picture(&mut self) -> Result<RgbaImage, String> {
        self.cx
            .capture_screenshot(self.window)
            .map_err(|e| e.to_string())
    }

    /// Lets the window's tasks and the player run a moment.
    fn step(&mut self) {
        self.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
        self.cx.advance_clock(Duration::from_millis(20));
        self.cx.run_until_parked();
    }

    /// Draws until `ok` says the picture is right, for 10 seconds at most; the last picture.
    fn until(&mut self, mut ok: impl FnMut(&RgbaImage) -> bool) -> (bool, RgbaImage) {
        let start = Instant::now();
        loop {
            self.step();
            let image = self.picture().expect("a picture");
            if ok(&image) {
                return (true, image);
            }
            if start.elapsed() > Duration::from_secs(10) {
                return (false, image);
            }
        }
    }

    fn heard(&self, event: impl Fn(&VideoEvent) -> bool) -> bool {
        self.events.borrow().iter().any(event)
    }

    /// A click at (`x`, `y`), in logical pixels.
    fn click(&mut self, x: f32, y: f32) {
        self.drag((x, y), (x, y));
    }

    /// Presses the left button at one point, moves to another and lets go (logical pixels).
    fn drag(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        let from = point(px(x0), px(y0));
        let to = point(px(x1), px(y1));
        let mut events = vec![
            PlatformInput::MouseMove(MouseMoveEvent {
                position: from,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                click_count: 1,
                ..Default::default()
            }),
        ];
        if from != to {
            events.extend((1..=8).map(|step| {
                let t = step as f32 / 8.;
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x0 + (x1 - x0) * t), px(y0 + (y1 - y0) * t)),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                })
            }));
        }
        events.push(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            click_count: 1,
            ..Default::default()
        }));
        for event in events {
            self.cx
                .update_window(self.window, |_, w, cx| {
                    w.dispatch_event(event, cx);
                })
                .expect("the window");
            self.cx.run_until_parked();
        }
    }

    /// Waits for the video to be near `secs`, for 10 seconds at most; where it is.
    fn wait_at(&mut self, secs: f64) -> Option<f64> {
        let start = Instant::now();
        loop {
            self.step();
            let at = self.cx.read_entity(&self.video, |v, _| v.position());
            if at.is_some_and(|at| (at - secs).abs() < 0.3) || start.elapsed().as_secs() >= 10 {
                return at;
            }
        }
    }
}

/// The colour at (`x`, `y`) in logical pixels, whatever the picture's scale.
fn rgb(image: &RgbaImage, x: f32, y: f32) -> [u8; 3] {
    let scale = image.width() as f32 / W;
    let p = image.get_pixel((x * scale) as u32, (y * scale) as u32).0;
    [p[0], p[1], p[2]]
}

fn green([r, g, b]: [u8; 3]) -> bool {
    g > 180 && r < 90 && b < 90
}

fn red([r, g, b]: [u8; 3]) -> bool {
    r > 200 && g < 60 && b < 60
}

/// A point inside the play mark (56 across, in the middle), beside its triangle.
const IN_MARK: (f32, f32) = (W / 2., H / 2. + 22.);

#[test]
fn a_clip_plays_on_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let Some(clip) = green_clip(dir.path()) else {
        return;
    };
    let mut shown = match Shown::open(&clip, Setup::clip()) {
        Ok(s) => s,
        Err(e) => return eprintln!("skipped: no headless renderer here ({e})"),
    };
    // its frames fill the window: green everywhere, no play mark
    let (ok, image) = shown.until(|i| green(rgb(i, W / 4., H / 4.)));
    assert!(ok, "no frame: {:?}", rgb(&image, W / 4., H / 4.));
    let (ok, image) = shown.until(|i| green(rgb(i, IN_MARK.0, IN_MARK.1)));
    assert!(
        ok,
        "a mark over a playing clip: {:?}",
        rgb(&image, IN_MARK.0, IN_MARK.1)
    );
    // the host heard it play, and its shape
    let (ok, _) = shown.until(|_| true);
    assert!(ok);
    assert!(shown.heard(|e| *e == VideoEvent::Playing(true)));
    assert!(shown.heard(|e| matches!(e, VideoEvent::Aspect(a) if (a - 16. / 9.).abs() < 0.01)));
    let aspect = shown.cx.read_entity(&shown.video, |v, _| v.aspect());
    assert!(aspect.is_some_and(|a| (a - 16. / 9.).abs() < 0.01));
    assert!(!shown.heard(|e| matches!(e, VideoEvent::Failed(_))));
}

#[test]
fn a_trailer_shows_its_poster_until_clicked() {
    let dir = tempfile::tempdir().unwrap();
    let Some(clip) = green_clip(dir.path()) else {
        return;
    };
    let setup = Setup {
        // never the speakers in a test
        silent: true,
        muted: true,
        ..Setup::trailer().with_poster(red_poster(dir.path()))
    };
    let mut shown = match Shown::open(&clip, setup) {
        Ok(s) => s,
        Err(e) => return eprintln!("skipped: no headless renderer here ({e})"),
    };
    // the poster, under the play mark; nothing loads yet
    let (ok, image) = shown.until(|i| red(rgb(i, W / 4., H / 4.)));
    assert!(ok, "no poster: {:?}", rgb(&image, W / 4., H / 4.));
    let [r, g, _] = rgb(&image, IN_MARK.0, IN_MARK.1);
    assert!(r > 40 && r < 140 && g < 40, "no play mark: {r} {g}");
    assert!(!shown.cx.read_entity(&shown.video, |v, _| v.is_playing()));
    assert!(shown.events.borrow().is_empty());

    // a click plays it: its frames replace the poster
    shown.click(W / 2., H / 2.);
    let (ok, image) = shown.until(|i| green(rgb(i, W / 4., H / 4.)));
    assert!(
        ok,
        "no frame after the click: {:?}",
        rgb(&image, W / 4., H / 4.)
    );
    assert!(shown.heard(|e| *e == VideoEvent::Playing(true)));
    let (ok, _) = shown.until(|i| green(rgb(i, IN_MARK.0, IN_MARK.1)));
    assert!(ok, "the play mark stayed");

    // paused by the host: the mark is back over the frame
    shown.cx.update_entity(&shown.video, |v, cx| v.pause(cx));
    let (ok, image) = shown.until(|i| {
        let [r, g, _] = rgb(i, IN_MARK.0, IN_MARK.1);
        g > 40 && g < 140 && r < 40
    });
    assert!(
        ok,
        "no mark when paused: {:?}",
        rgb(&image, IN_MARK.0, IN_MARK.1)
    );
    assert!(shown.heard(|e| *e == VideoEvent::Playing(false)));
    // the controls show while it's paused: the bottom edge is darker than the frame
    let [_, g, _] = rgb(&image, W / 4., H - 6.);
    assert!(g < 150, "no controls: {g}");

    // the seek bar, from the play button to the time ("0:01 / 0:03", about 64 wide; silent, so
    // no sound buttons after it): a click moves the video there, and so does a drag; the video
    // stays paused
    let (row, left, right) = (CONTROLS_Y, 12. + 28. + 8., W - 12. - 64. - 8.);
    let along = |f: f32| left + (right - left) * f;
    shown.click(along(0.75), row);
    let at = shown.wait_at(2.25);
    assert!(
        at.is_some_and(|at| (at - 2.25).abs() < 0.3),
        "a click went to {at:?}"
    );
    shown.drag((along(0.25), row), (along(0.5), row));
    let at = shown.wait_at(1.5);
    assert!(
        at.is_some_and(|at| (at - 1.5).abs() < 0.3),
        "a drag went to {at:?}"
    );
    assert!(!shown.cx.read_entity(&shown.video, |v, _| v.is_playing()));

    // the play button plays it again, once (the click doesn't reach the picture too)
    shown.click(26., row);
    shown.step();
    assert!(shown.cx.read_entity(&shown.video, |v, _| v.is_playing()));
    let plays = shown
        .events
        .borrow()
        .iter()
        .filter(|e| **e == VideoEvent::Playing(true))
        .count();
    assert_eq!(plays, 2);
}

/// The middle of the controls' row: 8 above the bottom, 28 high.
const CONTROLS_Y: f32 = H - 8. - 14.;

#[test]
fn a_missing_video_says_so() {
    if !video::supported() {
        return eprintln!("skipped: GStreamer lacks {:?}", ludrift_video::missing());
    }
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nothing-here.webm");
    let mut shown = match Shown::open(&missing, Setup::clip()) {
        Ok(s) => s,
        Err(e) => return eprintln!("skipped: no headless renderer here ({e})"),
    };
    let start = Instant::now();
    while !shown.heard(|e| matches!(e, VideoEvent::Failed(_))) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no failure heard"
        );
        shown.step();
    }
    let error = shown.cx.read_entity(&shown.video, |v, _| v.error());
    assert_eq!(error.as_deref(), Some("Video not found."));
    assert!(!shown.cx.read_entity(&shown.video, |v, _| v.is_playing()));
    // on black: the play mark's triangle (playing again tries again), and the line at the bottom
    let (ok, _) = shown.until(|i| {
        bright_in(
            i,
            (W / 2. - 14., H / 2. - 14.),
            (W / 2. + 14., H / 2. + 14.),
        )
    });
    assert!(ok, "no play mark");
    let (ok, _) = shown.until(|i| bright_in(i, (12., H - 40.), (W / 2., H - 12.)));
    assert!(ok, "no line saying why");
}

/// Whether something light is drawn between two corners (logical pixels).
fn bright_in(image: &RgbaImage, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) -> bool {
    let scale = image.width() as f32 / W;
    let (x0, y0, x1, y1) = (x0 * scale, y0 * scale, x1 * scale, y1 * scale);
    (y0 as u32..y1 as u32)
        .flat_map(|y| (x0 as u32..x1 as u32).map(move |x| (x, y)))
        .any(|(x, y)| image.get_pixel(x, y).0[..3].iter().all(|c| *c > 150))
}
