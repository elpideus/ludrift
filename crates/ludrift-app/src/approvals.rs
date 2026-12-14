//! Approving AI changes in Ludrift. While it runs (its window open, or in the tray), its engine
//! serves the terminal and AI assistants over the socket; with AI access set to `ask`, each change
//! an assistant asks for waits until you allow or deny it ([`crate::asks`]).
//!
//! The engine calls [`WindowApprover::approve`] on the socket's thread, which blocks there; the
//! request travels to the window over a channel, and your answer travels back over another.

use ludrift_core::{ApprovalRequest, Approver, Engine};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// How long a request waits for an answer before it counts as denied.
const WAIT: Duration = Duration::from_secs(300);

/// A change waiting for your answer.
pub struct Pending {
    pub request: ApprovalRequest,
    answer: Sender<bool>,
    since: std::time::Instant,
}

impl Pending {
    /// Nobody waits for the answer any more: it counted as a no.
    pub fn expired(&self) -> bool {
        self.since.elapsed() >= WAIT
    }

    /// Answers it: `true` lets the change run.
    pub fn answer(self, allow: bool) {
        self.answer.send(allow).ok();
    }
}

/// The engine's approver while Ludrift runs.
struct WindowApprover {
    queue: Mutex<Sender<Pending>>,
}

impl Approver for WindowApprover {
    fn approve(&self, request: &ApprovalRequest) -> bool {
        let (answer, reply) = mpsc::channel();
        let pending = Pending {
            request: request.clone(),
            answer,
            since: std::time::Instant::now(),
        };
        let sent = self
            .queue
            .lock()
            .map(|q| q.send(pending).is_ok())
            .unwrap_or(false);
        // Ludrift is quitting: nobody can answer
        sent && reply.recv_timeout(WAIT).unwrap_or(false)
    }
}

/// Makes Ludrift's window program the engine's approver; it reads the requests from the receiver.
pub fn install(engine: &Engine) -> Receiver<Pending> {
    let (queue, requests) = mpsc::channel();
    engine.set_approver(Some(std::sync::Arc::new(WindowApprover {
        queue: Mutex::new(queue),
    })));
    requests
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::{AiAccess, Caller};
    use serde_json::Value;

    #[test]
    fn a_change_waits_for_the_window() {
        let engine = std::sync::Arc::new(ludrift_modules::engine().unwrap());
        engine.set_ai_access(AiAccess::Ask);
        let requests = install(&engine);
        // a change from AI, on another thread (like the socket's)
        let e = engine.clone();
        let call = std::thread::spawn(move || e.call(Caller::Ai, "ai.access", Value::Null).is_ok());
        assert!(call.join().unwrap(), "reading needs no approval");
        // pick an action that changes something but fails harmlessly afterwards
        let e = engine.clone();
        let call = std::thread::spawn(move || {
            e.call(
                Caller::Ai,
                "game.favorite",
                serde_json::json!({ "game": "#999999999", "on": true }),
            )
        });
        let pending = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(pending.request.action.name, "game.favorite");
        pending.answer(false);
        let err = call.join().unwrap().unwrap_err().to_string();
        assert!(err.contains("rejected"), "{err}");
    }
}
