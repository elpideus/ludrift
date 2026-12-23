//! Long jobs and their progress (a runtime downloading, later games installing): any engine event
//! whose topic ends in `.progress`, with `name`, `done` and `total`, becomes a running job here
//! until it's done. Views observe the model to draw progress bars.

use crate::i18n::t;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{AppContext as _, Context, ElementId, Entity};
use ludrift_core::Engine;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a button and a line in Downloads say for what is done ([`Job::doing`]): "Updating",
/// "Checking files"…
pub fn label(doing: &str) -> &'static str {
    match doing {
        "install" | "setup" => t("jobs-installing"),
        "installer" => t("jobs-installer-open"),
        "update" => t("jobs-updating"),
        "repair" => t("jobs-checking"),
        "move" => t("jobs-moving"),
        "uninstall" => t("jobs-uninstalling"),
        "prepare" => t("jobs-preparing"),
        "wait" => t("jobs-waiting"),
        "paused" => t("jobs-paused-plain"),
        "art" => t("jobs-pictures"),
        _ => t("jobs-downloading"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub name: String,
    /// What is done: "install", "update", "repair", "move", "uninstall", "prepare"; empty for a plain download.
    pub what: String,
    pub done: u64,
    pub total: u64,
    /// While it's paused: when it goes on (the engine's words).
    pub why: String,
    /// The same, as the engine names it (see [`wait_words`]).
    pub wait: serde_json::Value,
    /// It ended without doing it (failed or stopped: the engine's `"ok": false`). It leaves the
    /// running jobs without a "Done" line; a notification tells what happened.
    pub failed: bool,
    /// An installer's music: whether it's muted. None: there's none, or nothing to mute it with.
    pub muted: Option<bool>,
}

impl Job {
    /// When it goes on, in the user's language.
    pub fn why_words(&self) -> String {
        wait_words(&self.wait).unwrap_or_else(|| self.why.clone())
    }
}

/// Why work waits, in the user's language, from the engine's name for it
/// (`ludrift_core::waiting::Wait::key`). `None`: it doesn't name one.
pub fn wait_words(wait: &serde_json::Value) -> Option<String> {
    match wait["kind"].as_str()? {
        "game" => Some(t("jobs-goes-on-after-game").into()),
        "until" => Some(crate::i18n::tf(
            "jobs-goes-on-at",
            &[("time", wait["at"].as_str().unwrap_or_default().into())],
        )),
        _ => None,
    }
}

impl Job {
    /// What is done, as a key for [`label`] and [`Job::stop_hint`]: install, update, repair, move,
    /// uninstall, prepare, wait, paused, download.
    pub fn doing(&self) -> &'static str {
        match self.what.as_str() {
            "install" => "install",
            // one of your own games, by its installer: itself, or with its own window
            "setup" => "setup",
            "installer" => "installer",
            "update" => "update",
            "repair" => "repair",
            "move" => "move",
            "uninstall" => "uninstall",
            // the Windows folder of a game's first start
            "prepare" => "prepare",
            "wait" => "wait",
            "paused" => "paused",
            // pictures from SteamGridDB
            "art" => "art",
            _ => "download",
        }
    }

    /// Work on a game's files, that the user can stop.
    pub fn stoppable(doing: &str) -> bool {
        matches!(
            doing,
            "install" | "setup" | "installer" | "update" | "repair" | "move" | "wait" | "paused"
        )
    }

    /// What a stop button says, for what is done ([`Job::doing`]): what becomes of the work so far.
    pub fn stop_hint(doing: &str) -> &'static str {
        match doing {
            "move" => t("jobs-stop-move"),
            "setup" | "installer" => t("jobs-stop-setup"),
            "wait" => t("jobs-stop-wait"),
            // an install asks; one that waits may be one
            "install" | "paused" => t("jobs-stop-ask"),
            _ => t("jobs-stop"),
        }
    }

    /// It tells how far it is in bytes (some tell files, or parts of a hundred): it has a speed.
    pub fn moves_bytes(&self) -> bool {
        self.total >= 1 << 20 && matches!(self.doing(), "install" | "update" | "move" | "download")
    }

    /// 0.0 to 1.0 (0 when the total isn't known).
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).min(1.0) as f32
        }
    }
}

/// How fast something downloads, lately: for its speed, and the line in Downloads.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    /// How far it was, lately (newest last): the speed is taken over these.
    seen: VecDeque<(Instant, u64)>,
    /// Bytes a second, one for each second, newest last.
    pub rates: VecDeque<f32>,
    /// The fastest of them all.
    pub peak: f32,
    /// When the last one was taken.
    taken: Option<Instant>,
}

