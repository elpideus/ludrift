//! A game set to a source's latest Proton: the choices there are, and the source kept up to date.
//! One test: the folders are the process's. The builds are stand-ins.

use ludrift_core::{Caller, Engine, Module, ModuleInfo, Registrar, Safety, action};
use ludrift_settings::module::SettingsModule;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The builds here, writing down which sources are to be kept up to date.
struct Builds(Arc<Mutex<Vec<Value>>>);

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
            // two are the system's packages, shown by the names of others
            Ok(json!([
                { "name": "GE-Proton10-29", "kind": "proton" },
                { "name": "GE-Proton10-29", "id": "proton-ge-custom", "kind": "proton" },
                { "name": "proton-cachyos", "id": "proton-cachyos (system)", "kind": "proton" },
                { "name": "cachyos 11 (slr)", "id": "proton-cachyos-slr", "kind": "proton" },
            ]))
        }));
        r.action(action("runtimes.latest", "", Safety::Reads, |_, _: Value| {
            let latest = |id: &str, name: &str, kind: &str, build: Option<&str>| {
                json!({ "id": id, "name": name, "kind": kind, "build": build })
            };
            Ok(json!([
                latest("ge-proton", "GE-Proton", "proton", Some("GE-Proton10-29")),
                latest("dw-proton", "DW-Proton", "proton", None),
                latest("proton-cachyos", "Proton-CachyOS", "proton", None),
                latest("wine-staging", "Wine Staging", "wine", None),
            ]))
        }));
        let kept = self.0.clone();
        r.action(action(
            "runtimes.keep-new",
            "",
            Safety::Changes,
            move |_, i: Value| {
                kept.lock().unwrap().push(i);
                Ok(Value::Null)
            },
        ));
    }
}

#[test]
fn a_game_follows_a_sources_latest_proton() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        // SAFETY: the only test here, before it starts anything
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    let kept = Arc::new(Mutex::new(Vec::new()));
    let engine = Engine::builder()
        .boxed(Box::new(SettingsModule))
        .boxed(Box::new(Builds(kept.clone())))
        .build()
        .unwrap();
    let set = |build: &str| {
        let game = json!({ "store": "gog", "store_id": "1", "name": "Hades",
            "values": { "runtime": build } });
        let page = engine.call(Caller::Window, "settings.set", game).unwrap();
        let settings = page["settings"].as_array().unwrap().clone();
        let runtime = settings.into_iter().find(|s| s["key"] == "runtime");
        (runtime.unwrap(), page["missing_build"].clone())
    };
    let labels = |runtime: &Value| -> Vec<String> {
        let choices = runtime["choices"].as_array().unwrap();
        let label = |c: &Value| c["label"].as_str().unwrap().to_string();
        choices.iter().map(label).collect()
    };

    let (runtime, missing) = set("GE-Proton10-29");
    let first = [
        "Default",
        "GE-Proton · Latest",
        "DW-Proton · Latest",
        "Proton-CachyOS · Latest",
        "cachyos 11 (slr)",
        "GE-Proton10-29",
        "GE-Proton10-29",
        "proton-cachyos",
    ];
    assert_eq!(labels(&runtime), first);
    assert_eq!(missing, Value::Null);
    assert!(kept.lock().unwrap().is_empty());

    // a build of the system's shown by a name that is already something isn't what that name means;
    // one a game names only by what it's shown as is
    for (named, means) in [
        ("GE-Proton10-29", "GE-Proton10-29"),
        ("proton-cachyos", "proton-cachyos"),
        ("proton-ge-custom", "proton-ge-custom"),
        ("cachyos 11 (slr)", "proton-cachyos-slr"),
    ] {
        assert_eq!(set(named).0["value"], means, "{named}");
    }
    kept.lock().unwrap().clear();

    // its latest is here; from now on the source is kept up to date
    let (runtime, missing) = set("ge-proton");
    assert_eq!(runtime["value"], "ge-proton");
    assert_eq!(labels(&runtime), first);
    assert_eq!(missing, Value::Null);
    let on = json!({ "source": "ge-proton", "on": true });
    assert_eq!(kept.lock().unwrap().drain(..).collect::<Vec<_>>(), [on]);

    // one with nothing here is fetched before the game starts
    let (_, missing) = set("dw-proton");
    assert_eq!(missing, "dw-proton");

    // Valve's comes from Steam: it's named, and nothing keeps it
    kept.lock().unwrap().clear();
    let (runtime, missing) = set("valve");
    assert_eq!(labels(&runtime).last().unwrap(), "Valve's Proton · Latest");
    assert_eq!(missing, "valve");
    assert!(kept.lock().unwrap().is_empty());
}
