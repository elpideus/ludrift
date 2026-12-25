//! Videos inside the window: trailers (Steam's HLS streams, mp4, webm), YouTube videos (an HLS
//! playlist with the sound apart, from the engine's `videos.stream`) and the short silent clips in
//! store pages. GStreamer decodes them; the window draws the frames.
//!
//! A [`Player`] plays one video. Its frames come out as BGRA pixels, scaled down to a width at most,
//! and the window takes the newest one when it draws ([`Player::frame_since`]). Sound goes to the
//! desktop's sound output through GStreamer, which keeps it in step with the picture.
//!
//! No GLib main loop: each player has a thread for GStreamer's messages and the controls, so a
//! control never waits on the network. Dropping a player stops it.
//!
//! Needs GStreamer 1.22 or newer: playbin3, souphttpsrc, hlsdemux2 and decoders for H.264 and VP9
//! (gst-libav, gst-plugins-good's vpx, or the graphics card's). [`available`] says whether they're
//! all there.

use gst::glib;
use gst::prelude::*;
use gst_video::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;

/// How a player starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Start with the sound off; [`Player::set_muted`] turns it on.
    pub muted: bool,
    /// No sound at all: no sound output is opened (store clips, tests). [`Player::set_muted`] and
    /// [`Player::set_volume`] then do nothing.
    pub silent: bool,
    /// Start again at the end. Without a gap where the format allows it (local files, and most
    /// clips once they're downloaded).
    pub looping: bool,
    /// Play as soon as it can; otherwise stop on the first frame.
    pub autoplay: bool,
    /// Scale bigger videos down to this width, keeping their shape. 0: their own size.
    pub max_width: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            muted: false,
            silent: false,
            looping: false,
            autoplay: true,
            max_width: 0,
        }
    }
}

/// One picture of the video.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// BGRA, 4 bytes a pixel, rows of `width * 4` bytes with no padding, top row first. Opaque
    /// (alpha 255).
    pub data: Arc<[u8]>,
    /// 1 for the first frame, one more for each frame after it.
    pub seq: u64,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.data.len())
            .field("seq", &self.seq)
            .finish()
    }
}

/// Whether GStreamer and everything a trailer or a store clip needs are installed. When not, the
/// window shows pictures instead.
pub fn available() -> bool {
    missing().is_empty()
}

/// What's missing for videos, in GStreamer's names ("hlsdemux2", "H.264 decoder"); empty when
/// nothing is.
pub fn missing() -> &'static [&'static str] {
    static MISSING: OnceLock<Vec<&'static str>> = OnceLock::new();
    MISSING.get_or_init(|| {
        if init().is_err() {
            return vec!["GStreamer"];
        }
        let mut missing = Vec::new();
        for element in [
            "playbin3",
            "appsink",
            "videoconvertscale",
            "souphttpsrc",
            "hlsdemux2",
            "matroskademux",
            "qtdemux",
        ] {
            if gst::ElementFactory::find(element).is_none() {
                missing.push(element);
            }
        }
        for (caps, name) in [
            ("video/x-h264", "H.264 decoder"),
            ("video/x-vp9", "VP9 decoder"),
        ] {
            if !decodes(caps) {
                missing.push(name);
            }
        }
        missing
    })
}

fn init() -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| gst::init().map_err(|e| format!("GStreamer didn't start: {e}")))
        .clone()
}

/// Whether some installed decoder takes `caps`.
fn decodes(caps: &str) -> bool {
    let caps = gst::Caps::builder(caps).build();
    let kind = gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_VIDEO;
    gst::ElementFactory::factories_with_type(kind, gst::Rank::MARGINAL)
        .iter()
        .any(|f| f.can_sink_any_caps(&caps))
}

/// One video playing. Cheap to ask from the window's thread: nothing here waits on GStreamer,
/// except dropping it (a few milliseconds).
pub struct Player {
    pipeline: gst::Element,
    shared: Arc<Shared>,
    commands: mpsc::Sender<Command>,
    worker: Option<JoinHandle<()>>,
    silent: bool,
}

/// What the player's thread, GStreamer's threads and the window share.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    stopping: AtomicBool,
}

#[derive(Default)]
struct State {
    frame: Option<Frame>,
    seq: u64,
    /// The video's own size, before scaling (square pixels).
    natural: Option<(u32, u32)>,
    duration: Option<f64>,
    error: Option<String>,
    buffering: Option<u8>,
    /// Whether it should be playing: what the controls said, true also while it's buffering.
    playing: bool,
    ended: bool,
    /// Where a seek goes, until it's there.
    seeking_to: Option<f64>,
    /// The plugins GStreamer said it lacks, in its words ("H.264 (High Profile) decoder").
    missing: Vec<String>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells the window there's something new to show.
    fn changed(&self) {
        let f = self
            .on_change
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(f) = f {
            f();
        }
    }
}

