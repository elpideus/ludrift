//! A game's settings page, as the window, the terminal and AI assistants see it: every setting that
//! reaches the game, with its effective value, where that value comes from, whether it applies
//! right now, and what the game's community profile suggests. Also the changes to it.

use crate::advice::{Advice, Game};
use crate::config::{self, AppConfig, GameConfig, GameInfo};
use crate::profile::{self, Profile, Profiles};
use crate::resolve::{self, Source};
use crate::runner::Runner;
use crate::schema::{GROUPS, Group, Schema, SettingDef};
use crate::screen::Screen;
use crate::value::Value;
use crate::{Paths, slug};
use ludrift_steam::{LinuxVersion, System};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Which game: its settings file (by key or name), or a Steam app id.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Which {
    /// The game's settings file: its key (as `settings games` shows it) or its name.
    pub game: Option<String>,
    /// Or a Steam app id. A Steam game gets its settings file the first time a value is set.
    pub steam_id: Option<u64>,
    /// The game's name, used when its settings file is made.
    pub name: Option<String>,
    /// Or, for a game Ludrift starts itself: its library store (epic, gog, twintail, custom)…
    pub store: Option<String>,
    /// …and its id there. It gets its settings file the first time a value is set.
    pub store_id: Option<String>,
    /// The game's folder, for its engine and what it ships (smart filtering).
    pub dir: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Suggestion {
    pub value: Value,
    pub why: String,
}

/// One setting on the page.
#[derive(Debug, Serialize)]
pub struct Item {
    #[serde(flatten)]
    pub def: SettingDef,
    /// What the game gets: from the layers (defaults → your defaults → this game → preset).
    pub value: Value,
    /// Where `value` comes from.
    pub source: Source,
    /// The game's own value, if it has one.
    pub own: Option<Value>,
    /// Whether it applies right now, given the other values (see `off` for why not).
    pub applies: bool,
    /// What the game's community profile suggests, when that differs from the value and you
    /// haven't hidden it.
    pub suggestion: Option<Suggestion>,
    /// The value is the one the game's community profile suggests (on this PC): its reason, so
    /// the page says where the value comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_why: Option<String>,
    /// Said under it while it holds: what else to do, or what suits this PC (see advice.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<Advice>,
    /// Advice that would be said here, waved away: its id, to have it back (`settings.advice`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice_hidden: Option<&'static str>,
}

/// A preset the game can use: one of its own, or one its community profile offers.
#[derive(Debug, Serialize)]
pub struct PresetInfo {
    pub id: String,
    pub name: String,
    pub help: String,
    /// offered by the game's community profile
    pub profile: bool,
}

/// A newer version of the game's community profile, waiting for you to take it.
#[derive(Debug, Serialize)]
pub struct ProfileUpdate {
    pub version: u32,
    pub changes: Vec<crate::profile::Change>,
}

#[derive(Debug, Serialize)]
pub struct Page {
    /// The settings file's key, once the game has one.
    pub key: Option<String>,
    pub name: String,
    pub file: Option<PathBuf>,
    /// The community profile describing the game: its id, name and version.
    pub profile: Option<String>,
    pub profile_name: Option<String>,
    pub profile_version: Option<u32>,
    /// The Proton the profile's suggestions were tried with.
    pub proton: Option<String>,
    pub notes: Vec<String>,
    /// A newer version of the profile that waits for you (see `profiles take`).
    pub update: Option<ProfileUpdate>,
    /// The profile was updated and `profiles undo` can bring the one before back.
    pub undo_update: bool,
    /// The preset in use (None: the game's own settings).
    pub preset: Option<String>,
    /// The presets this game can pick.
    pub presets: Vec<PresetInfo>,
    /// The Proton or Wine build the game names that isn't on this PC (from a preset, or another
    /// PC): it's fetched before the game starts (`runtimes ensure`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_build: Option<String>,
    pub groups: Vec<Group>,
    pub settings: Vec<Item>,
    /// The screens that are on, what each can do and what the desktop uses of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<Screen>,
    /// It starts as a Linux game, without Proton.
    pub native: bool,
    /// The Linux version a Steam game has.
    #[serde(skip)]
    pub linux: Option<LinuxVersion>,
    /// What the advice looks at.
    #[serde(skip)]
    pub about: Game,
}

fn profiles(paths: &Paths) -> Profiles {
    Profiles::load(&profile::dirs(paths))
}

/// The game's settings file, if it has one.
pub fn existing_game(paths: &Paths, which: &Which) -> Result<Option<GameConfig>, String> {
    if let Some(id) = which.steam_id {
        return Ok(config::game_for_steam(paths, id).0);
    }
    if let (Some(store), Some(id)) = (&which.store, &which.store_id) {
        return Ok(config::game_for_store(paths, store, id));
    }
    let Some(wanted) = which.game.as_deref() else {
        return Err("say which game: game=<key or name>, or steam_id=<app id>".into());
    };
    let lower = wanted.to_lowercase();
    let (games, _) = config::all_games(paths);
    games
        .into_iter()
        .find(|g| g.key.to_lowercase() == lower || g.info.name.to_lowercase() == lower)
        .map(Some)
        .ok_or_else(|| {
            format!("no game called “{wanted}” has settings (see: ludrift settings games)")
        })
}

/// The settings file a game gets the first time (not saved): a Steam game's, or a store game's.
fn new_game(
    paths: &Paths,
    app: &AppConfig,
    profiles: &Profiles,
    which: &Which,
) -> Result<GameConfig, String> {
    if let Some(id) = which.steam_id {
        return Ok(new_steam_game(
            paths,
            app,
            profiles,
            id,
            which.name.as_deref(),
        ));
    }
    let (Some(store), Some(id)) = (&which.store, &which.store_id) else {
        return Err("no such game".into());
    };
    let name = which
        .name
        .clone()
        .unwrap_or_else(|| format!("{store} {id}"));
    let base = slug(&name);
    let base = if base.is_empty() {
        format!("{store}-{id}")
    } else {
        base
    };
    let mut key = base.clone();
    let mut n = 2;
    while GameConfig::path_for(paths, &key).exists() {
        key = format!("{base}-{n}");
        n += 1;
    }
    let profile = profiles.for_store(store, id);
    let info = GameInfo {
        name,
        profile: profile.map(|p| p.id.clone()),
        engine: profile.and_then(|p| p.engine.clone()).or_else(|| {
            which
                .dir
                .as_deref()
                .and_then(|d| ludrift_steam::engine_of(std::path::Path::new(d)))
        }),
        via: Some(store.clone()),
        store: Some(store.clone()),
        store_id: Some(id.clone()),
        ..Default::default()
    };
    let mut game = GameConfig::new(paths, &key, info);
    let pc = crate::facts::of_pc(crate::facts::Pc::here());
    for (k, v) in resolve::start_values(profile, app.new_games, &pc) {
        game.set(&k, Some(v));
    }
    Ok(game)
}

/// A game's settings file key, making (and saving) the file the first time, as a first launch does.
pub fn key(paths: &Paths, which: &Which) -> Result<String, String> {
    if let Some(game) = existing_game(paths, which)? {
        return Ok(game.key);
    }
    let app = AppConfig::load(paths)?;
    let game = new_game(paths, &app, &profiles(paths), which)?;
    game.save()?;
    Ok(game.key)
}

/// A Steam game's new settings file (not saved), named and filled like the launcher does the first
/// time it meets a game.
fn new_steam_game(
    paths: &Paths,
    app: &AppConfig,
    profiles: &Profiles,
    id: u64,
    name: Option<&str>,
) -> GameConfig {
    let profile = profiles.for_steam(id);
    let _ = paths;
    let root = crate::ludrift_steam_root();
    let installed = ludrift_steam::installed_apps(&root)
        .into_iter()
        .find(|a| a.id == id);
    let name = profile
        .map(|p| p.name.clone())
        .or_else(|| name.map(str::to_string))
        .or_else(|| installed.as_ref().map(|a| a.name.clone()))
        .unwrap_or_else(|| format!("Steam game {id}"));
    let base = profile.map(|p| p.id.clone()).unwrap_or_else(|| slug(&name));
    let base = if base.is_empty() {
        format!("steam-{id}")
    } else {
        base
    };
    let mut key = base.clone();
    let mut n = 2;
    while GameConfig::path_for(paths, &key).exists() {
        key = format!("{base}-{n}");
        n += 1;
    }
    let info = GameInfo {
        name,
        steam: Some(id),
        profile: profile.map(|p| p.id.clone()),
        engine: profile
            .and_then(|p| p.engine.clone())
            .or_else(|| installed.and_then(|a| ludrift_steam::engine_of(&a.install_dir))),
        via: Some("Steam".into()),
        ..Default::default()
    };
    let mut game = GameConfig::new(paths, &key, info);
    let pc = crate::facts::of_pc(crate::facts::Pc::here());
    for (k, v) in resolve::start_values(profile, app.new_games, &pc) {
        game.set(&k, Some(v));
    }
    game
}

/// The community profile describing a game: the one its settings name, else one with its store id.
pub fn profile_for<'a>(profiles: &'a Profiles, game: &GameConfig) -> Option<&'a Profile> {
    game.info
        .profile
        .as_deref()
        .and_then(|p| profiles.get(p))
        .or_else(|| game.info.steam.and_then(|s| profiles.for_steam(s)))
        .or_else(|| match (&game.info.store, &game.info.store_id) {
            (Some(store), Some(id)) => profiles.for_store(store, id),
            _ => None,
        })
}

