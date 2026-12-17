//! A game's values, from the layers that make them, each overriding the one before:
//!
//! 1. Ludrift's defaults (they change nothing about how a game starts)
//! 2. your defaults for every game (settings.toml's [defaults])
//! 3. the game's own values: those of its preset in use, else its own settings
//!
//! A preset belongs to one game: a whole set of its settings, in the game's file. One its
//! community profile offers goes over the game's own settings until it's picked (then it's copied
//! into the game's presets, see `presets::pick`).
//!
//! Profiles are not a layer: they only suggest. A suggestion becomes a value when you use it, or when
//! Ludrift meets a game for the first time (see `start_values`).

use crate::config::{AppConfig, GameConfig, NewGames};
use crate::profile::Profile;
use crate::schema::Schema;
use crate::value::Value;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "preset", rename_all = "snake_case")]
pub enum Source {
    Default,
    AllGames,
    Game,
    Preset(String),
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub values: BTreeMap<String, Value>,
    pub source: BTreeMap<String, Source>,
    pub preset: Option<String>,
}

impl Resolved {
    pub fn get(&self, key: &str) -> Value {
        self.values
            .get(key)
            .cloned()
            .unwrap_or(Value::Str(String::new()))
    }
    pub fn on(&self, key: &str) -> bool {
        self.values.get(key).is_some_and(Value::as_bool)
    }
    pub fn text(&self, key: &str) -> String {
        match self.values.get(key) {
            Some(Value::Str(s)) => s.clone(),
            Some(v) => v.to_string(),
            None => String::new(),
        }
    }
    pub fn num(&self, key: &str) -> f64 {
        self.values.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }
}

/// Whether a game can use a preset: one of its own, or one its profile offers.
pub fn known(game: &GameConfig, profile: Option<&Profile>, id: &str) -> bool {
    game.preset(id).is_some() || profile.is_some_and(|p| p.presets.contains_key(id))
}

pub fn resolve(
    schema: &Schema,
    app: &AppConfig,
    game: &GameConfig,
    profile: Option<&Profile>,
    preset: Option<&str>,
) -> Resolved {
    let mut values = BTreeMap::new();
    let mut source = BTreeMap::new();
    let mut put = |m: &BTreeMap<String, Value>, s: Source| {
        for (k, v) in m {
            values.insert(k.clone(), v.clone());
            source.insert(k.clone(), s.clone());
        }
    };
    put(&schema.defaults(), Source::Default);
    put(&app.defaults, Source::AllGames);
    let mut used = None;
    let own = preset.and_then(|id| game.preset(id));
    let offered = preset.and_then(|id| profile.and_then(|p| p.presets.get(id)));
    match (preset, own, offered) {
        // the game's own preset: its settings, in place of the game's
        (Some(id), Some(p), _) => {
            put(&p.values, Source::Preset(id.into()));
            used = Some(id.to_string());
        }
        // one its profile offers: over the game's own settings
        (Some(id), None, Some(p)) => {
            put(&game.values, Source::Game);
            put(&p.values, Source::Preset(id.into()));
            used = Some(id.to_string());
        }
        _ => put(&game.values, Source::Game),
    }
    // what the game's runner can't use doesn't reach it, even from your defaults for every game
    for k in crate::runner::Runner::of(&game.info).excluded() {
        values.remove(&k);
        source.remove(&k);
    }
    values.insert(
        "engine".into(),
        Value::str(game.info.engine.clone().unwrap_or_default()),
    );
    Resolved {
        values,
        source,
        preset: used,
    }
}

/// Why a preset is in use.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresetWhy {
    /// `ludrift-run --preset=…`
    Asked,
    /// picked in the game's settings
    Picked,
    /// no preset applies
    None,
}

/// The preset a launch uses: the one asked for, else the one picked in the game's settings.
pub fn pick_preset(
    game: &GameConfig,
    profile: Option<&Profile>,
    asked: Option<&str>,
) -> (Option<String>, PresetWhy) {
    if let Some(a) = asked {
        if a == "none" || a.is_empty() {
            return (None, PresetWhy::Asked);
        }
        if known(game, profile, a) {
            return (Some(a.into()), PresetWhy::Asked);
        }
    }
    match &game.preset {
        Some(p) if known(game, profile, p) => (Some(p.clone()), PresetWhy::Picked),
        _ => (None, PresetWhy::None),
    }
}

