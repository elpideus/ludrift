//! A game's prefix is deleted only when no other game uses it. One test: the folders are the
//! process's.

use ludrift_core::{Caller, Engine};
use ludrift_library::{LibraryModule, db, queries, umu};
use serde_json::{Value, json};

#[test]
fn a_prefix_another_game_uses_stays() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .build()
        .unwrap();
    let call = |name: &str, game: i64| -> Result<Value, String> {
        engine
            .call(Caller::Window, name, json!({ "game": format!("#{game}") }))
            .map_err(|e| e.to_string())
    };
    let conn = db::open(&db::path()).unwrap();
    let prefix = umu::prefix_dir("Disc");
    assert!(prefix.starts_with(d.path()));
    let folder = prefix.join("drive_c/Program Files/Disc");
    let make = || {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("game.exe"), vec![0u8; 5000]).unwrap();
        std::fs::write(prefix.join("system.reg"), vec![0u8; 300]).unwrap();
    };
    make();
    let disc = queries::new_custom(&conn, "Disc").unwrap();
    let id = queries::own(&conn, disc).unwrap().unwrap().store_id;
    queries::set_program(&conn, &id, &folder.join("game.exe"), &[], None).unwrap();
    queries::set_folder(&conn, &id, Some(&folder)).unwrap();
    queries::set_place(&conn, &id, Some(&folder), Some(5000)).unwrap();

    // what Uninstall deletes by itself isn't counted
    let rest = call("prefix.rest", disc).unwrap();
    assert_eq!(
        (&rest["size_bytes"], &rest["shared_with"]),
        (&json!(300), &json!([]))
    );

    let shared = |with: &str| {
        assert_eq!(
            call("prefix.rest", disc).unwrap()["shared_with"],
            json!([with])
        );
        let why = call("prefix.delete", disc).unwrap_err();
        assert!(why.contains(with), "{why}");
        assert!(prefix.join("system.reg").is_file());
    };
    // a name that comes to the same folder
    let twin = queries::add_custom(&conn, "Twin", "/bin/true", &[], None).unwrap();
    // (adding one by hand refuses such a name; a store's can have it)
    conn.execute("UPDATE games SET name = 'Disc!' WHERE id = ?1", [twin])
        .unwrap();
    assert_ne!(twin, disc);
    shared("Disc!");
    queries::remove_custom(&conn, twin).unwrap();
    // a program in it
    let tool = folder.join("tool.exe").display().to_string();
    let tool = queries::add_custom(&conn, "Tool", &tool, &[], None).unwrap();
    shared("Tool");
    queries::remove_custom(&conn, tool).unwrap();
    // another game's settings
    let games = ludrift_settings::paths::Paths::new().games();
    assert!(games.starts_with(d.path()));
    std::fs::create_dir_all(&games).unwrap();
    let file = games.join("other.toml");
    let text = |name: &str| {
        let env = format!("WINEPREFIX={}", prefix.display());
        format!("[game]\nname = \"{name}\"\n[settings]\nenv = \"{env}\"\n")
    };
    std::fs::write(&file, text("Other")).unwrap();
    shared("Other");
    // its own don't count
    std::fs::write(&file, text("Disc")).unwrap();
    // nor does a game whose folder only starts the same
    queries::add_custom(&conn, "Disc 2", "/bin/true", &[], None).unwrap();

    call("game.uninstall", disc).unwrap();
    assert!(!folder.exists() && prefix.join("system.reg").is_file());
    assert_eq!(call("prefix.rest", disc).unwrap()["size_bytes"], 300);
    call("prefix.delete", disc).unwrap();
    assert!(!prefix.exists());
    assert_eq!(call("prefix.rest", disc).unwrap(), Value::Null);
    call("game.remove", disc).unwrap();
}
