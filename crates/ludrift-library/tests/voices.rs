//! A game with voice languages of its own, and a version that isn't out yet: chosen and downloaded
//! through the library. One test: the folders are the process's.

use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Progress, Registrar, Store, StoreGame, Voice,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// What was done to its games.
static DONE: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WANTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn done(what: String) {
    DONE.lock().unwrap().push(what);
}

fn did() -> Vec<String> {
    std::mem::take(&mut *DONE.lock().unwrap())
}

struct Pretend;

impl Store for Pretend {
    fn id(&self) -> &'static str {
        "pretend"
    }
    fn name(&self) -> &'static str {
        "Pretend"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let game = |id: &str, installed| StoreGame {
            id: id.into(),
            name: format!("Game {id}"),
            installed,
            ..Default::default()
        };
        Ok(vec![
            game("here", true),
            game("not", false),
            game("theirs", true),
        ])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn cares_for(&self, id: &str) -> bool {
        id != "theirs"
    }
    fn update(&self, id: &str, _: &Progress) -> Result<(), String> {
        done(format!("update {id}"));
        Ok(())
    }
    fn voices(&self, id: &str) -> Result<Vec<Voice>, String> {
        if id == "theirs" {
            return Ok(Vec::new());
        }
        let wanted = WANTED.lock().unwrap();
        let voice = |v: &str| Voice {
            id: v.into(),
            bytes: 5,
            wanted: wanted.iter().any(|w| w == v),
            ..Default::default()
        };
        Ok(vec![voice("en-us"), voice("ja-jp")])
    }
    fn choose_voices(&self, _: &str, voices: &[String]) -> Result<(), String> {
        *WANTED.lock().unwrap() = voices.to_vec();
        Ok(())
    }
    fn ahead(&self, id: &str) -> Result<Option<(String, bool)>, String> {
        assert_ne!(id, "not");
        Ok((id == "here").then(|| ("2.0".into(), false)))
    }
    fn prepare(&self, id: &str, _: &Progress) -> Result<(), String> {
        done(format!("prepare {id}"));
        Ok(())
    }
}

struct PretendModule;

impl Module for PretendModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "pretend",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Pretend);
    }
}

#[test]
fn voices_and_the_next_version_are_the_games_own() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .boxed(Box::new(PretendModule))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    let ask = |name: &str, game: &str| call(name, json!({ "game": game })).unwrap();
    call("library.refresh", Value::Null).unwrap();
    assert_eq!(
        ask("game.info", "Game here")["copies"][0]["cared_for"],
        true
    );
    assert_eq!(
        ask("game.info", "Game theirs")["copies"][0]["cared_for"],
        false
    );

    // an installed game gets them at once, one that isn't when it's installed
    let choose = |game: &str, voices: &[&str]| {
        call(
            "game.choose-voices",
            json!({ "game": game, "voices": voices }),
        )
        .unwrap()
    };
    let now = choose("Game not", &["ja-jp"]);
    let wanted = |v: &Value| {
        [
            v["voices"][0]["wanted"].clone(),
            v["voices"][1]["wanted"].clone(),
        ]
    };
    assert_eq!(
        (now["store"].clone(), wanted(&now)),
        (json!("pretend"), [json!(false), json!(true)])
    );
    assert_eq!(did(), Vec::<String>::new());
    choose("Game here", &["en-us"]);
    assert_eq!(did(), ["update here"]);
    // none to choose from
    assert_eq!(ask("game.voices", "Game theirs")["voices"], json!([]));
    call(
        "game.choose-voices",
        json!({ "game": "Game theirs", "voices": [] }),
    )
    .unwrap_err();

    assert_eq!(
        ask("game.next-version", "Game here")["next"],
        json!({ "store": "pretend", "version": "2.0", "ready": false })
    );
    for none in ["Game not", "Game theirs"] {
        assert_eq!(ask("game.next-version", none)["next"], Value::Null);
    }
    // it stands in Downloads like the others
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = told.clone();
    engine.subscribe("downloads.progress", move |e| {
        heard.lock().unwrap().push(e.data["what"].clone());
    });
    assert_eq!(ask("game.ahead", "Game here")["done"], "ahead");
    assert_eq!(did(), ["prepare here"]);
    assert!(
        told.lock().unwrap().iter().all(|w| w == "ahead"),
        "{told:?}"
    );
}
