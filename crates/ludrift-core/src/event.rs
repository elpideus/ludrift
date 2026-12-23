//! Events: how modules tell each other that something happened, without depending on each other.
//!
//! An event has a topic (`game.started`, `download.finished`) and some JSON data. A module listens to
//! a topic, or to every topic under a group (`game.`), through [`crate::Registrar::on`].

use crate::module::Listener;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, RwLock};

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

/// Sends events from outside an action (a store's long install, a background thread): what
/// [`crate::Registrar::events`] gives a module. It reaches the same listeners as
/// [`crate::Context::emit`], once the engine is built.
#[derive(Clone, Default)]
pub struct Events {
    pub(crate) listeners: Arc<RwLock<Vec<(String, Listener)>>>,
}

impl Events {
    /// Sends an event to every module (and front end) listening to its topic.
    pub fn emit(&self, event: &Event) {
        // copy the matching listeners out first, so a listener may subscribe or emit itself
        let matching: Vec<Listener> = self
            .listeners
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(pattern, _)| matches(pattern, &event.topic))
            .map(|(_, l)| l.clone())
            .collect();
        for listener in matching {
            listener(event);
        }
    }

    pub(crate) fn add(&self, topic: &str, listener: Listener) {
        self.listeners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push((topic.to_string(), listener));
    }

    pub(crate) fn heard(&self, topic: &str) -> bool {
        self.listeners
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(pattern, _)| pattern == topic)
    }
}

/// Something Ludrift tells the user now (a friend's message, an achievement, a finished download):
/// event `notification.new`. The window draws it as Ludrift's own toast and keeps it in its Alerts
/// panel; clicking it opens Ludrift, at the game's page when there is one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Notification {
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// The game it's about, as a store's reference (`steam:268910`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Notifications of one conversation (a friend's messages): a new one updates the one still
    /// shown, with a count, instead of adding another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl Notification {
    pub const TOPIC: &'static str = "notification.new";

    pub fn event(&self) -> Event {
        Event::new(Self::TOPIC, serde_json::to_value(self).unwrap_or_default())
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
