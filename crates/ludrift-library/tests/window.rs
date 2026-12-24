//! Updating a game only its store's own program can update: its window opens, nothing stands in the
//! line of downloads, and the store is read again on its own. One test: the folders are the process's.

use ludrift_core::{
    AiAccess, Caller, Engine, LaunchCommand, Module, ModuleInfo, Progress, Registrar, Store,
    StoreGame,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// How often the window was opened, and how often each store was read.
static OPENED: AtomicUsize = AtomicUsize::new(0);
static READ: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// A store with a game that has an update until its window was opened twice.
struct Pretend(&'static str);

impl Store for Pretend {
    fn id(&self) -> &'static str {
        self.0
    }
    fn name(&self) -> &'static str {
        "Pretend"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        READ.lock().unwrap().push(self.0);
        Ok(vec![StoreGame {
            id: "1".into(),
            name: format!("Game of {}", self.0),
            installed: true,
            update: (OPENED.load(SeqCst) < 2).then(|| "7.3.0".into()),
            ..Default::default()
        }])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn updates_in_window(&self, _: &str) -> bool {
        true
    }
    fn update(&self, id: &str, _: &Progress) -> Result<(), String> {
        assert_eq!(id, "1");
        OPENED.fetch_add(1, SeqCst);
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
        r.store(Pretend("one"));
        r.store(Pretend("two"));
    }
}

#[test]
fn an_update_opens_the_stores_window() {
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
    let call = |caller, name: &str, input: Value| {
        engine.call(caller, name, input).map_err(|e| e.to_string())
    };
    let update = || {
        let games = call(Caller::Window, "library.list", json!({})).unwrap();
        let games = games.as_array().unwrap().clone();
        let one = games.iter().find(|g| g["name"] == "Game of one").unwrap();
        one["update"].clone()
    };
    call(Caller::Window, "library.refresh", Value::Null).unwrap();
    assert_eq!(std::mem::take(&mut *READ.lock().unwrap()), ["one", "two"]);
    assert_eq!(update(), "7.3.0");

    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let heard = told.clone();
    engine.subscribe("downloads.", move |e| {
        heard.lock().unwrap().push(e.topic.clone());
    });
    let game = json!({ "game": "Game of one" });
    for times in 1..=2 {
        let done = call(Caller::Window, "game.update", game.clone()).unwrap();
        assert_eq!(done["window"], "Pretend");
        assert_eq!(OPENED.load(SeqCst), times);
    }
    // nothing downloads in Ludrift, and nothing was read: the update isn't in yet
    assert!(told.lock().unwrap().is_empty(), "{told:?}");
    assert!(READ.lock().unwrap().is_empty());
    assert_eq!(update(), "7.3.0");

    // a window is of no use to an assistant
    engine.set_ai_access(AiAccess::Allow);
    let why = call(Caller::Ai, "game.update", game).unwrap_err();
    assert!(why.contains("Pretend's window"), "{why}");
    assert_eq!(OPENED.load(SeqCst), 2);

    // read on its own, the other stores left alone
    let only = |store: &str| call(Caller::Window, "library.refresh", json!({ "store": store }));
    only("one").unwrap();
    assert_eq!(*READ.lock().unwrap(), ["one"]);
    assert_eq!(update(), Value::Null);
    assert!(only("three").unwrap_err().contains("three"));
}
