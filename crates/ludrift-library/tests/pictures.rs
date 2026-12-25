//! A game's pictures, through the actions: what its store lacks comes from Steam, hides with the
//! setting and gives way to a cleared one; and where its logo sits. One test: the folders are the
//! process's.

use ludrift_core::{
    Art, Caller, Engine, GameDetails, Known, LaunchCommand, Module, ModuleInfo, Registrar, Safety,
    Store, StoreGame, action,
};
use ludrift_library::{LibraryModule, art};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Epic with one game that has a cover and no logo.
struct Epic;

impl Store for Epic {
    fn id(&self) -> &'static str {
        "epic"
    }
    fn name(&self) -> &'static str {
        "Epic"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        Ok(vec![StoreGame {
            id: "p".into(),
            name: "Portal".into(),
            art: Art {
                cover: Some("/cover.jpg".into()),
                hero: Some("/hero.jpg".into()),
                icon: Some("/icon.png".into()),
                ..Default::default()
            },
            ..Default::default()
        }])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Err("nothing starts here".into())
    }
}

const LOGO: &str = "https://steam.example/400/logo.png";

struct Pretend;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct FindInput {
    name: String,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct AppInput {
    app_id: u64,
}

impl Module for Pretend {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "pretend",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Epic);
        r.action(action(
            "lookup.find",
            "Finds a pretend game.",
            Safety::Reads,
            |_, i: FindInput| {
                Ok((i.name == "Portal").then(|| Known {
                    title: i.name,
                    on_steam: Some("400".into()),
                    details: GameDetails::default(),
                }))
            },
        ));
        r.action(action(
            "steam.pictures",
            "Lists a pretend game's pictures.",
            Safety::Reads,
            |_, i: AppInput| {
                assert_eq!(i.app_id, 400);
                Ok(json!({ "logo": [LOGO], "cover": ["https://steam.example/400/cover.jpg"] }))
            },
        ));
    }
}

#[test]
fn a_games_pictures_through_the_actions() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        // SAFETY: the only test of this program, before anything reads the environment
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    // the picture is in the cache: no network is asked
    let logo = art::file_for(&art::cache_dir(), LOGO);
    std::fs::create_dir_all(logo.parent().unwrap()).unwrap();
    image::RgbaImage::new(8, 4)
        .save_with_format(&logo, image::ImageFormat::Png)
        .unwrap();
    let logo = json!(logo);

    let engine = Engine::builder()
        .module(Pretend)
        .module(LibraryModule)
        .build()
        .unwrap();
    let found = Arc::new(Mutex::new(Vec::new()));
    let told = found.clone();
    engine.subscribe("art.found", move |e| {
        told.lock().unwrap().push(e.data.clone());
    });
    let call = |action: &str, input: Value| engine.call(Caller::Window, action, input).unwrap();
    call("library.refresh", Value::Null);
    let info = || call("game.info", json!({ "game": "Portal" }));
    let shown = || call("art.shown", json!({ "game": "Portal" }))["logo"].clone();
    assert_eq!(info()["art"]["logo"], Value::Null);

    // off: nobody is asked
    call("art.elsewhere", json!({ "on": false }));
    assert_eq!(call("art.look", json!({}))["games"], 0);
    call("art.elsewhere", json!({ "on": true }));
    let done = call("art.look", json!({}));
    assert_eq!((&done["games"], &done["found"]), (&json!(1), &json!(1)));
    let heard = found.lock().unwrap().clone();
    assert_eq!(heard.len(), 1);
    assert_eq!(
        (&heard[0]["kind"], &heard[0]["picture"]),
        (&json!("logo"), &logo)
    );
    assert_eq!(info()["art"]["logo"], logo);
    assert_eq!(
        (&shown()["from"], &shown()["spare"]),
        (&json!("steam"), &json!(true))
    );
    // (by its address, not the copy of it in the cache)
    assert_eq!(shown()["picture"], LOGO);
    // what the store has isn't looked for
    assert_eq!(info()["art"]["cover"], "/cover.jpg");

    // hidden at once, not forgotten
    call("art.elsewhere", json!({ "on": false }));
    assert_eq!(info()["art"]["logo"], Value::Null);
    call("art.elsewhere", json!({ "on": true }));
    assert_eq!(info()["art"]["logo"], logo);

    // none, until it's taken back; a refresh changes nothing of it
    let kind = |k: &str| json!({ "game": "Portal", "kind": k });
    for k in ["logo", "cover"] {
        call("art.clear", kind(k));
    }
    call("library.refresh", Value::Null);
    let now = info();
    assert_eq!(
        (&now["art"]["logo"], &now["art"]["cover"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(now["cleared"], json!(["cover", "logo"]));
    assert_eq!(shown()["from"], "none");
    assert_eq!(call("art.look", json!({ "games": ["Portal"] }))["games"], 0);
    call("art.unchoose", kind("logo"));
    call("art.unchoose", kind("cover"));
    let now = info();
    assert_eq!(
        (&now["art"]["logo"], &now["art"]["cover"]),
        (&logo, &json!("/cover.jpg"))
    );
    assert_eq!(now["cleared"], Value::Null);

    // where the logo sits: for all, and for one
    let general = || call("art.settings", json!({}))["logo_place"].clone();
    assert_eq!(general(), "maker");
    call("art.logo-place", json!({ "place": "bottom-left" }));
    assert_eq!(general(), "bottom-left");
    assert_eq!(info()["logo_place"], Value::Null);
    call(
        "art.logo-place",
        json!({ "game": "Portal", "place": "center" }),
    );
    assert_eq!(info()["logo_place"], "center");
    assert_eq!(general(), "bottom-left");
    call("art.logo-place", json!({ "game": "Portal" }));
    assert_eq!(info()["logo_place"], Value::Null);

    // the name beside a logo in the middle: for all, and for one
    let general = || call("art.settings", json!({}))["name_with_logo"].clone();
    assert_eq!(general(), false);
    call("art.name-with-logo", json!({ "on": true }));
    assert_eq!(general(), true);
    assert_eq!(info()["name_with_logo"], Value::Null);
    call(
        "art.name-with-logo",
        json!({ "game": "Portal", "on": false }),
    );
    assert_eq!(
        (info()["name_with_logo"].clone(), general()),
        (json!(false), json!(true))
    );
    call("art.name-with-logo", json!({ "game": "Portal" }));
    assert_eq!(info()["name_with_logo"], Value::Null);
}
