//! Builds that aren't touched: a release that can't be installed, the user's own builds, one a game
//! runs with. One test: the folders are the process's.

mod around;

use around::{Around, answer, build, folders, own_build, pack, release};
use ludrift_core::{Caller, Engine, playing};
use ludrift_runtimes::RuntimesModule;
use serde_json::{Value, json};
use std::process::Command;
use std::sync::{Arc, Mutex};

#[test]
fn builds_go_and_come_only_when_they_can() {
    let d = tempfile::tempdir().unwrap();
    folders(d.path());
    let runtimes = d.path().join("Games/Runtimes");
    build(&runtimes, "ge-proton", "GE-Proton10-28");
    own_build(&runtimes, "GE-Proton10-20");
    let around = Around {
        named: Arc::new(Mutex::new(Some(json!({})))),
        archives: d.path().join("archives"),
        ..Around::default()
    };
    let engine = Engine::builder()
        .boxed(Box::new(RuntimesModule))
        .boxed(Box::new(around.clone()))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    let look = || call("runtimes.update-kept", Value::Null).unwrap();
    let downloads = || around.fetched.lock().unwrap().len();
    let here = |name: &str| runtimes.join(name).join("proton").is_file();
    let nothing = json!({ "updated": [], "again": false, "problems": [], "failed": [] });
    let on = json!({ "source": "ge-proton", "on": true });
    call("runtimes.keep-new", on).unwrap();

    // a release that isn't a build: downloaded once, told once
    std::fs::create_dir_all(d.path().join("src/GE-Proton10-29/docs")).unwrap();
    let size = pack(d.path(), "GE-Proton10-29", ".tar.gz");
    answer(d.path(), "ge-proton", "GE-Proton10-29", ".tar.gz", size);
    let did = look();
    let why = "The archive held no Proton or Wine build.";
    assert_eq!(
        did["failed"],
        json!([{ "name": "GE-Proton10-29", "why": why }])
    );
    assert_eq!((&did["again"], downloads()), (&json!(false), 1));
    assert_eq!((look(), downloads()), (nothing.clone(), 1));
    assert!(!d.path().join("CACHE/runtimes/ahead").exists());
    // a day later it gets another try, without a word
    let state = d.path().join("STATE/runtimes-kept-new.json");
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    let when = &mut kept["ge-proton"]["failed"]["downloaded"];
    *when = json!(when.as_u64().unwrap() - 24 * 3600);
    std::fs::write(&state, kept.to_string()).unwrap();
    assert_eq!((look(), downloads()), (nothing.clone(), 2));

    // no room for the next one: nothing is downloaded
    let (petabyte, next) = (1u64 << 50, "GE-Proton10-30");
    answer(d.path(), "ge-proton", next, ".tar.gz", petabyte);
    let did = look();
    assert_eq!(did["failed"][0]["name"], next);
    let why = did["failed"][0]["why"].as_str().unwrap();
    assert!(why.starts_with("Not enough room"), "{why}");
    assert_eq!((look(), downloads()), (nothing.clone(), 2));
    // it comes as soon as there is; the user's own build stays
    release(d.path(), "ge-proton", next, ".tar.gz");
    let did = look();
    assert_eq!(did["updated"][0]["name"], next);
    assert_eq!(did["updated"][0]["removed"], json!(["GE-Proton10-28"]));
    assert_eq!((&did["failed"], downloads()), (&json!([]), 3));
    assert!(here("GE-Proton10-20") && here(next));

    // by hand too, and it isn't counted
    release(d.path(), "ge-proton", "GE-Proton10-31", ".tar.gz");
    let did = call("runtimes.update", json!({ "source": "ge-proton" })).unwrap();
    assert_eq!(did["removed"], json!([next]));
    assert_eq!(did["kept"], json!([]));
    assert!(here("GE-Proton10-20"));

    // what games on the default get without a build, named as the default or not
    let named = || json!({ "name": "GE-Proton10-31" });
    let goes = |name: &str| {
        let r = call("runtimes.replacements", json!({ "name": name })).unwrap();
        ["default", "followed", "then", "in_use"].map(|k| r[k].clone())
    };
    let old = "GE-Proton10-20";
    let on_default = |default: bool| [json!(default), json!(true), json!(old), Value::Null];
    assert_eq!(goes("GE-Proton10-31"), on_default(false));
    call("runtimes.set-default", named()).unwrap();
    assert_eq!(goes("GE-Proton10-31"), on_default(true));
    assert_eq!(
        goes(old),
        [
            json!(false),
            json!(false),
            json!("GE-Proton10-31"),
            json!(null)
        ]
    );

    // a game is about to start with it, then runs with it, then something nobody knows does
    let refused = || {
        let e = call("runtimes.remove", named()).unwrap_err();
        assert_eq!(goes("GE-Proton10-31")[3], json!(e.clone()));
        assert!(here("GE-Proton10-31"));
        let default = call("runtimes.default", Value::Null).unwrap();
        assert_eq!(default["chosen"], "GE-Proton10-31");
        e
    };
    let game = playing::start(1, "Hades", "epic");
    call("runtimes.ensure", named()).unwrap();
    assert_eq!(refused(), "Hades is starting, and may need GE-Proton10-31.");
    let mut runs = Command::new("sleep")
        .arg("60")
        .env("PROTONPATH", runtimes.join("GE-Proton10-31"))
        .env(playing::ENV, game.id())
        .spawn()
        .unwrap();
    // what it was started with shows a moment later
    let env = format!("/proc/{}/environ", runs.id());
    while std::fs::read(&env).unwrap().is_empty() {
        std::thread::yield_now();
    }
    assert_eq!(refused(), "GE-Proton10-31 is in use by Hades.");
    drop(game);
    assert_eq!(refused(), "A game is running on GE-Proton10-31.");
    runs.kill().unwrap();
    runs.wait().unwrap();
    let done = call("runtimes.remove", named()).unwrap();
    assert_eq!(done["name"], "GE-Proton10-31");
    assert!(!here("GE-Proton10-31"));
}
