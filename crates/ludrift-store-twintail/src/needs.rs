//! What a game's manifest says it needs to run on Linux (`extra.compat_overrides`), and how Ludrift
//! gives it when it starts the game itself, as Twintail would.

use ludrift_core::LaunchCommand;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The source of Proton builds with a workaround for Star Rail's signature check: its Wine makes
/// `StarRail.exe` pass it, with nothing put in the game's folder. Twintail puts a library there.
const SIGNATURES: &str = "dw-proton";

/// Wuthering Waves on Steam: Proton builds know its fixes by this number.
const WUTHERING_WAVES: &str = "umu-3513350";

/// What a game needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Why only Twintail can start it, when that's so.
    pub twintail: Option<&'static str>,
    /// The runner its manifest insists on, by Twintail's name for it.
    runner: Option<String>,
    /// Its signature check has to be passed for it.
    signatures: bool,
    /// Variables it starts with.
    env: BTreeMap<&'static str, String>,
    /// Its manifest lets the player choose DirectX or Vulkan.
    graphics: bool,
    /// Windows components, by winetricks' names.
    components: Vec<String>,
}

impl Needs {
    pub fn of(manifest: &Value) -> Needs {
        let compat = &manifest["extra"]["compat_overrides"];
        let switches = &manifest["extra"]["switches"];
        let on = |v: &Value| v.as_bool() == Some(true);
        // only plain words: they go into a command and a list with commas
        let words = |v: &Value| -> Vec<String> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|w| !w.is_empty() && !w.starts_with('-'))
                .filter(|w| w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .map(str::to_string)
                .collect()
        };
        let biz = manifest["biz"].as_str().unwrap_or_default();
        let is = |game: &str| biz.split('_').next() == Some(game);

        let twintail = if on(&switches["jadeite"]) {
            Some("it needs Twintail's patch")
        } else if is("endfield") {
            Some("it has to be started by its launcher")
        } else {
            None
        };
        let linux = &compat["override_runner"]["linux"];
        let runner = linux["runner_version"]
            .as_str()
            .filter(|v| on(&linux["enabled"]) && !v.is_empty())
            .map(str::to_string);

        let mut env = BTreeMap::new();
        let switched = words(&compat["proton_compat_config"]);
        if !switched.is_empty() {
            env.insert("STEAM_COMPAT_CONFIG", switched.join(","));
        }
        if is("wuwa") {
            env.insert("GAMEID", WUTHERING_WAVES.to_string());
        }
        if is("wuwa") || is("pgr") {
            // Kuro's sign-in helper, which doesn't work in Wine: without it, the game asks itself
            env.insert("WINEDLLOVERRIDES", "KRSDKExternal.exe=d".to_string());
        }
        Needs {
            twintail,
            runner,
            signatures: on(&compat["stub_wintrust"]) || on(&compat["block_first_req"]),
            env,
            graphics: on(&switches["graphics_api"]),
            components: words(&compat["winetricks_verbs"]),
        }
    }

    /// Adds what it starts with. `graphics`: the DirectX or Vulkan picked in Twintail, as arguments.
    pub fn add_to(&self, cmd: &mut LaunchCommand, graphics: &str) {
        for (k, v) in &self.env {
            cmd.env.insert((*k).to_string(), v.clone());
        }
        if self.graphics {
            cmd.args
                .extend(graphics.split_whitespace().map(str::to_string));
        }
    }

    /// The Proton build it asks for, as [`ludrift_core::Store::runtime`] gives it. `runners` is the
    /// folder of Twintail's lists of builds.
    pub fn build(&self, runners: &Path) -> Option<String> {
        self.runner
            .as_deref()
            .and_then(|r| match runners.is_dir() {
                true => release_of(runners, r),
                false => twintails_own(r),
            })
            .or_else(|| self.signatures.then(|| SIGNATURES.to_string()))
    }

    /// The components to install once. A prefix Ludrift `prepared` has Visual C++.
    pub fn components(&self, prepared: bool) -> Vec<&str> {
        self.components
            .iter()
            .map(String::as_str)
            .filter(|c| !(prepared && c.starts_with("vcrun")))
            .collect()
    }
}

/// One of Twintail's own builds, by its name: its lists aren't there without Twintail.
fn twintails_own(runner: &str) -> Option<String> {
    let version = runner.strip_suffix("-proton-twintail")?;
    Some(format!("twintail-{version}-slr"))
}

