//! A real YouTube video, played without sound: Ludrift's own yt-dlp (fetched into a temporary
//! folder) finds its streams (`videos.stream`), and the player shows them and seeks in them. Uses
//! the network (GitHub, YouTube), so it's left out of a plain `cargo test`:
//!     cargo test -p ludrift-video --test youtube -- --ignored

use ludrift_video::{Options, Player};
use std::time::{Duration, Instant};

/// gameranx's "Cyberpunk 2077 (Next-Gen) - Before You Buy", 8 minutes 19.
const VIDEO: &str = "https://www.youtube.com/watch?v=8WP6qnR5NXM";

fn wait_for<T>(secs: u64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        if let Some(v) = f() {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
#[ignore]
fn a_youtube_video_plays() {
    if !ludrift_video::available() {
        eprintln!("skipped: missing {:?}", ludrift_video::missing());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (cache, runtimes) = (dir.path().join("cache"), dir.path().join("Runtimes"));
    let asked = Instant::now();
    let stream = ludrift_buying::stream(VIDEO, false, &cache, &runtimes).unwrap();
    eprintln!("{stream:?} in {} ms", asked.elapsed().as_millis());
    assert_eq!(stream.id, "8WP6qnR5NXM");
    assert!(stream.url.starts_with("file://") && stream.url.ends_with(".m3u8"));
    assert_eq!((stream.width, stream.height), (1920, 1080));
    assert!(stream.sound);
    assert!(runtimes.join("tools/yt-dlp").is_file());
    // kept: the same answer again, without yt-dlp
    let again = Instant::now();
    assert_eq!(
        ludrift_buying::stream(VIDEO, false, &cache, &runtimes).unwrap(),
        stream
    );
    assert!(again.elapsed() < Duration::from_millis(100));

    let opts = Options {
        silent: true,
        max_width: 640,
        ..Options::default()
    };
    let player = Player::open(&stream.url, opts).unwrap();
    let first = wait_for(20, || player.frame_since(0)).expect("no frame");
    assert_eq!((first.width, first.height), (640, 360));
    let duration = player.duration().unwrap();
    assert!(
        (duration - stream.duration_secs.unwrap()).abs() < 2.0,
        "{duration}"
    );
    // it moves, and goes where it's sent
    assert!(wait_for(10, || player.frame_since(first.seq + 30)).is_some());
    player.seek(300.0);
    let at = wait_for(15, || {
        player.position().filter(|p| (300.5..330.0).contains(p))
    });
    assert!(at.is_some(), "position {:?}", player.position());
    assert_eq!(player.error(), None);
}