enum Command {
    /// From the start when `restart`: it had ended.
    Play {
        restart: bool,
    },
    Pause,
    Seek(f64),
}

impl Player {
    /// Opens a video: an `https://` or `file://` address (or a file's path) of an HLS stream
    /// (`.m3u8`, its sound in it or apart), an mp4 or a webm. It starts loading at once; a video
    /// that can't be played shows in [`error`](Self::error), not here. Fails only when GStreamer
    /// can't be used.
    pub fn open(url: &str, opts: Options) -> Result<Player, String> {
        Player::open_with(url, opts, None)
    }

    /// `audio_sink`: where the sound goes in place of the desktop's output (tests: a fakesink).
    fn open_with(
        url: &str,
        opts: Options,
        audio_sink: Option<gst::Element>,
    ) -> Result<Player, String> {
        init()?;
        let uri = to_uri(url)?;
        let shared = Arc::new(Shared::default());
        shared.state().playing = opts.autoplay;

        let sink = video_sink(opts.max_width, shared.clone())?;
        let pipeline = gst::ElementFactory::make("playbin3")
            .property("uri", &uri)
            .property("video-sink", &sink)
            .build()
            .map_err(|_| "GStreamer's playbin3 is missing.".to_string())?;
        // Video only, as it comes (the sink converts and scales), and the audio unless silent.
        // No subtitles, no visualisations, no deinterlacing.
        let flags = if opts.silent {
            "video+native-video"
        } else {
            "video+audio+soft-volume+native-video"
        };
        // A looping clip is kept on disk as it downloads (a temporary file, gone with the player):
        // played again from there, with no gap and no second download.
        let download = opts.looping && progressive(&uri);
        if download && let Some(folder) = download_folder() {
            let template = folder.join("clip-XXXXXX").to_string_lossy().into_owned();
            let bin = pipeline
                .downcast_ref::<gst::Bin>()
                .expect("playbin3 is a bin");
            // The download buffer (downloadbuffer) comes with GStreamer's file name; ours replaces it.
            bin.connect_deep_element_added(move |_, _, element| {
                if element.find_property("temp-template").is_some()
                    && element
                        .property::<Option<String>>("temp-template")
                        .is_some()
                {
                    element.set_property("temp-template", &template);
                }
            });
        }
        let flags = if download {
            format!("{flags}+download")
        } else {
            flags.to_string()
        };
        pipeline.set_property_from_str("flags", &flags);
        // The bus keeps working when stopped, so the thread still hears the wake-up on drop.
        pipeline.set_property("auto-flush-bus", false);
        if opts.muted && !opts.silent {
            pipeline.set_property("mute", true);
        }
        if let Some(sink) = audio_sink {
            pipeline.set_property("audio-sink", sink);
        }

        let bus = pipeline
            .bus()
            .ok_or_else(|| "GStreamer's playbin3 has no bus.".to_string())?;
        let (commands, received) = mpsc::channel();
        let worker = Worker {
            pipeline: pipeline.clone(),
            bus,
            shared: shared.clone(),
            looping: opts.looping,
            segments: opts.looping,
            prerolled: false,
            pending_seek: None,
            buffering: false,
            failed: false,
        };
        let worker = std::thread::Builder::new()
            .name("ludrift-video".into())
            .spawn(move || worker.run(received))
            .map_err(|e| format!("Couldn't start the video's thread: {e}"))?;

        Ok(Player {
            pipeline,
            shared,
            commands,
            worker: Some(worker),
            silent: opts.silent,
        })
    }

    /// The newest frame, when it's newer than frame `seq` (0: any frame).
    pub fn frame_since(&self, seq: u64) -> Option<Frame> {
        self.shared
            .state()
            .frame
            .as_ref()
            .filter(|f| f.seq > seq)
            .cloned()
    }

    /// The video's own size (before scaling, in square pixels), once the first frame is in. It can
    /// change in a stream that switches quality.
    pub fn natural_size(&self) -> Option<(u32, u32)> {
        self.shared.state().natural
    }

    /// Width over height, once known.
    pub fn aspect(&self) -> Option<f32> {
        self.natural_size()
            .filter(|&(_, h)| h > 0)
            .map(|(w, h)| w as f32 / h as f32)
    }

