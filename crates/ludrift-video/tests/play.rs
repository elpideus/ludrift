//! Plays short clips made on the spot with gst-launch-1.0, always without sound. Skipped, with a
//! note, where gst-launch-1.0 or the plugins aren't installed.

use ludrift_video::{Frame, Options, Player};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// 2 seconds of colour bars, 640×360 at 30 frames a second: VP8 with a silent Opus track.
fn webm(dir: &Path) -> Option<PathBuf> {
    let path = dir.join("bars.webm");
    let pipeline = format!(
        "webmmux name=mux ! filesink location={} \
         videotestsrc num-buffers=60 ! video/x-raw,width=640,height=360,framerate=30/1 \
         ! vp8enc deadline=1 ! mux. \
         audiotestsrc wave=silence num-buffers=94 ! audioconvert ! opusenc ! mux.",
        path.display()
    );
    launch(&pipeline).then_some(path)
}

/// 1 second, 320×240, H.264 in mp4.
fn mp4(dir: &Path) -> Option<PathBuf> {
    let path = dir.join("bars.mp4");
    let encoder = ["x264enc", "openh264enc"].into_iter().find(|e| {
        Command::new("gst-inspect-1.0")
            .arg(e)
            .output()
            .is_ok_and(|o| o.status.success())
    })?;
    let pipeline = format!(
        "videotestsrc num-buffers=30 ! video/x-raw,width=320,height=240,framerate=30/1 \
         ! videoconvert ! {encoder} ! h264parse ! mp4mux ! filesink location={}",
        path.display()
    );
    launch(&pipeline).then_some(path)
}

/// Runs a gst-launch-1.0 pipeline (the temporary folder's path has no spaces).
fn launch(pipeline: &str) -> bool {
    Command::new("gst-launch-1.0")
        .arg("-q")
        .args(pipeline.split_whitespace())
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Whether this PC plays videos; a note when not.
fn playable() -> bool {
    if !ludrift_video::available() {
        eprintln!("skipped: missing {:?}", ludrift_video::missing());
    }
    ludrift_video::available()
}

/// A clip, or None (with a note) where this PC can't make or play one.
fn clip(make: fn(&Path) -> Option<PathBuf>, dir: &Path) -> Option<PathBuf> {
    if Command::new("gst-launch-1.0")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("skipped: gst-launch-1.0 isn't installed");
        return None;
    }
    if !playable() {
        return None;
    }
    let made = make(dir);
    if made.is_none() {
        eprintln!("skipped: gst-launch-1.0 couldn't make the clip (an encoder is missing)");
    }
    made
}

fn silent(autoplay: bool, looping: bool, max_width: u32) -> Options {
    Options {
        muted: true,
        silent: true,
        looping,
        autoplay,
        max_width,
    }
}

fn wait_for<T>(secs: f64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs_f64(secs) {
        if let Some(v) = f() {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

fn first_frame(player: &Player) -> Frame {
    wait_for(10.0, || player.frame_since(0)).expect("no frame")
}

fn newest(player: &Player) -> u64 {
    player.frame_since(0).map_or(0, |f| f.seq)
}

/// The BGRA pixel at (`x`, `y`).
fn pixel(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = (y * f.width + x) as usize * 4;
    f.data[i..i + 4].try_into().unwrap()
}

#[test]
fn frames_come_scaled_in_bgra() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = clip(webm, dir.path()) else {
        return;
    };
    let player = Player::open(path.to_str().unwrap(), silent(true, false, 320)).unwrap();
    let changes = Arc::new(AtomicUsize::new(0));
    let counter = changes.clone();
    player.on_change(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });

    let frame = first_frame(&player);
    assert_eq!((frame.width, frame.height), (320, 180));
    assert_eq!(frame.data.len(), 320 * 180 * 4);
    assert_eq!(player.natural_size(), Some((640, 360)));
    assert!((player.aspect().unwrap() - 16.0 / 9.0).abs() < 0.01);
    // Colour bars: white, then yellow (red and green, no blue). In BGRA, blue comes first.
    let white = pixel(&frame, 10, 20);
    assert!(white.iter().take(3).all(|c| *c > 150), "{white:?}");
    assert_eq!(white[3], 255);
    let yellow = pixel(&frame, 320 * 3 / 14, 20);
    assert!(
        yellow[0] < 70 && yellow[1] > 150 && yellow[2] > 150,
        "{yellow:?}"
    );

    // Only newer frames, and they keep coming.
    assert!(player.frame_since(newest(&player)).is_none());
    let seq = newest(&player);
    assert!(wait_for(3.0, || player.frame_since(seq + 10)).is_some());
    assert!(changes.load(Ordering::SeqCst) > 10);
    assert!(player.is_playing());
    assert!((player.duration().unwrap() - 2.0).abs() < 0.1);
}

#[test]
fn mp4_at_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = clip(mp4, dir.path()) else {
        return;
    };
    let uri = format!("file://{}", path.display());
    let player = Player::open(&uri, silent(true, false, 0)).unwrap();
    let frame = first_frame(&player);
    assert_eq!((frame.width, frame.height), (320, 240));
    assert!(wait_for(5.0, || player.ended().then_some(())).is_some());
    assert!((player.duration().unwrap() - 1.0).abs() < 0.1);
    assert_eq!(player.error(), None);
}

