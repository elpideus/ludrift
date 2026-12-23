//! A game with a license to accept: Play asks first, and a no (or no window to ask in) keeps the
//! game from starting. One test: the folders are the process's.

use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Question, Registrar, Store, StoreGame,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Licensed;

impl Store for Licensed {
    fn id(&self) -> &'static str {
        "licensed"
    }
    fn name(&self) -> &'static str {
        "Licensed"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        Ok(vec![StoreGame {
            id: "nte".into(),
            name: "NTE".into(),
            installed: true,
            ..Default::default()
        }])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    /// Never starts anything here: the answer comes back as the reason.
    fn before_start(&self, _: &str, ask: &dyn Fn(&Question) -> bool) -> Result<(), String> {
        let yes = ask(&Question {
            game: "NTE".into(),
            title: "NTE EULA".into(),
            text: "Read this.".into(),
            url: String::new(),
        });
        Err(if yes { "accepted" } else { "declined" }.into())
    }
}

impl Module for Licensed {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "licensed",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Licensed);
    }
}

#[test]
fn play_asks_about_a_license_first() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let engine = Arc::new(
        Engine::builder()
            .boxed(Box::new(LibraryModule))
            .boxed(Box::new(Licensed))
            .build()
            .unwrap(),
    );
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    call("library.refresh", Value::Null).unwrap();
    let play = || call("game.launch", json!({ "game": "NTE" })).unwrap_err();

    // no window to ask in: a no at once, not a wait
    let began = Instant::now();
    assert!(play().contains("declined"));
    assert!(began.elapsed() < Duration::from_secs(5));

    let answer = Arc::new(Mutex::new(true));
    let (a, e) = (answer.clone(), engine.clone());
    engine.subscribe("install.question", move |q| {
        assert_eq!(q.data["title"], "NTE EULA");
        let (id, accept, e) = (q.data["id"].clone(), *a.lock().unwrap(), e.clone());
        std::thread::spawn(move || {
            e.call(
                Caller::Window,
                "install.answer",
                json!({ "id": id, "accept": accept }),
            )
            .unwrap();
        });
    });
    assert!(play().contains("accepted"));
    *answer.lock().unwrap() = false;
    assert!(play().contains("declined"));
}
