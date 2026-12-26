//! A Steam game with a Linux version: what "Proton / Wine" offers, and the settings that reach it.
//! One test: the folders are the process's. Steam's files are stand-ins.

use ludrift_core::{Caller, Engine, Module, ModuleInfo, Registrar, Safety, action};
use ludrift_settings::module::SettingsModule;
use serde_json::{Value, json};
use std::path::Path;

struct Builds;

impl Module for Builds {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "builds",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.action(action("runtimes.list", "", Safety::Reads, |_, _: Value| {
            Ok(json!([{ "name": "GE-Proton10-29", "kind": "proton" }]))
        }));
        r.action(action(
            "runtimes.latest",
            "",
            Safety::Reads,
            |_, _: Value| Ok(json!([])),
        ));
    }
}

fn text(k: &str, v: &str) -> Vec<u8> {
    [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat()
}

fn map(k: &str, inside: &[Vec<u8>]) -> Vec<u8> {
    [&[0u8][..], k.as_bytes(), &[0], &inside.concat(), &[8]].concat()
}

/// Steam's app cache in the older one-file format.
fn app_cache(root: &Path, apps: &[(u32, Vec<Vec<u8>>)]) {
    let mut out = [0x0756_4428u32.to_le_bytes(), 1u32.to_le_bytes()].concat();
    for (id, inside) in apps {
        let tree = [map("appinfo", inside), vec![8]].concat();
        out.extend(id.to_le_bytes());
        out.extend((60 + tree.len() as u32).to_le_bytes());
        out.extend([0u8; 60]);
        out.extend(tree);
    }
    out.extend(0u32.to_le_bytes());
    std::fs::create_dir_all(root.join("appcache")).unwrap();
    std::fs::write(root.join("appcache/appinfo.vdf"), out).unwrap();
}

#[test]
fn a_game_with_a_linux_version_offers_both() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        // SAFETY: the only test here, before it starts anything
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    // no builds of this system's own
    // SAFETY: as above
    unsafe { std::env::set_var("LUDRIFT_SYSTEM_TOOLS_DIR", d.path().join("system")) };
    let games = d.path().join("Games");
    std::fs::create_dir_all(d.path().join("CONFIG")).unwrap();
    std::fs::write(
        d.path().join("CONFIG/ludrift.toml"),
        format!("folder = \"{}\"\n", games.display()),
    )
    .unwrap();
    let root = games.join("Launchers/Steam/home/.local/share/Steam");
    let depot = |id: &str, on: &str| map(id, &[map("config", &[text("oslist", on)])]);
    let game = |systems: &str| {
        vec![
            map("common", &[text("name", "G"), text("oslist", systems)]),
            map("depots", &[depot("11", "windows"), depot("13", "linux")]),
        ]
    };
    let tool = |id: &str, shown: &str| map(id, &[text("display_name", shown)]);
    let tools = [
        tool("proton_11", "Proton 11.0-3"),
        tool("steamlinuxruntime_sniper", "Steam Linux Runtime 3.0"),
    ];
    let picks = [map("30", &[text("tool", "proton-stable")])];
    let play = [map("compat_tools", &tools), map("app_mappings", &picks)];
    let play = vec![
        map("common", &[text("name", "Steam Play")]),
        map("extended", &play),
    ];
    app_cache(
        &root,
        &[
            (20, game("windows,linux")),
            (30, game("windows,linux")),
            (40, game("windows")),
            (891390, play),
        ],
    );
    // the Linux version of the first is here
    std::fs::create_dir_all(root.join("steamapps/common/G")).unwrap();
    std::fs::write(
        root.join("steamapps/appmanifest_20.acf"),
        "\"AppState\" { \"appid\" \"20\" \"name\" \"G\" \"StateFlags\" \"4\" \"installdir\" \"G\" \
         \"InstalledDepots\" { \"13\" { \"manifest\" \"1\" } } }",
    )
    .unwrap();
    let engine = Engine::builder()
        .boxed(Box::new(SettingsModule))
        .boxed(Box::new(Builds))
        .build()
        .unwrap();
    let view = |app: u64| {
        let page = engine.call(Caller::Window, "settings.view", json!({ "steam_id": app }));
        page.unwrap()
    };
    let set = |app: u64, build: &str| {
        let input = json!({ "steam_id": app, "name": "G", "values": { "runtime": build } });
        engine.call(Caller::Window, "settings.set", input)
    };
    let find = |page: &Value, key: &str| -> Value {
        let all = page["settings"].as_array().unwrap();
        all.iter().find(|s| s["key"] == key).unwrap().clone()
    };
    let labels = |page: &Value| -> Vec<String> {
        let runtime = find(page, "runtime");
        let choices = runtime["choices"].as_array().unwrap();
        let of = |c: &Value| c["label"].as_str().unwrap().to_string();
        choices.iter().map(of).collect()
    };
    let applies = |page: &Value, key: &str| find(page, key)["applies"] == true;

    // it starts its Linux version: what only Proton does isn't there
    let page = view(20);
    assert_eq!(page["native"], true);
    let both = [
        "Native Linux",
        "Default Proton",
        "Valve's Proton · Latest",
        "Proton 11.0-3",
        "GE-Proton10-29",
        "Steam Linux Runtime 3.0",
    ];
    assert_eq!(labels(&page), both);
    let help = find(&page, "runtime")["help"].to_string();
    assert!(help.contains("has a Linux version"), "{help}");
    for key in ["low_latency", "descriptor_heap", "vkd3d_config"] {
        assert!(!applies(&page, key), "{key}");
    }
    for key in ["runtime", "mangohud", "gamescope", "frame_cap", "env"] {
        assert!(applies(&page, key), "{key}");
    }
    assert_eq!(find(&page, "runtime")["advice"], Value::Null);

    // Proton picked: the Windows version, which isn't the one here
    for build in ["proton", "GE-Proton10-29"] {
        let page = set(20, build).unwrap();
        assert_eq!(
            (&page["native"], labels(&page)),
            (&json!(false), both.map(String::from).to_vec())
        );
        assert_eq!(page["missing_build"], Value::Null, "{build}");
        assert!(applies(&page, "low_latency"));
        let advice = find(&page, "runtime")["advice"]["text"].to_string();
        assert!(advice.contains("downloads the Windows one"), "{advice}");
    }
    // only a build is something games need
    let named = engine.call(Caller::Window, "settings.builds", json!({ "whole": true }));
    assert_eq!(named.unwrap(), json!({ "GE-Proton10-29": ["G"] }));
    // asked for by name
    let page = set(20, "native").unwrap();
    assert_eq!(page["native"], true);
    assert_eq!(find(&page, "runtime")["value"], "native");
    assert_eq!(page["missing_build"], Value::Null);
    let named = labels(&page);
    assert_eq!(named.iter().filter(|l| *l == "Native Linux").count(), 2);

    // one Valve starts through Proton
    let page = view(30);
    assert_eq!(page["native"], false);
    assert_eq!(labels(&page)[..2], ["Default", "Native Linux"]);
    assert_eq!(set(30, "native").unwrap()["native"], true);

    // no Linux version: no runtime for one either
    let page = view(40);
    assert_eq!(page["native"], false);
    let windows = [
        "Default",
        "Valve's Proton · Latest",
        "Proton 11.0-3",
        "GE-Proton10-29",
    ];
    assert_eq!(labels(&page), windows);
    let no = set(40, "native").unwrap_err().to_string();
    assert!(no.contains("no Linux version"), "{no}");
    // the default Proton is what it has already
    assert_eq!(find(&set(40, "proton").unwrap(), "runtime")["value"], "");
}
