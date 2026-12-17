//! A game's presets: named, whole sets of its settings (its Proton, graphics, variables, arguments…),
//! in the game's own file. One is picked at a time, and while it is, its settings are the game's:
//! a change goes into it. None picked: the game's own settings. A preset belongs to one game; there
//! are no presets shared between games.

use crate::config::{self, GameConfig, Preset};
use crate::page::{self, Which};
use crate::profile::{self, Profiles};
use crate::{Paths, slug};

/// What `--preset=` takes for no preset.
pub const NONE: &str = "none";

/// The longest name a preset takes.
const NAME_MAX: usize = 40;

/// The game's settings file, made (and saved) now if it had none, as a first change does.
fn game_file(paths: &Paths, which: &Which) -> Result<GameConfig, String> {
    let key = page::key(paths, which)?;
    config::all_games(paths)
        .0
        .into_iter()
        .find(|g| g.key == key)
        .ok_or_else(|| format!("no settings file “{key}”"))
}

/// A name a preset of this game can take: not empty, not too long, and not another of its presets'
/// (`but`: this one's).
fn checked_name(game: &GameConfig, name: &str, but: Option<&str>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A preset needs a name.".into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("A preset's name is {NAME_MAX} letters at most."));
    }
    let lower = name.to_lowercase();
    if game
        .presets
        .iter()
        .any(|p| Some(p.id.as_str()) != but && p.name.to_lowercase() == lower)
    {
        return Err(format!(
            "{} has a preset called {name} already.",
            game.info.name
        ));
    }
    Ok(name.to_string())
}

/// Picks the preset a game uses (None: its own settings). One its profile offers is copied into
/// the game's presets first: the game's own settings with the profile's values over them, so its
/// Proton and variables come along. The game gets its settings file now if it had none.
pub fn pick(paths: &Paths, which: &Which, id: Option<&str>) -> Result<(), String> {
    let mut game = game_file(paths, which)?;
    let id = id.filter(|id| *id != NONE);
    if let Some(id) = id
        && game.preset(id).is_none()
    {
        let profiles = Profiles::load(&profile::dirs(paths));
        let offered = page::profile_for(&profiles, &game)
            .and_then(|p| p.presets.get(id))
            .ok_or_else(|| format!("{} has no preset “{id}”", game.info.name))?;
        let mut values = game.values.clone();
        values.extend(offered.values.clone());
        let preset = Preset {
            id: id.to_string(),
            name: offered.name.clone(),
            values,
        };
        game.put_preset(preset);
    }
    game.use_preset(id);
    game.save()
}

/// Makes a preset of the game's settings in use (all of them: Proton, variables and arguments
/// too), and picks it. Gives its id.
pub fn save_from(paths: &Paths, which: &Which, name: &str) -> Result<String, String> {
    let mut game = game_file(paths, which)?;
    let name = checked_name(&game, name, None)?;
    let base = match slug(&name) {
        s if s.is_empty() || s == NONE => "preset".to_string(),
        s => s,
    };
    let mut id = base.clone();
    let mut n = 2;
    while game.preset(&id).is_some() {
        id = format!("{base}-{n}");
        n += 1;
    }
    let values = game.own().clone();
    game.put_preset(Preset {
        id: id.clone(),
        name,
        values,
    });
    game.use_preset(Some(&id));
    game.save()?;
    Ok(id)
}

pub fn rename(paths: &Paths, which: &Which, id: &str, name: &str) -> Result<(), String> {
    let mut game =
        page::existing_game(paths, which)?.ok_or_else(|| "the game has no presets".to_string())?;
    let mut preset = game
        .preset(id)
        .cloned()
        .ok_or_else(|| format!("{} has no preset “{id}”", game.info.name))?;
    preset.name = checked_name(&game, name, Some(id))?;
    game.put_preset(preset);
    game.save()
}