    /// Calls `f` when there's something new: a frame, the end, an error, buffering. It runs on
    /// GStreamer's threads, so it should only wake the window (send on a channel) and never wait on
    /// it.
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self
            .shared
            .on_change
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// Plays; from the start when it had ended, again after an error.
    pub fn play(&self) {
        let restart = {
            let mut s = self.shared.state();
            s.playing = true;
            s.error = None;
            let ended = std::mem::take(&mut s.ended);
            if ended {
                s.seeking_to = Some(0.0);
            }
            ended
        };
        self.send(Command::Play { restart });
    }

    pub fn pause(&self) {
        self.shared.state().playing = false;
        self.send(Command::Pause);
    }

    pub fn toggle(&self) {
        if self.is_playing() {
            self.pause()
        } else {
            self.play()
        }
    }

    /// Goes to `secs` from the start; a paused video shows the frame there.
    pub fn seek(&self, secs: f64) {
        let mut secs = secs.max(0.0);
        if let Some(d) = self.duration() {
            secs = secs.min(d);
        }
        {
            let mut s = self.shared.state();
            s.seeking_to = Some(secs);
            s.ended = false;
        }
        self.send(Command::Seek(secs));
    }

    /// Where it is, in seconds.
    pub fn position(&self) -> Option<f64> {
        {
            let s = self.shared.state();
            if s.seeking_to.is_some() {
                return s.seeking_to;
            }
            if s.ended && s.duration.is_some() {
                return s.duration;
            }
        }
        self.pipeline
            .query_position::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
    }

    /// How long it is, in seconds, once known.
    pub fn duration(&self) -> Option<f64> {
        if let Some(d) = self.shared.state().duration {
            return Some(d);
        }
        let d = self
            .pipeline
            .query_duration::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
            .filter(|d| *d > 0.0)?;
        self.shared.state().duration = Some(d);
        Some(d)
    }

    /// Whether it plays, or will as soon as it has loaded enough.
    pub fn is_playing(&self) -> bool {
        let s = self.shared.state();
        s.playing && !s.ended && s.error.is_none()
    }

    /// Whether it played to the end (never when looping).
    pub fn ended(&self) -> bool {
        self.shared.state().ended
    }

    pub fn set_muted(&self, muted: bool) {
        if !self.silent {
            self.pipeline.set_property("mute", muted);
        }
    }

    pub fn is_muted(&self) -> bool {
        self.silent || self.pipeline.property::<bool>("mute")
    }

    /// The sound's volume, from 0.0 (none) to 1.0 (as recorded), linear.
    pub fn set_volume(&self, volume: f64) {
        if !self.silent {
            self.pipeline.set_property("volume", volume.clamp(0.0, 1.0));
        }
    }

    pub fn volume(&self) -> f64 {
        if self.silent {
            0.0
        } else {
            self.pipeline.property::<f64>("volume")
        }
    }

    /// Why it can't play, in plain words.
    pub fn error(&self) -> Option<String> {
        self.shared.state().error.clone()
    }

    /// How much of what it needs before playing on has loaded (0 to 99), while it waits for it.
    pub fn buffering(&self) -> Option<u8> {
        self.shared.state().buffering
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            wake(&self.pipeline);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        *self
            .shared
            .on_change
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        let _ = self.pipeline.set_state(gst::State::Null);
        wake(&self.pipeline);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Wakes the player's thread from its wait on the bus.
fn wake(pipeline: &gst::Element) {
    if let Some(bus) = pipeline.bus() {
        let _ = bus.post(gst::message::Application::new(gst::Structure::new_empty(
            "ludrift-wake",
        )));
    }
}

fn to_uri(url: &str) -> Result<String, String> {
    if url.contains("://") {
        return Ok(url.to_string());
    }
    let path = std::path::Path::new(url);
    if path.is_absolute() {
        return glib::filename_to_uri(path, None)
            .map(|u| u.to_string())
            .map_err(|e| format!("Not a usable path: {e}"));
    }
    Err(format!("Not a video address: {url}"))
}

/// A file over HTTP, not a stream in pieces (HLS, DASH).
fn progressive(uri: &str) -> bool {
    let path = uri
        .split(['?', '#'])
        .next()
        .unwrap_or(uri)
        .to_ascii_lowercase();
    (path.starts_with("https://") || path.starts_with("http://"))
        && !path.ends_with(".m3u8")
        && !path.ends_with(".mpd")
}

/// Where looping clips wait while they play: `~/.cache/ludrift/video`. Emptied once each run, of
/// what a crash left (a file still being played keeps working without its name).
fn download_folder() -> Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let folder = ludrift_core::dirs::cache().join("video");
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
            std::fs::create_dir_all(&folder).ok()?;
            Some(folder)
        })
        .clone()
}

