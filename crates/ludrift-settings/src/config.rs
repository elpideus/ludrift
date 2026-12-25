//! Your settings, in TOML files you can also edit by hand:
//!
//! - `~/.config/ludrift/settings.toml`: Ludrift's own options and your defaults for every game
//! - `~/.config/ludrift/games/<game>.toml`: one file per game, with its values and its presets
//!
//! Saving changes only what was edited: comments, order and formatting stay as they are. The file
//! before each save is kept in a `.backup` folder beside it (the last 20 per file).

use crate::paths::Paths;
use crate::value::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table};

const KEEP_BACKUPS: usize = 20;

/// What a new game starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewGames {
    /// its profile's suggested values
    Suggested,
    /// Ludrift's defaults and yours only
    Defaults,
}

/// One of a game's presets: a whole set of its settings (its Proton, graphics, variables…), used
/// in place of the game's settings while it's picked. A preset belongs to one game.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug)]
pub struct AppConfig {
    pub path: PathBuf,
    doc: DocumentMut,
    pub check_updates: bool,
    pub auto_profile_updates: bool,
    pub new_games: NewGames,
    /// your values for every game; a game's own value wins
    pub defaults: BTreeMap<String, Value>,
    /// the mouse buttons Ludrift remaps through Input Remapper ([remap]): the mouse, and per button
    /// the key it presses and whether that's on
    pub remap: BTreeMap<String, Value>,
    /// the advice hidden for every game ([advice], each `false`; see advice.rs)
    pub advice: BTreeMap<String, Value>,
}

const APP_HEADER: &str = "\
# Ludrift's settings. Edit them in Ludrift, or here: Ludrift keeps your comments when it saves.
";

impl AppConfig {
    pub fn load(paths: &Paths) -> Result<AppConfig, String> {
        let path = paths.app_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            // the header goes on a table, or it would end up at the bottom of the file
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!("{APP_HEADER}\n[app]\n"),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let doc: DocumentMut = text
            .parse()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let app = doc.get("app").and_then(Item::as_table_like);
        let flag = |k: &str, d: bool| {
            app.and_then(|t| t.get(k))
                .and_then(Item::as_bool)
                .unwrap_or(d)
        };
        let new_games = match app.and_then(|t| t.get("new_games")).and_then(Item::as_str) {
            Some("defaults") => NewGames::Defaults,
            _ => NewGames::Suggested,
        };
        Ok(AppConfig {
            check_updates: flag("check_updates", true),
            auto_profile_updates: flag("auto_profile_updates", false),
            new_games,
            defaults: values_of(doc.get("defaults")),
            remap: values_of(doc.get("remap")),
            advice: values_of(doc.get("advice")),
            path,
            doc,
        })
    }

    pub fn set_option(&mut self, key: &str, v: Value) {
        table(&mut self.doc, &["app"]).insert(key, toml_edit::value(v.to_toml()));
        match key {
            "check_updates" => self.check_updates = v.as_bool(),
            "auto_profile_updates" => self.auto_profile_updates = v.as_bool(),
            "new_games" => {
                self.new_games = if v.as_str() == "defaults" {
                    NewGames::Defaults
                } else {
                    NewGames::Suggested
                }
            }
            _ => {}
        }
    }

    pub fn set_default(&mut self, key: &str, v: Option<Value>) {
        set_in(&mut self.doc, &["defaults"], key, v.clone());
        match v {
            Some(v) => self.defaults.insert(key.into(), v),
            None => self.defaults.remove(key),
        };
    }

    /// Hides a line of advice for every game, or takes that back.
    pub fn show_advice(&mut self, id: &str, shown: bool) {
        show_advice(&mut self.doc, &mut self.advice, id, shown);
    }

    pub fn set_remap(&mut self, key: &str, v: Option<Value>) {
        set_in(&mut self.doc, &["remap"], key, v.clone());
        match v {
            Some(v) => self.remap.insert(key.into(), v),
            None => self.remap.remove(key),
        };
    }

    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    pub fn save(&self) -> Result<(), String> {
        write_with_backup(&self.path, &self.doc.to_string())
    }
}

