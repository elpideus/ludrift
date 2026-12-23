//! One download at a time, through the engine, with a pretend store of two games: which one works,
//! pausing it, starting the other, and what's left of the line when Ludrift is closed. One test: the
//! folders and the line are the process's.

use ludrift_core::line::{self, Item};
use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Progress, Question, Registrar, STOPPED,
    Store, StoreGame,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the store was asked and did, in order: "one begins at 0", "one stops at 3", "one is done".
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// How far each game is: installing again goes on from there.
static FAR: Mutex<[u64; 2]> = Mutex::new([0, 0]);
/// The game that may be finished.
static FINISH: Mutex<Option<usize>> = Mutex::new(None);

fn log(line: String) {
    LOG.lock().unwrap().push(line);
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
        let game = |id: &str| StoreGame {
            id: id.into(),
            name: format!("Game {id}"),
            ..Default::default()
        };
        let gone = LOG.lock().unwrap().iter().any(|l| l == "three goes");
        let three = StoreGame {
            installed: !gone,
            ..game("three")
        };
        Ok(vec![game("one"), game("two"), three])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn install(
        &self,
        id: &str,
        _: &Path,
        progress: &Progress,
        _: &dyn Fn(&Question) -> bool,
    ) -> Result<(), String> {
        let n = usize::from(id == "two");
        log(format!("{id} begins at {}", FAR.lock().unwrap()[n].min(1)));
        loop {
            let far = {
                let mut far = FAR.lock().unwrap();
                far[n] += 1;
                far[n]
            };
            progress.at(far, 1_000_000);
            if progress.stopped() {
                log(format!("{id} stops"));
                return Err(STOPPED.into());
            }
            if *FINISH.lock().unwrap() == Some(n) {
                // all of it came: it's the end only once this returns
                progress.at(1_000_000, 1_000_000);
                log(format!("{id} is done"));
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn uninstall(&self, id: &str) -> Result<(), String> {
        log(format!("{id} goes"));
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

fn call(engine: &Engine, name: &str, input: Value) -> Result<Value, String> {
    engine
        .call(Caller::Window, name, input)
        .map_err(|e| e.to_string())
}

fn install(engine: &Arc<Engine>, name: &str) -> std::thread::JoinHandle<Result<Value, String>> {
    let (e, game) = (engine.clone(), json!({ "game": name }));
    std::thread::spawn(move || call(&e, "game.install", game))
}

/// Waits until the store did all this since the last time it was asked, and no more.
fn did(what: &[&str]) {
    let from = Instant::now();
    while LOG.lock().unwrap().len() < what.len() {
        assert!(
            from.elapsed() < Duration::from_secs(10),
            "{what:?}: {LOG:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    // and nothing more comes
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(std::mem::take(&mut *LOG.lock().unwrap()), what);
}

#[test]
fn games_download_one_at_a_time() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    let library = d.path().join("Games");
    std::fs::create_dir_all(&library).unwrap();
    unsafe { std::env::set_var("LUDRIFT_FOLDER", &library) };
    let engine = Arc::new(
        Engine::builder()
            .boxed(Box::new(LibraryModule))
            .boxed(Box::new(PretendModule))
            .build()
            .unwrap(),
    );
    call(&engine, "library.refresh", Value::Null).unwrap();
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let heard = told.clone();
    engine.subscribe("downloads.progress", move |e| {
        // whoever follows it takes this for its end
        let n = |k: &str| e.data[k].as_u64().unwrap();
        let ends = n("total") > 0 && n("done") >= n("total");
        assert_eq!(ends, e.data["ok"].is_boolean(), "{}", e.data);
        let line = format!("{} {}", e.data["name"], e.data["what"]).replace('"', "");
        let mut told = heard.lock().unwrap();
        if told.last() != Some(&line) {
            told.push(line);
        }
    });
    assert!(line::keep().is_empty());

    // an uninstall doesn't wait for hours: the download gives way, and goes on after it
    let one = install(&engine, "Game one");
    did(&["one begins at 0"]);
    call(&engine, "game.uninstall", json!({ "game": "Game three" })).unwrap();
    did(&["one stops", "three goes", "one begins at 1"]);

    // the second waits for the first
    let two = install(&engine, "Game two");
    did(&[]);
    let places = line::places();
    let [a, b] = [0, 1].map(|n: usize| places[n].item);
    assert_eq!((places[0].name.as_str(), line::turn(a)), ("Game one", true));
    assert!(told.lock().unwrap().contains(&"Game two wait".to_string()));

    // paused, it stops, and the second doesn't begin
    line::pause(a);
    did(&["one stops"]);
    assert_eq!(told.lock().unwrap().last().unwrap(), "Game one paused");
    // it's still being installed: nothing else can be done to it
    let work = call(&engine, "game.work", json!({ "game": "Game one" })).unwrap();
    assert_eq!(work["work"], "install");

    // the second is asked for: it works, and the paused one stays paused after it
    line::first(b);
    did(&["two begins at 0"]);
    *FINISH.lock().unwrap() = Some(1);
    two.join().unwrap().unwrap();
    did(&["two is done"]);
    assert!(!one.is_finished() && line::paused(a));

    // gone on with, from where it was
    line::first(a);
    did(&["one begins at 1"]);

    // Ludrift closes: it stops, and the file says how to go on
    line::settle();
    call(&engine, "game.cancel", json!({ "game": "Game one" })).unwrap();
    assert_eq!(one.join().unwrap().unwrap_err(), STOPPED);
    did(&["one stops"]);
    assert!(line::places().is_empty());
    let left = line::keep();
    assert_eq!((left.len(), left[0].item), (1, a));
    let (action, input) = left[0].again.clone().unwrap();
    let Item::Game(id) = a else { panic!("{a}") };
    assert_eq!(
        (action.as_str(), &input),
        (
            "game.install",
            &json!({ "game": format!("#{id}"), "store": "pretend" })
        )
    );
    *FINISH.lock().unwrap() = Some(0);
    call(&engine, &action, input).unwrap();
    did(&["one begins at 1", "one is done"]);
    assert!(line::places().is_empty() && line::keep().is_empty());
}
