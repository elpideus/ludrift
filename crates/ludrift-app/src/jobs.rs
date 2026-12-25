//! Long jobs and their progress (a runtime downloading, later games installing): any engine event
//! whose topic ends in `.progress`, with `name`, `done` and `total`, becomes a running job here
//! until it's done. Views observe the model to draw progress bars.

use crate::controls;
use crate::i18n::t;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{App, AppContext as _, Context, ElementId, Entity};
use ludrift_core::Engine;
use serde::Deserialize as _;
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
        "switch" => t("jobs-switching"),
        "ahead" => t("jobs-downloading"),
        "move" => t("jobs-moving"),
        "uninstall" => t("jobs-uninstalling"),
        "prepare" => t("jobs-preparing"),
        "wait" | "later" => t("jobs-waiting"),
        "paused" => t("jobs-paused-plain"),
        "art" => t("jobs-pictures"),
        _ => t("jobs-downloading"),
    }
}

/// What a line says that waits to be done ([`Job::of`]): "Install", "Update"…
pub fn kind(of: &str) -> Option<&'static str> {
    Some(match of {
        "install" => t("jobs-kind-install"),
        "update" => t("jobs-kind-update"),
        "repair" => t("jobs-kind-repair"),
        "switch" => t("jobs-kind-switch"),
        "ahead" => t("jobs-kind-ahead"),
        "move" => t("jobs-kind-move"),
        "uninstall" => t("jobs-kind-uninstall"),
        _ => return None,
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub name: String,
    /// What is done: "install", "update", "repair", "switch" (to another version), "move", "uninstall",
    /// "prepare"; empty for a plain download.
    pub what: String,
    /// While it waits or is paused: what it's for ("install").
    pub of: String,
    pub done: u64,
    pub total: u64,
    /// Bytes a second from the network and to the drive, when whoever downloads tells them.
    pub speed: Option<u64>,
    pub disk: Option<u64>,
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
    /// What is done, as a key for [`label`] and [`Job::stop_hint`]: install, update, repair, switch,
    /// ahead, move, uninstall, prepare, wait (its turn), later (a game's end, the hours), paused (by the user),
    /// download.
    pub fn doing(&self) -> &'static str {
        match self.what.as_str() {
            "install" => "install",
            // one of your own games, by its installer: itself, or with its own window
            "setup" => "setup",
            "installer" => "installer",
            "update" => "update",
            "repair" => "repair",
            "switch" => "switch",
            // a version that isn't out yet
            "ahead" => "ahead",
            "move" => "move",
            "uninstall" => "uninstall",
            // the Windows folder of a game's first start
            "prepare" => "prepare",
            "wait" => "wait",
            "paused" if self.wait["kind"].is_string() => "later",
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
            "install"
                | "setup"
                | "installer"
                | "update"
                | "repair"
                | "switch"
                | "ahead"
                | "move"
                | "wait"
                | "later"
                | "paused"
        )
    }

    /// What a stop button says, for what is done ([`Job::doing`]): what becomes of the work so far.
    pub fn stop_hint(doing: &str) -> &'static str {
        match doing {
            "move" => t("jobs-stop-move"),
            "switch" => t("jobs-stop-switch"),
            "setup" | "installer" => t("jobs-stop-setup"),
            "wait" => t("jobs-stop-wait"),
            // an install asks; one that waits may be one
            "install" | "later" | "paused" => t("jobs-stop-ask"),
            _ => t("jobs-stop"),
        }
    }

    /// Work that can be paused: it stands in the line of downloads.
    pub fn pausable(doing: &str) -> bool {
        matches!(
            doing,
            "install" | "update" | "repair" | "switch" | "ahead" | "later"
        )
    }

    /// It leaves the game as it is (a version that isn't out yet is downloaded): the game can be
    /// played meanwhile.
    pub fn beside(&self) -> bool {
        self.what == "ahead" || self.of == "ahead"
    }

    /// It tells how far it is in bytes (some tell files, or parts of a hundred): it has a speed.
    pub fn moves_bytes(&self) -> bool {
        self.total >= 1 << 20
            && matches!(
                self.doing(),
                "install" | "update" | "switch" | "ahead" | "move" | "download" | "setup"
            )
    }

    /// Nothing happens to it now.
    fn rests(&self) -> bool {
        matches!(self.doing(), "wait" | "later" | "paused")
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
    /// The same to the drive; empty when nobody tells it.
    pub disk: VecDeque<f32>,
    /// What whoever downloads told last: from the network, to the drive.
    told: Option<(Instant, f32, Option<f32>)>,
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

    /// Whoever downloads says how fast it goes.
    fn tell(&mut self, now: Instant, speed: u64, disk: Option<u64>) {
        self.told = Some((now, speed as f32, disk.map(|d| d as f32)));
    }

    /// Takes the speed of this second, when it's time. Whether it did.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some((at, speed, disk)) = self.told else {
            return self.keep(now, self.now(now));
        };
        // it says nothing any more
        let here = now.duration_since(at) < Self::OVER;
        let kept = self.keep(now, if here { speed } else { 0. });
        if kept && (disk.is_some() || !self.disk.is_empty()) {
            self.disk
                .push_back(disk.filter(|_| here).unwrap_or_default());
            if self.disk.len() > Self::SECONDS {
                self.disk.pop_front();
            }
        }
        kept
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

    /// The speed over the last seconds: the time that's left is told from it, and doesn't jump.
    pub fn lately(&self) -> Option<f32> {
        let last = || self.rates.iter().rev().take(15).filter(|r| **r >= 1.);
        let n = last().count();
        (n > 0).then(|| last().sum::<f32>() / n as f32)
    }
}

