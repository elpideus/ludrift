//! The settings engine as a Ludrift module: its actions, for the window, the terminal and AI.
//!
//! The rest of this crate is GSet's engine, moved in; this file is the only place that knows about
//! Ludrift's module system.

use crate::Paths;
use crate::config;
use crate::value::Value;
use ludrift_core::{ActionError, Module, ModuleInfo, NoInput, Registrar, Safety, action};
use ludrift_steam::LinuxVersion;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The per-game settings module.
pub struct SettingsModule;

#[derive(Serialize)]
struct GameSummary {
    /// the game file's name, without .toml: how commands refer to it
    key: String,
    name: String,
    steam: Option<u64>,
    via: Option<String>,
    runner: Option<String>,
    script: Option<String>,
    file: PathBuf,
}

/// A setting games have, as a search looks for it.
#[derive(Serialize)]
struct SettingName {
    key: String,
    label: String,
    /// what people also call it
    words: &'static str,
    /// the tab that holds it
    group: String,
}

#[derive(Serialize)]
struct GameList {
    games: Vec<GameSummary>,
    /// game files that couldn't be read
    problems: Vec<String>,
}

#[derive(Serialize)]
struct Where {
    /// your settings: settings.toml and games/
    config: PathBuf,
    /// downloaded community profiles
    data: PathBuf,
    /// the launch log
    state: PathBuf,
    games: PathBuf,
    launch_log: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
struct GameRef {
    /// The game: its key (as `settings games` shows it) or its name.
    game: String,
}

#[derive(Serialize)]
struct GameValues {
    key: String,
    name: String,
    file: PathBuf,
    /// the values set for this game (not the defaults it inherits): its preset's, while one is
    /// picked
    values: BTreeMap<String, Value>,
    /// the preset picked
    preset: Option<String>,
    /// the game's presets, by id: their names
    presets: BTreeMap<String, String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetInput {
    /// The game's settings file: its key or its name.
    game: Option<String>,
    /// Or a Steam app id (the game gets its settings file now if it has none).
    steam_id: Option<u64>,
    /// The game's name, for its new settings file.
    name: Option<String>,
    /// Or, for a game Ludrift starts itself: its library store (epic, gog, twintail, custom)…
    store: Option<String>,
    /// …and its id there.
    store_id: Option<String>,
    /// The game's folder (its engine, for a new settings file).
    dir: Option<String>,
    /// The settings to change, by key (see `settings view`): a switch, a number or text; null
    /// removes the game's own value.
    values: BTreeMap<String, Option<serde_json::Value>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UndoInput {
    /// The game's settings file: its key or its name.
    game: Option<String>,
    /// Or a Steam app id.
    steam_id: Option<u64>,
    /// Or, for a game Ludrift starts itself: its library store (epic, gog, twintail, custom)…
    store: Option<String>,
    /// …and its id there.
    store_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileRef {
    /// The profile's id (as `profiles list` shows it).
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OnInput {
    on: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ExportInput {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The file to write the profile to (it's replaced if it's there).
    file: String,
}

#[derive(Deserialize, JsonSchema)]
struct PickInput {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The preset's id (`settings view` lists the game's), or null: the game's own settings.
    preset: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct AdviceInput {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The advice's id, as `settings view` gives it.
    advice: String,
    /// Shows it again. Left out: it's hidden.
    #[serde(default)]
    shown: bool,
    /// Hides it for every game, not only this one.
    #[serde(default)]
    everywhere: bool,
}

#[derive(Deserialize, JsonSchema)]
struct NewPresetInput {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The preset's name ("Battery", "Streaming").
    preset_name: String,
}

#[derive(Deserialize, JsonSchema)]
struct PresetRef {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The preset's id (`settings view` lists the game's).
    preset: String,
}

#[derive(Deserialize, JsonSchema)]
struct RenameInput {
    #[serde(flatten)]
    which: crate::page::Which,
    /// The preset's id (`settings view` lists the game's).
    preset: String,
    /// Its new name.
    preset_name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangesInput {
    /// Only this game's changes (its name).
    game: Option<String>,
    /// How many (default 30).
    limit: Option<usize>,
}

/// Who asked, for the change log.
/// A build's name for matching: lower case letters and digits ("Proton - Experimental" and
/// "Proton Experimental" are one build).
fn build_key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Where a build goes in the list: Experimental, Hotfix, numbered Protons newest first, other
/// builds by name, Steam's runtimes last.
fn build_order(label: &str) -> (u8, i64, String) {
    let lower = label.to_lowercase();
    if lower.starts_with("proton") && lower.contains("experimental") {
        return (0, 0, lower);
    }
    if lower.starts_with("proton") && lower.contains("hotfix") {
        return (1, 0, lower);
    }
    if lower.starts_with("steam linux runtime") || lower.starts_with("legacy steam runtime") {
        return (4, 0, lower);
    }
    // "Proton 9.0-4" → 9000, "Proton 3.16-9" → 3016
    if let Some(v) = lower.strip_prefix("proton ") {
        let v = v.split(['-', ' ']).next().unwrap_or("");
        let mut parts = v.split('.');
        if let Some(Ok(major)) = parts.next().map(str::parse::<i64>) {
            let minor: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
            return (2, -(major * 1000 + minor), lower);
        }
    }
    (3, 0, lower)
}

/// What the Linux version is called among the choices of "Proton / Wine".
const NATIVE_LINUX: &str = "Native Linux";

/// The help of "Proton / Wine" for a game that also has a Linux version.
const TWO_VERSIONS: &str = "This game has a Linux version: Native Linux starts it, without Proton.\n\
     Pick a Proton build for the Windows version, when the Linux one won't start, runs worse or is behind.\n\
     Steam downloads the version you pick before the next start. Each may keep saves of its own.";

/// A source's newest Proton as a choice of "Proton / Wine": the game follows the source.
#[derive(Clone, Debug, PartialEq)]
struct Latest {
    /// What the setting holds: the source's id.
    id: String,
    /// The source's name.
    name: String,
    /// It's on this PC; else it's fetched before the game starts.
    here: bool,
}

impl Latest {
    /// Valve's own Protons, that Steam fetches and updates.
    const VALVE: &str = "valve";

    fn valve(here: bool) -> Latest {
        Latest {
            id: Latest::VALVE.into(),
            name: "Valve's Proton".into(),
            here,
        }
    }

    fn label(&self) -> String {
        format!("{} · Latest", self.name)
    }

    /// The ones there are, as `runtimes.latest` lists them.
    fn all(cx: &ludrift_core::Context) -> Vec<Latest> {
        let list = cx
            .call("runtimes.latest", serde_json::Value::Null)
            .unwrap_or_default();
        list.as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["kind"] == "proton")
            .filter_map(|l| {
                Some(Latest {
                    id: l["id"].as_str()?.into(),
                    name: l["name"].as_str()?.into(),
                    here: l["build"].is_string(),
                })
            })
            .collect()
    }
}

/// A game was set to a build: when that's a source's latest, the source's builds are kept up to date
/// from now on, or it would never move. Left as it is when that can't be.
fn follow_latest(cx: &ludrift_core::Context, build: &str) {
    if Latest::all(cx)
        .iter()
        .any(|l| l.id == build && l.id != Latest::VALVE)
    {
        let _ = cx.call(
            "runtimes.keep-new",
            serde_json::json!({ "source": build, "on": true }),
        );
    }
}

/// What a game's settings keep of the build picked for it: the build's id, when it's here by the
/// name given (a system package's listed name changes with each version).
fn kept_as(cx: &ludrift_core::Context, build: &str) -> Option<String> {
    let build = ludrift_steam::build_named(build)?;
    let named = cx.call("runtimes.named", serde_json::json!({ "name": build }));
    let named = named.ok().filter(|n| n["latest"] != true)?;
    named["id"].as_str().map(str::to_string)
}

/// Fills the choices of a page that depend on the PC: its graphics cards ([`with_cards`]), and
/// "Proton / Wine": each source's latest ([`Latest`]), the Proton builds Ludrift offers, and for a
/// Steam game also Steam's own tools it doesn't have (every Valve Proton, which Steam fetches when
/// first used), each build once. Neither Steam nor umu starts a game with plain Wine: Wine builds are
/// left out. "Default" first. Then what depends on the screen, and the advice that holds.
fn with_choices(
    cx: &ludrift_core::Context,
    which: &crate::page::Which,
    page: crate::page::Page,
) -> crate::page::Page {
    let mut page = with_cards(cx, page);
    use crate::schema::Choice;
    let steam = which.steam_id.is_some() || which.store.as_deref() == Some("steam");
    // (value, label)
    let mut builds: Vec<(String, String)> = Vec::new();
    // every build here, Wine's too (one a game names isn't missing)
    let mut here: Vec<String> = Vec::new();
    let list = cx.call("runtimes.list", serde_json::Value::Null).ok();
    if let Some(list) = &list {
        for r in list.as_array().into_iter().flatten() {
            let Some(name) = r["name"].as_str() else {
                continue;
            };
            let id = r["id"].as_str().unwrap_or(name);
            here.extend([id, name].map(str::to_string));
            if r["kind"] == "wine" {
                continue;
            }
            builds.push((id.to_string(), name.to_string()));
        }
    }
    let mut latest = Latest::all(cx);
    if steam {
        let tools = ludrift_steam::compat_tools(&crate::ludrift_steam_root());
        if ludrift_steam::newest_valve_proton(&tools).is_some()
            && !latest.iter().any(|l| l.id == Latest::VALVE)
        {
            latest.push(Latest::valve(true));
        }
        let picked = page.settings.iter().find(|i| i.def.key == "runtime");
        let picked = picked.map_or("", |i| i.value.as_str());
        // Steam's Linux runtimes only start a Linux version
        let of_use = |tool: &str| {
            page.linux.is_some() || !ludrift_steam::is_linux_tool(tool) || tool == picked
        };
        for (tool, shown) in tools.into_iter().filter(|(tool, _)| of_use(tool)) {
            let known = builds.iter().any(|(_, label)| {
                let k = build_key(label);
                k == build_key(&shown) || k == build_key(&tool)
            });
            if !known {
                builds.push((tool, shown));
            }
        }
    }
    builds.sort_by_key(|b| build_order(&b.1));
    let mut choices = Vec::new();
    // what starts by itself, then the other of the two
    match page.linux {
        Some(LinuxVersion::Default) => {
            choices.push(Choice::new("", NATIVE_LINUX));
            choices.push(Choice::new(ludrift_steam::PROTON, "Default Proton"));
        }
        Some(LinuxVersion::Offered) => {
            choices.push(Choice::new("", "Default"));
            choices.push(Choice::new(ludrift_steam::NATIVE, NATIVE_LINUX));
        }
        None => choices.push(Choice::new("", "Default")),
    }
    choices.extend(
        latest
            .iter()
            .map(|l| Choice::new(Value::str(&l.id), l.label())),
    );
    choices.extend(
        builds
            .iter()
            .map(|(value, label)| Choice::new(Value::str(value), label.clone())),
    );
    for item in &mut page.settings {
        if item.def.key == "runtime" {
            item.def.choices = choices.clone();
            if page.linux.is_some() {
                item.def.help = TWO_VERSIONS.into();
            }
            match (item.value.as_str(), page.linux) {
                // the Linux version starts by itself, and is asked for by name
                (ludrift_steam::NATIVE, Some(LinuxVersion::Default)) => item
                    .def
                    .choices
                    .insert(1, Choice::new(ludrift_steam::NATIVE, NATIVE_LINUX)),
                // here the default Proton is the default, or the only way
                (ludrift_steam::PROTON, None | Some(LinuxVersion::Offered))
                | (ludrift_steam::NATIVE, None) => item.value = Value::str(""),
                _ => {}
            }
            // the default build and the Linux version aren't builds to look for
            if ludrift_steam::build_named(item.value.as_str()).is_none() {
                continue;
            }
            // one the game names that isn't here (a preset's): listed too, and fetched before the
            // game starts
            let mut name = item.value.as_str().to_string();
            // (named by what it's shown as, which changes for a system package's; not one that is a
            // build's own name, or a source's Latest, though another build is shown as that)
            let stands = latest.iter().any(|l| l.id == name) || builds.iter().any(|b| b.0 == name);
            if let Some((id, _)) = builds.iter().find(|b| !stands && b.1 == name) {
                name.clone_from(id);
                item.value = Value::str(id);
            }
            if let Some(l) = latest.iter().find(|l| l.id == name) {
                page.missing_build = (!l.here).then_some(name);
                continue;
            }
            let is_here = here.contains(&name)
                || choices
                    .iter()
                    .any(|c| c.value.as_str() == name || build_key(&c.label) == build_key(&name));
            if !is_here {
                let label = match name.as_str() {
                    Latest::VALVE => Latest::valve(false).label(),
                    _ => name.clone(),
                };
                item.def.choices.push(Choice::new(Value::str(&name), label));
                page.missing_build = Some(name);
            }
        }
    }
    let around = around(cx, which, &page, &list.unwrap_or_default());
    crate::advice::fit(&mut page, &around.screens);
    crate::advice::fill(&mut page, &around);
    page.screens = around.screens;
    page
}

/// What the advice needs to know of this PC, for a game's page.
fn around(
    cx: &ludrift_core::Context,
    which: &crate::page::Which,
    page: &crate::page::Page,
    builds: &serde_json::Value,
) -> crate::advice::Around {
    let paths = Paths::new();
    let host = crate::plan::Host::detect(&paths);
    let on_path = |name: &str| {
        std::env::var_os("PATH")
            .is_some_and(|dirs| std::env::split_paths(&dirs).any(|d| d.join(name).is_file()))
    };
    // (a program given by its path is looked for there)
    let there = |name: &str| match name {
        "gamescope-clipboard" => host.clipboard_helper.is_some(),
        path if path.contains('/') => paths.expand(path).is_file(),
        name => on_path(name),
    };
    let in_front = match page.about.values.get("run_before") {
        Some(v) => crate::advice::first_program(v.as_str()),
        None => None,
    };
    let programs = [
        "gamescope",
        "mangohud",
        "obs-gamecapture",
        "gamescope-clipboard",
    ];
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| paths.home.join(".config"), PathBuf::from);
    crate::advice::Around {
        screens: crate::screen::look(),
        cards: host.cards.clone(),
        missing: programs
            .map(String::from)
            .into_iter()
            .chain(in_front)
            .filter(|p| !there(p))
            .collect(),
        mouse: crate::mouse::reach(crate::mouse::DRIVER.as_ref()),
        mangohud_cap: std::fs::read_to_string(config.join("MangoHud/MangoHud.conf"))
            .ok()
            .and_then(|conf| crate::advice::mangohud_cap(&conf)),
        gamemode: ludrift_core::prefs::Prefs::load().while_playing.gamemode
            && on_path("gamemoderun"),
        build: build_of(cx, which, page, builds),
    }
}

/// The Proton build a game runs with: the one picked for it, else the one its store asks for or the
/// default. None: it isn't known (Steam picks for its games when Ludrift has no default), or it isn't
/// here.
fn build_of(
    cx: &ludrift_core::Context,
    which: &crate::page::Which,
    page: &crate::page::Page,
    builds: &serde_json::Value,
) -> Option<crate::advice::Build> {
    use crate::advice::Build;
    if page.about.native {
        return None;
    }
    let value = |key: &str| {
        let v = page.about.values.get(key).map(Value::to_string);
        v.filter(|v| !v.is_empty())
    };
    // a game with a runner of its own names a folder
    if let Some(folder) = value("proton") {
        let folder = Paths::new().expand(&folder);
        return Build::read(&folder.file_name()?.to_string_lossy(), &folder);
    }
    let of_store = || {
        let (store, id) = (which.store.as_deref()?, which.store_id.as_deref()?);
        cx.engine().store(store)?.runtime(id)
    };
    let default = || {
        // (Steam starts its games with a build of its own then)
        which.store.as_deref().filter(|s| *s != "steam")?;
        let default = cx.call("runtimes.default", serde_json::Value::Null).ok()?;
        default["runtime"]["name"].as_str().map(str::to_string)
    };
    let picked = value("runtime").filter(|v| ludrift_steam::build_named(v).is_some());
    let name = picked
        .or_else(of_store)
        .or_else(|| ludrift_core::prefs::Prefs::load().runtime)
        .or_else(default)?;
    let wanted = build_key(&name);
    let build = builds.as_array()?.iter().find(|b| {
        ["id", "name", "release"]
            .iter()
            .any(|k| b[*k].as_str().is_some_and(|n| build_key(n) == wanted))
    })?;
    Build::read(
        build["name"].as_str()?,
        std::path::Path::new(build["path"].as_str()?),
    )
}

/// Fills the "Graphics card" choices of a page: the cards in this PC by name, "Default" first. A
/// card chosen earlier that isn't there any more is listed too, so it can be told from the others.
fn with_cards(cx: &ludrift_core::Context, mut page: crate::page::Page) -> crate::page::Page {
    use crate::schema::Choice;
    let info = cx.call("system.info", serde_json::Value::Null).ok();
    let names: Vec<(String, String)> = info
        .iter()
        .flat_map(|i| i["gpus"].as_array().into_iter().flatten())
        .filter_map(|g| {
            let device = g["device_id"].as_str()?.trim_start_matches("0x");
            let vendor = g["vendor"].as_str()?;
            let name = match g["name"].as_str() {
                // "GeForce RTX 3060" says whose it is; "UHD Graphics 770" doesn't
                Some(n) if vendor == "NVIDIA" || n.contains(vendor) => n.to_string(),
                Some(n) => format!("{vendor} {n}"),
                None => format!("{vendor} card"),
            };
            Some((device.to_lowercase(), name))
        })
        .collect();
    let mut choices = vec![Choice::new("", "Default").about("The game and the system choose")];
    for card in crate::facts::cards(std::path::Path::new("/")) {
        let device = card.split(':').nth(1).unwrap_or_default();
        let label = names
            .iter()
            .find(|(d, _)| d == device)
            .map_or_else(|| card.clone(), |(_, n)| n.clone());
        choices.push(Choice::new(Value::str(&card), label));
    }
    for item in &mut page.settings {
        if item.def.key == "gpu" {
            item.def.choices = choices.clone();
            if let Some(gone) = item
                .own
                .as_ref()
                .filter(|own| !choices.iter().any(|c| c.value.same(own)))
            {
                item.def
                    .choices
                    .push(Choice::new(gone.clone(), "A card that isn't in this PC"));
            }
        }
    }
    page
}

/// A game's settings page after a change, as `settings view` gives it.
fn game_page(
    cx: &ludrift_core::Context,
    paths: &Paths,
    which: &crate::page::Which,
) -> Result<crate::page::Page, ActionError> {
    let page = crate::page::view(paths, which).map_err(ActionError::Failed)?;
    Ok(with_choices(cx, which, page))
}

/// The builds games name, each with those games (by name, once each).
fn builds_named(games: &[config::GameConfig]) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut named: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for g in games {
        let own = g.values.get("runtime");
        let presets = g.presets.iter().filter_map(|p| p.values.get("runtime"));
        for build in own.into_iter().chain(presets) {
            let Some(build) = ludrift_steam::build_named(build.as_str()) else {
                continue;
            };
            let names = named.entry(build.to_string()).or_default();
            if !names.contains(&g.info.name) {
                names.push(g.info.name.clone());
            }
        }
    }
    named
}

/// Everything in the settings that needs a build on this PC: what games name ([`builds_named`]), and
/// also what they'd take from a preset their profile offers, your defaults for every game, and the
/// builds their variables, commands and scripts point to. An error: some of it can't be read, so
/// nobody can say what's needed.
fn builds_needed(paths: &Paths) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
    let (folder, file) = (paths.games(), paths.app_file());
    let read = [
        (&folder, std::fs::read_dir(&folder).err()),
        (&file, std::fs::metadata(&file).err()),
    ];
    for (path, failed) in read {
        // (on a drive that isn't mounted now, they may name any build)
        if let Some(e) = failed.filter(|_| !ludrift_core::files::absent(path)) {
            return Err(format!("{}: {e}", path.display()));
        }
    }
    let (games, problems) = config::all_games(paths);
    if let Some(problem) = problems.into_iter().next() {
        return Err(problem);
    }
    let app = config::AppConfig::load(paths)?;
    let profiles = crate::profile::Profiles::load(&crate::profile::dirs(paths));
    let mut needed = builds_named(&games);
    let mut need = |build: &str, game: &str| {
        let Some(build) = ludrift_steam::build_named(build) else {
            return;
        };
        let names = needed.entry(build.to_string()).or_default();
        if !names.iter().any(|n| n == game) {
            names.push(game.to_string());
        }
    };
    let told = |e: std::io::Error| e.to_string();
    for g in &games {
        let name = g.info.name.as_str();
        let offered = g
            .preset
            .as_ref()
            .and_then(|id| crate::page::profile_for(&profiles, g)?.presets.get(id));
        if let Some(build) = offered.and_then(|p| p.values.get("runtime")) {
            need(build.as_str(), name);
        }
        let presets = g.presets.iter().map(|p| &p.values);
        let all = presets.chain([&g.values]).chain(offered.map(|p| &p.values));
        for text in all.flat_map(|v| v.values()).map(Value::as_str) {
            for build in ludrift_core::text::builds_in_command(text).map_err(told)? {
                need(&build, name);
            }
        }
        if let Some(script) = &g.info.script {
            let script = paths.expand(script);
            for build in ludrift_core::text::builds_in_program(&script).map_err(told)? {
                need(&build, name);
            }
        }
    }
    const EVERY_GAME: &str = "Every game";
    for (key, value) in &app.defaults {
        if key == "runtime" {
            need(value.as_str(), EVERY_GAME);
        }
        for build in ludrift_core::text::builds_in_command(value.as_str()).map_err(told)? {
            need(&build, EVERY_GAME);
        }
    }
    Ok(needed)
}

/// Gives the games naming one of `from` the build `to` (None: the default), and saves them. Gives
/// their names.
fn move_build(
    games: Vec<config::GameConfig>,
    from: &[String],
    to: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut moved = Vec::new();
    for mut g in games {
        if g.move_build(from, to) {
            g.save()?;
            moved.push(g.info.name.clone());
        }
    }
    Ok(moved)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BuildsInput {
    /// Also the builds games' variables, commands and scripts point to, and an error when some
    /// settings can't be read: to know that nothing needs a build.
    #[serde(default)]
    whole: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MoveBuildInput {
    /// The build's names, as games may name it (its listed name, its folder's name).
    from: Vec<String>,
    /// The build they get instead; left out or empty: the default build.
    to: Option<String>,
}

fn caller(cx: &ludrift_core::Context) -> &'static str {
    match cx.caller {
        ludrift_core::Caller::Window => "window",
        ludrift_core::Caller::Terminal => "terminal",
        ludrift_core::Caller::Ai => "ai",
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ResetInput {
    /// The game's settings file: its key or its name.
    game: Option<String>,
    /// Or a Steam app id.
    steam_id: Option<u64>,
    /// Or, for a game Ludrift starts itself: its library store (epic, gog, twintail, custom)…
    store: Option<String>,
    /// …and its id there.
    store_id: Option<String>,
    /// The settings to put back; empty puts back all of the game's own values.
    #[serde(default)]
    keys: Vec<String>,
}

impl Module for SettingsModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "settings",
            name: "Game settings",
            summary: "Per-game launch settings: Gamescope, MangoHud, Proton options and more (GSet's engine).",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "settings.builds",
            "Lists the Proton and Wine builds games name (their own settings and their presets), each with those games.",
            Safety::Reads,
            |_, i: BuildsInput| {
                let paths = Paths::new();
                if i.whole {
                    return builds_needed(&paths).map_err(ActionError::Failed);
                }
                let (games, _) = config::all_games(&paths);
                Ok(builds_named(&games))
            },
        ));
        r.action(action(
            "settings.move-build",
            "Gives the games that name a Proton build (in their own settings or their presets) another one, or the default build: before the build is removed.",
            Safety::Changes,
            |_, i: MoveBuildInput| {
                let paths = Paths::new();
                let (games, _) = config::all_games(&paths);
                move_build(games, &i.from, i.to.as_deref()).map_err(ActionError::Failed)
            },
        ));
        r.action(action(
            "settings.games",
            "Lists the games that have settings, with how each one starts.",
            Safety::Reads,
            |_, _: NoInput| {
                let (games, problems) = config::all_games(&Paths::new());
                Ok(GameList {
                    games: games
                        .into_iter()
                        .map(|g| GameSummary {
                            key: g.key,
                            name: g.info.name,
                            steam: g.info.steam,
                            via: g.info.via,
                            runner: g.info.runner,
                            script: g.info.script,
                            file: g.path,
                        })
                        .collect(),
                    problems,
                })
            },
        ));
        r.action(action(
            "settings.names",
            "Lists the settings every game has: each one's name, what people also call it, and its group.",
            Safety::Reads,
            |_, _: NoInput| {
                let names = crate::schema::builtin().into_iter().map(|s| SettingName {
                    key: s.key,
                    label: s.label,
                    words: s.words,
                    group: s.group,
                });
                Ok(names.collect::<Vec<_>>())
            },
        ));
        r.action(action(
            "settings.show",
            "Shows the values set for one game (only its own, not the defaults it inherits).",
            Safety::Reads,
            |_, input: GameRef| {
                let (games, _) = config::all_games(&Paths::new());
                let wanted = input.game.to_lowercase();
                let game = games
                    .into_iter()
                    .find(|g| {
                        g.key.to_lowercase() == wanted || g.info.name.to_lowercase() == wanted
                    })
                    .ok_or_else(|| {
                        ActionError::failed(format!(
                            "no game called “{}” has settings (see: ludrift settings games)",
                            input.game
                        ))
                    })?;
                Ok(GameValues {
                    values: game.own().clone(),
                    presets: game
                        .presets
                        .iter()
                        .map(|p| (p.id.clone(), p.name.clone()))
                        .collect(),
                    key: game.key,
                    name: game.info.name,
                    file: game.path,
                    preset: game.preset,
                })
            },
        ));
        r.action(action(
            "settings.view",
            "Shows a game's settings page: every setting with its value, where the value comes from, whether it applies, the community profile's suggestions, and advice that fits this PC.",
            Safety::Reads,
            |cx, which: crate::page::Which| {
                let page = crate::page::view(&Paths::new(), &which).map_err(ActionError::Failed)?;
                Ok(with_choices(cx, &which, page))
            },
        ));
        r.action(action(
            "settings.set",
            "Changes some of a game's settings (null removes the game's own value, so it follows the defaults).",
            Safety::Changes,
            |cx, mut i: SetInput| {
                let which = crate::page::Which {
                    game: i.game,
                    steam_id: i.steam_id,
                    name: i.name,
                    store: i.store,
                    store_id: i.store_id,
                    dir: i.dir,
                };
                let paths = Paths::new();
                if let Some(Some(build)) = i.values.get_mut("runtime")
                    && let Some(id) = build.as_str().and_then(|b| kept_as(cx, b))
                {
                    *build = id.into();
                }
                if let Some(Some(build)) = i.values.get("runtime")
                    && *build == ludrift_steam::NATIVE
                {
                    let page = crate::page::view(&paths, &which).map_err(ActionError::Failed)?;
                    if page.linux.is_none() {
                        let what = format!("{} has no Linux version.", page.name);
                        return Err(ActionError::failed(what));
                    }
                }
                let page = crate::page::set(&paths, &which, &i.values).map_err(ActionError::Failed)?;
                if let Some(Some(build)) = i.values.get("runtime") {
                    follow_latest(cx, build.as_str().unwrap_or_default());
                }
                let page = with_choices(cx, &which, page);
                let keys: Vec<String> = i.values.keys().cloned().collect();
                crate::page::log_change(&paths, caller(cx), "set", &page.name, &keys);
                Ok(page)
            },
        ));
        r.action(action(
            "settings.reset",
            "Puts some (or all) of a game's settings back to the defaults.",
            Safety::Changes,
            |cx, i: ResetInput| {
                let which = crate::page::Which {
                    game: i.game,
                    steam_id: i.steam_id,
                    name: None,
                    store: i.store,
                    store_id: i.store_id,
                    dir: None,
                };
                let paths = Paths::new();
                let page =
                    crate::page::reset(&paths, &which, &i.keys).map_err(ActionError::Failed)?;
                crate::page::log_change(&paths, caller(cx), "reset", &page.name, &i.keys);
                Ok(with_choices(cx, &which, page))
            },
        ));
        r.action(action(
            "settings.key",
            "Gives a game's settings file, making it the first time (as a first launch does). Ludrift uses it to start games with their settings.",
            Safety::Reads,
            |_, w: crate::page::Which| {
                crate::page::key(&Paths::new(), &w)
                    .map(|key| serde_json::json!({ "key": key }))
                    .map_err(ActionError::Failed)
            },
        ));
        r.action(action(
            "settings.undo",
            "Puts a game's settings back as they were before its last change (again: one further back).",
            Safety::Changes,
            |cx, i: UndoInput| {
                let which = crate::page::Which {
                    game: i.game,
                    steam_id: i.steam_id,
                    name: None,
                    store: i.store,
                    store_id: i.store_id,
                    dir: None,
                };
                let paths = Paths::new();
                let page = crate::page::undo(&paths, &which).map_err(ActionError::Failed)?;
                crate::page::log_change(&paths, caller(cx), "undo", &page.name, &[]);
                Ok(with_choices(cx, &which, page))
            },
        ));
        r.action(action(
            "settings.advice",
            "Hides a line of advice on a game's settings page, for this game or every one, or shows it again.",
            Safety::Changes,
            |cx, i: AdviceInput| {
                let page = crate::page::show_advice(
                    &Paths::new(),
                    &i.which,
                    &i.advice,
                    i.shown,
                    i.everywhere,
                )
                .map_err(ActionError::Failed)?;
                Ok(with_choices(cx, &i.which, page))
            },
        ));
        r.action(action(
            "settings.changes",
            "Lists the latest settings changes, newest first: when, by whom (window, terminal, ai), what.",
            Safety::Reads,
            |_, i: ChangesInput| {
                Ok(crate::page::changes(&Paths::new(), i.game.as_deref(), i.limit.unwrap_or(30)))
            },
        ));
        r.action(action(
            "presets.pick",
            "Picks the preset a game uses: one of its own, or one its community profile offers (copied into the game's presets); null: the game's own settings.",
            Safety::Changes,
            |cx, i: PickInput| {
                let paths = Paths::new();
                crate::presets::pick(&paths, &i.which, i.preset.as_deref())
                    .map_err(ActionError::Failed)?;
                let page = game_page(cx, &paths, &i.which)?;
                let build = page.settings.iter().find(|s| s.def.key == "runtime");
                if let Some(build) = build.filter(|_| i.preset.is_some()) {
                    follow_latest(cx, build.value.as_str());
                }
                Ok(page)
            },
        ));
        r.action(action(
            "presets.save",
            "Makes a preset of a game's settings in use (all of them: its Proton, variables and arguments too), and the game picks it. A preset belongs to that game only.",
            Safety::Changes,
            |cx, i: NewPresetInput| {
                let paths = Paths::new();
                let id = crate::presets::save_from(&paths, &i.which, &i.preset_name)
                    .map_err(ActionError::Failed)?;
                let page = game_page(cx, &paths, &i.which)?;
                crate::page::log_change(&paths, caller(cx), "preset", &page.name, &[id]);
                Ok(page)
            },
        ));
        r.action(action(
            "presets.rename",
            "Renames one of a game's presets.",
            Safety::Changes,
            |cx, i: RenameInput| {
                let paths = Paths::new();
                crate::presets::rename(&paths, &i.which, &i.preset, &i.preset_name)
                    .map_err(ActionError::Failed)?;
                game_page(cx, &paths, &i.which)
            },
        ));
        r.action(action(
            "presets.delete",
            "Deletes one of a game's presets: the game's own settings apply again if it was picked.",
            Safety::Changes,
            |cx, i: PresetRef| {
                let paths = Paths::new();
                crate::presets::delete(&paths, &i.which, &i.preset).map_err(ActionError::Failed)?;
                game_page(cx, &paths, &i.which)
            },
        ));
        r.action(action(
            "profiles.update",
            "Downloads the community's game profiles (signed; never while a game starts): new ones go in, newer versions wait for you unless updates are automatic.",
            Safety::Changes,
            |_, _: NoInput| crate::community::update(&Paths::new()).map_err(ActionError::Failed),
        ));
        r.action(action(
            "profiles.list",
            "Lists the game profiles Ludrift knows, the updates waiting for you with what each changes, and when the community's were last downloaded.",
            Safety::Reads,
            |_, _: NoInput| crate::community::list(&Paths::new()).map_err(ActionError::Failed),
        ));
        r.action(action(
            "profiles.take",
            "Takes a profile update that waits (it changes what the game's page shows and suggests, never your values).",
            Safety::Changes,
            |_, i: ProfileRef| {
                crate::community::take(&Paths::new(), &i.id).map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "taken": i.id }))
            },
        ));
        r.action(action(
            "profiles.undo",
            "Puts back the profile an update replaced (within a week); the update waits again.",
            Safety::Changes,
            |_, i: ProfileRef| {
                crate::community::undo(&Paths::new(), &i.id).map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "undone": i.id }))
            },
        ));
        r.action(action(
            "profiles.automatic",
            "Turns automatic profile updates on or off (off: newer versions wait for you to take them).",
            Safety::Changes,
            |_, i: OnInput| {
                let paths = Paths::new();
                let mut app = config::AppConfig::load(&paths).map_err(ActionError::Failed)?;
                app.set_option("auto_profile_updates", Value::Bool(i.on));
                app.save().map_err(ActionError::Failed)?;
                Ok(serde_json::json!({ "automatic": i.on }))
            },
        ));
        r.action(action(
            "profiles.export",
            "Writes a profile made from one game's settings (see profiles draft) to a file.",
            Safety::Changes,
            |_, i: ExportInput| {
                let paths = Paths::new();
                let game =
                    crate::community::game_of(&paths, &i.which).map_err(ActionError::Failed)?;
                let d = crate::community::draft(&paths, &game).map_err(ActionError::Failed)?;
                let file = paths.expand(&i.file);
                std::fs::write(&file, &d.text)
                    .map_err(|e| ActionError::failed(format!("{}: {e}", file.display())))?;
                Ok(serde_json::json!({ "file": file, "id": d.id }))
            },
        ));
        r.action(action(
            "profiles.draft",
            "Makes a game profile from one game's settings, to share: its text, its file in the community repository, and the page that submits it.",
            Safety::Reads,
            |_, which: crate::page::Which| {
                let paths = Paths::new();
                let game = crate::community::game_of(&paths, &which).map_err(ActionError::Failed)?;
                crate::community::draft(&paths, &game).map_err(ActionError::Failed)
            },
        ));
        r.action(action(
            "settings.paths",
            "Shows where the settings, the community profiles and the launch log are kept.",
            Safety::Reads,
            |_, _: NoInput| {
                let p = Paths::new();
                Ok(Where {
                    games: p.games(),
                    launch_log: p.log_file(),
                    config: p.config,
                    data: p.data,
                    state: p.state,
                })
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_builds_games_name_come_with_the_games() {
        let d = tempfile::tempdir().unwrap();
        let paths = crate::paths::Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let games = d.path().join("c/games");
        std::fs::create_dir_all(&games).unwrap();
        std::fs::write(
            games.join("a.toml"),
            "[game]\nname = \"A\"\n[settings]\nruntime = \"GE-Proton10-25\"\n\
             [presets.x]\nname = \"X\"\n[presets.x.settings]\nruntime = \"dwproton-11.0-19\"\n",
        )
        .unwrap();
        std::fs::write(
            games.join("b.toml"),
            "[game]\nname = \"B\"\n[settings]\nruntime = \"GE-Proton10-25\"\n",
        )
        .unwrap();
        std::fs::write(games.join("c.toml"), "[game]\nname = \"C\"\n").unwrap();
        let named = super::builds_named(&crate::config::all_games(&paths).0);
        let mut ge = named["GE-Proton10-25"].clone();
        ge.sort();
        assert_eq!(ge, ["A", "B"]);
        assert_eq!(named["dwproton-11.0-19"], ["A"]);
        assert_eq!(named.len(), 2);
        // GE-Proton10-25 goes: A and B get another build; then the dwproton one goes, to the default
        let from = ["GE-Proton10-25".to_string()];
        let moved = super::move_build(
            crate::config::all_games(&paths).0,
            &from,
            Some("GE-Proton10-30"),
        )
        .unwrap();
        assert_eq!(moved, ["A", "B"]);
        let from = ["dwproton-11.0-19".to_string()];
        let moved = super::move_build(crate::config::all_games(&paths).0, &from, None).unwrap();
        assert_eq!(moved, ["A"]);
        let named = super::builds_named(&crate::config::all_games(&paths).0);
        assert_eq!(named.keys().collect::<Vec<_>>(), ["GE-Proton10-30"]);
        let a = std::fs::read_to_string(games.join("a.toml")).unwrap();
        assert!(
            a.contains("[presets.x.settings]") && !a.contains("dwproton"),
            "{a}"
        );
    }

    #[test]
    fn everything_that_needs_a_build_is_told_or_nothing() {
        let d = tempfile::tempdir().unwrap();
        let paths = crate::paths::Paths {
            config: d.path().join("c"),
            data: d.path().join("d"),
            state: d.path().join("s"),
            home: d.path().into(),
        };
        let needed = || super::builds_needed(&paths);
        // no game has settings yet
        assert!(needed().unwrap().is_empty());
        let write = |file: &str, text: &str| {
            let file = d.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        write(
            "c/games/a.toml",
            "[game]\nname = \"A\"\n[settings]\nruntime = \"GE-Proton10-25\"\n\
             [presets.x]\nname = \"X\"\n[presets.x.settings]\n\
             env = \"DXVK_HUD=1 PROTONPATH=/g/Runtimes/GE-Proton9-1\"\n",
        );
        // a script of the user's starts it, and a preset its profile offers is picked
        write(
            "c/games/b.toml",
            "[game]\nname = \"B\"\nscript = \"~/start.sh\"\nprofile = \"b\"\npreset = \"fix\"\n",
        );
        write(
            "start.sh",
            "#!/bin/sh\nexec \"$HOME/Games/Runtimes/GE-Proton9-2/proton\" run b.exe\n",
        );
        write(
            "d/profiles/b.toml",
            "schema = 1\nid = \"b\"\nversion = 1\nname = \"B\"\n\
             [presets.fix]\nname = \"Runs\"\n[presets.fix.values]\nruntime = \"GE-Proton9-3\"\n",
        );
        write(
            "c/settings.toml",
            "[defaults]\nruntime = \"GE-Proton9-4\"\n",
        );
        let told = needed().unwrap();
        let told: Vec<(&str, &str)> = told
            .iter()
            .map(|(build, games)| (build.as_str(), games[0].as_str()))
            .collect();
        assert_eq!(
            told,
            [
                ("GE-Proton10-25", "A"),
                ("GE-Proton9-1", "A"),
                ("GE-Proton9-2", "B"),
                ("GE-Proton9-3", "B"),
                ("GE-Proton9-4", "Every game"),
            ]
        );
        // one game's settings can't be read: it may name any build
        write("c/games/c.toml", "[game\nname = ");
        assert!(needed().is_err());
        std::fs::remove_dir_all(d.path().join("c/games")).unwrap();
        assert!(needed().is_ok());
        write("c/games", "not a folder");
        assert!(needed().is_err());
        std::fs::remove_file(d.path().join("c/games")).unwrap();
        // on a drive that isn't mounted: the games' settings, then the defaults
        for file in ["games", "settings.toml"] {
            let (at, drive) = (d.path().join("c").join(file), d.path().join("drive"));
            let _ = std::fs::remove_file(&at);
            std::os::unix::fs::symlink(drive.join(file), &at).unwrap();
            assert!(needed().is_err(), "{file}");
            std::fs::remove_file(&at).unwrap();
            assert!(needed().is_ok(), "{file}");
        }
    }

    #[test]
    fn a_preset_pick_reads_with_its_game() {
        let i: super::PickInput = serde_json::from_value(
            serde_json::json!({ "steam_id": 892970, "preset": "steam-deck" }),
        )
        .unwrap();
        assert_eq!(i.which.steam_id, Some(892970));
        assert_eq!(i.preset.as_deref(), Some("steam-deck"));
        let i: super::PickInput =
            serde_json::from_value(serde_json::json!({ "game": "valheim", "preset": null }))
                .unwrap();
        assert_eq!(i.preset, None);
    }

    #[test]
    fn proton_builds_match_and_order() {
        assert_eq!(
            super::build_key("Proton - Experimental"),
            super::build_key("Proton Experimental")
        );
        let mut labels = vec![
            "System Wine",
            "Proton 3.16-9",
            "Steam Linux Runtime 3.0",
            "Proton 11.0-3",
            "Proton Hotfix",
            "GE-Proton11-18",
            "Proton - Experimental",
            "Proton 9.0-4",
        ];
        labels.sort_by_key(|l| super::build_order(l));
        assert_eq!(
            labels,
            [
                "Proton - Experimental",
                "Proton Hotfix",
                "Proton 11.0-3",
                "Proton 9.0-4",
                "Proton 3.16-9",
                "GE-Proton11-18",
                "System Wine",
                "Steam Linux Runtime 3.0"
            ]
        );
    }
}
