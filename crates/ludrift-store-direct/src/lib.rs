//! Games Ludrift downloads straight from their makers, without an account or the makers' launchers:
//! HoYoverse's, for now ([`kept::GAMES`]). Ludrift installs, updates and repairs them ([`kept`]), shows
//! them in the Store, and starts them through umu with what each one needs ([`needs`]) and its own
//! per-game settings.
//!
//! What each version is made of, and what a game needs on Linux, comes from the manifests the
//! TwintailTeam publishes ([`newest`]). Their launcher isn't used: what an older Ludrift installed with
//! its own copy of it is taken over once ([`taken`]).
//!
//! In the library the store's id is still `twintail`: games, settings and playtime are kept by it.

use ludrift_core::{
    GameDetails, LaunchCommand, Leftover, Module, ModuleInfo, Progress, Question, Registrar, Store,
    StoreGame, StoreItem, Voice,
};
use ludrift_sophon::web::Internet;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub mod kept;
pub mod needs;
pub mod newest;
pub mod taken;
use kept::Desk;
use needs::Needs;
use newest::Source;

/// The store's id in the library.
const ID: &str = "twintail";

/// "GenshinImpact (Global)" → "Genshin Impact"; other regions stay ("Genshin Impact (China)").
pub fn nice_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in raw.trim().chars() {
        if c.is_uppercase() && prev.is_some_and(|p| p.is_lowercase()) {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out.trim_end_matches(" (Global)").trim().to_string()
}

pub struct DirectStore;

impl Store for DirectStore {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Direct"
    }

    fn games(&self) -> Result<Vec<StoreGame>, String> {
        with_desk(|d| {
            taken::take(&taken::list(), d)?;
            Ok(d.games(&newest::of))
        })
    }

    fn has_pages(&self) -> bool {
        false
    }

    /// Who makes one of the games there are to install: the rest is looked up by its name.
    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        let game = kept::GAMES.iter().find(|(game, ..)| *game == id);
        Ok(game.map(|(_, name, maker)| GameDetails {
            title: Some(name.to_string()),
            developers: vec![maker.to_string()],
            ..Default::default()
        }))
    }

    fn offers(&self) -> Vec<StoreItem> {
        let hero = |source: &Source| newest::known(source).hero.filter(|p| !p.is_empty());
        kept::offers(ID, &hero)
    }

    fn take(&self, game: &str) -> Result<String, String> {
        with_desk(|d| d.add(game))
    }

    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        if !kept::is_id(id) {
            return Err(format!("“{id}” isn't the id of a game"));
        }
        let (i, manifest) = with_desk(|d| d.install_of(id)).ok_or("It isn't in the library.")?;
        start(&i, &manifest, newest::of(&i.source))
    }

    fn runtime(&self, id: &str) -> Option<String> {
        needs_of(id)?.build()
    }

    fn runtime_known(&self, id: &str) -> bool {
        with_desk(|d| d.install_of(id)).is_none_or(|(_, manifest)| !manifest.is_null())
    }

    fn setup_key(&self, id: &str, prepared: bool) -> Option<String> {
        let needs = needs_of(id)?;
        let components = needs.components(prepared);
        (!components.is_empty()).then(|| format!("components: {}", components.join(" ")))
    }

    /// Its Windows components, with umu's winetricks: one at a time, as umu leaves all of them out
    /// when one is there already.
    fn setup(&self, id: &str, prepared: bool) -> Result<Vec<LaunchCommand>, String> {
        let needs = needs_of(id).unwrap_or_default();
        Ok(needs
            .components(prepared)
            .into_iter()
            .map(|c| LaunchCommand::new("winetricks").arg(c))
            .collect())
    }

    fn cares_for(&self, id: &str) -> bool {
        with_desk(|d| d.keeps(id))
    }

    fn install(
        &self,
        id: &str,
        library: &Path,
        progress: &Progress,
        _ask: &dyn Fn(&Question) -> bool,
    ) -> Result<(), String> {
        with_desk(|d| d.install(id, library, progress))
    }

    fn update(&self, id: &str, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.update(id, progress))
    }

    fn repair(&self, id: &str, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.repair(id, progress))
    }

    fn move_to(&self, id: &str, library: &Path, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.move_to(id, library, progress))
    }

    fn uninstall(&self, id: &str) -> Result<(), String> {
        with_desk(|d| d.uninstall(id))
    }

    fn leftover(&self, id: &str) -> Option<Leftover> {
        with_desk(|d| d.leftover(id))
    }

    fn discard(&self, id: &str) -> Result<(), String> {
        with_desk(|d| d.discard(id))
    }

    fn voices(&self, id: &str) -> Result<Vec<Voice>, String> {
        with_desk(|d| d.voices(id))
    }

    fn choose_voices(&self, id: &str, voices: &[String]) -> Result<(), String> {
        with_desk(|d| d.choose_voices(id, voices))
    }

    fn ahead(&self, id: &str) -> Result<Option<(String, bool)>, String> {
        match self.cares_for(id) {
            true => with_desk(|d| d.ahead(id)),
            false => Ok(None),
        }
    }

    fn prepare(&self, id: &str, progress: &Progress) -> Result<(), String> {
        with_desk(|d| d.prepare(id, progress))
    }
}