/// The line of downloads (event `downloads.line`): games and links, in their order.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Line {
    pub items: Vec<InLine>,
    /// The user paused what worked: nothing goes on until they say so.
    pub held: bool,
    /// Whose turn it is.
    pub now: Option<String>,
}

/// Something that stands in the line.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct InLine {
    /// `game:5`, `link:3`.
    pub item: String,
    pub name: String,
    pub paused: bool,
}

impl Line {
    /// The one that's looked at: the one that works, or the one the user paused.
    pub fn first(&self) -> Option<&str> {
        let first = || self.items.first().map(|i| i.item.as_str());
        self.now.as_deref().or_else(first)
    }
}

/// Work that's done.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub name: String,
    /// What it was ([`Job::doing`]).
    pub what: &'static str,
    /// How much was downloaded, when it told.
    pub bytes: Option<u64>,
    /// Unix seconds.
    pub at: u64,
}

#[derive(Clone, Default)]
pub struct Jobs {
    pub running: Vec<Job>,
    /// The latest finished jobs, newest first (this session).
    pub finished: Vec<Finished>,
    pub line: Line,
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

    /// Takes a finished one off the list (`None`: all of them).
    pub fn forget(&mut self, name: Option<&str>) {
        self.finished.retain(|f| name.is_some_and(|n| n != f.name));
    }