/// The values a game starts with the first time Ludrift meets it: its profile's suggestions that
/// hold on this PC (`facts`), when you start new games from them.
pub fn start_values(
    profile: Option<&Profile>,
    new_games: NewGames,
    facts: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    match (profile, new_games) {
        (Some(p), NewGames::Suggested) => p
            .suggestions_for(facts)
            .map(|(k, s)| (k.clone(), s.value.clone()))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// Suggestions that hold on this PC (`facts`), differ from the game's value and that you haven't
/// hidden.
pub fn open_suggestions(
    schema: &Schema,
    profile: Option<&Profile>,
    game: &GameConfig,
    base: &Resolved,
    facts: &BTreeMap<String, Value>,
) -> Vec<String> {
    let Some(p) = profile else { return Vec::new() };
    p.suggestions_for(facts)
        .filter(|(k, s)| {
            schema.get(k).is_some_and(|d| !d.hidden)
                && !base.values.get(*k).is_some_and(|v| v.same(&s.value))
                && !game.dismissed.get(*k).is_some_and(|d| d.same(&s.value))
        })
        .map(|(k, _)| k.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GameInfo, Preset};
    use crate::paths::Paths;

    fn setup() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        (d, p)
    }

    #[test]
    fn layers_and_presets() {
        let (_d, paths) = setup();
        let mut app = AppConfig::load(&paths).unwrap();
        app.set_default("mangohud", Some(true.into()));
        app.set_default("frame_cap", Some(Value::Int(120)));
        let mut game = GameConfig::new(
            &paths,
            "nte",
            GameInfo {
                name: "NTE".into(),
                engine: Some("unreal".into()),
                ..Default::default()
            },
        );
        game.set("render_scale", Some(Value::Int(75)));
        game.set("env", Some(Value::str("A=1")));
        game.put_preset(Preset {
            id: "work".into(),
            name: "Work".into(),
            values: [("render_scale".into(), Value::Int(100))].into(),
        });
        let schema = Schema::for_game(None);

        let base = resolve(&schema, &app, &game, None, None);
        assert_eq!(base.get("mangohud"), Value::Bool(true));
        assert_eq!(base.source["mangohud"], Source::AllGames);
        assert_eq!(base.get("render_scale"), Value::Int(75));
        assert_eq!(base.get("frame_cap"), Value::Int(120));
        assert_eq!(base.get("engine"), Value::str("unreal"));

        // nothing picked: no preset
        assert_eq!(pick_preset(&game, None, None), (None, PresetWhy::None));
        game.use_preset(Some("work"));
        let (p, why) = pick_preset(&game, None, None);
        assert_eq!((p.as_deref(), why), (Some("work"), PresetWhy::Picked));
        let work = resolve(&schema, &app, &game, None, p.as_deref());
        // the preset's settings in place of the game's: its own variables don't come along
        assert_eq!(work.get("render_scale"), Value::Int(100));
        assert_eq!(work.source["render_scale"], Source::Preset("work".into()));
        assert_eq!(work.get("env"), Value::str(""));
        // your defaults for every game still apply
        assert_eq!(work.get("frame_cap"), Value::Int(120));
        // asked for beats the pick; "none" means none; another game's preset isn't known
        assert_eq!(pick_preset(&game, None, Some("none")).0, None);
        assert_eq!(
            pick_preset(&game, None, Some("battery")),
            (Some("work".into()), PresetWhy::Picked)
        );
    }

    #[test]
    fn suggestions_never_become_values_by_themselves() {
        let (_d, paths) = setup();
        let app = AppConfig::load(&paths).unwrap();
        let profile = crate::profile::Profile::parse(
            "schema = 1\nid = \"g\"\nversion = 2\nname = \"G\"\n[suggest]\nrender_scale = { value = 67, why = \"faster\" }\nvsync = { value = \"off\" }\n",
        )
        .unwrap();
        let schema = Schema::for_game(Some(&profile));
        let mut game = GameConfig::new(&paths, "g", GameInfo::default());
        for (k, v) in start_values(
            Some(&profile),
            crate::config::NewGames::Suggested,
            &BTreeMap::new(),
        ) {
            game.set(&k, Some(v));
        }
        game.set("render_scale", Some(Value::Int(75)));
        let base = resolve(&schema, &app, &game, None, None);
        assert_eq!(
            base.get("render_scale"),
            Value::Int(75),
            "your value, not the suggestion"
        );
        assert_eq!(
            open_suggestions(&schema, Some(&profile), &game, &base, &BTreeMap::new()),
            vec!["render_scale".to_string()]
        );
        game.dismiss("render_scale", Some(Value::Int(67)));
        assert!(
            open_suggestions(&schema, Some(&profile), &game, &base, &BTreeMap::new()).is_empty()
        );
        assert!(
            start_values(
                Some(&profile),
                crate::config::NewGames::Defaults,
                &BTreeMap::new()
            )
            .is_empty()
        );
    }
}