/// Does something with the games, where they really are.
fn with_desk<T>(f: impl FnOnce(&Desk) -> T) -> T {
    static WEB: LazyLock<Internet> = LazyLock::new(Internet::default);
    f(&Desk {
        records: &ludrift_core::dirs::data().join(ID),
        libraries: &ludrift_core::prefs::Prefs::load().library_folders(),
        web: &*WEB,
        manifest: &newest::manifest,
    })
}

/// A game as it starts.
#[derive(Clone, Debug, Default)]
pub struct Install {
    /// Empty: it isn't installed.
    pub version: String,
    pub directory: PathBuf,
    /// The Windows folder it had with Twintail. Empty: none.
    pub prefix: String,
    /// The DirectX or Vulkan picked for it, as arguments.
    pub graphics: String,
    /// Where its manifest comes from.
    pub source: Source,
}

/// "7.2.10" is newer than "7.2.9".
fn newer(a: &str, than: &str) -> bool {
    let parts = |s: &str| -> Vec<u64> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter_map(|x| x.parse().ok())
            .collect()
    };
    parts(a) > parts(than)
}

/// A manifest without its versions: what it tells about the game itself.
fn about(manifest: &Value) -> Value {
    let mut about = manifest.clone();
    if let Some(all) = about.as_object_mut() {
        all.retain(|k, _| matches!(k.as_str(), "biz" | "latest_version" | "paths" | "extra"));
    }
    if let Some(extra) = about["extra"].as_object_mut() {
        extra.remove("preload");
    }
    about
}

/// The newest version a manifest names.
fn latest_of(manifest: &serde_json::Value) -> Option<String> {
    manifest["latest_version"].as_str().map(str::to_string)
}

/// Whether there's a prefix in a folder Twintail named (it only made it at its first start).
fn is_prefix(folder: &str) -> bool {
    let folder = Path::new(folder);
    folder.is_absolute()
        && ["drive_c", "pfx/drive_c"]
            .iter()
            .any(|c| folder.join(c).is_dir())
}

/// What a game needs, as its manifest says.
fn needs_of(id: &str) -> Option<Needs> {
    let (_, manifest) = with_desk(|d| d.install_of(id))?;
    Some(Needs::of(&manifest)).filter(|n| n.missing.is_none())
}

/// The command that starts a game, or why it can't start. `manifest` is the one of its version;
/// `newest`: the newest version known.
fn start(i: &Install, manifest: &Value, newest: Option<String>) -> Result<LaunchCommand, String> {
    if i.version.is_empty() {
        return Err("It isn't installed.".into());
    }
    // an update that replaced files one by one and was stopped has to be finished first
    if kept::unfinished(&i.directory, &i.version).is_some() {
        return Err("Its update stopped halfway. Update it again to finish.".into());
    }
    if let Some(v) = newest.filter(|n| kept::is_ours(&i.source) && newer(n, &i.version)) {
        return Err(format!(
            "Version {v} is out, and it only plays the newest one. Update it first."
        ));
    }
    if manifest.is_null() {
        return Err("What it needs to start can't be read from GitHub.".into());
    }
    let needs = Needs::of(manifest);
    if let Some(why) = needs.missing {
        return Err(format!("Ludrift can't start it yet: {why}."));
    }
    let exe = manifest["paths"]["exe_filename"]
        .as_str()
        .ok_or("Its manifest names no program.")?;
    let program = i.directory.join(exe);
    if !program.is_file() {
        return Err(format!("{} isn't there.", program.display()));
    }
    let mut cmd = LaunchCommand::new(&program);
    cmd.working_dir = Some(i.directory.clone());
    cmd.is_game_process = true;
    // the prefix from Twintail, when it made one (the game's sign-in is there), else Ludrift's
    if is_prefix(&i.prefix) {
        cmd.env.insert("WINEPREFIX".into(), i.prefix.clone());
    }
    needs.add_to(&mut cmd, &i.graphics);
    // through Proton's steam.exe: umu's own starter is the default, and from it Genshin wants its
    // Windows driver and closes (driverError.log: "Error [4,643,0]")
    cmd.env.insert("UMU_USE_STEAM".into(), "1".into());
    Ok(cmd)
}