impl Trace {
    /// How many seconds the line in Downloads covers.
    pub const SECONDS: usize = 90;
    /// The speed is an average over this long: stores tell how far they are in jumps.
    const OVER: Duration = Duration::from_secs(5);
    /// Some tell it every second or two: until then, it went on as before.
    const BETWEEN: Duration = Duration::from_secs(2);

    /// It got this far.
    pub fn at(&mut self, now: Instant, done: u64) {
        // another step of the work (checking, then downloading) counts from the start again
        if self.seen.back().is_some_and(|(_, d)| done < *d) {
            self.seen.clear();
        }
        if self.seen.back().is_none_or(|(_, d)| *d != done) {
            self.seen.push_back((now, done));
        }
        // one from before the time looked at stays, to measure from
        while self
            .seen
            .get(1)
            .is_some_and(|(t, _)| now.duration_since(*t) >= Self::OVER)
        {
            self.seen.pop_front();
        }
    }

    /// Bytes a second now; it falls to nothing when nothing comes.
    fn now(&self, now: Instant) -> f32 {
        let (Some((start, from)), Some((last, to))) = (self.seen.front(), self.seen.back()) else {
            return 0.;
        };
        let quiet = now.duration_since(*last);
        if quiet >= Self::OVER {
            return 0.;
        }
        let until = if quiet < Self::BETWEEN { *last } else { now };
        let over = until.duration_since(*start).max(Duration::from_millis(900));
        (to - from) as f32 / over.as_secs_f32()
    }

    /// Takes the speed of this second, when it's time. Whether it did.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.keep(now, self.now(now))
    }

    /// Keeps a speed told by whoever downloads, when it's time. Whether it did.
    pub fn keep(&mut self, now: Instant, rate: f32) -> bool {
        if self
            .taken
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(950))
        {
            return false;
        }
        self.taken = Some(now);
        self.rates.push_back(rate);
        if self.rates.len() > Self::SECONDS {
            self.rates.pop_front();
        }
        self.peak = self.peak.max(rate);
        true
    }

    /// The latest speed, once there is one.
    pub fn speed(&self) -> Option<f32> {
        self.rates.back().copied().filter(|r| *r >= 1.)
    }
}

#[derive(Default)]
pub struct Jobs {
    pub running: Vec<Job>,
    /// The latest finished jobs' names, newest first (this session).
    pub finished: Vec<String>,
    /// How fast those that tell bytes go, by name.
    traces: HashMap<String, Trace>,
}

impl Jobs {
    pub fn get(&self, name: &str) -> Option<&Job> {
        self.running.iter().find(|j| j.name == name)
    }

    /// How fast it goes, when it tells bytes.
    pub fn trace(&self, name: &str) -> Option<&Trace> {
        self.traces.get(name)
    }

    /// Takes the speeds of this second. Whether anything changed.
    fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for t in self.traces.values_mut() {
            changed |= t.tick(now);
        }
        changed
    }

    fn update(&mut self, job: Job, now: Instant) {
        let finished = job.failed || (job.total > 0 && job.done >= job.total);
        let place = self.running.iter().position(|j| j.name == job.name);
        let was_running = place.is_some();
        if finished || !job.moves_bytes() {
            self.traces.remove(&job.name);
        } else {
            let trace = self.traces.entry(job.name.clone()).or_default();
            trace.at(now, job.done);
        }
        // each keeps its place in the list while it runs
        if !finished {
            match place {
                Some(i) => self.running[i] = job,
                None => self.running.push(job),
            }
            return;
        }
        self.running.retain(|j| j.name != job.name);
        if was_running && !job.failed {
            self.finished.retain(|n| n != &job.name);
            self.finished.insert(0, job.name);
            self.finished.truncate(10);
        }
    }
}

/// The button that mutes an installer's music, or lets it be heard. The next installers stay so.
pub fn mute_button(
    id: impl Into<ElementId>,
    muted: bool,
    jobs: &Entity<Jobs>,
    engine: &Arc<Engine>,
) -> Button {
    let (jobs, engine) = (jobs.clone(), engine.clone());
    Button::new(id)
        .ghost()
        .small()
        .icon(Icon::new(if muted {
            Lucide::VolumeX
        } else {
            Lucide::Volume2
        }))
        .tooltip(t(if muted { "jobs-unmute" } else { "jobs-mute" }))
        .on_click(move |_, _, cx| {
            let input = serde_json::json!({ "muted": !muted });
            crate::downloads::act(&engine, "installer.mute", input, cx);
            // the button turns at once
            jobs.update(cx, |j, cx| {
                for job in j.running.iter_mut().filter(|j| j.muted.is_some()) {
                    job.muted = Some(!muted);
                }
                cx.notify();
            });
        })
}

