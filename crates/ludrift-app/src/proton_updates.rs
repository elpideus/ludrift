//! Auto-update for Proton builds, as the window program does it: a look a few minutes after the
//! start, then a few times a day (`runtimes.update-kept`, which gives way to games and waits as
//! downloads do). Builds that came or went get one notification, and so does a new one that can't be
//! installed; one that couldn't be downloaded is tried again before long, without a word.
//!
//! Views that show builds follow [`changes`]: builds come and go by themselves.

use crate::i18n::{t, tf};
use crate::notices::Notices;
use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use futures::future::{Either, select};
use gpui_kit::{App, AppContext as _, Entity, Global};
use ludrift_core::{Caller, Engine, Notification};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The first look, after the start.
const FIRST: Duration = Duration::from_secs(5 * 60);
/// Then every so often.
const EVERY: Duration = Duration::from_secs(5 * 3600);
/// After one that had to wait, or that failed.
const AGAIN: Duration = Duration::from_secs(20 * 60);
/// After a source's Auto-update is turned on: time to turn it off again.
const TURNED_ON: Duration = Duration::from_secs(3 * 60);

/// Notified when the builds here, or which sources are kept up to date, have changed.
pub struct Changes;

struct Followed(Entity<Changes>);

impl Global for Followed {}

/// What tells that the builds here changed (none in a window without its program around it).
pub fn changes(cx: &App) -> Option<Entity<Changes>> {
    cx.try_global::<Followed>().map(|f| f.0.clone())
}

/// What a look did (`runtimes.update-kept`).
#[derive(Debug, Default, Deserialize)]
struct Look {
    updated: Vec<Updated>,
    /// Something waits, or failed.
    again: bool,
    problems: Vec<String>,
    /// New builds that can't be installed, each told in one look only.
    failed: Vec<Failed>,
}

#[derive(Debug, Deserialize)]
struct Failed {
    name: String,
    why: String,
}

#[derive(Debug, Deserialize)]
struct Updated {
    name: String,
    /// It came just now.
    fetched: bool,
    removed: Vec<String>,
}

/// Follows the builds, and keeps them up to date for as long as Ludrift runs.
pub fn start(engine: &Arc<Engine>, notices: Entity<Notices>, cx: &mut App) {
    let changes = cx.new(|_| Changes);
    cx.set_global(Followed(changes.clone()));
    // whether a source was turned on
    let (tell, mut told) = unbounded::<bool>();
    engine.subscribe("runtimes.changed", move |e| {
        tell.unbounded_send(e.data["on"] == true).ok();
    });
    let (hurry, mut hurried) = unbounded::<()>();
    cx.spawn(async move |cx| {
        while let Some(turned_on) = told.next().await {
            cx.update(|cx| changes.update(cx, |_, cx| cx.notify()));
            if turned_on {
                hurry.unbounded_send(()).ok();
            }
        }
    })
    .detach();
    // a system package's build is named by what an update of it doesn't change
    let names = engine.clone();
    std::thread::spawn(move || {
        if let Err(e) = names.call(Caller::Window, "runtimes.steady-names", Value::Null) {
            log::info!("Proton builds: {e}");
        }
    });
    let engine = engine.clone();
    cx.spawn(async move |cx| {
        let mut due = Instant::now() + FIRST;
        loop {
            let left = due.saturating_duration_since(Instant::now());
            let timer = std::pin::pin!(cx.background_executor().timer(left));
            if let Either::Right(_) = select(timer, hurried.next()).await {
                due = due.min(Instant::now() + TURNED_ON);
                continue;
            }
            // a thread of its own: it may wait long, and there are only a few for the window
            let (tell, told) = futures::channel::oneshot::channel();
            let engine = engine.clone();
            std::thread::spawn(move || tell.send(look(&engine)));
            let look = told.await.unwrap_or_default();
            due = Instant::now() + if look.again { AGAIN } else { EVERY };
            for note in notes(&look) {
                cx.update(|cx| notices.update(cx, |list, cx| list.push(note, cx)));
            }
        }
    })
    .detach();
}

fn look(engine: &Engine) -> Look {
    let told = engine
        .call(Caller::Window, "runtimes.update-kept", Value::Null)
        .map_err(|e| e.to_string())
        .and_then(|v| serde_json::from_value::<Look>(v).map_err(|e| e.to_string()));
    let look = told.unwrap_or_else(|e| Look {
        again: true,
        problems: vec![e],
        ..Look::default()
    });
    for problem in &look.problems {
        log::info!("Proton builds: {problem}");
    }
    look
}

/// "GE-Proton11-19 installed. GE-Proton11-18 removed.", then each build that can't be installed, with
/// its cause; nothing when nothing changed.
fn notes(look: &Look) -> Vec<Notification> {
    let said = |id: &str, name: &str| tf(id, &[("name", name.into())]);
    let mut lines = Vec::new();
    for u in &look.updated {
        if u.fetched {
            lines.push(said("proton-updates-installed", &u.name));
        }
        if !u.removed.is_empty() {
            lines.push(said("proton-updates-removed", &u.removed.join(", ")));
        }
    }
    let failed = look.failed.iter().map(|f| {
        let said = [
            ("name", f.name.as_str().into()),
            ("why", f.why.as_str().into()),
        ];
        tf("proton-updates-failed", &said)
    });
    let changed = (!lines.is_empty()).then(|| lines.join(" "));
    let note = |body| Notification {
        title: t("proton-updates-title").into(),
        body,
        ..Default::default()
    };
    changed.into_iter().chain(failed).map(note).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_look_says_what_changed_and_nothing_else() {
        let look = |updated: Value, failed: Value| -> Vec<Notification> {
            let look =
                json!({ "updated": updated, "again": false, "problems": [], "failed": failed });
            notes(&serde_json::from_value(look).unwrap())
        };
        let said = |updated: Value| {
            let mut notes = look(updated, json!([]));
            assert!(notes.len() < 2);
            notes.pop().map(|n| n.body)
        };
        assert_eq!(said(json!([])), None);
        let build = |fetched: bool, removed: Value| {
            json!({ "source": "ge-proton", "name": "GE-Proton11-19", "fetched": fetched,
                "removed": removed, "kept": [], "default_moved": false })
        };
        assert_eq!(said(json!([build(false, json!([]))])), None);
        assert_eq!(
            said(json!([build(true, json!(["GE-Proton11-18"]))])).unwrap(),
            "GE-Proton11-19 installed. GE-Proton11-18 removed."
        );
        // an older one in use at the update goes later
        assert_eq!(
            said(json!([build(
                false,
                json!(["GE-Proton11-17", "GE-Proton11-18"])
            )]))
            .unwrap(),
            "GE-Proton11-17, GE-Proton11-18 removed."
        );
        // one that can't be installed is told apart, with its cause
        let why = "Not enough room: it needs 3.2 GB, 1.2 GB are free.";
        let told = look(
            json!([build(true, json!([]))]),
            json!([{ "name": "proton-EM-10.0-30", "why": why }]),
        );
        let told: Vec<&str> = told.iter().map(|n| n.body.as_str()).collect();
        assert_eq!(
            told,
            [
                "GE-Proton11-19 installed.",
                "proton-EM-10.0-30 isn't installed. Not enough room: it needs 3.2 GB, 1.2 GB are free."
            ]
        );
    }
}