/// Converts and scales to BGRA at most `max_width` wide, keeping the shape, and hands each frame
/// to `shared`.
fn video_sink(max_width: u32, shared: Arc<Shared>) -> Result<gst::Element, String> {
    let missing = |name: &str| format!("GStreamer's {name} is missing.");
    let scale = gst::ElementFactory::make("videoconvertscale")
        .build()
        .map_err(|_| missing("videoconvertscale"))?;
    let max = if max_width == 0 {
        i32::MAX
    } else {
        max_width.min(i32::MAX as u32) as i32
    };
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", "BGRA")
        .field("width", gst::IntRange::new(1, max))
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    // One frame waits at most; a late one is dropped (and the decoder told to skip ahead).
    let sink = gst_app::AppSink::builder()
        .caps(&caps)
        .max_buffers(1)
        .drop(true)
        .enable_last_sample(false)
        .qos(true)
        .max_lateness(20_000_000)
        .build();

    // The size before scaling, for natural_size.
    let input = scale
        .static_pad("sink")
        .ok_or_else(|| missing("videoconvertscale"))?;
    let (shared_preroll, input_preroll) = (shared.clone(), input.clone());
    let input_sample = input.clone();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            // Paused: the first frame, and the frame a seek lands on.
            .new_preroll(move |sink| {
                let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                keep(&shared_preroll, &sample, &input_preroll);
                Ok(gst::FlowSuccess::Ok)
            })
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                keep(&shared, &sample, &input_sample);
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );

    let bin = gst::Bin::new();
    bin.add_many([&scale, sink.upcast_ref()])
        .map_err(|_| missing("appsink"))?;
    scale.link(&sink).map_err(|_| missing("appsink"))?;
    let ghost = gst::GhostPad::with_target(&input).map_err(|_| missing("videoconvertscale"))?;
    bin.add_pad(&ghost)
        .map_err(|_| missing("videoconvertscale"))?;
    Ok(bin.upcast())
}

/// Copies a frame out of GStreamer's buffer as the newest one.
fn keep(shared: &Shared, sample: &gst::Sample, input: &gst::Pad) {
    let (Some(caps), Some(buffer)) = (sample.caps(), sample.buffer()) else {
        return;
    };
    let Ok(info) = gst_video::VideoInfo::from_caps(caps) else {
        return;
    };
    let Ok(frame) = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info) else {
        return;
    };
    let (width, height) = (info.width(), info.height());
    let (row, rows) = (width as usize * 4, height as usize);
    let stride = frame.plane_stride()[0] as usize;
    let Ok(plane) = frame.plane_data(0) else {
        return;
    };
    if rows == 0 || stride < row || plane.len() < stride * (rows - 1) + row {
        return;
    }
    // Rows with padding (GStreamer doesn't pad BGRA here, but could) are packed.
    let data: Arc<[u8]> = if stride == row {
        Arc::from(&plane[..row * rows])
    } else {
        plane
            .chunks(stride)
            .take(rows)
            .flat_map(|r| &r[..row])
            .copied()
            .collect()
    };
    // Read for every frame: a stream that switches quality changes it.
    let natural = natural_size(input);

    {
        let mut s = shared.state();
        s.seq += 1;
        s.frame = Some(Frame {
            width,
            height,
            data,
            seq: s.seq,
        });
        if natural.is_some() {
            s.natural = natural;
        }
    }
    shared.changed();
}

/// The display size of what comes into the scaler: its pixels made square.
fn natural_size(input: &gst::Pad) -> Option<(u32, u32)> {
    let caps = input.current_caps()?;
    let info = gst_video::VideoInfo::from_caps(&caps).ok()?;
    let par = info.par();
    let (n, d) = (par.numer().max(1) as u64, par.denom().max(1) as u64);
    let width = (info.width() as u64 * n / d) as u32;
    Some((width, info.height()))
}

/// The player's thread: GStreamer's messages and the controls, one at a time.
struct Worker {
    pipeline: gst::Element,
    bus: gst::Bus,
    shared: Arc<Shared>,
    looping: bool,
    /// Loop with segment seeks, which leave no gap; off once the format shows it can't.
    segments: bool,
    /// The first frame is in and the pipeline paused or playing: seeks work from here.
    prerolled: bool,
    /// A seek asked for before that.
    pending_seek: Option<f64>,
    /// Paused to load more.
    buffering: bool,
    /// Stopped on an error; playing again starts over.
    failed: bool,
}

