//! Repairs, updates and installs from a made-up server, in temporary folders.

use super::*;
use crate::fake::{Files, PIECE, Server, appends, hex, is, noise, write};

fn old() -> Files {
    Files::from([
        ("game.exe", noise(100_000, 1)),
        ("data/same.blk", noise(130_000, 2)),
        ("data/changed.blk", noise(PIECE * 5, 3)),
        ("data/gone/old.blk", noise(50_000, 4)),
        ("data/empty", Vec::new()),
        ("pkg_version", b"1.0".to_vec()),
    ])
}

/// The next version: a file grown, one with a piece changed, one that has another's pieces.
fn new() -> Files {
    let mut f = old();
    let was = old();
    f.get_mut("game.exe").unwrap().extend(noise(30_000, 5));
    f.get_mut("data/changed.blk").unwrap()[PIECE * 2 + 7] ^= 1;
    f.remove("data/gone/old.blk");
    let mut moved = noise(PIECE, 6);
    moved.extend(&was["data/same.blk"][..PIECE * 3]);
    f.insert("data/new/moved.blk", moved);
    f.insert("data/empty too", Vec::new());
    f.insert("pkg_version", b"1.1".to_vec());
    f
}

/// Does something with a [`Work`] on this folder; it's stopped when the server says so.
fn work<T>(
    server: &Server,
    dir: &Path,
    parts: &[Part],
    does: impl FnOnce(&Work) -> Result<T, String>,
) -> (Result<T, String>, (u64, u64)) {
    let far = Cell::new((0, 0));
    let at = |done, total| far.set((done, total));
    let stopped = || {
        let given = server.given.load(Relaxed);
        server.stop_after.is_some_and(|n| given >= n)
    };
    let progress = Progress::new(&at, &stopped);
    let result = does(&Work {
        dir,
        parts,
        web: server,
        progress: &progress,
    });
    (result, far.get())
}

#[test]
fn a_repair_downloads_only_the_damaged_pieces() {
    let server = Server::default();
    let parts = [server.version("1.0", &old())];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(dir, &old());
    fs::write(dir.join("my settings.ini"), "mine").unwrap();
    // nothing to do: nothing is written, nothing is asked for but the list
    let (mended, (done, total)) = work(&server, dir, &parts, |w| w.repair());
    assert_eq!(mended.unwrap(), Vec::<String>::new());
    assert!(done == total && total > 0);
    assert_eq!(server.pieces(), 0);
    is(dir, &old(), &["my settings.ini"]);
    // a byte changed, a file gone, one cut short, one too long, an empty one with something in it
    let mut bytes = old()["data/changed.blk"].clone();
    bytes[PIECE * 3] ^= 0xff;
    fs::write(dir.join("data/changed.blk"), bytes).unwrap();
    fs::remove_file(dir.join("pkg_version")).unwrap();
    fs::write(dir.join("game.exe"), &old()["game.exe"][..PIECE + 9]).unwrap();
    let mut longer = old()["data/same.blk"].clone();
    longer.push(0);
    fs::write(dir.join("data/same.blk"), longer).unwrap();
    fs::write(dir.join("data/empty"), "x").unwrap();
    let (mended, (done, total)) = work(&server, dir, &parts, |w| w.repair());
    assert_eq!(
        mended.unwrap(),
        [
            "data/changed.blk",
            "data/empty",
            "data/same.blk",
            "game.exe",
            "pkg_version"
        ]
    );
    assert_eq!(done, total);
    // one of changed.blk, the last two of game.exe, pkg_version's
    assert_eq!(server.pieces(), 4);
    is(dir, &old(), &["my settings.ini"]);
}

