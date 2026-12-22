//! Your own games are measured again after they're played, through the engine: many update
//! themselves. One test: the folders are the process's.

use ludrift_core::prefs::{Prefs, WhilePlaying};
use ludrift_core::{Caller, Engine};
use ludrift_library::{LibraryModule, db, prefix, queries};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn call(engine: &Engine, name: &str, input: Value) -> Result<Value, String> {
    engine
        .call(Caller::Window, name, input)
        .map_err(|e| e.to_string())
}

/// A game that updates itself: played, it writes `bytes` beside its program.
fn game(folder: &Path, bytes: usize) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let program = folder.join("game.sh");
    std::fs::write(
        &program,
        format!("#!/bin/sh\nhead -c {bytes} /dev/zero > \"${{0%/*}}/update\"\n"),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[test]
fn a_game_that_updated_itself_is_measured_again() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    let library = d.path().join("Games");
    std::fs::create_dir_all(&library).unwrap();
    unsafe { std::env::set_var("LUDRIFT_FOLDER", &library) };
    // this PC's power profile and notifications are left alone
    Prefs {
        while_playing: WhilePlaying {
            pause_downloads: false,
            performance: false,
            quiet: false,
            gamemode: false,
        },
        ..Prefs::default()
    }
    .save()
    .unwrap();
    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .build()
        .unwrap();
    let changes = Arc::new(AtomicUsize::new(0));
    let heard = changes.clone();
    engine.subscribe("library.changed", move |_| {
        heard.fetch_add(1, Ordering::SeqCst);
    });
    let changes = || changes.swap(0, Ordering::SeqCst);
    let size = |name: &str| {
        call(&engine, "game.info", json!({ "game": name })).unwrap()["copies"][0]["size_bytes"]
            .clone()
    };
    let play = |name: &str| call(&engine, "game.track", json!({ "game": name }));

    // one its installer filled
    let folder = library.join("PC_Games/Custom/Grower");
    let program = game(&folder, 5000);
    let before = prefix::dir_size(&folder);
    {
        let conn = db::open(&db::path()).unwrap();
        let id = queries::new_custom(&conn, "Grower").unwrap();
        let id = queries::own(&conn, id).unwrap().unwrap().store_id;
        queries::set_program(&conn, &id, &program, &[], None).unwrap();
        queries::set_folder(&conn, &id, Some(&folder)).unwrap();
        queries::set_place(&conn, &id, Some(&folder), Some(before)).unwrap();
    }
    assert_eq!(size("Grower"), before);
    play("Grower").unwrap();
    assert_eq!(size("Grower"), before + 5000);
    // the playtime, then the size
    assert_eq!(changes(), 2);
    play("Grower").unwrap();
    assert_eq!((size("Grower"), changes()), (json!(before + 5000), 1));

    // its drive isn't there: what it takes is still what it took
    std::fs::rename(&folder, d.path().join("away")).unwrap();
    assert!(play("Grower").is_err());
    assert_eq!((size("Grower"), changes()), (json!(before + 5000), 0));

    // a program added as it is: what else is in its folder may not be the game's
    let program = game(&d.path().join("Tools"), 70);
    call(
        &engine,
        "game.add",
        json!({ "name": "Script", "program": program }),
    )
    .unwrap();
    play("Script").unwrap();
    assert!(d.path().join("Tools/update").is_file());
    assert_eq!(size("Script"), Value::Null);
}