impl Worker {
    fn run(mut self, commands: mpsc::Receiver<Command>) {
        self.start();
        while !self.stopping() {
            loop {
                match commands.try_recv() {
                    Ok(command) if !self.stopping() => self.command(command),
                    Err(TryRecvError::Empty) => break,
                    _ => return self.stop(),
                }
            }
            if let Some(message) = self.bus.timed_pop(gst::ClockTime::from_mseconds(250))
                && !self.stopping()
            {
                self.message(&message);
            }
        }
        self.stop();
    }

    fn stopping(&self) -> bool {
        self.shared.stopping.load(Ordering::SeqCst)
    }

    fn stop(&self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }

    /// Loads it. Paused first when looping: the seek that makes looping gapless is done paused, on
    /// the first frame.
    fn start(&mut self) {
        self.prerolled = false;
        self.buffering = false;
        let playing = self.shared.state().playing;
        let state = if playing && !self.looping {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.pipeline.set_state(state);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Play { restart } => {
                if self.failed {
                    self.failed = false;
                    let _ = self.pipeline.set_state(gst::State::Null);
                    return self.start();
                }
                if restart {
                    self.seek(0.0);
                }
                if !self.buffering {
                    let _ = self.pipeline.set_state(gst::State::Playing);
                }
            }
            Command::Pause => {
                let _ = self.pipeline.set_state(gst::State::Paused);
            }
            Command::Seek(secs) => self.seek(secs),
        }
    }

    fn seek(&mut self, secs: f64) {
        if !self.prerolled {
            self.pending_seek = Some(secs);
            return;
        }
        let mut flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
        if self.looping && self.segments {
            flags |= gst::SeekFlags::SEGMENT;
        }
        let to = Some(gst::ClockTime::from_seconds_f64(secs.max(0.0)));
        let mut done = self.seek_with(flags, to);
        if !done && flags.contains(gst::SeekFlags::SEGMENT) {
            self.segments = false;
            done = self.seek_with(flags - gst::SeekFlags::SEGMENT, to);
        }
        let mut s = self.shared.state();
        s.ended = false;
        if !done {
            // It can't seek (a live stream): it stays where it is.
            s.seeking_to = None;
        }
    }

    fn seek_with(&self, flags: gst::SeekFlags, to: Option<gst::ClockTime>) -> bool {
        self.pipeline
            .seek(
                1.0,
                flags,
                gst::SeekType::Set,
                to,
                gst::SeekType::Set,
                gst::ClockTime::NONE,
            )
            .is_ok()
    }

    fn message(&mut self, message: &gst::Message) {
        use gst::MessageView as M;
        match message.view() {
            // Paused or playing with a frame in: the first time, or after a seek.
            M::AsyncDone(_) => {
                let first = !self.prerolled;
                self.prerolled = true;
                self.shared.state().seeking_to = None;
                if first {
                    if let Some(secs) = self.pending_seek.take() {
                        self.seek(secs);
                    } else if self.looping {
                        self.seek(0.0);
                    }
                    if self.shared.state().playing && !self.buffering {
                        let _ = self.pipeline.set_state(gst::State::Playing);
                    }
                }
            }
            // A looping video at its end: back to the start without stopping.
            M::SegmentDone(_) if self.looping => {
                let start = Some(gst::ClockTime::ZERO);
                if !self.seek_with(gst::SeekFlags::SEGMENT, start) {
                    self.segments = false;
                    self.seek(0.0);
                }
            }
            M::Eos(_) => {
                if self.looping {
                    // The format didn't loop by segments: start again with a plain seek.
                    self.segments = false;
                    self.seek(0.0);
                } else {
                    {
                        let mut s = self.shared.state();
                        s.ended = true;
                        s.playing = false;
                    }
                    let _ = self.pipeline.set_state(gst::State::Paused);
                    self.shared.changed();
                }
            }
            M::Buffering(b) => {
                let percent = b.percent().clamp(0, 100) as u8;
                let playing = {
                    let mut s = self.shared.state();
                    s.buffering = (percent < 100).then_some(percent);
                    s.playing && !s.ended
                };
                if percent < 100 {
                    if !self.buffering && playing {
                        let _ = self.pipeline.set_state(gst::State::Paused);
                    }
                    self.buffering = true;
                } else {
                    self.buffering = false;
                    if playing {
                        let _ = self.pipeline.set_state(gst::State::Playing);
                    }
                }
                self.shared.changed();
            }
            // The sound output changed: pick a new clock.
            M::ClockLost(_) => {
                if self.shared.state().playing && !self.buffering {
                    let _ = self.pipeline.set_state(gst::State::Paused);
                    let _ = self.pipeline.set_state(gst::State::Playing);
                }
            }
            M::DurationChanged(_) => self.shared.state().duration = None,
            M::Element(e) => {
                let Some(s) = e.structure().filter(|s| s.name() == "missing-plugin") else {
                    return;
                };
                let name = s
                    .get::<String>("name")
                    .unwrap_or_else(|_| "a plugin".into());
                // Without the video's decoder nothing shows, even if the sound plays.
                let video = s
                    .get::<gst::Caps>("detail")
                    .ok()
                    .and_then(|c| c.structure(0).map(|s| s.name().starts_with("video/")))
                    .unwrap_or(false);
                let mut state = self.shared.state();
                if video && state.error.is_none() {
                    state.error = Some(format!("Missing GStreamer plugin: {name}."));
                }
                state.missing.push(name);
                drop(state);
                if video {
                    self.fail();
                }
            }
            M::Error(e) => {
                let network = e
                    .src()
                    .and_then(|o| o.downcast_ref::<gst::Element>())
                    .and_then(|el| el.element_class().metadata("klass"))
                    .is_some_and(|k| k.contains("Network"));
                {
                    let mut s = self.shared.state();
                    if s.error.is_none() {
                        s.error = Some(plain_error(&e.error(), network, &s.missing));
                    }
                }
                self.fail();
            }
            _ => {}
        }
    }