#[test]
fn an_update_reuses_what_is_there() {
    let server = Server::default();
    let had = Had {
        version: "1.0".into(),
        parts: vec![server.version("1.0", &old())],
        patches: vec![],
    };
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(dir, &old());
    fs::write(dir.join("data/my save"), "mine").unwrap();
    let recorded = Cell::new(0);
    let record = || {
        // the version is noted before the mark goes
        assert!(half_changed(dir) || recorded.get() > 0);
        recorded.set(recorded.get() + 1);
        Ok(())
    };
    let (r, (done, total)) = work(&server, dir, &parts, |w| w.update(Some(&had), &record));
    r.unwrap();
    assert_eq!((done, recorded.get()), (total, 1));
    is(dir, &new(), &["data/my save"]);
    assert!(!dir.join("data/gone").exists());
    // game.exe's last two, one of changed.blk, one of moved.blk, pkg_version's
    assert_eq!(server.pieces(), 5);
    // once more, with nothing known of what's there: every file is looked at, none is needed
    let (r, _) = work(&server, dir, &parts, |w| w.update(None, &record));
    r.unwrap();
    assert_eq!((server.pieces(), recorded.get()), (0, 2));
    is(dir, &new(), &["data/my save"]);
}

#[test]
fn an_update_from_a_version_nobody_knows_checks_everything() {
    let server = Server::default();
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    // no version, and one whose list isn't on the server any more
    let gone = Had {
        version: "0.1".into(),
        parts: vec![Part {
            list: "https://x/list/gone".into(),
            sum: "0".repeat(32),
            folder: "https://x/pieces/".into(),
        }],
        patches: vec![],
    };
    for had in [None, Some(&gone)] {
        write(d.path(), &old());
        let (r, _) = work(&server, d.path(), &parts, |w| w.update(had, &|| Ok(())));
        r.unwrap();
        // what the old version had and the new hasn't isn't known: it stays
        is(d.path(), &new(), &["data/gone/old.blk"]);
    }
}

#[test]
fn old_files_that_arent_what_they_should_be_dont_spoil_an_update() {
    let server = Server::default();
    let had = Had {
        version: "1.0".into(),
        parts: vec![server.version("1.0", &old())],
        patches: vec![server.patches(
            "1.0",
            &[(
                "game.exe",
                Some(("game.exe", 100_000)),
                appends(&old()["game.exe"], &noise(30_000, 5)),
            )],
        )],
    };
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    let mut wrong = old();
    // the pieces to reuse and the file to patch: right in size, not in what's in them
    wrong.get_mut("data/changed.blk").unwrap()[3] ^= 1;
    wrong.get_mut("game.exe").unwrap()[3] ^= 1;
    write(d.path(), &wrong);
    let (r, (done, total)) = work(&server, d.path(), &parts, |w| {
        w.update(Some(&had), &|| Ok(()))
    });
    r.unwrap();
    assert_eq!(done, total);
    is(d.path(), &new(), &[]);
}

#[test]
fn a_patch_is_used_when_its_smaller() {
    let server = Server::default();
    let added = noise(30_000, 5);
    let had = Had {
        version: "1.0".into(),
        parts: vec![server.version("1.0", &old())],
        patches: vec![server.patches(
            "1.0",
            &[
                (
                    "game.exe",
                    Some(("game.exe", 100_000)),
                    appends(&old()["game.exe"], &added),
                ),
                // whole, and as a patch of nothing; the first is smaller than the piece it needs
                ("pkg_version", None, b"1.1".to_vec()),
                (
                    "data/new/moved.blk",
                    None,
                    appends(b"", &new()["data/new/moved.blk"]),
                ),
            ],
        )],
    };
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &old());
    let (r, (done, total)) = work(&server, d.path(), &parts, |w| {
        w.update(Some(&had), &|| Ok(()))
    });
    r.unwrap();
    assert_eq!(done, total);
    is(d.path(), &new(), &[]);
    // one of changed.blk, one of moved.blk (its patch is the whole file)
    assert_eq!(server.pieces(), 2);
}