#[test]
fn pause_seek_play_to_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = clip(webm, dir.path()) else {
        return;
    };
    let player = Player::open(path.to_str().unwrap(), silent(false, false, 0)).unwrap();

    // Not autoplay: it stops on the first frame.
    let first = first_frame(&player);
    assert_eq!((first.width, first.height), (640, 360));
    assert!(!player.is_playing());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        player.frame_since(first.seq).is_none(),
        "moved while paused"
    );
    assert!(player.position().unwrap() < 0.05);

    // A paused seek shows the frame there.
    let seq = newest(&player);
    player.seek(1.0);
    assert!(wait_for(5.0, || player.frame_since(seq)).is_some());
    let at = wait_for(5.0, || player.position().filter(|p| (p - 1.0).abs() < 0.05));
    assert!(at.is_some(), "position {:?}", player.position());
    assert!(!player.is_playing());

    // Plays, pauses, stays paused.
    player.play();
    assert!(player.is_playing());
    let seq = newest(&player);
    assert!(wait_for(3.0, || player.frame_since(seq + 5)).is_some());
    player.pause();
    assert!(!player.is_playing());
    std::thread::sleep(Duration::from_millis(150));
    let held = newest(&player);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(newest(&player), held, "moved while paused");

    // To the end: it stops there, on its last frame.
    player.toggle();
    assert!(wait_for(5.0, || player.ended().then_some(())).is_some());
    assert!(!player.is_playing());
    assert!((player.position().unwrap() - player.duration().unwrap()).abs() < 0.1);
    let last = newest(&player);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(newest(&player), last);

    // Playing again starts over.
    player.play();
    assert!(!player.ended());
    assert!(wait_for(3.0, || player.frame_since(last + 5)).is_some());
    let p = player.position().unwrap();
    assert!(p < 1.5, "position {p}");
}

#[test]
fn loops_without_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = clip(webm, dir.path()) else {
        return;
    };
    let player = Player::open(path.to_str().unwrap(), silent(true, true, 320)).unwrap();
    first_frame(&player);

    // Past the end twice, watching the longest wait between frames.
    let (start, mut seen, mut seq) = (Instant::now(), Instant::now(), newest(&player));
    let mut longest = Duration::ZERO;
    while start.elapsed() < Duration::from_millis(4500) {
        let now = newest(&player);
        if now != seq {
            if seq > 2 {
                longest = longest.max(seen.elapsed());
            }
            seq = now;
            seen = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!player.ended());
    assert!(player.is_playing());
    // 30 frames a second for about 4.4 seconds.
    assert!(seq > 110, "{seq} frames");
    assert!(longest < Duration::from_millis(150), "waited {longest:?}");
    assert!(player.position().unwrap() < 2.1);
    assert_eq!(player.error(), None);

    // A seek keeps it looping.
    player.seek(1.5);
    let at = wait_for(3.0, || player.position().filter(|p| (1.4..1.9).contains(p)));
    assert!(at.is_some(), "position {:?}", player.position());
    let back = wait_for(3.0, || player.position().filter(|p| *p < 1.0));
    assert!(back.is_some(), "position {:?}", player.position());
    assert!(!player.ended());
}

#[test]
fn drops_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let Some(path) = clip(webm, dir.path()) else {
        return;
    };
    let path = path.to_str().unwrap();

    // While playing.
    let player = Player::open(path, silent(true, true, 0)).unwrap();
    first_frame(&player);
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    drop(player);
    let playing = start.elapsed();

    // Before anything has loaded.
    let player = Player::open(path, silent(true, false, 0)).unwrap();
    let start = Instant::now();
    drop(player);
    let loading = start.elapsed();

    assert!(playing < Duration::from_millis(300), "{playing:?}");
    assert!(loading < Duration::from_millis(300), "{loading:?}");
}

#[test]
fn errors_in_plain_words() {
    if !playable() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();

    let gone = dir.path().join("gone.webm");
    let player = Player::open(gone.to_str().unwrap(), silent(true, false, 0)).unwrap();
    let error = wait_for(5.0, || player.error());
    assert_eq!(error.as_deref(), Some("Video not found."));
    assert!(!player.is_playing());
    assert!(player.frame_since(0).is_none());
    // Playing again tries again.
    player.play();
    assert!(wait_for(5.0, || player.error()).is_some());

    let text = dir.path().join("text.webm");
    std::fs::write(&text, "not a video, only words. ".repeat(200)).unwrap();
    let player = Player::open(text.to_str().unwrap(), silent(true, false, 0)).unwrap();
    let error = wait_for(5.0, || player.error());
    assert_eq!(error.as_deref(), Some("Not a video."));

    assert!(Player::open("bars.webm", silent(true, false, 0)).is_err());
}