/// How Ludrift starts a game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub name: String,
    /// Steam app id, or a non-Steam shortcut's id
    pub steam: Option<u64>,
    /// the community profile that describes it
    pub profile: Option<String>,
    /// unity, unreal, or empty when not known: how the API and resolution reach the game
    pub engine: Option<String>,
    /// what starts it: Steam, Steam shortcut, Heroic, …
    pub via: Option<String>,
    /// the game's section in game-mouse.conf, for the mouse DPI switch
    pub mouse_section: Option<String>,
    /// a script of yours that starts the game instead of Ludrift's own launch (the settings then don't apply)
    pub script: Option<String>,
    /// how Ludrift starts a game outside Steam (sober, umu; see runner.rs). None: Steam's
    /// (or a launcher's) own command, wrapped
    pub runner: Option<String>,
    /// the library store of a game outside Steam (epic, gog, twintail, custom), with its id there
    pub store: Option<String>,
    pub store_id: Option<String>,
}

#[derive(Debug)]
pub struct GameConfig {
    pub key: String,
    pub path: PathBuf,
    doc: DocumentMut,
    pub info: GameInfo,
    /// the game's settings, without a preset
    pub values: BTreeMap<String, Value>,
    /// the game's presets ([presets.<id>]): each a whole set of its settings
    pub presets: Vec<Preset>,
    /// suggestions you hid: the suggested value at the time (a different suggestion shows again)
    pub dismissed: BTreeMap<String, Value>,
    /// the advice hidden for this game ([advice], each `false`; see advice.rs)
    pub advice: BTreeMap<String, Value>,
    /// the preset in use ([game] preset): its settings are the game's while it's picked
    pub preset: Option<String>,
}

impl GameConfig {
    pub fn path_for(paths: &Paths, key: &str) -> PathBuf {
        paths.games().join(format!("{key}.toml"))
    }

    /// A game file that isn't on disk yet.
    pub fn new(paths: &Paths, key: &str, info: GameInfo) -> GameConfig {
        let header = format!(
            "# Ludrift settings for {}.\n# Edit them in Ludrift, or here: Ludrift keeps your comments when it saves.\n\n[game]\n",
            if info.name.is_empty() {
                key
            } else {
                &info.name
            }
        );
        let mut g = GameConfig {
            key: key.into(),
            path: Self::path_for(paths, key),
            doc: header.parse().expect("a comment is valid TOML"),
            info: GameInfo::default(),
            values: BTreeMap::new(),
            presets: Vec::new(),
            dismissed: BTreeMap::new(),
            advice: BTreeMap::new(),
            preset: None,
        };
        g.set_info(info);
        g
    }

