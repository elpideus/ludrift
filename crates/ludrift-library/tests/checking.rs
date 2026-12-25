//! Asking the stores for their games (`library.refresh`): it says when it starts and when it ends,
//! and the games already known can be listed while a store is slow to answer. One test: the folders
//! are the process's.

use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Registrar, Store, StoreGame,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// What the store lists, and whether it may answer yet.
#[derive(Default)]
struct Answer {
    games: Vec<&'static str>,
    open: bool,
}

/// A store that answers only when the test lets it.
struct Slow(Arc<(Mutex<Answer>, Condvar)>);

impl Store for Slow {
    fn id(&self) -> &'static str {
        "slow"
    }
    fn name(&self) -> &'static str {
        "Slow"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let (answer, ready) = &*self.0;
        let answer = ready
            .wait_while(answer.lock().unwrap(), |a| !a.open)
            .unwrap();
        Ok(answer
            .games
            .iter()
            .map(|name| StoreGame {
                id: name.to_lowercase(),
                name: (*name).into(),
                ..Default::default()
            })
            .collect())
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
}

struct SlowModule(Arc<(Mutex<Answer>, Condvar)>);

impl Module for SlowModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "slow",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Slow(self.0.clone()));
    }
}

fn call(engine: &Engine, name: &str, input: Value) -> Result<Value, String> {
    engine
        .call(Caller::Window, name, input)
        .map_err(|e| e.to_string())
}

fn names(engine: &Engine) -> Vec<String> {
    let list = call(engine, "library.list", Value::Null).unwrap();
    let mut names: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn the_library_reads_while_the_stores_are_asked() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let store = Arc::new((Mutex::new(Answer::default()), Condvar::new()));
    let engine = Arc::new(
        Engine::builder()
            .boxed(Box::new(LibraryModule))
            .boxed(Box::new(SlowModule(store.clone())))
            .build()
            .unwrap(),
    );
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    let h = heard.clone();
    engine.subscribe("library.", move |event| {
        let what = match event.topic.as_str() {
            "library.checking" if event.data["done"] == true => "end",
            "library.checking" => "start",
            other => other,
        };
        h.lock().unwrap().push(what.to_string());
    });
    let answer = |games: Vec<&'static str>, open: bool| {
        let (a, ready) = &*store;
        *a.lock().unwrap() = Answer { games, open };
        ready.notify_all();
    };

    // the first check: started, the games saved, ended
    answer(vec!["Cuphead"], true);
    call(&engine, "library.refresh", Value::Null).unwrap();
    assert_eq!(*heard.lock().unwrap(), ["start", "library.changed", "end"]);
    assert_eq!(names(&engine), ["Cuphead"]);

    // the store is slow: the games known so far list at once meanwhile
    heard.lock().unwrap().clear();
    answer(vec!["Cuphead", "Syberia"], false);
    let e = engine.clone();
    let check = std::thread::spawn(move || call(&e, "library.refresh", json!(null)));
    let began = Instant::now();
    while heard.lock().unwrap().is_empty() {
        assert!(began.elapsed() < Duration::from_secs(10), "it never began");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*heard.lock().unwrap(), ["start"]);
    let asked = Instant::now();
    assert_eq!(names(&engine), ["Cuphead"]);
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "listing waited for the store"
    );

    // the store answers: the new game is there, and the check ended
    answer(vec!["Cuphead", "Syberia"], true);
    check.join().unwrap().unwrap();
    assert_eq!(names(&engine), ["Cuphead", "Syberia"]);
    assert_eq!(*heard.lock().unwrap(), ["start", "library.changed", "end"]);

    // asked anew: what came is told
    heard.lock().unwrap().clear();
    answer(vec!["Cuphead", "Syberia", "Warframe"], true);
    let told = call(&engine, "library.refresh", json!({ "anew": true })).unwrap();
    assert_eq!(*heard.lock().unwrap(), ["start", "library.changed", "end"]);
    assert_eq!(names(&engine), ["Cuphead", "Syberia", "Warframe"]);
    assert_eq!(told[0]["store"], "slow");
    assert_eq!(told[0]["new"], 1);
    assert_eq!(told[0]["added"].as_array().unwrap().len(), 1);
}
