//! The debug report: what someone helping needs to know about a game that doesn't work, as plain
//! text to paste anywhere. Nothing in it names the user ([`crate::runs::shareable`]).

use crate::model::GameInfo;
use crate::runs;
use ludrift_core::Context;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// How much of the last run's log goes in.
const LOG_BYTES: u64 = 24 * 1024;

/// The report of one game.
pub fn of(cx: &Context, game: &GameInfo) -> String {
    let name = &game.summary.name;
    let mut t = String::new();
    let version = cx.call("ludrift.version", Value::Null).unwrap_or_default();
    let _ = writeln!(t, "{name} (Ludrift {})", version.as_str().unwrap_or("?"));
    let _ = writeln!(t, "\n## This PC");
    if let Ok(pc) = cx.call("system.info", Value::Null) {
        let _ = write!(t, "{}", this_pc(&pc));
    }
    let _ = writeln!(t, "\n## The game");
    for c in &game.copies {
        let _ = writeln!(
            t,
            "{} {}{}",
            c.store,
            c.store_id,
            if c.installed { ", installed" } else { "" }
        );
        if let Some(d) = &c.install_dir {
            let _ = writeln!(t, "in {}", d.display());
        }
    }
    let which = match crate::launch::pick_copy(game, None).ok() {
        Some(c) if c.store == "steam" => {
            json!({ "steam_id": c.store_id.parse::<u64>().unwrap_or(0) })
        }
        Some(c) => json!({ "store": c.store, "store_id": c.store_id, "name": name }),
        None => json!({ "name": name }),
    };
    if let Ok(mut page) = cx.call("settings.view", which) {
        name_build(cx, &mut page);
        let changed = changed_settings(&page);
        let _ = writeln!(t, "\n## Changed settings");
        let _ = write!(
            t,
            "{}",
            if changed.is_empty() {
                "none\n"
            } else {
                &changed
            }
        );
    }
    let log = runs::tail(&runs::log_path(game.summary.id), LOG_BYTES);
    let _ = writeln!(t, "\n## Last run");
    let _ = writeln!(
        t,
        "{}",
        if log.trim().is_empty() {
            "It printed nothing."
        } else {
            log.trim_end()
        }
    );
    let home = std::env::var("HOME").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    runs::shareable(&t, &home, &user)
}

fn this_pc(pc: &Value) -> String {
    let s = |k: &str| pc[k].as_str().unwrap_or("?").to_string();
    let mut t = format!(
        "{}, Linux {}, {} on {}\n{} ({} threads), {} GiB memory\n",
        s("system"),
        s("kernel"),
        s("desktop"),
        s("session"),
        s("cpu"),
        pc["cpu_threads"],
        pc["memory_gib"],
    );
    for g in pc["gpus"].as_array().into_iter().flatten() {
        let _ = writeln!(
            t,
            "{} {}, driver {}",
            g["vendor"].as_str().unwrap_or("?"),
            g["name"].as_str().unwrap_or("?"),
            g["driver"].as_str().unwrap_or("?"),
        );
    }
    t
}

/// A game that follows a source's latest Proton, or the system's package of one: the build that is
/// now says more.
fn name_build(cx: &Context, page: &mut Value) {
    let settings = page["settings"].as_array_mut();
    let Some(build) = settings
        .into_iter()
        .flatten()
        .find(|s| s["key"] == "runtime")
    else {
        return;
    };
    let named = cx.call("runtimes.named", json!({ "name": build["value"] }));
    if let Ok(now) = named
        && now["here"] == true
        && let (Some(id), Some(name)) = (build["value"].as_str(), now["name"].as_str())
        && (now["latest"] == true || now["id"] == id && name != id)
    {
        build["value"] = format!("{id}, now {name}").into();
    }
}

/// The settings that aren't at their default, one a line.
fn changed_settings(page: &Value) -> String {
    let mut t = String::new();
    for s in page["settings"].as_array().into_iter().flatten() {
        let value = &s["value"];
        if value.is_null() || *value == s["default"] {
            continue;
        }
        let shown = match value {
            Value::String(v) => v.clone(),
            v => v.to_string(),
        };
        let _ = writeln!(t, "{}: {shown}", s["label"].as_str().unwrap_or("?"));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_settings_are_told() {
        let page = json!({ "settings": [
            { "label": "VSync", "value": "off", "default": "" },
            { "label": "MangoHud", "value": false, "default": false },
            { "label": "Frame cap", "value": 60, "default": 0 },
        ]});
        assert_eq!(changed_settings(&page), "VSync: off\nFrame cap: 60\n");
    }
}