/// The release a runner of Twintail's is (`10.0-20260420-proton-twintail` is
/// `twintail-10.0-20260420-slr`): its list says where it's downloaded.
fn release_of(runners: &Path, runner: &str) -> Option<String> {
    std::fs::read_dir(runners)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .find_map(|p| {
            let list: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
            let url = list["versions"]
                .as_array()?
                .iter()
                .find(|v| v["version"].as_str() == Some(runner))?["url"]
                .as_str()?;
            let (_, rest) = url.split_once("/releases/download/")?;
            rest.split_once('/').map(|(tag, _)| tag.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(biz: &str, compat: Value, switches: Value) -> Value {
        json!({ "biz": biz, "extra": { "compat_overrides": compat, "switches": switches } })
    }

    #[test]
    fn a_game_starts_with_what_its_manifest_asks_for() {
        let waves = Needs::of(&manifest(
            "wuwa_global",
            json!({ "proton_compat_config": ["noopwr", "noxalia"],
                "winetricks_verbs": ["vcrun2022", "corefonts", "d3dcompiler_47"] }),
            json!({ "graphics_api": true }),
        ));
        let mut cmd = LaunchCommand::new("/g/Client-Win64-Shipping.exe");
        waves.add_to(&mut cmd, "-dx12 -krqlv=hd");
        assert_eq!(cmd.args, ["-dx12", "-krqlv=hd"]);
        assert_eq!(cmd.env["STEAM_COMPAT_CONFIG"], "noopwr,noxalia");
        assert_eq!(cmd.env["GAMEID"], "umu-3513350");
        assert_eq!(cmd.env["WINEDLLOVERRIDES"], "KRSDKExternal.exe=d");
        // Visual C++ is in a prefix Ludrift prepared
        assert_eq!(waves.components(true), ["corefonts", "d3dcompiler_47"]);
        assert_eq!(waves.components(false).len(), 3);

        // a game that doesn't let its graphics be picked gets no argument for them
        let genshin = Needs::of(&manifest(
            "hk4e_global",
            json!({ "proton_compat_config": ["noxalia"], "winetricks_verbs": [] }),
            json!({ "graphics_api": false }),
        ));
        let mut cmd = LaunchCommand::new("/g/GenshinImpact.exe");
        genshin.add_to(&mut cmd, "-dx12");
        assert!(cmd.args.is_empty());
        assert_eq!(cmd.env.len(), 1);
        assert_eq!(genshin.twintail, None);
        assert!(genshin.components(false).is_empty());
    }

    #[test]
    fn only_twintail_starts_what_needs_its_programs() {
        let of = |biz, switches| Needs::of(&manifest(biz, json!({}), switches)).twintail;
        assert!(of("bh3_global", json!({ "jadeite": true })).is_some());
        assert!(of("endfield_global", json!({})).is_some());
        assert!(of("bh3_global", json!({ "jadeite": false })).is_none());
        // a manifest without any of it
        assert_eq!(Needs::of(&json!({})), Needs::default());
    }

    #[test]
    fn a_game_gets_the_proton_build_it_asks_for() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("broken.json"), "{").unwrap();
        std::fs::write(
            d.path().join("proton_twintail.json"),
            json!({ "versions": [
                { "version": "11.0-1-proton-twintail", "url": "https://github.com/T/p/releases/download/twintail-11.0-1-slr/p.tar.xz" },
                { "version": "10.0-20260420-proton-twintail", "url": "https://github.com/T/p/releases/download/twintail-10.0-20260420-slr/p.tar.xz" },
            ] })
            .to_string(),
        )
        .unwrap();
        let build = |compat| Needs::of(&manifest("x_global", compat, json!({}))).build(d.path());
        let runner = |enabled: bool, name: &str| json!({ "override_runner": { "linux": { "enabled": enabled, "runner_version": name } } });
        assert_eq!(
            build(runner(true, "10.0-20260420-proton-twintail")).as_deref(),
            Some("twintail-10.0-20260420-slr")
        );
        assert_eq!(build(runner(false, "10.0-20260420-proton-twintail")), None);
        // one the lists don't have: Ludrift's default
        assert_eq!(build(runner(true, "9.0-1-proton-twintail")), None);
        // without Twintail there are no lists: its own builds are known by their names
        let honkai = json!({ "override_runner": { "linux": { "enabled": true, "runner_version": "10.0-20260420-proton-twintail" } } });
        assert_eq!(
            Needs::of(&manifest("bh3_global", honkai, json!({})))
                .build(&d.path().join("none"))
                .as_deref(),
            Some("twintail-10.0-20260420-slr")
        );
        // Star Rail's signature check
        assert_eq!(
            build(json!({ "stub_wintrust": true, "block_first_req": true })).as_deref(),
            Some("dw-proton")
        );
        assert_eq!(build(json!({ "stub_wintrust": false })), None);
    }

    #[test]
    fn only_plain_words_are_taken_from_a_manifest() {
        let odd = Needs::of(&manifest(
            "x_global",
            json!({ "proton_compat_config": ["noxalia", "a,b", "cmdlineappend:x", 3],
                "winetricks_verbs": ["corefonts", "--force", "a b", ""] }),
            json!({}),
        ));
        assert_eq!(odd.env["STEAM_COMPAT_CONFIG"], "noxalia");
        assert_eq!(odd.components(false), ["corefonts"]);
    }
}
