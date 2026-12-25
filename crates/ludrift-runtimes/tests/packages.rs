//! A Proton the system's package manager brings, whose listed name changes with each version: the
//! default and games go on with it. One test: the folders are the process's.

use ludrift_core::{Caller, Engine};
use ludrift_runtimes::RuntimesModule;
use ludrift_settings::module::SettingsModule;
use serde_json::{Value, json};
use std::path::Path;

/// A version of a package's build: the folder stays.
fn package(system: &Path, folder: &str, name: &str) {
    let path = system.join(folder);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("proton"), "#!/usr/bin/env python3\n").unwrap();
    let vdf = format!("\"display_name\" \"{name}\"\n");
    std::fs::write(path.join("compatibilitytool.vdf"), vdf).unwrap();
}

#[test]
fn a_packages_build_stays_picked_when_its_updated() {
    let d = tempfile::tempdir().unwrap();
    for what in [
        "CONFIG",
        "DATA",
        "CACHE",
        "STATE",
        "RUNTIME",
        "SYSTEM_TOOLS",
    ] {
        // SAFETY: the only test here, before it starts anything
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    // SAFETY: as above
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let system = d.path().join("SYSTEM_TOOLS");
    let ge = d.path().join("Games/Runtimes/GE-Proton10-29");
    std::fs::create_dir_all(&ge).unwrap();
    std::fs::write(ge.join("proton"), "#!/usr/bin/env python3\n").unwrap();
    let old = "proton-cachyos-11.0-20261204 (steam linux runtime)";
    let new = "proton-cachyos-11.0-20261223 (steam linux runtime)";
    package(&system, "proton-cachyos-slr", old);
    package(
        &system,
        "proton-cachyos",
        "proton-cachyos-11.0-20261204 (native)",
    );

    // named as Ludrift named it before: the default, a game, one of its presets
    let games = d.path().join("CONFIG/games");
    std::fs::create_dir_all(&games).unwrap();
    let prefs = d.path().join("CONFIG/ludrift.toml");
    std::fs::write(&prefs, format!("runtime = \"{old}\"\n")).unwrap();
    let hades = format!(
        "# mine\n[game]\nname = \"Hades\"\nstore = \"epic\"\nstore_id = \"1\"\n\n[settings]\n\
         mangohud = true # the frames\nruntime = \"{old}\"\n\n[presets.fast]\nname = \"Fast\"\n\n\
         [presets.fast.settings]\nruntime = \"{old}\"\n"
    );
    let other = "[game]\nname = \"Celeste\"\n[settings]\nruntime = \"GE-Proton10-29\"\n";
    std::fs::write(games.join("hades.toml"), &hades).unwrap();
    std::fs::write(games.join("celeste.toml"), other).unwrap();

    let engine = Engine::builder()
        .boxed(Box::new(RuntimesModule))
        .boxed(Box::new(SettingsModule))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    let default = || call("runtimes.default", Value::Null).unwrap();
    assert_eq!(default()["runtime"]["name"], old);

    // moved over, and nothing else in the files
    let done = call("runtimes.steady-names", Value::Null).unwrap();
    assert_eq!(done, json!({ "default": true, "games": ["Hades"] }));
    let read = |file: &str| std::fs::read_to_string(games.join(file)).unwrap();
    assert_eq!(read("hades.toml"), hades.replace(old, "proton-cachyos-slr"));
    assert_eq!(read("celeste.toml"), other);
    let kept_as = |name: &str| {
        let text = std::fs::read_to_string(&prefs).unwrap();
        text.lines().any(|l| l == format!("runtime = \"{name}\""))
    };
    assert!(kept_as("proton-cachyos-slr"));
    // once: there's nothing to do any more
    let before = std::fs::metadata(&prefs).unwrap().modified().unwrap();
    let done = call("runtimes.steady-names", Value::Null).unwrap();
    assert_eq!(done, json!({ "default": false, "games": [] }));
    let after = std::fs::metadata(&prefs).unwrap().modified().unwrap();
    assert_eq!(before, after);

    // the package is updated
    package(&system, "proton-cachyos-slr", new);
    let now = default();
    assert_eq!(now["runtime"]["name"], new);
    assert_eq!(
        (&now["gone"], &now["missing"]),
        (&Value::Null, &Value::Null)
    );
    let hades = json!({ "store": "epic", "store_id": "1" });
    let runtime = |page: &Value| {
        let settings = page["settings"].as_array().unwrap();
        let s = settings.iter().find(|s| s["key"] == "runtime").unwrap();
        let choices = s["choices"].as_array().unwrap();
        let label = choices.iter().find(|c| c["value"] == s["value"]);
        (s["value"].clone(), label.map(|c| c["label"].clone()))
    };
    let page = call("settings.view", hades.clone()).unwrap();
    assert_eq!(
        runtime(&page),
        (json!("proton-cachyos-slr"), Some(json!(new)))
    );
    assert_eq!(page["missing_build"], Value::Null);
    let got = call("runtimes.ensure", json!({ "name": "proton-cachyos-slr" })).unwrap();
    assert_eq!(
        (&got["name"], &got["fetched"]),
        (&json!(new), &json!(false))
    );
    assert_eq!(
        call("runtimes.named", json!({ "name": new })).unwrap(),
        json!({ "id": "proton-cachyos-slr", "name": new, "here": true, "latest": false })
    );

    // picked by any of its names, it's kept by its folder's; one whose folder is called as a source
    // apart from that source's latest
    let native = "proton-cachyos-11.0-20261204 (native)";
    for (named, kept) in [
        (new, "proton-cachyos-slr"),
        (native, "proton-cachyos (system)"),
        ("proton-cachyos (system)", "proton-cachyos (system)"),
        ("proton-cachyos", "proton-cachyos"),
    ] {
        call("runtimes.set-default", json!({ "name": named })).unwrap();
        assert!(kept_as(kept), "{kept}");
        assert_eq!(default()["chosen"], kept);
        let mut set = hades.clone();
        set["values"] = json!({ "runtime": named });
        let page = call("settings.set", set).unwrap();
        assert_eq!(runtime(&page).0, kept);
    }
    // the source's latest isn't the package's build: there's none here, and nothing was downloaded
    assert_eq!(default()["missing"], "proton-cachyos");
    assert_eq!(default()["gone"], Value::Null);
    call(
        "runtimes.set-default",
        json!({ "name": "proton-cachyos (system)" }),
    )
    .unwrap();
    let got = call(
        "runtimes.ensure",
        json!({ "name": "proton-cachyos (system)" }),
    );
    assert_eq!(got.unwrap()["name"], native);

    // the package is removed: it's told, with what stands in
    std::fs::remove_dir_all(system.join("proton-cachyos")).unwrap();
    let now = default();
    assert_eq!(now["gone"], "proton-cachyos (system)");
    assert_eq!(now["missing"], Value::Null);
    assert_eq!(now["runtime"]["id"], "GE-Proton10-29");
}
