//! Plays a video without sound for a few seconds and says what came out:
//! `cargo run -p ludrift-video --example probe -- <address> [seconds] [--loop] [--width N]
//! [--seek S]` (`--seek`: halfway through, go to S seconds).

use ludrift_video::{Frame, Options, Player};
use std::time::{Duration, Instant};

fn main() {
    let (mut url, mut seconds, mut looping, mut width, mut seek) = (None, 4.0, false, 1280, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--loop" => looping = true,
            "--width" => width = args.next().and_then(|w| w.parse().ok()).unwrap_or(width),
            "--seek" => seek = args.next().and_then(|s| s.parse::<f64>().ok()),
            _ => match arg.parse::<f64>() {
                Ok(s) => seconds = s,
                Err(_) => url = Some(arg),
            },
        }
    }
    let Some(url) = url else {
        eprintln!("usage: probe <address> [seconds] [--loop] [--width N] [--seek S]");
        std::process::exit(2);
    };

    let checking = Instant::now();
    if !ludrift_video::available() {
        println!("missing: {:?}", ludrift_video::missing());
    }
    println!("GStreamer checked in {} ms", checking.elapsed().as_millis());

    let opened = Instant::now();
    let ms = || opened.elapsed().as_millis();
    let opts = Options {
        silent: true,
        looping,
        max_width: width,
        ..Options::default()
    };
    let player = match Player::open(&url, opts) {
        Ok(p) => p,
        Err(e) => {
            println!("error: {e}");
            std::process::exit(1);
        }
    };

    let mut first = None;
    let mut last: Option<Frame> = None;
    let mut lowest_buffering = None::<u8>;
    let (mut seen, mut longest_wait) = (Instant::now(), Duration::ZERO);
    let mut sought = None;
    while opened.elapsed() < Duration::from_secs_f64(seconds) && player.error().is_none() {
        if let Some(frame) = player.frame_since(last.as_ref().map_or(0, |f| f.seq)) {
            match &last {
                None => {
                    first = Some(opened.elapsed());
                    println!(
                        "first frame after {} ms: {}x{}",
                        ms(),
                        frame.width,
                        frame.height
                    );
                }
                Some(l) => {
                    if (l.width, l.height) != (frame.width, frame.height) {
                        println!("size now {}x{} at {} ms", frame.width, frame.height, ms());
                    }
                    if l.seq < 5 && frame.seq >= 5 {
                        println!("moving after {} ms", ms());
                    }
                    if sought.is_none() {
                        longest_wait = longest_wait.max(seen.elapsed());
                    }
                }
            }
            if let Some((at, to)) = sought.take() {
                let took = Instant::now().duration_since(at).as_millis();
                println!("seek to {to} s: a frame after {took} ms");
            }
            seen = Instant::now();
            last = Some(frame);
        }
        if let Some(to) = seek
            && opened.elapsed() > Duration::from_secs_f64(seconds / 2.0)
        {
            seek = None;
            player.seek(to);
            sought = Some((Instant::now(), to));
            seen = Instant::now();
        }
        if let Some(b) = player.buffering() {
            lowest_buffering = Some(lowest_buffering.map_or(b, |l| l.min(b)));
        }
        if player.ended() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let played = first.map(|f| opened.elapsed().saturating_sub(f));
    println!("natural size: {:?}", player.natural_size());
    println!(
        "frames: {} in {:.1} s",
        last.as_ref().map_or(0, |f| f.seq),
        played.unwrap_or_default().as_secs_f64()
    );
    println!(
        "longest wait between frames: {} ms",
        longest_wait.as_millis()
    );
    println!("duration: {:?}", player.duration());
    println!("position: {:?}", player.position());
    println!("ended: {}", player.ended());
    if let Some(b) = lowest_buffering {
        println!("buffering went down to {b}%");
    }
    println!("error: {:?}", player.error());
    let dropping = Instant::now();
    drop(player);
    println!("dropped in {} ms", dropping.elapsed().as_millis());
}