/// The jobs model, following the engine's progress events.
pub fn follow<V: 'static>(engine: &Arc<Engine>, cx: &mut Context<V>) -> Entity<Jobs> {
    let jobs = cx.new(|_| Jobs::default());
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    engine.subscribe("", move |event| {
        if !event.topic.ends_with(".progress") {
            return;
        }
        let d = &event.data;
        let field = |k: &str| d.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0);
        if let Some(name) = d.get("name").and_then(serde_json::Value::as_str) {
            tx.send(Job {
                name: name.to_string(),
                what: d["what"].as_str().unwrap_or_default().to_string(),
                done: field("done"),
                total: field("total"),
                why: d["why"].as_str().unwrap_or_default().to_string(),
                wait: d["wait"].clone(),
                failed: d["ok"] == serde_json::Value::Bool(false),
                muted: d["muted"].as_bool(),
            })
            .ok();
        }
    });
    let model = jobs.downgrade();
    cx.spawn(async move |_, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let news: Vec<Job> = rx.try_iter().collect();
            let now = cx.background_executor().now();
            let alive = model.update(cx, |j, cx| {
                let mut changed = !news.is_empty();
                for job in news {
                    j.update(job, now);
                }
                changed |= j.tick(now);
                if changed {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Jobs {
        fn take(&mut self, job: Job) {
            self.update(job, Instant::now());
        }
    }

    #[test]
    fn a_speed_is_what_came_lately() {
        let start = Instant::now();
        let at = |s: f32| start + Duration::from_secs_f32(s);
        const MB: u64 = 1 << 20;
        let mut t = Trace::default();
        // 10 MB a second, told four times a second
        for i in 0..40u64 {
            t.at(at(i as f32 / 4.), i * 10 * MB / 4);
            t.tick(at(i as f32 / 4.));
        }
        assert_eq!(t.rates.len(), 10);
        let speed = t.speed().unwrap() / MB as f32;
        assert!((9. ..11.).contains(&speed), "{speed}");
        // nothing comes any more: it falls, then there's none
        t.tick(at(12.));
        assert!(t.speed().unwrap() < speed * MB as f32);
        t.tick(at(16.));
        assert_eq!(t.speed(), None);
        // the fastest stays
        assert!(t.peak >= speed * MB as f32);
        // the next step of the work starts from nothing again: no speed below zero
        t.at(at(17.), 0);
        t.at(at(18.), 5 * MB);
        t.tick(at(18.));
        assert!((4. ..6.).contains(&(t.speed().unwrap() / MB as f32)));
    }

    #[test]
    fn a_steady_download_has_a_steady_speed() {
        let start = Instant::now();
        let mut t = Trace::default();
        // 25 MB a second, looked at five times a second, told every 1.2 s
        for i in 0..300u64 {
            let now = start + Duration::from_millis(i * 200);
            let told = i / 6 * 1200;
            t.at(now, 30_000_000_000 + told * 25_000);
            t.tick(now);
        }
        let after: Vec<f32> = t.rates.iter().skip(3).copied().collect();
        assert!(after.len() > 50);
        assert!(after.iter().all(|r| (24e6..26e6).contains(r)), "{after:?}");
    }

    #[test]
    fn only_work_that_tells_bytes_has_a_speed() {
        let job = |what: &str, total| Job {
            name: "Cuphead".into(),
            what: what.into(),
            done: 0,
            total,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed: false,
            muted: None,
        };
        assert!(job("install", 4 << 30).moves_bytes());
        assert!(job("", 500 << 20).moves_bytes());
        // a check tells files, the first start of a game parts of a hundred
        assert!(!job("repair", 40_000).moves_bytes());
        assert!(!job("prepare", 100).moves_bytes());
        assert!(!job("install", 0).moves_bytes());
    }

    #[test]
    fn a_job_runs_until_done() {
        let mut j = Jobs::default();
        j.take(Job {
            name: "GE-Proton10-26".into(),
            what: String::new(),
            done: 10,
            total: 100,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed: false,
            muted: None,
        });
        assert_eq!(j.get("GE-Proton10-26").unwrap().fraction(), 0.1);
        j.take(Job {
            name: "GE-Proton10-26".into(),
            what: String::new(),
            done: 100,
            total: 100,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed: false,
            muted: None,
        });
        assert!(j.running.is_empty());
        assert_eq!(j.finished, ["GE-Proton10-26"]);
    }

    #[test]
    fn a_failed_job_leaves_without_done() {
        let job = |done, failed| Job {
            name: "Arknights: Endfield".into(),
            what: "install".into(),
            done,
            total: 1,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed,
            muted: None,
        };
        let mut j = Jobs::default();
        j.take(job(0, false));
        j.take(job(1, true));
        assert!(j.running.is_empty());
        assert!(j.finished.is_empty());
    }
}