    /// Takes the speeds of this second. Whether anything changed.
    fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (name, t) in &mut self.traces {
            // the speeds of one that's paused stay as they were
            let rests = |j: &Job| j.name == *name && j.rests();
            if !self.running.iter().any(rests) {
                changed |= t.tick(now);
            }
        }
        changed
    }

    fn update(&mut self, job: Job, now: Instant) {
        let finished = job.failed || (job.total > 0 && job.done >= job.total);
        let place = self.running.iter().position(|j| j.name == job.name);
        if job.rests() && !finished {
            if let Some(t) = self.traces.get_mut(&job.name) {
                // it begins again from there
                t.told = None;
                t.seen.clear();
            }
        } else if finished || !job.moves_bytes() {
            self.traces.remove(&job.name);
        } else {
            let trace = self.traces.entry(job.name.clone()).or_default();
            trace.at(now, job.done);
            if let Some(speed) = job.speed {
                trace.tell(now, speed, job.disk);
            }
        }
        // each keeps its place in the list while it runs
        if !finished {
            match place {
                Some(i) => self.running[i] = job,
                None => self.running.push(job),
            }
            return;
        }
        // the end is told as 1 of 1: how much it was, it said before
        let was = place.map(|i| self.running.remove(i));
        if let Some(was) = was.filter(|_| !job.failed) {
            self.finished.retain(|f| f.name != job.name);
            self.finished.insert(
                0,
                Finished {
                    what: match was.doing() {
                        "wait" | "later" | "paused" => job.doing(),
                        d => d,
                    },
                    bytes: was.moves_bytes().then_some(was.total),
                    name: job.name,
                    at: crate::notices::now(),
                },
            );
            self.finished.truncate(20);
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
    controls::button(id)
        .ghost()
        .small()
        .icon(Icon::new(if muted {
            Lucide::VolumeX
        } else {
            Lucide::Volume2
        }))
        .tooltip(t(mute_words(muted)))
        .on_click(move |_, _, cx| mute(!muted, &jobs, &engine, cx))
}

/// What the music's button and menu line say.
pub fn mute_words(muted: bool) -> &'static str {
    if muted { "jobs-unmute" } else { "jobs-mute" }
}

/// Mutes an installer's music, or lets it be heard.
pub fn mute(muted: bool, jobs: &Entity<Jobs>, engine: &Arc<Engine>, cx: &mut App) {
    let input = serde_json::json!({ "muted": muted });
    crate::downloads::act(engine, "installer.mute", input, cx);
    // the button turns at once
    jobs.update(cx, |j, cx| {
        for job in j.running.iter_mut().filter(|j| j.muted.is_some()) {
            job.muted = Some(muted);
        }
        cx.notify();
    });
}