    pub fn load(path: &Path) -> Result<GameConfig, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(path, &text)
    }

    pub fn parse(path: &Path, text: &str) -> Result<GameConfig, String> {
        let doc: DocumentMut = text
            .parse()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("game")
            .to_string();
        let g = doc.get("game").and_then(Item::as_table_like);
        let s = |k: &str| {
            g.and_then(|t| t.get(k))
                .and_then(Item::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let steam = g.and_then(|t| t.get("steam")).and_then(|i| {
            i.as_integer()
                .map(|n| n as u64)
                .or_else(|| i.as_str().and_then(|s| s.trim().parse().ok()))
        });
        let info = GameInfo {
            name: s("name").unwrap_or_else(|| key.clone()),
            steam,
            profile: s("profile"),
            engine: s("engine"),
            via: s("via"),
            mouse_section: s("mouse_section"),
            script: s("script"),
            runner: s("runner"),
            store: s("store"),
            store_id: s("store_id"),
        };
        let mut presets = Vec::new();
        if let Some(t) = doc.get("presets").and_then(Item::as_table_like) {
            for (id, item) in t.iter() {
                let Some(p) = item.as_table_like() else {
                    continue;
                };
                presets.push(Preset {
                    id: id.to_string(),
                    name: p
                        .get("name")
                        .and_then(Item::as_str)
                        .unwrap_or(id)
                        .to_string(),
                    values: values_of(p.get("settings")),
                });
            }
        }
        let preset = s("preset");
        Ok(GameConfig {
            key,
            path: path.to_path_buf(),
            info,
            values: values_of(doc.get("settings")),
            presets,
            dismissed: values_of(doc.get("dismissed")),
            advice: values_of(doc.get("advice")),
            preset,
            doc,
        })
    }

    pub fn set_info(&mut self, info: GameInfo) {
        let t = table(&mut self.doc, &["game"]);
        let mut put = |k: &str, v: Option<&str>| match v {
            Some(v) if !v.is_empty() => {
                t.insert(k, toml_edit::value(v));
            }
            _ => {
                t.remove(k);
            }
        };
        put("name", Some(&info.name));
        put("via", info.via.as_deref());
        put("profile", info.profile.as_deref());
        put("engine", info.engine.as_deref());
        put("mouse_section", info.mouse_section.as_deref());
        put("script", info.script.as_deref());
        put("runner", info.runner.as_deref());
        put("store", info.store.as_deref());
        put("store_id", info.store_id.as_deref());
        match info.steam {
            Some(id) => {
                t.insert("steam", toml_edit::value(id as i64));
            }
            None => {
                t.remove("steam");
            }
        }
        self.info = info;
    }

    pub fn preset(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// The preset in use, when it's one of the game's.
    fn used(&self) -> Option<&Preset> {
        self.preset.as_deref().and_then(|id| self.preset(id))
    }

    /// The game's settings in use: its preset's, else its own.
    pub fn own(&self) -> &BTreeMap<String, Value> {
        self.used().map_or(&self.values, |p| &p.values)
    }

    /// Sets or removes (None) one of the game's settings in use: in its preset while one is picked.
    pub fn set(&mut self, key: &str, v: Option<Value>) {
        if let Some(id) = self.used().map(|p| p.id.clone()) {
            set_in(&mut self.doc, &["presets", &id, "settings"], key, v.clone());
            if let Some(p) = self.presets.iter_mut().find(|p| p.id == id) {
                match v {
                    Some(v) => p.values.insert(key.into(), v),
                    None => p.values.remove(key),
                };
            }
            return;
        }
        set_in(&mut self.doc, &["settings"], key, v.clone());
        match v {
            Some(v) => self.values.insert(key.into(), v),
            None => self.values.remove(key),
        };
    }

    /// Gives the game `to` (None: the default build) where its own settings or one of its presets
    /// name a Proton build of `from` (one going away). Whether anything changed.
    pub fn move_build(&mut self, from: &[String], to: Option<&str>) -> bool {
        let named = |v: Option<&Value>| matches!(v, Some(Value::Str(b)) if from.contains(b));
        let to = to.filter(|t| !t.is_empty()).map(Value::str);
        let mut changed = false;
        if named(self.values.get("runtime")) {
            set_in(&mut self.doc, &["settings"], "runtime", to.clone());
            match &to {
                Some(v) => self.values.insert("runtime".into(), v.clone()),
                None => self.values.remove("runtime"),
            };
            changed = true;
        }
        for p in &mut self.presets {
            if named(p.values.get("runtime")) {
                set_in(
                    &mut self.doc,
                    &["presets", &p.id, "settings"],
                    "runtime",
                    to.clone(),
                );
                match &to {
                    Some(v) => p.values.insert("runtime".into(), v.clone()),
                    None => p.values.remove("runtime"),
                };
                changed = true;
            }
        }
        changed
    }

    /// Adds or replaces one of the game's presets (its name and settings).
    pub fn put_preset(&mut self, p: Preset) {
        let t = table(&mut self.doc, &["presets", &p.id]);
        t.insert("name", toml_edit::value(p.name.as_str()));
        let mut st = Table::new();
        for (k, v) in &p.values {
            st.insert(k, toml_edit::value(v.to_toml()));
        }
        t.insert("settings", Item::Table(st));
        match self.presets.iter_mut().find(|x| x.id == p.id) {
            Some(slot) => *slot = p,
            None => self.presets.push(p),
        }
    }

    /// Deletes one of the game's presets; the game's own settings apply again if it was in use.
    pub fn remove_preset(&mut self, id: &str) {
        if let Some(t) = self
            .doc
            .get_mut("presets")
            .and_then(Item::as_table_like_mut)
        {
            t.remove(id);
        }
        self.presets.retain(|p| p.id != id);
        if self.preset.as_deref() == Some(id) {
            self.use_preset(None);
        }
    }

    /// Picks the preset in use (None: the game's own settings).
    pub fn use_preset(&mut self, preset: Option<&str>) {
        let t = table(&mut self.doc, &["game"]);
        match preset {
            Some(p) => {
                t.insert("preset", toml_edit::value(p));
            }
            None => {
                t.remove("preset");
            }
        }
        self.preset = preset.map(String::from);
    }

    pub fn dismiss(&mut self, key: &str, v: Option<Value>) {
        set_in(&mut self.doc, &["dismissed"], key, v.clone());
        match v {
            Some(v) => self.dismissed.insert(key.into(), v),
            None => self.dismissed.remove(key),
        };
    }

    /// Hides a line of advice for this game, or takes that back.
    pub fn show_advice(&mut self, id: &str, shown: bool) {
        show_advice(&mut self.doc, &mut self.advice, id, shown);
    }

    /// Adds a comment line above a setting (used by the import to say where a value came from).
    pub fn note(&mut self, key: &str, comment: &str) {
        if let Some(mut k) = self
            .doc
            .get_mut("settings")
            .and_then(Item::as_table_mut)
            .and_then(|t| t.key_mut(key))
        {
            k.leaf_decor_mut().set_prefix(format!("# {comment}\n"));
        }
    }

    pub fn text(&self) -> String {
        self.doc.to_string()
    }

    pub fn save(&self) -> Result<(), String> {
        write_with_backup(&self.path, &self.doc.to_string())
    }
}

/// Every game file, sorted by file name, with the ones that couldn't be read.
pub fn all_games(paths: &Paths) -> (Vec<GameConfig>, Vec<String>) {
    let mut games = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(paths.games()) else {
        return (games, problems);
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    for f in files {
        match GameConfig::load(&f) {
            Ok(g) => games.push(g),
            Err(e) => problems.push(e),
        }
    }
    (games, problems)
}

/// The game file with this Steam id. Two files with the same id: the first by name, and a warning.
pub fn game_for_steam(paths: &Paths, id: u64) -> (Option<GameConfig>, Option<String>) {
    let (games, _) = all_games(paths);
    let mut found = games.into_iter().filter(|g| g.info.steam == Some(id));
    let first = found.next();
    let warning = found.next().map(|other| {
        format!(
            "{} also has Steam id {id}; using {}",
            other.path.display(),
            first.as_ref().map(|g| g.key.as_str()).unwrap_or("")
        )
    });
    (first, warning)
}

/// The settings file of a game outside Steam, by its library store and id.
pub fn game_for_store(paths: &Paths, store: &str, id: &str) -> Option<GameConfig> {
    let (games, _) = all_games(paths);
    games
        .into_iter()
        .find(|g| g.info.store.as_deref() == Some(store) && g.info.store_id.as_deref() == Some(id))
}

fn values_of(item: Option<&Item>) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    if let Some(t) = item.and_then(Item::as_table_like) {
        for (k, v) in t.iter() {
            if let Some(v) = Value::from_toml(v)
                && !replaced(k, &v)
            {
                out.insert(k.to_string(), v);
            }
        }
    }
    out
}

/// `[advice] <id> = false`, in a game's file or settings.toml; shown again, the line goes.
fn show_advice(doc: &mut DocumentMut, hidden: &mut BTreeMap<String, Value>, id: &str, shown: bool) {
    let off = (!shown).then_some(Value::Bool(false));
    set_in(doc, &["advice"], id, off.clone());
    match off {
        Some(v) => hidden.insert(id.into(), v),
        None => hidden.remove(id),
    };
}

/// A value another setting stands for now: the descriptor heap was one of the vkd3d-proton options
/// before it had a switch of its own, on by default.
fn replaced(key: &str, value: &Value) -> bool {
    key == "vkd3d_config" && value.as_str() == "descriptor_heap"
}

/// The table at this path, made if missing.
fn table<'a>(doc: &'a mut DocumentMut, path: &[&str]) -> &'a mut Table {
    let mut t = doc.as_table_mut();
    for (i, part) in path.iter().enumerate() {
        let entry = t.entry(part).or_insert_with(|| {
            let mut n = Table::new();
            n.set_implicit(i + 1 < path.len());
            Item::Table(n)
        });
        if !entry.is_table() {
            // an inline table or a value where a table should be: make it a table
            let mut n = Table::new();
            if let Some(it) = entry.as_inline_table() {
                for (k, v) in it.iter() {
                    n.insert(k, Item::Value(v.clone()));
                }
            }
            *entry = Item::Table(n);
        }
        t = entry.as_table_mut().expect("just made a table");
    }
    t
}