/// The store of games from their makers.
pub struct DirectModule;

impl Module for DirectModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "direct",
            name: "Direct downloads",
            summary: "Games downloaded straight from their makers, without their launchers: Genshin Impact, Honkai, Zenless Zone Zero, Petit Planet.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.store(DirectStore);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_like_names() {
        assert_eq!(nice_name("GenshinImpact (Global)"), "Genshin Impact");
        assert_eq!(nice_name("HonkaiImpact 3rd (Global)"), "Honkai Impact 3rd");
        assert_eq!(
            nice_name("ZenlessZoneZero (China)"),
            "Zenless Zone Zero (China)"
        );
    }

    #[test]
    fn a_game_starts_as_its_manifest_says() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("gi");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("GenshinImpact.exe"), "").unwrap();
        let prefix = d.path().join("prefixes/gi");
        std::fs::create_dir_all(prefix.join("pfx/drive_c")).unwrap();
        let i = Install {
            version: "7.2.0".into(),
            directory: game.clone(),
            prefix: prefix.display().to_string(),
            source: kept::source("hk4e_global"),
            ..Default::default()
        };
        let manifest = |jadeite: bool| {
            serde_json::json!({ "paths": { "exe_filename": "GenshinImpact.exe" },
                "extra": { "switches": { "jadeite": jadeite } } })
        };
        let cmd = start(&i, &manifest(false), None).unwrap();
        assert_eq!(cmd.program, game.join("GenshinImpact.exe"));
        assert_eq!(cmd.env["WINEPREFIX"], i.prefix);
        assert_eq!(cmd.env["UMU_USE_STEAM"], "1", "started from steam.exe");
        assert_eq!((cmd.env.len(), cmd.wrapper.len()), (2, 0));
        // a prefix that was never made: Ludrift's own
        let fresh = Install {
            prefix: d.path().join("prefixes/new").display().to_string(),
            ..i.clone()
        };
        let cmd = start(&fresh, &manifest(false), None).unwrap();
        assert!(!cmd.env.contains_key("WINEPREFIX"));

        // it only plays the newest version; what's older or the same changes nothing
        let at = |i: &Install, newest: &str| start(i, &manifest(false), Some(newest.into()));
        assert!(at(&i, "7.2.0").is_ok() && at(&i, "7.1.0").is_ok());
        assert!(at(&i, "7.3.0").unwrap_err().starts_with("Version 7.3.0"));
        // one Ludrift can't update isn't kept from starting
        let other = Install {
            source: kept::source("wuwa_global"),
            ..i.clone()
        };
        assert!(at(&other, "7.3.0").is_ok());

        let e = start(&i, &manifest(true), None).unwrap_err();
        assert_eq!(e, "Ludrift can't start it yet: it needs a patch.");
        start(&i, &Value::Null, None).unwrap_err();
        let gone = Install {
            directory: d.path().join("gone"),
            ..i
        };
        assert!(
            start(&gone, &manifest(false), None)
                .unwrap_err()
                .ends_with("isn't there.")
        );
        assert!(DirectStore.launch("a;b").is_err());
        assert!(newer("7.2.10", "7.2.9") && !newer("7.2.0", "7.2.0"));
    }

    #[test]
    fn every_game_there_is_to_install_has_a_name_and_a_maker() {
        for (game, name, maker) in kept::GAMES {
            let d = DirectStore.details(game).unwrap().unwrap();
            assert_eq!(
                (d.title.as_deref(), &*d.developers),
                (Some(name), &[maker.to_string()][..])
            );
            assert!(kept::is_ours(&kept::source(game)));
        }
        assert_eq!(DirectStore.details("01a1-ff").unwrap(), None);
        let picture = |s: &Source| (s.file == "hyg_global.json").then(|| "https://x/p".to_string());
        let offers = kept::offers(ID, &picture);
        assert_eq!(offers.len(), kept::GAMES.len());
        let direct = offers[0].direct.as_ref().unwrap();
        assert_eq!(
            (&*direct.game, &*direct.maker),
            ("twintail:hk4e_global", "HoYoverse")
        );
        assert_eq!((&offers[0].hero, offers[0].free), (&None, true));
        assert_eq!(offers[4].hero.as_deref(), Some("https://x/p"));
    }
}
