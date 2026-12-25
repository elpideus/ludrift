//! "Latest" and the builds kept up to date, through the actions. One test: the folders are the
//! process's. The sites' answers are kept as if fetched a moment ago, and the download engine is a
//! stand-in: nothing asks the network.

mod around;

use around::{Around, build, folders, release};
use ludrift_core::{Caller, Engine};
use ludrift_runtimes::RuntimesModule;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[test]
fn a_source_is_kept_up_to_date() {
    let d = tempfile::tempdir().unwrap();
    folders(d.path());
    let runtimes = d.path().join("Games/Runtimes");
    build(&runtimes, "ge-proton", "GE-Proton10-27");
    build(&runtimes, "ge-proton", "GE-Proton10-28");
    release(d.path(), "ge-proton", "GE-Proton10-29", ".tar.gz");

    let named = Arc::new(Mutex::new(Some(json!({}))));
    let names = |v: Option<Value>| *named.lock().unwrap() = v;
    let engine = Engine::builder()
        .boxed(Box::new(RuntimesModule))
        .boxed(Box::new(Around {
            named: named.clone(),
            archives: d.path().join("archives"),
            ..Around::default()
        }))
        .build()
        .unwrap();
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = told.clone();
    engine.subscribe("runtimes.progress", move |e| {
        heard.lock().unwrap().push(e.data.clone());
    });
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    let look = || {
        let look = call("runtimes.update-kept", Value::Null).unwrap();
        assert_eq!(look["problems"], json!([]));
        look
    };
    let nothing = json!({ "updated": [], "again": false, "problems": [], "failed": [] });
    let here = |name: &str| runtimes.join(name).join("proton").is_file();
    let default = |what: &str| call("runtimes.default", Value::Null).unwrap()[what].clone();

    // off until it's turned on, by hand or by following the source's latest
    assert_eq!(look(), nothing);
    call("runtimes.set-default", json!({ "name": "ge-proton" })).unwrap();
    assert_eq!(default("runtime")["name"], "GE-Proton10-28");
    assert_eq!(default("missing"), Value::Null);
    let latest = call("runtimes.latest", Value::Null).unwrap();
    assert_eq!(
        latest[0],
        json!({ "id": "ge-proton", "name": "GE-Proton", "kind": "proton",
            "build": "GE-Proton10-28", "keep_new": true })
    );

    // a game plays: it waits
    let game = ludrift_core::playing::start_alone("steam").unwrap();
    assert_eq!(look()["again"], true);
    assert!(!here("GE-Proton10-29"));
    drop(game);

    // the new one comes; while the settings can't be read, nothing goes
    names(None);
    let did = look();
    assert_eq!(did["updated"][0]["name"], "GE-Proton10-29");
    assert_eq!(did["updated"][0]["fetched"], true);
    assert_eq!(did["updated"][0]["removed"], json!([]));
    assert!(here("GE-Proton10-27") && here("GE-Proton10-28") && here("GE-Proton10-29"));
    assert_eq!(default("runtime")["name"], "GE-Proton10-29");
    assert!(!d.path().join("CACHE/runtimes/ahead").exists());
    let last = told.lock().unwrap().last().unwrap().clone();
    assert_eq!(last["name"], "GE-Proton10-29");
    assert_eq!(last["done"], last["total"]);

    // then the one no game is set to goes, and the other when its game moves on
    names(Some(json!({ "GE-Proton10-27": ["Cuphead"] })));
    let did = look();
    assert_eq!(did["updated"][0]["fetched"], false);
    assert_eq!(did["updated"][0]["removed"], json!(["GE-Proton10-28"]));
    assert_eq!(
        did["updated"][0]["kept"],
        json!([{ "name": "GE-Proton10-27", "why": "games", "games": ["Cuphead"] }])
    );
    assert_eq!(look(), nothing);
    names(Some(json!({ "ge-proton": ["Cuphead"] })));
    let did = look();
    assert_eq!(did["updated"][0]["removed"], json!(["GE-Proton10-27"]));
    assert_eq!(look(), nothing);

    // one got by hand since then is the user's, until the source is turned on again
    build(&runtimes, "ge-proton", "GE-Proton10-20");
    assert_eq!(look(), nothing);
    for on in [false, true] {
        let input = json!({ "source": "ge-proton", "on": on });
        call("runtimes.keep-new", input).unwrap();
    }
    // a game is about to start with it
    let got = call("runtimes.ensure", json!({ "name": "GE-Proton10-20" })).unwrap();
    assert_eq!(got["fetched"], false);
    assert_eq!(got["latest"], false);
    assert_eq!(look()["again"], true);
    assert!(here("GE-Proton10-20"));
    std::fs::remove_dir_all(d.path().join("CACHE/runtimes/given")).unwrap();
    let did = look();
    assert_eq!(did["updated"][0]["removed"], json!(["GE-Proton10-20"]));

    // by hand, the default moves along when it was an older one by its name
    build(&runtimes, "ge-proton", "GE-Proton10-21");
    call("runtimes.set-default", json!({ "name": "GE-Proton10-21" })).unwrap();
    let did = call("runtimes.update", json!({ "source": "ge-proton" })).unwrap();
    assert_eq!(did["default_moved"], true);
    assert_eq!(did["removed"], json!(["GE-Proton10-21"]));
    assert_eq!(default("chosen"), "GE-Proton10-29");

    // with preferences that can't be read, an update by hand removes nothing either
    build(&runtimes, "ge-proton", "GE-Proton10-22");
    let prefs = d.path().join("CONFIG/ludrift.toml");
    let whole = std::fs::read_to_string(&prefs).unwrap();
    std::fs::write(&prefs, "runtime=\"GE-Proton10-22\"\ntheme = [").unwrap();
    let did = call("runtimes.update", json!({ "source": "ge-proton" })).unwrap();
    assert_eq!(did["removed"], json!([]));
    assert_eq!(did["kept"][0]["why"], "unsure");
    assert!(here("GE-Proton10-22"));
    std::fs::write(&prefs, whole).unwrap();
    std::fs::remove_dir_all(runtimes.join("GE-Proton10-22")).unwrap();

    // the last of its source: the games on its latest count, as they'd fetch it again
    let goes = call("runtimes.replacements", json!({ "name": "GE-Proton10-29" })).unwrap();
    assert_eq!(goes["games"], json!(["Cuphead"]));

    // a latest with nothing here is fetched when something needs it
    release(d.path(), "proton-em", "proton-EM-10.0-30", ".tar.xz");
    call("runtimes.set-default", json!({ "name": "proton-em" })).unwrap();
    assert_eq!(default("missing"), "proton-em");
    let got = call("runtimes.ensure", json!({ "name": "proton-em" })).unwrap();
    assert_eq!(got["name"], "proton-EM-10.0-30");
    assert_eq!(got["fetched"], true);
    assert_eq!(got["latest"], true);
    assert_eq!(default("runtime")["name"], "proton-EM-10.0-30");
    assert_eq!(default("missing"), Value::Null);
    assert_eq!(
        call("runtimes.named", json!({ "name": "proton-em" })).unwrap(),
        json!({ "id": "proton-EM-10.0-30", "name": "proton-EM-10.0-30", "here": true, "latest": true })
    );

    // Valve's come with Steam's games
    let e = call("runtimes.set-default", json!({ "name": "valve" })).unwrap_err();
    assert!(e.contains("Valve"), "{e}");
    assert!(call("runtimes.ensure", json!({ "name": "valve" })).is_err());
}