#[test]
fn a_patch_that_doesnt_work_is_no_trouble() {
    for damage in ["the patch", "the list", "the server"] {
        let server = Server::default();
        let mut patch = appends(&old()["game.exe"], &noise(30_000, 5));
        if damage == "the patch" {
            let at = patch.len() - 10;
            patch[at] ^= 1;
        }
        let mut had = Had {
            version: "1.0".into(),
            parts: vec![server.version("1.0", &old())],
            patches: vec![
                server.patches("1.0", &[("game.exe", Some(("game.exe", 100_000)), patch)]),
            ],
        };
        match damage {
            "the list" => had.patches[0].sum = hex([7; 16]),
            "the server" => {
                lock(&server.files).remove("https://x/diffs/patches_1");
            }
            _ => {}
        }
        let parts = [server.version("1.1", &new())];
        let d = tempfile::tempdir().unwrap();
        write(d.path(), &old());
        let (r, _) = work(&server, d.path(), &parts, |w| {
            w.update(Some(&had), &|| Ok(()))
        });
        r.unwrap();
        is(d.path(), &new(), &[]);
        assert_eq!(server.pieces(), 5, "{damage}");
    }
}

/// Stopped again and again, at any point: the game is the old version until the end, and each time
/// goes on from the last.
#[test]
fn an_update_stopped_halfway_goes_on() {
    let mut server = Server::default();
    let had = Had {
        version: "1.0".into(),
        parts: vec![server.version("1.0", &old())],
        patches: vec![server.patches(
            "1.0",
            &[(
                "game.exe",
                Some(("game.exe", 100_000)),
                appends(&old()["game.exe"], &noise(30_000, 5)),
            )],
        )],
    };
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(dir, &old());
    let lists: usize = lock(&server.files)
        .iter()
        .filter(|(u, _)| u.contains("list"))
        .map(|(_, b)| b.len())
        .sum();
    let mut times = 0;
    loop {
        // a little further each time
        server.given = AtomicU64::new(0);
        server.stop_after = Some(lists as u64 + 20_000 * times);
        let (r, _) = work(&server, dir, &parts, |w| w.update(Some(&had), &|| Ok(())));
        times += 1;
        match r {
            Ok(()) => break,
            Err(why) => assert_eq!(why, STOPPED),
        }
        assert!(!half_changed(dir));
        for (name, bytes) in old() {
            assert!(fs::read(dir.join(name)).unwrap() == bytes, "{name}");
        }
        assert!(times < 40);
    }
    assert!(times > 1);
    is(dir, &new(), &[]);
}

#[test]
fn an_update_can_be_downloaded_ahead() {
    let server = Server::default();
    let had = Had {
        version: "1.0".into(),
        parts: vec![server.version("1.0", &old())],
        patches: vec![],
    };
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(dir, &old());
    let (r, _) = work(&server, dir, &parts, |w| w.prepare(Some(&had)));
    r.unwrap();
    assert!(!half_changed(dir));
    for (name, bytes) in old() {
        assert!(fs::read(dir.join(name)).unwrap() == bytes, "{name}");
    }
    // a repair of the old version in between leaves it alone
    let (r, _) = work(&server, dir, &had.parts, |w| w.repair());
    assert!(r.unwrap().is_empty());
    server.pieces();
    let (r, _) = work(&server, dir, &parts, |w| w.update(Some(&had), &|| Ok(())));
    r.unwrap();
    assert_eq!(server.pieces(), 0);
    is(dir, &new(), &[]);
    // and what's ahead can be thrown away
    let (r, _) = work(&server, dir, &had.parts, |w| w.prepare(None));
    r.unwrap();
    assert!(dir.join(FOLDER).exists());
    discard(dir).unwrap();
    is(dir, &new(), &[]);
}

