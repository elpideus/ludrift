//! Stopping an install, through the engine, with a pretend store: what it downloaded stays, or is
//! deleted when the user asks. One test: the folders are the process's.

use ludrift_core::{
    Caller, Engine, LaunchCommand, Leftover, Module, ModuleInfo, Progress, Question, Registrar,
    STOPPED, Store, StoreGame,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A store with one game; its install writes a file, then waits until it's stopped.
struct Pretend(PathBuf);

impl Pretend {
    fn folder(&self) -> PathBuf {
        self.0.join("PC_Games/Pretend/Game")
    }
}

impl Store for Pretend {
    fn id(&self) -> &'static str {
        "pretend"
    }
    fn name(&self) -> &'static str {
        "Pretend"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        Ok(vec![StoreGame {
            id: "g1".into(),
            name: "Pretend Game".into(),
            ..Default::default()
        }])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn install(
        &self,
        _: &str,
        library: &Path,
        progress: &Progress,
        _: &dyn Fn(&Question) -> bool,
    ) -> Result<(), String> {
        assert_eq!(library, self.0);
        std::fs::create_dir_all(self.folder()).unwrap();
        std::fs::write(self.folder().join("part"), "half a game").unwrap();
        progress.at(1, 10);
        while !progress.stopped() {
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(STOPPED.into())
    }
    fn leftover(&self, _: &str) -> Option<Leftover> {
        self.folder().is_dir().then(|| Leftover {
            folder: self.folder(),
            bytes: 11,
        })
    }
    fn discard(&self, _: &str) -> Result<(), String> {
        std::fs::remove_dir_all(self.folder()).map_err(|e| e.to_string())
    }
}

struct PretendModule(PathBuf);

impl Module for PretendModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "pretend",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Pretend(self.0.clone()));
    }
}

fn call(engine: &Engine, name: &str, input: Value) -> Result<Value, String> {
    engine
        .call(Caller::Window, name, input)
        .map_err(|e| e.to_string())
}

/// Installs the game on a thread, stops it once it has begun, and waits for the install to end.
fn install_and_stop(engine: &std::sync::Arc<Engine>, discard: bool) {
    let e = engine.clone();
    let install =
        std::thread::spawn(move || call(&e, "game.install", json!({ "game": "Pretend Game" })));
    let started = Instant::now();
    while call(engine, "game.work", json!({ "game": "Pretend Game" })).unwrap()["work"] != "install"
    {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "it never began"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    call(
        engine,
        "game.cancel",
        json!({ "game": "Pretend Game", "discard": discard }),
    )
    .unwrap();
    assert!(install.join().unwrap().is_err());
    assert_eq!(
        call(engine, "game.work", json!({ "game": "Pretend Game" })).unwrap()["work"],
        Value::Null
    );
}

#[test]
fn a_stopped_install_keeps_or_deletes_what_it_downloaded() {
    let d = tempfile::tempdir().unwrap();
    // (RUNTIME too: installs wait while a game runs, and one may be running on this PC)
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    let library = d.path().join("Games");
    std::fs::create_dir_all(&library).unwrap();
    unsafe { std::env::set_var("LUDRIFT_FOLDER", &library) };
    let engine = std::sync::Arc::new(
        Engine::builder()
            .boxed(Box::new(LibraryModule))
            .boxed(Box::new(PretendModule(library.clone())))
            .build()
            .unwrap(),
    );
    call(&engine, "library.refresh", Value::Null).unwrap();
    let folder = Pretend(library.clone()).folder();
    let leftover = || call(&engine, "game.leftover", json!({ "game": "Pretend Game" })).unwrap();

    // kept: the page shows it, and Delete deletes it
    install_and_stop(&engine, false);
    assert!(folder.join("part").exists());
    assert_eq!(leftover()["leftover"]["store"], "pretend");
    assert_eq!(leftover()["leftover"]["bytes"], 11);
    call(&engine, "game.discard", json!({ "game": "Pretend Game" })).unwrap();
    assert!(!folder.exists());
    assert_eq!(leftover()["leftover"], Value::Null);
    assert!(call(&engine, "game.discard", json!({ "game": "Pretend Game" })).is_err());

    // deleted as it stops
    install_and_stop(&engine, true);
    assert!(!folder.exists());
    assert_eq!(leftover()["leftover"], Value::Null);
}