/// A Steam game's install folder, from Steam's manifests.
fn install_dir(game: &GameConfig) -> Option<PathBuf> {
    let id = game.info.steam?;
    let root = crate::ludrift_steam_root();
    ludrift_steam::installed_apps(&root)
        .into_iter()
        .find(|a| a.id == id)
        .map(|a| a.install_dir)
}

/// A setting with the choices that do something now: the mouse isn't slowed through Gamescope while
/// Gamescope is off, and a Linux game has no DirectX (kept where it's what's picked). `native`: it
/// starts as a Linux game.
fn offered(d: &SettingDef, resolved: &resolve::Resolved, native: bool) -> SettingDef {
    let mut d = d.clone();
    let picked = resolved.get(&d.key);
    match d.key.as_str() {
        "mouse" if !resolved.on("gamescope") => d
            .choices
            .retain(|c| c.value.as_str() != "gamescope" || c.value.same(&picked)),
        "graphics_api" if native => d
            .choices
            .retain(|c| !c.value.as_str().starts_with("d3d") || c.value.same(&picked)),
        // Proton's variables do nothing there
        "env" if native => d.placeholder = Some("e.g. SDL_VIDEODRIVER=wayland".into()),
        _ => {}
    }
    d
}

fn page_of(
    app: &AppConfig,
    profiles: &Profiles,
    game: &GameConfig,
    saved: bool,
    dir: Option<&str>,
) -> Page {
    let profile = profile_for(profiles, game);
    let schema = Schema::of(profile, Runner::of(&game.info));
    let picked = resolve::pick_preset(game, profile, None).0;
    let resolved = resolve::resolve(&schema, app, game, profile, picked.as_deref());
    // what the game's folder and the PC allow (smart filtering): for the page only
    let folder = install_dir(game).or_else(|| dir.map(PathBuf::from));
    let mut facts = crate::facts::facts(folder.as_deref(), crate::facts::Pc::here());
    // a Steam game may have both versions, and what's picked says which starts; any other game is what
    // its folder holds
    let root = crate::ludrift_steam_root();
    let linux = game
        .info
        .steam
        .and_then(|id| ludrift_steam::linux_version(&root, id));
    let native = match linux {
        Some(version) => version.starts_with(&resolved.text("runtime")),
        None => folder.as_deref().is_some_and(crate::facts::native),
    };
    facts.insert("native".into(), Value::Bool(native));
    let open = resolve::open_suggestions(&schema, profile, game, &resolved, &facts);
    // the suggestions that hold here and that the game follows
    let followed: BTreeMap<String, String> = profile
        .map(|p| {
            p.suggestions_for(&facts)
                .filter(|(k, s)| resolved.get(k).same(&s.value))
                .map(|(k, s)| (k.clone(), s.why.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut known = resolved.values.clone();
    known.extend(facts);
    let settings = schema
        .settings
        .iter()
        .filter(|d| {
            !d.hidden
                || game.own().contains_key(&d.key)
                || resolved
                    .source
                    .get(&d.key)
                    .is_some_and(|s| *s != Source::Default)
        })
        .map(|d| Item {
            value: resolved.get(&d.key),
            source: resolved
                .source
                .get(&d.key)
                .cloned()
                .unwrap_or(Source::Default),
            own: game.own().get(&d.key).cloned(),
            // a Linux game outside Steam has no other version to pick a build for
            applies: schema.applies(&d.key, &known)
                && (d.key != "runtime" || !native || linux.is_some()),
            suggestion: profile
                .filter(|_| open.contains(&d.key))
                .and_then(|p| p.suggest.get(&d.key))
                .map(|s| Suggestion {
                    value: s.value.clone(),
                    why: s.why.clone(),
                }),
            suggested_why: followed.get(&d.key).cloned(),
            advice: None,
            advice_hidden: None,
            def: offered(d, &resolved, native),
        })
        .collect();
    // `false` hides it, as the files say it
    let waved = |of: &BTreeMap<String, Value>| {
        let hidden = of.iter().filter(|(_, shown)| !shown.as_bool());
        hidden.map(|(id, _)| id.clone()).collect()
    };
    let about = Game {
        values: known,
        native,
        other_version: linux
            .and(game.info.steam)
            .and_then(|id| ludrift_steam::installed_system(&root, id))
            .filter(|here| native != (*here == System::Linux)),
        folder: folder.is_some_and(|d| d.is_dir()),
        sandboxed: Runner::of(&game.info) == Runner::Sober,
        waved: waved(&game.advice),
        waved_everywhere: waved(&app.advice),
    };
    Page {
        key: saved.then(|| game.key.clone()),
        name: game.info.name.clone(),
        file: saved.then(|| game.path.clone()),
        profile: profile.map(|p| p.id.clone()),
        profile_name: profile.map(|p| p.name.clone()),
        profile_version: profile.map(|p| p.version),
        proton: profile.and_then(|p| p.proton.clone()),
        notes: profile.map(|p| p.notes.clone()).unwrap_or_default(),
        update: None,
        undo_update: false,
        missing_build: None,
        preset: resolved.preset,
        presets: game
            .presets
            .iter()
            .map(|p| PresetInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                help: String::new(),
                profile: false,
            })
            .chain(
                profile
                    .into_iter()
                    .flat_map(|p| &p.presets)
                    .filter(|(id, _)| game.preset(id).is_none())
                    .map(|(id, p)| PresetInfo {
                        id: id.clone(),
                        name: p.name.clone(),
                        help: p.help.clone(),
                        profile: true,
                    }),
            )
            .collect(),
        groups: GROUPS.to_vec(),
        settings,
        screens: Vec::new(),
        native,
        linux,
        about,
    }
}

/// The settings page of a game. A Steam game without a settings file shows what it would start
/// with.
pub fn view(paths: &Paths, which: &Which) -> Result<Page, String> {
    let app = AppConfig::load(paths)?;
    let profiles = profiles(paths);
    let mut page = match existing_game(paths, which)? {
        Some(game) => page_of(&app, &profiles, &game, true, which.dir.as_deref()),
        None => {
            let game = new_game(paths, &app, &profiles, which)?;
            page_of(&app, &profiles, &game, false, which.dir.as_deref())
        }
    };
    if let Some(id) = page.profile.clone() {
        let current = profiles.get(&id);
        // what changes on this PC: not suggestions for other PCs
        let pc = crate::facts::of_pc(crate::facts::Pc::here());
        page.update = profile::pending(paths, &id, current).map(|new| {
            let here: Vec<&String> = new.suggestions_for(&pc).map(|(k, _)| k).collect();
            let mut changes = current.map(|c| profile::diff(c, &new)).unwrap_or_default();
            changes.retain(|c| match c {
                profile::Change::Suggestion { key, .. } => here.contains(&key),
                _ => true,
            });
            ProfileUpdate {
                version: new.version,
                changes,
            }
        });
        page.undo_update = crate::community::can_undo(paths, &id);
    }
    Ok(page)
}

/// Sets (or, with `null`, removes) some of a game's own values, then saves. Unknown settings are
/// refused, so a typo can't slip into the file.
pub fn set(
    paths: &Paths,
    which: &Which,
    values: &BTreeMap<String, Option<serde_json::Value>>,
) -> Result<Page, String> {
    let app = AppConfig::load(paths)?;
    let profiles = profiles(paths);
    let mut game = match existing_game(paths, which)? {
        Some(g) => g,
        None => new_game(paths, &app, &profiles, which)?,
    };
    let schema = Schema::of(profile_for(&profiles, &game), Runner::of(&game.info));
    // while one of its presets is picked, a change goes into it
    for (key, v) in values {
        if schema.get(key).is_none() {
            return Err(format!(
                "“{key}” isn't one of this game's settings (see: ludrift settings view)"
            ));
        }
        let v = match v {
            None => None,
            Some(json) => Some(
                serde_json::from_value::<Value>(json.clone())
                    .map_err(|_| format!("{key}: a setting is a switch, a number or text"))?,
            ),
        };
        game.set(key, v);
    }
    game.save()?;
    Ok(page_of(&app, &profiles, &game, true, which.dir.as_deref()))
}

/// Hides a line of advice for a game (`everywhere`: for every game), or shows it again wherever it was
/// hidden.
pub fn show_advice(
    paths: &Paths,
    which: &Which,
    id: &str,
    shown: bool,
    everywhere: bool,
) -> Result<Page, String> {
    if !crate::advice::known(id) {
        return Err(format!(
            "no advice called “{id}” (see: ludrift settings view)"
        ));
    }
    let mut app = AppConfig::load(paths)?;
    if (shown && app.advice.contains_key(id)) || (!shown && everywhere) {
        app.show_advice(id, shown);
        app.save()?;
    }
    let game = existing_game(paths, which)?;
    let here = game.as_ref().is_some_and(|g| g.advice.contains_key(id));
    if (shown && here) || (!shown && !everywhere) {
        let mut game = match game {
            Some(g) => g,
            None => new_game(paths, &app, &profiles(paths), which)?,
        };
        game.show_advice(id, shown);
        game.save()?;
    }
    view(paths, which)
}

/// Removes some (or all) of a game's own values (its preset's, while one is picked), so they
/// follow the defaults again.
pub fn reset(paths: &Paths, which: &Which, keys: &[String]) -> Result<Page, String> {
    let app = AppConfig::load(paths)?;
    let profiles = profiles(paths);
    let Some(mut game) = existing_game(paths, which)? else {
        return view(paths, which);
    };
    let keys: Vec<String> = if keys.is_empty() {
        game.own().keys().cloned().collect()
    } else {
        keys.to_vec()
    };
    for k in &keys {
        game.set(k, None);
    }
    game.save()?;
    Ok(page_of(&app, &profiles, &game, true, which.dir.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().join("home"),
        };
        (d, p)
    }

    #[test]
    fn a_steam_game_gets_its_file_on_the_first_change() {
        let (_d, p) = paths();
        let which = Which {
            steam_id: Some(46500),
            name: Some("Syberia".into()),
            ..Default::default()
        };
        let page = view(&p, &which).unwrap();
        assert_eq!((page.key.as_deref(), page.name.as_str()), (None, "Syberia"));
        let mangohud = page
            .settings
            .iter()
            .find(|i| i.def.key == "mangohud")
            .unwrap();
        assert_eq!(mangohud.source, Source::Default);
        assert!(mangohud.own.is_none());

        let mut values = BTreeMap::new();
        values.insert("mangohud".to_string(), Some(serde_json::json!(true)));
        let page = set(&p, &which, &values).unwrap();
        assert_eq!(page.key.as_deref(), Some("syberia"));
        let mangohud = page
            .settings
            .iter()
            .find(|i| i.def.key == "mangohud")
            .unwrap();
        assert_eq!(
            (mangohud.source.clone(), mangohud.value.as_bool()),
            (Source::Game, true)
        );

        // by key now, and a typo is refused
        let by_key = Which {
            game: Some("syberia".into()),
            ..Default::default()
        };
        let mut bad = BTreeMap::new();
        bad.insert("mangohudd".to_string(), Some(serde_json::json!(true)));
        assert!(set(&p, &by_key, &bad).unwrap_err().contains("isn't one of"));

        let page = reset(&p, &by_key, &[]).unwrap();
        let mangohud = page
            .settings
            .iter()
            .find(|i| i.def.key == "mangohud")
            .unwrap();
        assert!(mangohud.own.is_none());
    }

    #[test]
    fn a_value_the_profile_suggests_says_so_and_why() {
        let (_d, p) = paths();
        std::fs::create_dir_all(p.config.join("profiles")).unwrap();
        std::fs::write(
            p.config.join("profiles/endfield.toml"),
            "schema = 1\nid = \"endfield\"\nversion = 1\nname = \"Endfield\"\n\
             steam = [4732690]\nengine = \"unity\"\n[suggest]\n\
             graphics_api = { value = \"vulkan\", why = \"DirectX 11 hung once.\" }\n",
        )
        .unwrap();
        let which = Which {
            steam_id: Some(4732690),
            name: Some("Endfield".into()),
            ..Default::default()
        };
        let api = |page: &Page| {
            let i = page
                .settings
                .iter()
                .find(|i| i.def.key == "graphics_api")
                .unwrap();
            (
                i.value.as_str().to_string(),
                i.suggested_why.clone(),
                i.suggestion.is_some(),
            )
        };
        // a new game starts with the suggestion: the page says where it comes from
        let page = view(&p, &which).unwrap();
        assert_eq!(
            api(&page),
            ("vulkan".into(), Some("DirectX 11 hung once.".into()), false)
        );
        // another value: the suggestion is offered instead
        let mut values = BTreeMap::new();
        values.insert("graphics_api".to_string(), Some(serde_json::json!("d3d11")));
        let page = set(&p, &which, &values).unwrap();
        assert_eq!(api(&page), ("d3d11".into(), None, true));
    }

    #[test]
    fn advice_waved_away_is_kept_and_comes_back() {
        let (_d, p) = paths();
        let which = Which {
            steam_id: Some(46500),
            name: Some("Syberia".into()),
            ..Default::default()
        };
        let waved = |page: &Page| (page.about.waved.len(), page.about.waved_everywhere.len());
        assert!(show_advice(&p, &which, "no-such", false, false).is_err());
        // for this game: in its file, made for it
        let page = show_advice(&p, &which, "vsync-own", false, false).unwrap();
        assert_eq!(
            (page.key.as_deref(), waved(&page)),
            (Some("syberia"), (1, 0))
        );
        let file = std::fs::read_to_string(page.file.unwrap()).unwrap();
        assert!(file.contains("[advice]\nvsync-own = false"), "{file}");
        // for every game: another one has it hidden too
        let other = Which {
            steam_id: Some(46510),
            ..Default::default()
        };
        let page = show_advice(&p, &other, "vsync-own", false, true).unwrap();
        assert_eq!((page.key.as_deref(), waved(&page)), (None, (0, 1)));
        // shown again: it's back wherever it was hidden
        let page = show_advice(&p, &which, "vsync-own", true, false).unwrap();
        assert_eq!(waved(&page), (0, 0));
    }

    #[test]
    fn asks_which_game() {
        let (_d, p) = paths();
        assert!(
            view(&p, &Which::default())
                .unwrap_err()
                .contains("which game")
        );
        assert!(
            view(
                &p,
                &Which {
                    game: Some("nope".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}

/// The backup a change left (`.backup/<key>-YYYYMMDD-HHMMSS.toml`), newest first.
fn backups_of(game: &GameConfig) -> Vec<PathBuf> {
    let Some(dir) = game.path.parent().map(|d| d.join(".backup")) else {
        return Vec::new();
    };
    let prefix = format!("{}-", game.key);
    let mut list: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    list.retain(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(&prefix))
            .and_then(|rest| rest.strip_suffix(".toml"))
            // only this game's: another game's key may start like this one (nte, nte-2)
            .is_some_and(|stamp| {
                stamp.len() == 15
                    && stamp
                        .chars()
                        .enumerate()
                        .all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() })
            })
    });
    list.sort();
    list.reverse();
    list
}

/// Puts a game's settings back as they were before its last change. That backup is used up, so
/// undoing again goes one change further back.
pub fn undo(paths: &Paths, which: &Which) -> Result<Page, String> {
    let app = AppConfig::load(paths)?;
    let profiles = profiles(paths);
    let Some(game) = existing_game(paths, which)? else {
        return Err("no settings yet: nothing to undo".into());
    };
    let Some(newest) = backups_of(&game).into_iter().next() else {
        return Err(format!("{}: nothing to undo.", game.info.name));
    };
    let text =
        std::fs::read_to_string(&newest).map_err(|e| format!("{}: {e}", newest.display()))?;
    text.parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("{}: unreadable backup: {e}", newest.display()))?;
    // no new backup: undoing must not undo itself
    let tmp = game.path.with_extension("toml.tmp");
    std::fs::write(&tmp, &text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &game.path).map_err(|e| format!("{}: {e}", game.path.display()))?;
    std::fs::remove_file(&newest).ok();
    let game = existing_game(paths, which)?.ok_or("the game's settings went missing")?;
    Ok(page_of(&app, &profiles, &game, true, which.dir.as_deref()))
}

/// Notes a change in `<state>/settings-changes.log`: when, who (window, terminal, ai), what.
pub fn log_change(paths: &Paths, who: &str, what: &str, game: &str, keys: &[String]) {
    use std::io::Write as _;
    let line = format!(
        "{} {who} {what} {game:?} {}\n",
        crate::clock::now_stamp(),
        keys.join(",")
    );
    std::fs::create_dir_all(&paths.state).ok();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.state.join("settings-changes.log"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The latest logged changes, newest first (only one game's, when given).
pub fn changes(paths: &Paths, game: Option<&str>, limit: usize) -> Vec<String> {
    let text =
        std::fs::read_to_string(paths.state.join("settings-changes.log")).unwrap_or_default();
    let wanted = game.map(|g| format!("{g:?}").to_lowercase());
    text.lines()
        .rev()
        .filter(|l| {
            wanted
                .as_ref()
                .is_none_or(|w| l.to_lowercase().contains(w.as_str()))
        })
        .take(limit)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[test]
    fn undo_steps_back_one_change_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().join("home"),
        };
        let which = Which {
            steam_id: Some(4242),
            name: Some("Test Game".into()),
            ..Default::default()
        };
        let one = |v: i64| -> BTreeMap<String, Option<serde_json::Value>> {
            [("frame_cap".to_string(), Some(serde_json::json!(v)))].into()
        };
        let cap = |p: &Page| {
            p.settings
                .iter()
                .find(|s| s.def.key == "frame_cap")
                .map(|s| s.value.clone())
        };
        set(&paths, &which, &one(60)).unwrap();
        // backups are named by the second: wait for the next one
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let p = set(&paths, &which, &one(120)).unwrap();
        assert_eq!(cap(&p), Some(Value::Int(120)));
        let p = undo(&paths, &which).unwrap();
        assert_eq!(cap(&p), Some(Value::Int(60)));
        assert!(
            undo(&paths, &which).is_err(),
            "the first save had nothing before it"
        );
        log_change(&paths, "ai", "set", "Test Game", &["frame_cap".into()]);
        let log = changes(&paths, Some("Test Game"), 10);
        assert_eq!(log.len(), 1);
        assert!(log[0].contains(" ai set \"Test Game\" frame_cap"));
    }
}
