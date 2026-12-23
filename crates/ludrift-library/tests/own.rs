//! A game from its installer, through the engine, with a pretend umu: installed, left half done,
//! uninstalled and added again. One test: the folders and PATH are the process's.

use ludrift_core::{Caller, Engine};
use ludrift_library::{LibraryModule, db, queries};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

/// Does what the file `mode` beside it says, in the folder the installer is told.
const UMU: &str = r#"#!/bin/sh
for a in "$@"; do
    case "$a" in /DIR=Z:*) dir=$(printf %s "${a#/DIR=Z:}" | tr '\\' /) ;; esac
done
mkdir -p "$dir/_Redist"
echo MZ > "$dir/_Redist/QuickSFV.EXE"
[ "$(cat "$(dirname "$0")/mode")" = crash ] && exit 253
if [ "$(cat "$(dirname "$0")/mode")" = unlucky ]; then
    echo x >> "$(dirname "$0")/tries"
    [ "$(wc -l < "$(dirname "$0")/tries")" -lt 3 ] &&
        yes "01d0:err:virtual:allocate_virtual_memory out of memory for allocation"
fi
echo MZ > "$dir/game.exe"
"#;

#[test]
fn an_uninstalled_game_is_added_again_as_it_was() {
    let d = tempfile::tempdir().unwrap();
    let at = |p: &str| d.path().join(p);
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), at(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", at("Games")) };
    // a library named from outside isn't this test's
    unsafe { std::env::remove_var("LUDRIFT_LIBRARY") };
    std::fs::create_dir_all(at("bin")).unwrap();
    std::fs::write(at("bin/umu-run"), UMU).unwrap();
    std::fs::set_permissions(at("bin/umu-run"), PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", at("bin").display());
    unsafe { std::env::set_var("PATH", path) };
    let mode = |m: &str| std::fs::write(at("bin/mode"), m).unwrap();
    for name in ["setup.exe", "other.exe"] {
        std::fs::write(at(name), b"MZ Inno Setup Setup Data (99.0)").unwrap();
    }

    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .build()
        .unwrap();
    let call = |action: &str, input: Value| {
        engine
            .call(Caller::Window, action, input)
            .map_err(|e| e.to_string())
    };
    let run =
        |file: &str, name: &str| call("installer.run", json!({ "file": at(file), "name": name }));
    let conn = db::open(&db::path()).unwrap();
    let games = || call("library.list", json!({})).unwrap();
    let folder = at("Games/PC_Games/Custom/Disc");

    // tools without the game: not installed, and nothing is left of it
    mode("crash");
    let why = run("setup.exe", "Disc").unwrap_err();
    assert!(why.contains("error 253"), "{why}");
    assert!(!folder.exists());
    assert_eq!(games(), json!([]));

    // its unpacker crashes by chance: it's started again, from nothing
    mode("unlucky");
    let first = run("setup.exe", "Disc").unwrap();
    assert_eq!(
        std::fs::read_to_string(at("bin/tries")).unwrap(),
        "x\n".repeat(3)
    );
    mode("good");
    assert_eq!(first["program"], json!(folder.join("game.exe")));
    assert_eq!(first["programs"].as_array().unwrap().len(), 1);
    let id = first["id"].as_i64().unwrap();
    let why = run("other.exe", "Disc").unwrap_err();
    assert!(why.contains("already added"), "{why}");

    // uninstalled: a failed try leaves it as it was
    call("game.uninstall", json!({ "game": format!("#{id}") })).unwrap();
    assert!(!folder.exists());
    let own = || queries::own(&conn, id).unwrap().unwrap();
    let store_id = own().store_id;
    mode("crash");
    assert!(run("other.exe", "DISC").is_err());
    assert_eq!(own().installer, Some(at("setup.exe")));
    assert_eq!(games().as_array().unwrap().len(), 1);

    mode("good");
    let again = run("other.exe", "Disc").unwrap();
    assert_eq!(again["id"], json!(id));
    assert_eq!(own().store_id, store_id);
    assert_eq!(own().installer, Some(at("other.exe")));
    assert!(folder.join("game.exe").is_file());
    assert_eq!(games().as_array().unwrap().len(), 1);
}
