//! A game's settings as the engine tells them (`settings view`): the fields the window needs, and what
//! it reads out of them.

use crate::help::Maker;
use crate::i18n::t;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize)]
pub struct SettingsPage {
    pub name: String,
    pub key: Option<String>,
    pub profile: Option<String>,
    #[serde(default)]
    pub profile_name: Option<String>,
    #[serde(default)]
    pub profile_version: Option<u32>,
    /// The Proton the profile's suggestions were tried with.
    #[serde(default)]
    pub proton: Option<String>,
    /// A newer version of the profile, waiting.
    #[serde(default)]
    pub update: Option<ProfileUpdate>,
    /// An update was taken lately: Undo puts the profile before it back.
    #[serde(default)]
    pub undo_update: bool,
    #[serde(default)]
    pub presets: Vec<PresetInfo>,
    /// The Proton build the game names that isn't on this PC (fetched before it starts).
    #[serde(default)]
    pub missing_build: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub preset: Option<String>,
    #[serde(default)]
    pub groups: Vec<GroupInfo>,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PresetInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub help: String,
    /// offered by the game's community profile
    #[serde(default)]
    pub profile: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProfileUpdate {
    pub version: u32,
    /// What it changes (`profile::Change`, tagged by `type`).
    #[serde(default)]
    pub changes: Vec<Value>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GroupInfo {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Source {
    pub kind: String,
    pub preset: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
    /// What it does, in a few words.
    #[serde(default)]
    pub about: Option<String>,
}

/// A line under a setting while it holds: what else to do, or what suits this PC.
#[derive(Clone, Debug, Deserialize)]
pub struct Advice {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub change: Option<Change>,
}

/// What an advice offers to do: values set together.
#[derive(Clone, Debug, Deserialize)]
pub struct Change {
    pub label: String,
    pub values: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Suggestion {
    pub value: Value,
    pub why: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: String,
    /// What people type when they look for it.
    #[serde(default)]
    pub words: String,
    pub group: String,
    /// The heading it's under in its group.
    #[serde(default)]
    pub section: String,
    /// It only does something on this maker's graphics cards (nvidia, amd).
    #[serde(default)]
    pub maker: Option<String>,
    /// toggle, choice, number, text or resolution
    pub kind: String,
    pub value: Value,
    /// What Ludrift has it at.
    #[serde(default)]
    pub default: Value,
    pub source: Source,
    pub own: Option<Value>,
    pub applies: bool,
    pub suggestion: Option<Suggestion>,
    /// The value is the one the community profile suggests: its reason.
    #[serde(default)]
    pub suggested_why: Option<String>,
    #[serde(default)]
    pub advice: Option<Advice>,
    /// An advice that would be said, waved away: its id.
    #[serde(default)]
    pub advice_hidden: Option<String>,
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// A value that isn't one of the choices can be typed.
    #[serde(default)]
    pub editable: bool,
    /// What it needs to do anything (`gamescope`, `mouse=dpi`).
    #[serde(default)]
    pub when: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub placeholder: Option<String>,
    #[serde(default)]
    pub mono: bool,
}

impl Setting {
    /// A value as the panel shows it: the choice's label, or the value itself.
    pub fn show(&self, value: &Value) -> String {
        if let Some(c) = self.choices.iter().find(|c| same(&c.value, value)) {
            return c.label.clone();
        }
        match value {
            Value::Bool(true) => t("game-settings-on").into(),
            Value::Bool(false) => t("game-settings-off").into(),
            Value::String(s) if s.is_empty() => t("game-settings-none").into(),
            Value::String(s) => s.clone(),
            Value::Number(n) => match &self.unit {
                Some(u) => format!("{n} {u}"),
                None => n.to_string(),
            },
            other => other.to_string(),
        }
    }

    /// Whether it differs from Ludrift's default.
    pub fn changed(&self) -> bool {
        !same(&self.value, &self.default)
    }

    /// Whether its value is one that was typed, not one of its choices.
    pub fn typed(&self) -> bool {
        self.editable && !self.choices.iter().any(|c| same(&c.value, &self.value))
    }

    /// The settings and facts it needs.
    pub fn needs(&self) -> impl Iterator<Item = &str> {
        self.when
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(|c| {
                let c = c.trim().trim_start_matches('!');
                c.split(['=', '!', '<', '>']).next().unwrap_or_default()
            })
    }

    /// A typed text as its value: a number where its choices are numbers.
    pub fn value_of(&self, text: &str) -> Option<Value> {
        if !self.choices.iter().any(|c| c.value.is_number()) {
            return Some(Value::String(text.to_string()));
        }
        let n: f64 = text.trim().replace(',', ".").parse().ok()?;
        if !n.is_finite() || n < 0. {
            return None;
        }
        Some(if n.fract() == 0. {
            json!(n as i64)
        } else {
            json!(n)
        })
    }
}

/// Two values are the same setting value (1 and 1.0 are).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-9,
        _ => a == b,
    }
}

pub fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// The words a search finds a setting by: its name, what it is, what people call it, its choices,
/// where it is, and the settings that only show once it's on.
pub fn setting_words(s: &Setting, group: &str, all: &[Setting]) -> String {
    let mut words = format!(
        "{} {} {} {} {} {group}",
        s.label, s.help, s.words, s.key, s.section
    );
    for c in &s.choices {
        words.push(' ');
        words.push_str(&c.label);
        words.push(' ');
        words.push_str(c.about.as_deref().unwrap_or_default());
    }
    for under in all
        .iter()
        .filter(|o| !o.applies && o.needs().any(|k| k == s.key))
    {
        words.push(' ');
        words.push_str(&under.label);
        words.push(' ');
        words.push_str(&under.words);
    }
    words
}

/// The settings under their headings, in order: a section's follow each other.
pub fn sections(settings: Vec<Setting>) -> Vec<(String, Vec<Setting>)> {
    let mut out: Vec<(String, Vec<Setting>)> = Vec::new();
    for s in settings {
        match out.last_mut() {
            Some((title, list)) if *title == s.section => list.push(s),
            _ => out.push((s.section.clone(), vec![s])),
        }
    }
    out
}

/// Whose card a value of "Graphics card" names.
pub fn maker_of_card(value: &Value) -> Option<Maker> {
    Maker::of(value.as_str()?.split(':').next()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help;

    fn setting(json: Value) -> Setting {
        let mut all = json!({ "key": "k", "label": "K", "group": "g", "kind": "choice",
            "value": 0, "source": { "kind": "default" }, "applies": true });
        all.as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn a_typed_value_is_what_its_choices_are() {
        let cap = setting(json!({ "value": 90, "editable": true, "unit": "FPS",
            "choices": [{ "value": 0, "label": "Off" }, { "value": 60, "label": "60 FPS" }] }));
        assert!(cap.typed());
        assert_eq!(cap.show(&cap.value), "90 FPS");
        assert_eq!(cap.value_of(" 90 "), Some(json!(90)));
        assert_eq!(cap.value_of("59,94"), Some(json!(59.94)));
        assert_eq!(cap.value_of("fast"), None);
        let options = setting(json!({ "value": "nodxr", "editable": true,
            "choices": [{ "value": "", "label": "None" }, { "value": "nodxr", "label": "No" }] }));
        assert!(!options.typed());
        assert_eq!(options.value_of("90"), Some(json!("90")));
    }

    #[test]
    fn a_hidden_setting_is_found_by_the_one_it_needs() {
        let gamescope = setting(json!({ "key": "gamescope", "label": "Gamescope" }));
        let scale = setting(json!({ "key": "render_scale", "label": "Render scale",
            "words": "resolution", "applies": false, "when": "gamescope, gpus>1" }));
        assert_eq!(scale.needs().collect::<Vec<_>>(), ["gamescope", "gpus"]);
        let all = [gamescope.clone(), scale];
        for typed in ["render scale", "resolution"] {
            assert!(help::matches(
                typed,
                &setting_words(&gamescope, "Display", &all)
            ));
        }
    }

    #[test]
    fn a_setting_is_found_by_what_people_call_it() {
        let vsync = setting(
            json!({ "key": "vsync", "label": "VSync", "words": "tearing input lag",
            "choices": [{ "value": "fast", "label": "Fast", "about": "The newest frame" }] }),
        );
        let words = setting_words(&vsync, "Graphics", &[]);
        for typed in ["tearing", "input lag", "newest"] {
            assert!(help::matches(typed, &words), "{typed}");
        }
        assert!(!help::matches("hdr", &words));
    }

    #[test]
    fn a_value_set_to_the_default_isnt_a_change() {
        let own = json!({ "kind": "game" });
        let of = |value: Value| setting(json!({ "value": value, "default": 0, "source": own }));
        assert!(of(json!(60)).changed());
        assert!(!of(json!(0)).changed() && !of(json!(0.0)).changed());
    }
}