/// The jobs model, following the engine's progress events.
pub fn follow<V: 'static>(engine: &Arc<Engine>, cx: &mut Context<V>) -> Entity<Jobs> {
    let jobs = cx.new(|_| Jobs::default());
    enum News {
        Job(Box<Job>),
        Line(Line),
    }
    let (tx, rx) = std::sync::mpsc::channel::<News>();
    let line = |v: &serde_json::Value| Line::deserialize(v).ok().map(News::Line);
    // what is in it already, for a window opened later
    let (first, asked) = (tx.clone(), engine.clone());
    cx.background_executor()
        .spawn(async move {
            let v = asked.call(
                ludrift_core::Caller::Window,
                "downloads.line",
                serde_json::Value::Null,
            );
            if let Some(news) = v.ok().and_then(|v| line(&v)) {
                first.send(news).ok();
            }
        })
        .detach();
    engine.subscribe("", move |event| {
        let d = &event.data;
        if event.topic == "downloads.line"
            && let Some(news) = line(d)
        {
            tx.send(news).ok();
        }
        if !event.topic.ends_with(".progress") {
            return;
        }
        let field = |k: &str| d.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0);
        if let Some(name) = d.get("name").and_then(serde_json::Value::as_str) {
            tx.send(News::Job(Box::new(Job {
                name: name.to_string(),
                what: d["what"].as_str().unwrap_or_default().to_string(),
                of: d["of"].as_str().unwrap_or_default().to_string(),
                done: field("done"),
                total: field("total"),
                speed: d["speed"].as_u64(),
                disk: d["disk"].as_u64(),
                why: d["why"].as_str().unwrap_or_default().to_string(),
                wait: d["wait"].clone(),
                failed: d["ok"] == serde_json::Value::Bool(false),
                muted: d["muted"].as_bool(),
            })))
            .ok();
        }
    });
    let model = jobs.downgrade();
    cx.spawn(async move |_, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let news: Vec<News> = rx.try_iter().collect();
            let now = cx.background_executor().now();
            let alive = model.update(cx, |j, cx| {
                let mut changed = !news.is_empty();
                for n in news {
                    match n {
                        News::Job(job) => j.update(*job, now),
                        News::Line(line) => j.line = line,
                    }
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
            ..Job::default()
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
            done: 10,
            total: 100,
            ..Job::default()
        });
        assert_eq!(j.get("GE-Proton10-26").unwrap().fraction(), 0.1);
        j.take(Job {
            name: "GE-Proton10-26".into(),
            done: 100,
            total: 100,
            ..Job::default()
        });
        assert!(j.running.is_empty());
        assert_eq!(j.finished.len(), 1);
        assert_eq!(j.finished[0].name, "GE-Proton10-26");
    }

    #[test]
    fn a_failed_job_leaves_without_done() {
        let job = |done, failed| Job {
            name: "Arknights: Endfield".into(),
            what: "install".into(),
            done,
            total: 1,
            failed,
            ..Job::default()
        };
        let mut j = Jobs::default();
        j.take(job(0, false));
        j.take(job(1, true));
        assert!(j.running.is_empty());
        assert!(j.finished.is_empty());
    }
    #[test]
    fn speeds_that_are_told_are_kept_and_rest_with_the_work() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let job = |what: &str, speed| Job {
            name: "Cuphead".into(),
            what: what.into(),
            of: "install".into(),
            done: 1 << 30,
            total: 4 << 30,
            speed,
            disk: speed.map(|s| s * 2),
            ..Job::default()
        };
        let mut j = Jobs::default();
        for s in 0..4 {
            j.update(job("install", Some(5_000_000)), at(s));
            j.tick(at(s));
        }
        let t = j.trace("Cuphead").unwrap();
        assert_eq!((t.speed(), t.rates.len()), (Some(5e6), 4));
        assert_eq!(t.disk.back(), Some(&1e7));
        // paused: what there was stays to be seen, and nothing is added
        j.update(job("paused", None), at(4));
        assert!(!j.tick(at(5)) && !j.tick(at(30)));
        assert_eq!(j.trace("Cuphead").unwrap().rates.len(), 4);
        // it goes on, and stops telling
        j.update(job("install", Some(7_000_000)), at(31));
        j.tick(at(31));
        assert_eq!(j.trace("Cuphead").unwrap().speed(), Some(7e6));
        j.tick(at(40));
        assert_eq!(j.trace("Cuphead").unwrap().speed(), None);
    }

    #[test]
    fn paused_is_the_users_later_is_not() {
        let job = |wait: serde_json::Value| Job {
            what: "paused".into(),
            wait,
            ..Job::default()
        };
        assert_eq!(job(serde_json::Value::Null).doing(), "paused");
        let game = serde_json::json!({ "kind": "game" });
        assert_eq!(job(game).doing(), "later");
    }

    #[test]
    fn a_version_ahead_of_its_release_leaves_the_game_free() {
        let job = |what: &str, of: &str| Job {
            what: what.into(),
            of: of.into(),
            ..Job::default()
        };
        assert!(job("ahead", "").beside() && job("paused", "ahead").beside());
        assert!(!job("update", "").beside() && !job("wait", "install").beside());
        assert_eq!(job("ahead", "").doing(), "ahead");
        assert!(Job::pausable("ahead") && Job::stoppable("ahead"));
    }

    #[test]
    fn the_line_shows_what_works_or_what_was_paused() {
        let line = |held, now: Option<&str>| Line {
            items: ["game:1", "link:2"]
                .map(|i| InLine {
                    item: i.into(),
                    ..InLine::default()
                })
                .to_vec(),
            held,
            now: now.map(String::from),
        };
        assert_eq!(line(false, Some("link:2")).first(), Some("link:2"));
        assert_eq!(line(true, None).first(), Some("game:1"));
        assert_eq!(Line::default().first(), None);
    }
}