/// The computer went off while the files were being replaced: the update finds out what's new
/// already and does the rest, also when a newer version came out since.
#[test]
fn files_half_replaced_are_seen_through() {
    let mut newest = new();
    newest.insert("pkg_version", b"1.2".to_vec());
    // of the same size as in 1.1, so only a look inside tells
    newest.get_mut("data/changed.blk").unwrap()[1] ^= 1;
    for wanted in [new(), newest] {
        let server = Server::default();
        let had = Had {
            version: "1.0".into(),
            parts: vec![server.version("1.0", &old())],
            patches: vec![],
        };
        let halfway = [server.version("1.1", &new())];
        let parts = [server.version("wanted", &wanted)];
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        write(dir, &old());
        fs::write(dir.join("data/changed.blk"), &new()["data/changed.blk"]).unwrap();
        fs::write(dir.join("game.exe"), &new()["game.exe"]).unwrap();
        fs::create_dir(dir.join(FOLDER)).unwrap();
        let (id, _) = work(&server, dir, &halfway, |w| Ok(w.id()));
        fs::write(dir.join(FOLDER).join(CHANGING), id.unwrap()).unwrap();
        assert!(half_changed(dir));
        // nothing else can be done to it
        assert!(work(&server, dir, &had.parts, |w| w.repair()).0.is_err());
        assert!(discard(dir).is_err());
        let (r, _) = work(&server, dir, &parts, |w| w.update(Some(&had), &|| Ok(())));
        r.unwrap();
        is(dir, &wanted, &[]);
    }
}

#[test]
fn files_replaced_one_by_one_give_the_same() {
    let mut server = Server::default();
    let parts = [server.version("1.1", &new())];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    write(dir, &old());
    let nearby = Nearby::new();
    let id = "x".to_string();
    let at = dir.join(FOLDER).join(&id);
    let meter = Meter::default();
    let shop = Shop {
        dir,
        at: &at,
        web: &server,
        nearby: &nearby,
        meter: &meter,
        id,
        one_by_one: true,
    };
    let (builds, _) = work(&server, dir, &parts, |w| {
        Ok(w.builds(w.lists(&parts, &meter)?, &nearby, None))
    });
    for b in builds.unwrap() {
        for p in 0..b.file.pieces.len() {
            shop.piece_of(&b, p).unwrap();
        }
        if b.file.pieces.is_empty() {
            shop.empty(&b).unwrap();
        }
        // it's in the game at once
        assert!(fs::read(dir.join(&b.file.name)).unwrap() == new()[&*b.file.name]);
    }
    server.stop_after = None;
}

#[test]
fn an_install_goes_on_through_a_bad_connection() {
    let server = Server {
        breaks_off: Some(17_000),
        ..Server::default()
    };
    let parts = [
        server.version("a", &old()),
        // a voice language: a list of its own
        server.version("b", &Files::from([("audio/en.pck", noise(90_000, 9))])),
    ];
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("Game");
    let (r, (done, total)) = work(&server, &dir, &parts, |w| w.install(&|| Ok(())));
    r.unwrap();
    assert_eq!(done, total);
    let mut all = old();
    all.insert("audio/en.pck", noise(90_000, 9));
    is(&dir, &all, &[]);
}

#[test]
fn what_comes_damaged_never_gets_into_the_game() {
    let server = Server::default();
    let parts = [server.version("1.0", &old())];
    for (url, bytes) in lock(&server.files).iter_mut() {
        if url.contains("/pieces/") {
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        }
    }
    let d = tempfile::tempdir().unwrap();
    let (r, _) = work(&server, d.path(), &parts, |w| w.install(&|| Ok(())));
    assert!(
        r.unwrap_err()
            .ends_with("a piece of it keeps coming damaged.")
    );
    assert!(!d.path().join("game.exe").exists());
    // a list that isn't the one the manifest means
    let mut wrong = parts.clone();
    wrong[0].sum = hex([1; 16]);
    let (r, _) = work(&server, d.path(), &wrong, |w| w.install(&|| Ok(())));
    assert_eq!(r.unwrap_err(), "The game's list of files came damaged.");
}
