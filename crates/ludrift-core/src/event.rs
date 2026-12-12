//! Events: how modules tell each other that something happened, without depending on each other.
//!
//! An event has a topic (`game.started`, `download.finished`) and some JSON data. A module listens to
//! a topic, or to every topic under a group (`game.`), through [`crate::Registrar::on`].

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    /// What happened, as `group.what`: `game.started`, `settings.changed`.
    pub topic: String,
    pub data: Value,
}

impl Event {
    pub fn new(topic: impl Into<String>, data: Value) -> Event {
        Event {
            topic: topic.into(),
            data,
        }
    }
}

/// Whether a listener for `pattern` hears `topic`: the same topic, or every topic in a group when
/// the pattern ends with a dot (`game.` hears `game.started`).
pub(crate) fn matches(pattern: &str, topic: &str) -> bool {
    if pattern.is_empty() {
        true
    } else if pattern.ends_with('.') {
        topic.starts_with(pattern)
    } else {
        pattern == topic
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn patterns() {
        assert!(super::matches("game.started", "game.started"));
        assert!(super::matches("game.", "game.started"));
        assert!(!super::matches("game.", "games.started"));
        assert!(!super::matches("game.started", "game.stopped"));
    }
}