/// Deletes one of the game's presets: its own settings apply again if it was picked.
pub fn delete(paths: &Paths, which: &Which, id: &str) -> Result<(), String> {
    let mut game =
        page::existing_game(paths, which)?.ok_or_else(|| "the game has no presets".to_string())?;
    if game.preset(id).is_none() {
        return Err(format!("{} has no preset “{id}”", game.info.name));
    }
    game.remove_preset(id);
    game.save()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;
    use std::collections::BTreeMap;

    fn setup() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().join("home"),
        };
        (d, p)
    }

    fn which(name: &str) -> Which {
        Which {
            store: Some("epic".into()),
            store_id: Some(format!("{name}-id")),
            name: Some(name.into()),
            ..Default::default()
        }
    }

    fn set(p: &Paths, game: &str, key: &str, v: serde_json::Value) {
        let mut values = BTreeMap::new();
        values.insert(key.to_string(), Some(v));
        page::set(p, &which(game), &values).unwrap();
    }

    fn value(p: &Paths, game: &str, key: &str) -> Value {
        let page = page::view(p, &which(game)).unwrap();
        page.settings
            .into_iter()
            .find(|s| s.def.key == key)
            .unwrap()
            .value
    }

    #[test]
    fn a_preset_is_the_whole_of_a_games_settings_and_only_its() {
        let (_d, p) = setup();
        set(&p, "Rocket", "frame_cap", serde_json::json!(40));
        set(&p, "Rocket", "env", serde_json::json!("DXVK_ASYNC=1"));
        let id = save_from(&p, &which("Rocket"), " Battery ").unwrap();
        assert_eq!(id, "battery");
        // all of it, its variables too, and it's picked
        let page = page::view(&p, &which("Rocket")).unwrap();
        assert_eq!(page.preset.as_deref(), Some("battery"));
        assert_eq!(page.presets[0].name, "Battery");
        assert_eq!(value(&p, "Rocket", "env"), Value::str("DXVK_ASYNC=1"));
        // the same name twice in a game: no; another game knows nothing of it
        assert!(save_from(&p, &which("Rocket"), "battery").is_err());
        set(&p, "Other", "vsync", serde_json::json!("off"));
        assert!(pick(&p, &which("Other"), Some("battery")).is_err());
        assert!(page::view(&p, &which("Other")).unwrap().presets.is_empty());
    }

    #[test]
    fn a_change_goes_into_the_preset_picked() {
        let (_d, p) = setup();
        set(&p, "Rocket", "frame_cap", serde_json::json!(40));
        save_from(&p, &which("Rocket"), "Battery").unwrap();
        set(&p, "Rocket", "frame_cap", serde_json::json!(30));
        set(&p, "Rocket", "env", serde_json::json!("A=1"));
        assert_eq!(value(&p, "Rocket", "frame_cap"), Value::Int(30));
        // none picked: the game's own settings, as they were
        pick(&p, &which("Rocket"), None).unwrap();
        assert_eq!(value(&p, "Rocket", "frame_cap"), Value::Int(40));
        assert_eq!(value(&p, "Rocket", "env"), Value::str(""));
        pick(&p, &which("Rocket"), Some("battery")).unwrap();
        assert_eq!(value(&p, "Rocket", "frame_cap"), Value::Int(30));
        // reset while it's picked: out of the preset
        page::reset(&p, &which("Rocket"), &["env".into()]).unwrap();
        assert_eq!(value(&p, "Rocket", "env"), Value::str(""));
        assert_eq!(value(&p, "Rocket", "frame_cap"), Value::Int(30));
    }

    #[test]
    fn renamed_and_deleted() {
        let (_d, p) = setup();
        set(&p, "Rocket", "frame_cap", serde_json::json!(40));
        save_from(&p, &which("Rocket"), "Battery").unwrap();
        set(&p, "Rocket", "frame_cap", serde_json::json!(144));
        save_from(&p, &which("Rocket"), "Fast").unwrap();
        assert!(rename(&p, &which("Rocket"), "battery", "Fast").is_err());
        rename(&p, &which("Rocket"), "battery", "Quiet").unwrap();
        let page = page::view(&p, &which("Rocket")).unwrap();
        assert_eq!(page.presets[0].name, "Quiet");
        assert_eq!(page.preset.as_deref(), Some("fast"));
        // the one picked, deleted: the game's own settings again
        delete(&p, &which("Rocket"), "fast").unwrap();
        let page = page::view(&p, &which("Rocket")).unwrap();
        assert_eq!(page.preset, None);
        assert_eq!(page.presets.len(), 1);
        assert_eq!(value(&p, "Rocket", "frame_cap"), Value::Int(40));
        assert!(delete(&p, &which("Rocket"), "fast").is_err());
    }
}