    /// Stops on an error; [`Player::play`] tries again.
    fn fail(&mut self) {
        self.failed = true;
        self.prerolled = false;
        self.pending_seek = None;
        {
            let mut s = self.shared.state();
            s.buffering = None;
            s.seeking_to = None;
        }
        let _ = self.pipeline.set_state(gst::State::Null);
        // What the stopped pipeline still had to say (more errors) would reach a new start.
        while self.bus.pop().is_some() {}
        self.shared.changed();
    }
}

/// GStreamer's error, as the window says it. `network`: it came from the part that downloads.
fn plain_error(error: &glib::Error, network: bool, missing: &[String]) -> String {
    use gst::{CoreError, ResourceError, StreamError};
    let said = sentence(error.message());
    if let Some(kind) = error.kind::<ResourceError>() {
        return match kind {
            ResourceError::NotFound => "Video not found.".into(),
            ResourceError::NotAuthorized => "Video refused: no access.".into(),
            _ if network => format!("Video unreachable: {said}"),
            _ => format!("Video unreadable: {said}"),
        };
    }
    // The download stopped without saying why: no connection, or no such server.
    if network && error.matches(StreamError::Failed) {
        return "Video unreachable.".into();
    }
    if error.matches(CoreError::MissingPlugin) || error.matches(StreamError::CodecNotFound) {
        return match missing.first() {
            Some(name) => format!("Missing GStreamer plugin: {name}."),
            None => "No decoder for this video.".into(),
        };
    }
    if error.matches(StreamError::TypeNotFound) || error.matches(StreamError::WrongType) {
        return "Not a video.".into();
    }
    if error.kind::<StreamError>().is_some() {
        return format!("Video damaged: {said}");
    }
    format!("Video: {said}")
}

