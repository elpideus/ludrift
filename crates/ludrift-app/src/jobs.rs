//! Long jobs and their progress (a runtime downloading, later games installing): any engine event
//! whose topic ends in `.progress`, with `name`, `done` and `total`, becomes a running job here
//! until it's done. Views observe the model to draw progress bars.

use crate::i18n::t;
use gpui_kit::{AppContext as _, Context, Entity};
use ludrift_core::Engine;
use std::sync::Arc;
use std::time::Duration;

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
    pub fn can_stop(&self) -> bool {
        matches!(
            self.what.as_str(),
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

    /// 0.0 to 1.0 (0 when the total isn't known).
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).min(1.0) as f32
        }
    }
}

#[derive(Default)]
pub struct Jobs {
    pub running: Vec<Job>,
    /// The latest finished jobs' names, newest first (this session).
    pub finished: Vec<String>,
}

impl Jobs {
    pub fn get(&self, name: &str) -> Option<&Job> {
        self.running.iter().find(|j| j.name == name)
    }

    fn update(&mut self, job: Job) {
        let finished = job.failed || (job.total > 0 && job.done >= job.total);
        let was_running = self.running.iter().any(|j| j.name == job.name);
        self.running.retain(|j| j.name != job.name);
        if !finished {
            self.running.push(job);
        } else if was_running && !job.failed {
            self.finished.retain(|n| n != &job.name);
            self.finished.insert(0, job.name);
            self.finished.truncate(10);
        }
    }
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
            if news.is_empty() {
                if model.upgrade().is_none() {
                    break;
                }
                continue;
            }
            let alive = model.update(cx, |j, cx| {
                for job in news {
                    j.update(job);
                }
                cx.notify();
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

    #[test]
    fn a_job_runs_until_done() {
        let mut j = Jobs::default();
        j.update(Job {
            name: "GE-Proton10-26".into(),
            what: String::new(),
            done: 10,
            total: 100,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed: false,
        });
        assert_eq!(j.get("GE-Proton10-26").unwrap().fraction(), 0.1);
        j.update(Job {
            name: "GE-Proton10-26".into(),
            what: String::new(),
            done: 100,
            total: 100,
            why: String::new(),
            wait: serde_json::Value::Null,
            failed: false,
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
        };
        let mut j = Jobs::default();
        j.update(job(0, false));
        j.update(job(1, true));
        assert!(j.running.is_empty());
        assert!(j.finished.is_empty());
    }
}
