//! A store's tool makes another version of a game in a copy of its folder, and the two change places.

use ludrift_core::beside::Beside;
use ludrift_core::trade::{Trade, Write, write_down};
use ludrift_core::versions::{self, Build};
use ludrift_core::{Progress, STOPPED};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn build(id: &str) -> Build {
    Build {
        id: id.into(),
        ..Default::default()
    }
}

fn put(game: &Path, at: &str, inside: &str) {
    let p = game.join(at);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, inside).unwrap();
}

fn trade<'a>(game: &Path, now: &str, keep: bool, write: Write<'a>) -> Trade<'a> {
    Trade {
        store: "gog",
        id: "1",
        beside: Beside::of(game).unwrap(),
        now: build(now),
        record: json!({ "build": now }),
        keep,
        write,
    }
}

#[test]
fn a_tool_makes_another_version_beside_the_game() {
    let d = tempfile::tempdir().unwrap();
    // the only test in this program: nothing else reads it meanwhile
    unsafe { std::env::set_var("LUDRIFT_DATA_DIR", d.path().join("data")) };
    let game: PathBuf = d.path().join("GOG/A Game");
    put(&game, "game.exe", "two");
    put(&game, "only-two.pak", "two");
    put(&game, "save", "first save");
    let store = RefCell::new(json!({ "build": "2" }));
    let write = |v: &Value| {
        *store.borrow_mut() = v.clone();
        Ok(())
    };
    let read = |at: &str| std::fs::read_to_string(game.join(at)).ok();
    let quiet = Progress::new(&|_, _| {}, &|| false);

    // stopped half way: the game is as it was, and what was done is there the next time
    let older = trade(&game, "2", true, &write);
    let stopped = older.make("1", true, &quiet, &|next| {
        put(next, "game.exe", "one");
        put(next, "../tool/state", "half way");
        Err(STOPPED.into())
    });
    assert_eq!(stopped, Err(STOPPED.into()));
    assert_eq!(read("game.exe").as_deref(), Some("two"));
    assert_eq!(*store.borrow(), json!({ "build": "2" }));
    // the player goes on playing until then
    std::thread::sleep(Duration::from_millis(20));
    put(&game, "save", "second save");
    let went_on = Cell::new(false);
    older
        .make("1", true, &quiet, &|next| {
            went_on.set(next.join("../tool/state").exists());
            std::fs::remove_file(next.join("only-two.pak")).unwrap();
            Ok((build("1"), json!({ "build": "1" })))
        })
        .unwrap();
    assert!(went_on.get());
    assert_eq!(read("game.exe").as_deref(), Some("one"));
    assert_eq!(read("only-two.pak"), None);
    assert_eq!(read("save").as_deref(), Some("second save"));
    assert_eq!(*store.borrow(), json!({ "build": "1" }));
    let r = versions::record("gog", "1");
    assert!(r.stay && r.on.is_none());
    assert_eq!(
        (r.seen[0].id.as_str(), r.kept[0].build.id.as_str()),
        ("1", "2")
    );
    // of the tool's own files, nothing is kept
    assert!(!r.kept[0].folder.join("tool").exists());

    // back to the one that was kept: today's saves come along
    std::thread::sleep(Duration::from_millis(1100));
    put(&game, "save", "third save");
    // the store's record can't be written: all as it was, and it's still kept
    let full: Write = &|v: &Value| match v["build"] == "2" {
        true => Err("a full drive".into()),
        false => Ok(()),
    };
    let kept = || versions::record("gog", "1").kept[0].clone();
    let fails = trade(&game, "1", false, full).back(kept(), false);
    assert!(fails.is_err());
    assert_eq!(read("game.exe").as_deref(), Some("one"));
    assert!(kept().folder.join("files/game.exe").exists());
    trade(&game, "1", false, &write)
        .back(kept(), false)
        .unwrap();
    assert_eq!(read("game.exe").as_deref(), Some("two"));
    assert_eq!(read("only-two.pak").as_deref(), Some("two"));
    assert_eq!(read("save").as_deref(), Some("third save"));
    assert_eq!(*store.borrow(), json!({ "build": "2" }));
    let r = versions::record("gog", "1");
    assert!(!r.stay && r.kept.is_empty());
    assert!(!d.path().join("GOG/.ludrift-versions").exists());

    // what a cut-off change left can't be read: nothing is written
    let bad = write_down("gog", "1", &write, &json!("was"), json!({ "now": 5 }));
    assert!(bad.is_err());
    assert_eq!(*store.borrow(), json!({ "build": "2" }));
}
