//! Long jobs and their progress (a runtime downloading, later games installing): any engine event
//! whose topic ends in `.progress`, with `name`, `done` and `total`, becomes a running job here
//! until it's done. Views observe the model to draw progress bars.

use gpui_kit::{AppContext as _, Context, Entity};
use ludrift_core::Engine;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub name: String,
    /// What is done: "install", "update", "repair", "move", "uninstall", "prepare"; empty for a plain download.
    pub what: String,
    pub done: u64,
    pub total: u64,
    /// While it's paused: when it goes on.
    pub why: String,
}

impl Job {
    /// "Updating", "Checking files"…: what its button and its line in Downloads say.
    pub fn doing(&self) -> &'static str {
        match self.what.as_str() {
            "install" => "Installing",
            "update" => "Updating",
            "repair" => "Checking files",
            "move" => "Moving",
            "uninstall" => "Uninstalling",
            // the Windows folder of a game's first start
            "prepare" => "Preparing",
            "wait" => "Waiting",
            "paused" => "Paused",
            _ => "Downloading",
        }
    }

    /// Work on a game's files, that the user can stop.
    pub fn can_stop(&self) -> bool {
        matches!(
            self.what.as_str(),
            "install" | "update" | "repair" | "move" | "wait" | "paused"
        )
    }

    /// What its stop button says: what becomes of the work done so far.
    pub fn stop_hint(doing: &str) -> &'static str {
        match doing {
            "Moving" => "Stop (it stays where it was)",
            "Waiting" => "Don't wait",
            _ => "Stop (what was downloaded stays)",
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
        let finished = job.total > 0 && job.done >= job.total;
        let was_running = self.running.iter().any(|j| j.name == job.name);
        self.running.retain(|j| j.name != job.name);
        if !finished {
            self.running.push(job);
        } else if was_running {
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
        });
        assert_eq!(j.get("GE-Proton10-26").unwrap().fraction(), 0.1);
        j.update(Job {
            name: "GE-Proton10-26".into(),
            what: String::new(),
            done: 100,
            total: 100,
            why: String::new(),
        });
        assert!(j.running.is_empty());
        assert_eq!(j.finished, ["GE-Proton10-26"]);
    }
}