fn set_in(doc: &mut DocumentMut, path: &[&str], key: &str, v: Option<Value>) {
    match v {
        Some(v) => {
            let t = table(doc, path);
            match t.get_mut(key).and_then(Item::as_value_mut) {
                // keep the comment around an existing value
                Some(old) => {
                    let decor = old.decor().clone();
                    *old = v.to_toml();
                    *old.decor_mut() = decor;
                }
                None => {
                    t.insert(key, toml_edit::value(v.to_toml()));
                }
            }
        }
        None => {
            let mut cur = doc.as_table_mut();
            for part in path {
                match cur.get_mut(part).and_then(Item::as_table_mut) {
                    Some(t) => cur = t,
                    None => return,
                }
            }
            cur.remove(key);
        }
    }
}

/// Writes the file through a temporary one, after copying the old one to .backup/.
pub fn write_with_backup(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Ok(old) = std::fs::read_to_string(path) {
        if old == text {
            return Ok(());
        }
        let backups = dir.join(".backup");
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
        if std::fs::create_dir_all(&backups).is_ok() {
            let _ = std::fs::write(
                backups.join(format!("{stem}-{}.toml", crate::clock::now_stamp())),
                old,
            );
            prune_backups(&backups, stem);
        }
    }
    // check it reads back before replacing anything
    text.parse::<DocumentMut>()
        .map_err(|e| format!("not saved, the new file wouldn't read back: {e}"))?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn prune_backups(dir: &Path, stem: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{stem}-");
    let mut mine: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".toml"))
        })
        .collect();
    mine.sort();
    while mine.len() > KEEP_BACKUPS {
        let _ = std::fs::remove_file(mine.remove(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dir: &Path) -> Paths {
        Paths {
            config: dir.join("config"),
            data: dir.join("data"),
            state: dir.join("state"),
            home: dir.to_path_buf(),
        }
    }

    #[test]
    fn game_files_keep_comments_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let text = "# my notes\n[game]\nname = \"NTE\"\nsteam = 4508340\n\n[settings]\n# keep me\nrender_scale = 75\ngamescope = true\n";
        std::fs::create_dir_all(p.games()).unwrap();
        let file = GameConfig::path_for(&p, "nte");
        std::fs::write(&file, text).unwrap();
        let mut g = GameConfig::load(&file).unwrap();
        assert_eq!(g.info.steam, Some(4508340));
        assert_eq!(g.values["render_scale"], Value::Int(75));
        g.set("render_scale", Some(Value::Int(67)));
        g.set("gamescope", None);
        g.put_preset(Preset {
            id: "work".into(),
            name: "Work".into(),
            values: [("render_scale".to_string(), Value::Int(100))].into(),
        });
        g.use_preset(Some("work"));
        // while it's in use, a change goes into the preset; the game's own settings stay
        g.set("gamescope", Some(Value::Bool(true)));
        g.save().unwrap();
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(
            saved.contains("# my notes") && saved.contains("# keep me"),
            "{saved}"
        );
        assert!(saved.contains("render_scale = 67"));
        let again = GameConfig::load(&file).unwrap();
        assert_eq!(again.preset.as_deref(), Some("work"));
        assert_eq!(again.preset("work").unwrap().name, "Work");
        assert_eq!(again.own()["render_scale"], Value::Int(100));
        assert_eq!(again.own()["gamescope"], Value::Bool(true));
        assert!(!again.values.contains_key("gamescope"));
        assert_eq!(
            std::fs::read_dir(p.games().join(".backup"))
                .unwrap()
                .count(),
            1
        );
        let (found, warning) = game_for_steam(&p, 4508340);
        assert_eq!(found.unwrap().key, "nte");
        assert!(warning.is_none());
    }

    #[test]
    fn app_file_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let mut app = AppConfig::load(&p).unwrap();
        assert!(
            !app.auto_profile_updates,
            "profile updates are manual by default"
        );
        app.set_default("mangohud", Some(Value::Bool(true)));
        app.save().unwrap();
        let again = AppConfig::load(&p).unwrap();
        assert_eq!(again.defaults["mangohud"], Value::Bool(true));
    }
}
