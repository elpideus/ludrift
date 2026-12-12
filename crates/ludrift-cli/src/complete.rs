//! Shell completion, generated from the action list so it never goes stale.
//!
//! `ludrift completions fish|zsh|bash` prints a small script. The script asks
//! `ludrift __complete WORDS…` what can come next: commands, then each command's arguments (game
//! names, collection names, a field's choices, `name=` for named arguments).

use ludrift_core::{ActionInfo, Caller, Engine};
use serde_json::Value;

const BUILTINS: [(&str, &str); 4] = [
    ("actions", "every command there is"),
    ("help", "how to use ludrift"),
    ("mcp", "the MCP server for AI assistants"),
    ("completions", "shell completion script (fish, zsh, bash)"),
];

/// The script for a shell, or None for a shell we don't know.
pub fn script(shell: &str) -> Option<&'static str> {
    match shell {
        "fish" => Some(
            "# ludrift completion for fish: ludrift completions fish > ~/.config/fish/completions/ludrift.fish\n\
             complete -c ludrift -f -a '(ludrift __complete (commandline -opc)[2..-1] 2>/dev/null)'\n",
        ),
        "zsh" => Some(
            "#compdef ludrift\n\
             # ludrift completion for zsh: ludrift completions zsh > \"${fpath[1]}/_ludrift\"\n\
             _ludrift() {\n  \
               local -a c\n  \
               c=(\"${(@f)$(ludrift __complete ${words[2,CURRENT-1]} 2>/dev/null | cut -f1)}\")\n  \
               compadd -a c\n\
             }\n\
             compdef _ludrift ludrift\n",
        ),
        "bash" => Some(
            "# ludrift completion for bash: ludrift completions bash > ~/.local/share/bash-completion/completions/ludrift\n\
             _ludrift() {\n  \
               local IFS=$'\\n'\n  \
               COMPREPLY=($(compgen -W \"$(ludrift __complete \"${COMP_WORDS[@]:1:COMP_CWORD-1}\" 2>/dev/null | cut -f1)\" -- \"${COMP_WORDS[COMP_CWORD]}\"))\n\
             }\n\
             complete -F _ludrift ludrift\n",
        ),
        _ => None,
    }
}

/// What can come after `words`: one candidate per line, with a tab and a description where there
/// is one (fish shows it; the zsh and bash scripts cut it off).
pub fn candidates(engine: &Engine, words: &[String]) -> Vec<String> {
    let groups = || {
        let mut g: Vec<String> = engine
            .actions()
            .filter_map(|a| a.name.split_once('.').map(|(g, _)| g.to_string()))
            .collect();
        g.dedup();
        g
    };
    match words {
        [] => BUILTINS
            .iter()
            .map(|(n, d)| format!("{n}\t{d}"))
            .chain(
                groups()
                    .into_iter()
                    .filter(|g| !BUILTINS.iter().any(|(b, _)| b == g)),
            )
            .collect(),
        [one] if one == "completions" => vec!["fish".into(), "zsh".into(), "bash".into()],
        [group] => engine
            .actions()
            .filter_map(|a| {
                let verb = a.name.strip_prefix(&format!("{group}."))?;
                Some(format!("{}\t{}", verb.replace('.', " "), a.summary))
            })
            .collect(),
        _ => {
            let found = (2..=words.len().min(4)).rev().find_map(|n| {
                engine
                    .action(&words[..n].join("."))
                    .map(|a| (a, &words[n..]))
            });
            match found {
                Some((action, given)) => arguments(engine, action, given),
                None => Vec::new(),
            }
        }
    }
}

/// The next argument of an action: values for the next required field, then `name=` for the rest.
fn arguments(engine: &Engine, action: &ActionInfo, given: &[String]) -> Vec<String> {
    let props = action
        .input
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let required: Vec<String> = action
        .input
        .get("required")
        .and_then(Value::as_array)
        .map(|r| {
            r.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let named: Vec<&str> = given
        .iter()
        .filter_map(|g| g.split_once('=').map(|(k, _)| k))
        .collect();
    let positional = given.iter().filter(|g| !g.contains('=')).count();
    let mut out = Vec::new();
    let open: Vec<&String> = required
        .iter()
        .filter(|f| !named.contains(&f.as_str()))
        .collect();
    // fields already filled by words given in order
    let filled: Vec<&str> = open.iter().take(positional).map(|f| f.as_str()).collect();
    // the required field this word would fill
    if let Some(field) = open.get(positional) {
        out.extend(values_for(engine, field, props.get(*field), &action.input));
    }
    for (name, schema) in &props {
        if !named.contains(&name.as_str()) && !filled.contains(&name.as_str()) {
            let what = schema
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            out.push(format!("{name}=\t{what}"));
        }
    }
    out
}

/// Choices for a field: game and collection names from the library, or the schema's own choices.
fn values_for(engine: &Engine, field: &str, schema: Option<&Value>, root: &Value) -> Vec<String> {
    let names = |action: &str, key: &str| -> Vec<String> {
        engine
            .call(Caller::Terminal, action, Value::Null)
            .ok()
            .and_then(|v| {
                v.as_array().map(|a| {
                    a.iter()
                        .filter_map(|x| x.get(key).and_then(Value::as_str).map(str::to_string))
                        .collect()
                })
            })
            .unwrap_or_default()
    };
    match field {
        "game" => names("library.list", "name"),
        "collection" => names("collections.list", "name"),
        _ => schema.map(|s| enum_values(s, root)).unwrap_or_default(),
    }
}

/// The allowed values of a field's schema (`enum`, or `oneOf` of constants, as schemars writes them),
/// following `$ref`s into the root schema's `$defs`.
fn enum_values(schema: &Value, root: &Value) -> Vec<String> {
    if let Some(name) = schema
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        return root
            .get("$defs")
            .and_then(|d| d.get(name))
            .map(|s| enum_values(s, root))
            .unwrap_or_default();
    }
    let mut out: Vec<String> = schema
        .get("enum")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    for key in ["oneOf", "anyOf"] {
        if let Some(list) = schema.get(key).and_then(Value::as_array) {
            for item in list {
                if let Some(c) = item.get("const").and_then(Value::as_str) {
                    out.push(c.to_string());
                }
                out.extend(enum_values(item, root));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scripts_exist_for_three_shells() {
        for s in ["fish", "zsh", "bash"] {
            assert!(script(s).unwrap().contains("__complete"));
        }
        assert!(script("tcsh").is_none());
    }

    #[test]
    fn enum_choices() {
        let root = json!({"$defs": {"Status": {"enum": ["playing", "beaten"]}}});
        assert_eq!(enum_values(&json!({"enum": ["a", "b"]}), &root), ["a", "b"]);
        assert_eq!(
            enum_values(&json!({"oneOf": [{"const": "x"}, {"const": "y"}]}), &root),
            ["x", "y"]
        );
        assert_eq!(
            enum_values(&json!({"$ref": "#/$defs/Status"}), &root),
            ["playing", "beaten"]
        );
        assert_eq!(
            enum_values(
                &json!({"anyOf": [{"$ref": "#/$defs/Status"}, {"type": "null"}]}),
                &root
            ),
            ["playing", "beaten"]
        );
    }

    #[test]
    fn commands_and_verbs() {
        let engine = ludrift_core::Engine::builder().build().unwrap();
        let top = candidates(&engine, &[]);
        assert!(top.iter().any(|c| c.starts_with("actions\t")));
        assert!(top.iter().any(|c| c == "modules"));
        let verbs = candidates(&engine, &["modules".into()]);
        assert!(verbs.iter().any(|c| c.starts_with("list\t")));
    }
}