/// `text` ending with a full stop.
fn sentence(text: &str) -> String {
    let text = text.trim().trim_end_matches('.');
    format!("{text}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_in_plain_words() {
        let not_found = glib::Error::new(gst::ResourceError::NotFound, "Not Found (404)");
        assert_eq!(plain_error(&not_found, true, &[]), "Video not found.");
        let offline = glib::Error::new(
            gst::ResourceError::OpenRead,
            "Could not resolve server name.",
        );
        assert_eq!(
            plain_error(&offline, true, &[]),
            "Video unreachable: Could not resolve server name."
        );
        let codec = glib::Error::new(gst::CoreError::MissingPlugin, "missing");
        assert_eq!(
            plain_error(&codec, false, &["H.264 (High Profile) decoder".into()]),
            "Missing GStreamer plugin: H.264 (High Profile) decoder."
        );
        let broken = glib::Error::new(gst::StreamError::Decode, "Could not decode stream");
        assert_eq!(
            plain_error(&broken, false, &[]),
            "Video damaged: Could not decode stream."
        );
        let dropped = glib::Error::new(gst::StreamError::Failed, "Internal data stream error.");
        assert_eq!(plain_error(&dropped, true, &[]), "Video unreachable.");
    }

    /// The window can keep a player anywhere, and hand frames to other threads.
    #[test]
    fn players_and_frames_cross_threads() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<Player>();
        send_sync::<Frame>();
    }

    #[test]
    fn addresses_and_paths() {
        assert_eq!(
            to_uri("https://example.com/a.webm").unwrap(),
            "https://example.com/a.webm"
        );
        assert_eq!(to_uri("/tmp/a b.mp4").unwrap(), "file:///tmp/a%20b.mp4");
        assert!(to_uri("a.mp4").is_err());
        assert!(progressive("https://cdn/a.webm?t=1"));
        assert!(!progressive("https://cdn/hls_264_master.m3u8?t=1"));
        assert!(!progressive("file:///tmp/a.webm"));
    }

    /// Half a second of video with (silent) sound, in a webm; None where it can't be made.
    fn clip_with_sound(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        if !available() {
            eprintln!("skipped: missing {:?}", missing());
            return None;
        }
        let path = dir.join("sound.webm");
        let made = std::process::Command::new("gst-launch-1.0")
            .arg("-q")
            .args(
                format!(
                    "webmmux name=mux ! filesink location={} \
                     videotestsrc num-buffers=15 ! video/x-raw,framerate=30/1 \
                     ! vp8enc deadline=1 ! mux. \
                     audiotestsrc wave=silence num-buffers=24 ! audioconvert ! opusenc ! mux.",
                    path.display()
                )
                .split_whitespace(),
            )
            .output()
            .is_ok_and(|o| o.status.success());
        if !made {
            eprintln!("skipped: gst-launch-1.0 couldn't make the clip");
        }
        made.then_some(path)
    }

    fn wait(secs: u64, mut done: impl FnMut() -> bool) -> bool {
        let start = std::time::Instant::now();
        while !done() {
            if start.elapsed().as_secs() >= secs {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        true
    }

    /// Runs a gst-launch-1.0 pipeline to its end. hlssink2 sometimes gets stuck there (about one run in
    /// thirty, GStreamer 1.28): one that takes over 10 seconds is stopped, and counts as failed.
    fn launched(pipeline: &str) -> bool {
        let child = std::process::Command::new("gst-launch-1.0")
            .arg("-q")
            .args(pipeline.split_whitespace())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return false };
        let mut ended = None;
        wait(10, || {
            ended = child.try_wait().ok().flatten();
            ended.is_some()
        });
        if ended.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        ended.is_some_and(|status| status.success())
    }

    /// An HLS stream as Ludrift writes YouTube's (`videos.stream`): a master playlist naming the
    /// picture's playlist and, apart, the sound's. 4 seconds in pieces of 1, H.264 and AAC.
    fn hls_with_sound_apart(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        if !available() {
            eprintln!("skipped: missing {:?}", missing());
            return None;
        }
        let has = |e: &str| gst::ElementFactory::find(e).is_some();
        let video = ["x264enc", "openh264enc"].into_iter().find(|e| has(e));
        let audio = ["avenc_aac", "fdkaacenc", "voaacenc"]
            .into_iter()
            .find(|e| has(e));
        let ts = has("hlssink2") && has("tsdemux");
        let (Some(video), Some(audio), true) = (video, audio, ts) else {
            eprintln!("skipped: no H.264 or AAC encoder, or no hlssink2 or tsdemux");
            return None;
        };
        let sink = |name: &str| {
            format!(
                "hlssink2 name=hls location={0}/{name}%05d.ts playlist-location={0}/{name}.m3u8 \
                 target-duration=1 playlist-length=0 max-files=0",
                dir.display()
            )
        };
        let pipelines = [
            format!(
                "videotestsrc num-buffers=120 ! video/x-raw,width=320,height=180,framerate=30/1 \
                 ! videoconvert ! {video} ! h264parse ! {}",
                sink("picture")
            ),
            format!(
                "audiotestsrc num-buffers=200 samplesperbuffer=1024 ! audio/x-raw,rate=48000 \
                 ! audioconvert ! {audio} ! aacparse ! hls.audio {}",
                sink("sound")
            ),
        ];
        for pipeline in pipelines {
            if !(0..3).any(|_| launched(&pipeline)) {
                eprintln!("skipped: gst-launch-1.0 couldn't make the stream");
                return None;
            }
        }
        let master = dir.join("video.m3u8");
        std::fs::write(
            &master,
            "#EXTM3U\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"sound\",NAME=\"Sound\",DEFAULT=YES,AUTOSELECT=YES,URI=\"sound.m3u8\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=400000,RESOLUTION=320x180,CODECS=\"avc1.640014\",AUDIO=\"sound\"\n\
             picture.m3u8\n",
        )
        .ok()?;
        Some(master)
    }

    /// Where the sound is, in the video's time: its last piece's.
    fn sound_at(sink: &gst::Element) -> Option<f64> {
        let sample = sink.property::<Option<gst::Sample>>("last-sample")?;
        let pts = sample.buffer()?.pts()?;
        let segment = sample.segment()?.downcast_ref::<gst::ClockTime>()?.clone();
        segment.to_stream_time(pts).map(|t| t.seconds_f64())
    }

    /// The sound apart plays with the picture, and follows a seek. Into a fakesink, never the
    /// speakers.
    #[test]
    fn hls_sound_apart_plays_in_step() {
        let dir = tempfile::tempdir().unwrap();
        let Some(master) = hls_with_sound_apart(dir.path()) else {
            return;
        };
        let quiet = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .property("enable-last-sample", true)
            .build()
            .unwrap();
        let opts = Options {
            autoplay: false,
            ..Options::default()
        };
        let player =
            Player::open_with(master.to_str().unwrap(), opts, Some(quiet.clone())).unwrap();
        assert!(wait(10, || player.frame_since(0).is_some()));
        assert_eq!(sinks(&player), ["GstAppSink", "GstFakeSink"]);
        assert!((player.duration().unwrap() - 4.0).abs() < 0.2);

        player.seek(2.0);
        assert!(wait(5, || player
            .position()
            .is_some_and(|p| (p - 2.0).abs() < 0.1)));
        player.play();
        // a moment of playing, then picture and sound are at the same place
        assert!(wait(5, || player.position().is_some_and(|p| p > 2.5)));
        let (picture, sound) = (player.position().unwrap(), sound_at(&quiet).unwrap());
        assert!((picture - sound).abs() < 0.25, "{picture} {sound}");
        assert!(wait(5, || player.ended()));
        assert_eq!(player.error(), None);
    }

    /// The pipeline's outputs (sinks, not the bins around them), inside bins too, sorted.
    fn sinks(player: &Player) -> Vec<String> {
        let bin = player.pipeline.downcast_ref::<gst::Bin>().unwrap();
        let mut sinks: Vec<String> = bin
            .iterate_recurse()
            .into_iter()
            .flatten()
            .filter(|e| !e.is::<gst::Bin>())
            .filter(|e| {
                e.element_class()
                    .metadata("klass")
                    .is_some_and(|k| k.contains("Sink"))
            })
            .map(|e| e.type_().name().to_string())
            .collect();
        sinks.sort();
        sinks
    }

    /// Silent opens no sound output, even for a video with sound.
    #[test]
    fn silent_has_no_sound_output() {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = clip_with_sound(dir.path()) else {
            return;
        };
        let opts = Options {
            silent: true,
            ..Options::default()
        };
        let player = Player::open(path.to_str().unwrap(), opts).unwrap();
        assert!(wait(10, || player.frame_since(0).is_some()));
        // (the search reaches inside bins: it finds the demuxer)
        let bin = player.pipeline.downcast_ref::<gst::Bin>().unwrap();
        let demuxer = bin
            .iterate_recurse()
            .into_iter()
            .flatten()
            .any(|e| e.factory().is_some_and(|f| f.name() == "matroskademux"));
        assert!(demuxer);
        assert_eq!(sinks(&player), ["GstAppSink"]);
        assert!(player.is_muted());
    }

    /// With sound, into a fakesink here (never the speakers): mute and volume, and the end comes
    /// with the sound's clock.
    #[test]
    fn sound_mutes_and_plays_along() {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = clip_with_sound(dir.path()) else {
            return;
        };
        let opts = Options {
            muted: true,
            ..Options::default()
        };
        let quiet = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build()
            .unwrap();
        let player = Player::open_with(path.to_str().unwrap(), opts, Some(quiet)).unwrap();
        assert!(player.is_muted());
        assert!(wait(10, || player.frame_since(0).is_some()));
        assert_eq!(sinks(&player), ["GstAppSink", "GstFakeSink"]);
        player.set_muted(false);
        assert!(!player.is_muted());
        player.set_volume(0.5);
        assert!((player.volume() - 0.5).abs() < 1e-6);
        player.set_volume(3.0);
        assert!((player.volume() - 1.0).abs() < 1e-6);
        assert!(wait(5, || player.ended()));
        assert_eq!(player.error(), None);
    }
}
