//! Turns terminal arguments into an action's JSON input, using the action's input schema.
//!
//! - `name=value` sets that field.
//! - Other words fill the required fields, in order: `ludrift settings show "Elden Ring"` sets `game`.
//! - `--input=JSON` gives the whole input; the words above are added on top.
//!
//! A value goes in as text when the field is text, and as JSON otherwise (`75`, `true`, `[1,2]`).
//! A list of text takes commas too: `verbs=vcrun2022,corefonts`.

use ludrift_core::ActionInfo;
use serde_json::{Map, Value};

pub fn build(action: &ActionInfo, args: &[String], json: Option<&str>) -> Result<Value, String> {
    let mut input: Map<String, Value> = match json {
        Some(text) => match serde_json::from_str(text) {
            Ok(Value::Object(m)) => m,
            Ok(_) => {
                return Err(
                    "--input must be a JSON object, like {\"game\": \"Elden Ring\"}".into(),
                );
            }
            Err(e) => return Err(format!("--input isn't valid JSON: {e}")),
        },
        None => Map::new(),
    };
    let properties = action.input.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = action
        .input
        .get("required")
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut free = required
        .iter()
        .filter(|k| !input.contains_key(**k))
        .copied()
        .collect::<Vec<_>>()
        .into_iter();

    for arg in args {
        let (key, raw) = match arg.split_once('=') {
            Some((k, v)) if properties.is_some_and(|p| p.contains_key(k)) => (k.to_string(), v),
            _ => match free.next() {
                Some(k) => (k.to_string(), arg.as_str()),
                None => return Err(format!("didn't expect “{arg}”")),
            },
        };
        let schema = properties.and_then(|p| p.get(&key));
        input.insert(key, value(raw, schema));
    }
    if let Some(missing) = required.iter().find(|k| !input.contains_key(**k)) {
        return Err(format!("missing “{missing}”"));
    }
    Ok(Value::Object(input))
}

/// Text for text fields; JSON for the others, falling back to text. A list of text that isn't
/// JSON is split at commas.
fn value(raw: &str, schema: Option<&Value>) -> Value {
    let is_text_list = schema.is_some_and(|s| {
        s.get("type") == Some(&Value::String("array".into()))
            && s.get("items")
                .and_then(|i| i.get("type"))
                .is_some_and(|t| t == "string")
    });
    if is_text_list && !raw.trim_start().starts_with('[') {
        return Value::Array(
            raw.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(|x| Value::String(x.to_string()))
                .collect(),
        );
    }
    let is_text = schema.and_then(|s| s.get("type")).is_some_and(|t| {
        t == "string"
            || t.as_array()
                .is_some_and(|a| a.iter().any(|x| x == "string"))
    });
    if is_text {
        return Value::String(raw.to_string());
    }
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::Safety;
    use serde_json::json;

    fn info() -> ActionInfo {
        ActionInfo {
            name: "settings.set".into(),
            summary: String::new(),
            safety: Safety::Changes,
            input: json!({
                "type": "object",
                "properties": {
                    "game": {"type": "string"},
                    "render_scale": {"type": "integer"},
                    "verbs": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["game"]
            }),
            module: "settings".into(),
        }
    }

    #[test]
    fn positional_and_named() {
        let i = build(
            &info(),
            &["Elden Ring".into(), "render_scale=75".into()],
            None,
        )
        .unwrap();
        assert_eq!(i, json!({"game": "Elden Ring", "render_scale": 75}));
    }

    #[test]
    fn text_fields_stay_text() {
        let i = build(&info(), &["game=true".into()], None).unwrap();
        assert_eq!(i, json!({"game": "true"}));
    }

    #[test]
    fn errors() {
        assert!(build(&info(), &[], None).unwrap_err().contains("missing"));
        assert!(
            build(&info(), &["a".into(), "b".into()], None)
                .unwrap_err()
                .contains("didn't expect")
        );
        assert!(build(&info(), &[], Some("[1]")).is_err());
        let i = build(&info(), &[], Some(r#"{"game":"Hades"}"#)).unwrap();
        assert_eq!(i["game"], "Hades");
    }

    #[test]
    fn lists_of_text_take_commas() {
        let v = build(
            &info(),
            &["Hades".into(), "verbs=vcrun2022, corefonts".into()],
            None,
        )
        .unwrap();
        assert_eq!(v["verbs"], json!(["vcrun2022", "corefonts"]));
        let v = build(&info(), &["Hades".into(), r#"verbs=["a,b"]"#.into()], None).unwrap();
        assert_eq!(v["verbs"], json!(["a,b"]), "JSON stays JSON");
    }
}
