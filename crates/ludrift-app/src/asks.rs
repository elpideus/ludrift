//! What waits for the user's answer: an AI assistant's change to allow, an install's license to
//! accept. The program holds them, not its window: with the window closed (Ludrift is in the tray) a
//! toast calls the user, and the window it opens shows the question.

use crate::approvals::{self, Pending};
use crate::i18n::{t, tf};
use gpui_kit::{App, AppContext as _, Entity, EventEmitter};
use ludrift_core::Engine;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

/// A question an install or a start waits on (event `install.question`).
#[derive(Clone, Debug, serde::Deserialize)]
pub struct InstallQuestion {
    pub id: u64,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub url: String,
}

/// Something new waits: what a toast says about it.
pub struct Asked {
    pub title: String,
    pub body: String,
}

/// The questions waiting, oldest first.
#[derive(Default)]
pub struct Asks {
    pub approvals: VecDeque<Pending>,
    pub questions: VecDeque<InstallQuestion>,
}

impl EventEmitter<Asked> for Asks {}

impl Asks {
    pub fn is_empty(&self) -> bool {
        self.approvals.is_empty() && self.questions.is_empty()
    }

    /// Takes new ones in and drops the requests nobody waits for any more. Gives what to say about
    /// the new ones, and whether anything changed.
    fn take(
        &mut self,
        approvals: Vec<Pending>,
        questions: Vec<InstallQuestion>,
    ) -> (Vec<Asked>, bool) {
        let before = self.approvals.len();
        self.approvals.retain(|p| !p.expired());
        let changed = before != self.approvals.len();
        let said: Vec<Asked> = approvals
            .iter()
            .map(|p| Asked {
                title: t("asks-ai-change").into(),
                body: p.request.action.summary.clone(),
            })
            .chain(questions.iter().map(|q| Asked {
                title: tf("asks-license", &[("game", (&q.game).into())]),
                body: t("asks-license-waits").into(),
            }))
            .collect();
        self.approvals.extend(approvals);
        self.questions.extend(questions);
        let changed = changed || !said.is_empty();
        (said, changed)
    }
}

/// The questions the engine has for the user, from now on.
pub fn follow(engine: &Arc<Engine>, cx: &mut App) -> Entity<Asks> {
    let requests = approvals::install(engine);
    let (asked, questions) = std::sync::mpsc::channel::<InstallQuestion>();
    let asked = std::sync::Mutex::new(asked);
    engine.subscribe("install.question", move |e| {
        if let Ok(q) = serde_json::from_value::<InstallQuestion>(e.data.clone()) {
            let _ = asked.lock().map(|tx| tx.send(q));
        }
    });
    let asks = cx.new(|_| Asks::default());
    let model = asks.downgrade();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let alive = model.update(cx, |a, cx| {
                let (said, changed) = a.take(
                    requests.try_iter().collect(),
                    questions.try_iter().collect(),
                );
                for s in said {
                    cx.emit(s);
                }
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
    asks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_waits_and_is_told_once() {
        let mut a = Asks::default();
        assert!(!a.take(Vec::new(), Vec::new()).1);
        let q = InstallQuestion {
            id: 1,
            game: "Cuphead".into(),
            title: "EULA".into(),
            text: String::new(),
            url: String::new(),
        };
        let (said, changed) = a.take(Vec::new(), vec![q]);
        assert!(changed);
        assert_eq!(said[0].title, "Cuphead: a license to accept");
        assert!(!a.is_empty());
        assert!(a.take(Vec::new(), Vec::new()).0.is_empty());
        assert_eq!(a.questions.len(), 1);
    }
}
