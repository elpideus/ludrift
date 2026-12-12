//! Printing results: readable text by default, JSON with `--json`.

use ludrift_core::{ActionInfo, Safety};
use serde_json::Value;

pub fn print_json(v: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
    );
}

/// Readable text: `key: value` lines, nested values indented, lists with dashes. Empty fields
/// (null) are left out.
pub fn print_human(v: &Value) {
    let mut out = String::new();
    human(v, 0, &mut out);
    print!("{out}");
    if !out.ends_with('\n') {
        println!();
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.into()),
        Value::Null => Some("-".into()),
        Value::Array(a) if a.is_empty() => Some("(none)".into()),
        Value::Object(o) if o.is_empty() => Some("(none)".into()),
        _ => None,
    }
}

/// Fields holding Unix times, shown as local dates.
const TIME_FIELDS: &[&str] = &["last_played", "added", "started", "ended"];

/// A Unix time as a local date and time: `2026-12-10 14:12`.
fn local_time(secs: i64) -> String {
    let t = secs as libc::time_t;
    // SAFETY: localtime_r fills the zeroed struct we own; both pointers are valid for the call
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return secs.to_string();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

fn human(v: &Value, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter().filter(|(_, v)| !v.is_null()) {
                let key = k.replace('_', " ");
                if TIME_FIELDS.contains(&k.as_str())
                    && let Some(secs) = val.as_i64()
                {
                    out.push_str(&format!("{pad}{key}: {}\n", local_time(secs)));
                    continue;
                }
                match scalar(val) {
                    Some(s) => out.push_str(&format!("{pad}{key}: {s}\n")),
                    None => {
                        out.push_str(&format!("{pad}{key}:\n"));
                        human(val, indent + 2, out);
                    }
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                match scalar(item) {
                    Some(s) => out.push_str(&format!("{pad}- {s}\n")),
                    None => {
                        if i > 0 && item.is_object() {
                            out.push('\n');
                        }
                        let mut block = String::new();
                        human(item, indent + 2, &mut block);
                        // the first line of each item gets the dash
                        let block = block.replacen(&format!("{pad}  "), &format!("{pad}- "), 1);
                        out.push_str(&block);
                    }
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", scalar(other).unwrap_or_default())),
    }
}

fn safety_word(s: Safety) -> &'static str {
    match s {
        Safety::Reads => "reads",
        Safety::Changes => "changes",
        Safety::NeverForAi => "not for AI",
    }
}

/// The command list, as the terminal shows it: `settings show    reads    Shows…`.
pub fn print_actions(actions: &[&ActionInfo]) {
    let width = actions.iter().map(|a| a.name.len()).max().unwrap_or(0) + 2;
    for a in actions {
        println!(
            "  {:<width$}{:<12}{}",
            a.name.replace('.', " "),
            safety_word(a.safety),
            a.summary
        );
    }
}

/// `ludrift GROUP VERB --help`.
pub fn print_action_help(a: &ActionInfo) {
    println!("ludrift {}\n\n{}\n", a.name.replace('.', " "), a.summary);
    println!("Safety: {} (module: {})", safety_word(a.safety), a.module);
    let props = a.input.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = a
        .input
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    match props {
        Some(p) if !p.is_empty() => {
            println!("\nTakes:");
            for (name, schema) in p {
                let kind = schema
                    .get("type")
                    .map(|t| t.to_string().replace('"', ""))
                    .unwrap_or_default();
                let what = schema
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let req = if required.contains(&name.as_str()) {
                    "required"
                } else {
                    "optional"
                };
                println!("  {name:<16} {kind:<10} {req:<9} {what}");
            }
        }
        _ => println!("\nTakes nothing."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn readable_text() {
        let mut out = String::new();
        human(
            &json!({"games": [{"key": "nte", "name": "NTE"}, {"key": "hades", "name": "Hades"}], "problems": []}),
            0,
            &mut out,
        );
        assert_eq!(
            out,
            "games:\n  - key: nte\n    name: NTE\n\n  - key: hades\n    name: Hades\nproblems: (none)\n"
        );
    }
}
