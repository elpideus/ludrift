//! Games looked after in temporary folders, with a made-up server, manifest and Twintail database.

use super::*;
use ludrift_sophon::fake::{Files, Server, is, noise, write};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::fs;
use std::sync::atomic::Ordering::Relaxed;

const VOICE: &str = "GenshinImpact_Data/StreamingAssets/AudioAssets/English(US)/1.pck";
const JAPANESE: &str = "GenshinImpact_Data/StreamingAssets/AudioAssets/Japanese/1.pck";
const TOLD: &str = "GenshinImpact_Data/Persistent/audio_lang_14";
const SHOT: &str = "ScreenShot/a.png";

fn game(version: u32) -> Files {
    let mut f = Files::from([
        ("GenshinImpact.exe", noise(90_000, 1)),
        ("GenshinImpact_Data/same.blk", noise(130_000, 2)),
        (
            "GenshinImpact_Data/changed.blk",
            noise(100_000, 10 + version),
        ),
        ("pkg_version", format!("1.{version}").into_bytes()),
    ]);
    if version == 0 {
        f.insert("GenshinImpact_Data/old.blk", noise(10, 3));
    }
    f
}

fn voice(name: &'static str, version: u32) -> Files {
    let seed = 100 + name.len() as u32 * 10 + version;
    Files::from([(name, noise(60_000, seed))])
}

fn and(a: &Files, b: &Files) -> Files {
    let mut f = a.clone();
    f.extend(b.clone());
    f
}

/// A server, the manifest of a game on it, and the places Ludrift keeps things.
struct World {
    d: tempfile::TempDir,
    server: Server,
    manifest: RefCell<Value>,
    libraries: Vec<PathBuf>,
    twintail_runs: Cell<bool>,
}

impl World {
    /// Versions 1.0 to 1.`newest`, the newest first.
    fn new(newest: u32) -> World {
        let d = tempfile::tempdir().unwrap();
        let world = World {
            server: Server::default(),
            manifest: RefCell::default(),
            libraries: vec![d.path().join("one"), d.path().join("two")],
            twintail_runs: Cell::new(false),
            d,
        };
        world.offers(newest, None);
        world
    }

    fn version(&self, n: u32) -> Value {
        let list = |name: &str, files: &Files, more: Value| {
            let p = self.server.version(name, files);
            let mut v = json!({
                "file_url": p.list, "file_hash": p.sum, "file_path": p.folder,
                "compressed_size": "1000", "region_code": "",
            });
            let more = more.as_object().unwrap().clone();
            v.as_object_mut().unwrap().extend(more);
            v
        };
        let elsewhere = Files::from([("other region", b"no".to_vec())]);
        json!({
            "metadata": {
                "version": format!("1.{n}"),
                "versioned_name": format!("GenshinImpact 1.{n} (Global)"),
            },
            "assets": { "game_icon": format!("https://x/icon{n}"), "game_background": "file:///x" },
            "game": { "diff": [], "full": [
                list(&format!("game{n}"), &game(n), json!({})),
                list("elsewhere", &elsewhere, json!({ "region_code": "jp_official" })),
            ]},
            "audio": { "diff": [], "full": [
                list(&format!("en{n}"), &voice(VOICE, n), json!({ "language": "en-us" })),
                list(&format!("ja{n}"), &voice(JAPANESE, n), json!({ "language": "ja-jp" })),
            ]},
        })
    }

    fn offers(&self, newest: u32, ahead: Option<u32>) {
        let versions: Vec<Value> = (0..=newest).rev().map(|n| self.version(n)).collect();
        *self.manifest.borrow_mut() = json!({
            "biz": "hk4e_global",
            "latest_version": format!("1.{newest}"),
            "paths": { "exe_filename": "GenshinImpact.exe", "screenshot_dir": "ScreenShot" },
            "game_versions": versions,
            "extra": { "preload": ahead.map_or(json!({}), |n| self.version(n)) },
        });
    }

    fn with<T>(&self, f: impl FnOnce(&Desk) -> T) -> T {
        f(&Desk {
            db: &self.d.path().join("data/storage.db"),
            records: &self.d.path().join("records"),
            libraries: &self.libraries,
            web: &self.server,
            manifest: &|s| {
                assert_eq!(
                    (s.repo.as_str(), s.file.as_str()),
                    (MANIFESTS, "hk4e_global.json")
                );
                Ok(self.manifest.borrow().clone())
            },
            twintail_runs: &|| self.twintail_runs.get(),
        })
    }

    /// Does some work; it's stopped when the server says so.
    fn work<T>(&self, f: impl FnOnce(&Desk, &Progress) -> Result<T, String>) -> Result<T, String> {
        let stopped = || {
            let given = self.server.given.load(Relaxed);
            self.server.stop_after.is_some_and(|n| given >= n)
        };
        self.with(|d| f(d, &Progress::new(&|_, _| (), &stopped)))
    }

    fn games(&self) -> Vec<StoreGame> {
        let db = self.d.path().join("data/storage.db");
        let newest = |_: &Source| latest_of(&self.manifest.borrow());
        let mut all = crate::games(&db, &newest).unwrap();
        self.with(|d| d.add_to(&mut all, &newest));
        all
    }

    fn folder(&self, library: usize) -> PathBuf {
        self.libraries[library].join("PC_Games/Twintail/Genshin Impact")
    }

    /// Twintail installed the game's 1.`n`, in the first library.
    fn by_twintail(&self, n: u32) -> &'static str {
        let db = self.d.path().join("data/storage.db");
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE repository (id TEXT, github_id TEXT);
             CREATE TABLE manifest (id TEXT, repository_id TEXT, display_name TEXT, filename TEXT);
             CREATE TABLE install (id TEXT PRIMARY KEY, manifest_id TEXT, version TEXT, name TEXT,
                directory TEXT, game_icon TEXT, game_background TEXT, ignore_updates bool,
                use_xxmi bool, use_fps_unlock bool, runner_prefix_path TEXT, region_code TEXT,
                graphics_api TEXT, sort_order INTEGER, last_played_time TEXT, total_playtime INTEGER);
             INSERT INTO repository VALUES ('r1', 'TwintailTeam/game-manifests');
             INSERT INTO manifest VALUES ('m1', 'r1', 'GenshinImpact (Global)', 'hk4e_global.json');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO install VALUES ('01a1-ff', 'm1', ?1, 'GenshinImpact', ?2, 'https://x/i',
                'https://x/b', 0, 0, 0, '', 'glb_official', '', 0, '1800000000', 7200)",
            params![format!("1.{n}"), self.folder(0).display().to_string()],
        )
        .unwrap();
        write(&self.folder(0), &game(n));
        "01a1-ff"
    }

    fn row(&self) -> Option<Install> {
        row(&self.d.path().join("data/storage.db"), "01a1-ff").unwrap()
    }
}

fn voices(of: &[&str]) -> Vec<String> {
    of.iter().map(|v| v.to_string()).collect()
}

#[test]
fn twintails_game_is_updated_and_twintail_knows() {
    let w = World::new(1);
    let id = w.by_twintail(0);
    fs::write(w.folder(0).join("mine"), "mine").unwrap();
    assert!(w.with(|d| d.keeps(id)));
    assert_eq!(w.games()[0].update.as_deref(), Some("1.1"));
    // not while Twintail could do the same
    w.twintail_runs.set(true);
    let e = w.work(|d, p| d.update(id, p)).unwrap_err();
    assert!(e.starts_with("Twintail is open"), "{e}");
    is(&w.folder(0), &game(0), &["mine"]);
    w.twintail_runs.set(false);

    w.work(|d, p| d.update(id, p)).unwrap();
    is(&w.folder(0), &game(1), &["mine"]);
    let row = w.row().unwrap();
    assert_eq!(
        (row.version.as_str(), row.name.as_str()),
        ("1.1", "GenshinImpact 1.1 (Global)")
    );
    assert_eq!((w.games().len(), &w.games()[0].update), (1, &None));
    // nothing was chosen for it: there's nothing to remember
    assert!(!w.d.path().join("records").exists());

    // damaged, and mended as the version it is
    fs::write(w.folder(0).join("GenshinImpact.exe"), "broken").unwrap();
    w.offers(2, None);
    w.work(|d, p| d.repair(id, p)).unwrap();
    is(&w.folder(0), &game(1), &["mine"]);
}

#[test]
fn a_game_isnt_made_where_its_drive_is_missing() {
    let w = World::new(1);
    let id = w.by_twintail(0);
    fs::remove_dir_all(w.folder(0)).unwrap();
    for there in [false, true] {
        if there {
            fs::create_dir_all(w.folder(0)).unwrap();
        }
        for e in [
            w.work(|d, p| d.update(id, p)),
            w.work(|d, p| d.repair(id, p)),
            w.work(|d, p| d.move_to(id, &w.libraries[1], p)),
        ] {
            let e = e.unwrap_err();
            assert!(e.ends_with("Is its drive connected?"), "{e}");
        }
    }
    // the whole drive: it isn't forgotten
    fs::remove_dir_all(&w.libraries[0]).unwrap();
    w.with(|d| d.uninstall(id, None)).unwrap_err();
    assert!(w.row().is_some());
}

#[test]
fn an_older_list_of_versions_changes_nothing() {
    let w = World::new(1);
    let id = w.by_twintail(2);
    assert_eq!(w.games()[0].update, None);
    let e = w.work(|d, p| d.update(id, p)).unwrap_err();
    assert!(e.contains("ends at 1.1"), "{e}");
    let e = w.work(|d, p| d.repair(id, p)).unwrap_err();
    assert!(e.contains("no list of the files of version 1.2"), "{e}");
    is(&w.folder(0), &game(2), &[]);
}

#[test]
fn a_game_is_installed_updated_and_uninstalled_without_twintail() {
    let w = World::new(0);
    assert!(w.with(|d| d.add("minecraft")).is_err());
    let id = w.with(|d| d.add("hk4e_global")).unwrap();
    assert_eq!(id, "hk4e_global");
    assert_eq!(w.with(|d| d.add("hk4e_global")).unwrap(), id);
    let of = |w: &World| w.games().remove(0);
    let g = of(&w);
    assert_eq!((g.name.as_str(), g.installed), ("Genshin Impact", false));
    // only a picture on the internet is one
    assert_eq!(g.art.icon.as_deref(), Some("https://x/icon0"));
    assert_eq!((g.art.hero, g.install_dir, g.update), (None, None, None));
    let (i, about) = w.with(|d| d.install_of(&id)).unwrap();
    assert!(crate::own_start(&i, &about, None).is_err());

    w.with(|d| d.choose_voices(&id, &voices(&["en-us"])))
        .unwrap();
    w.with(|d| d.choose_voices(&id, &voices(&["klingon"])))
        .unwrap_err();
    // a folder that has something isn't touched
    write(&w.folder(1), &Files::from([("mine", b"mine".to_vec())]));
    let e = w
        .work(|d, p| d.install(&id, &w.libraries[1], p))
        .unwrap_err();
    assert!(e.contains("has files already"), "{e}");
    w.work(|d, p| d.install(&id, &w.libraries[0], p)).unwrap();
    is(&w.folder(0), &and(&game(0), &voice(VOICE, 0)), &[TOLD]);
    let told = || fs::read_to_string(w.folder(0).join(TOLD)).unwrap();
    assert_eq!(told(), "English(US)");
    let g = of(&w);
    assert_eq!((g.installed, g.install_dir), (true, Some(w.folder(0))));
    let e = w
        .work(|d, p| d.install(&id, &w.libraries[1], p))
        .unwrap_err();
    assert_eq!(e, "It's installed already.");

    // it starts from its own record, unless a newer version is out
    let (i, about) = w.with(|d| d.install_of(&id)).unwrap();
    let cmd = crate::own_start(&i, &about, Some("1.0".into())).unwrap();
    assert_eq!(cmd.program, w.folder(0).join("GenshinImpact.exe"));
    assert!(cmd.is_game_process);
    let e = crate::own_start(&i, &about, Some("1.1".into())).unwrap_err();
    assert!(e.starts_with("Version 1.1 is out"), "{e}");

    // the update brings the other voices too; the game downloaded one itself meanwhile
    fs::write(w.folder(0).join(TOLD), "English(US)\r\nKorean\r\n").unwrap();
    w.offers(1, None);
    assert_eq!(of(&w).update.as_deref(), Some("1.1"));
    w.with(|d| d.choose_voices(&id, &voices(&["ja-jp"])))
        .unwrap();
    let choice = w.with(|d| d.voices(&id)).unwrap();
    let brief = |v: &Voice| (v.id.clone(), v.bytes, v.wanted, v.here, v.games_own);
    assert_eq!(
        choice.iter().map(brief).collect::<Vec<_>>(),
        [
            ("en-us".into(), 1000, false, true, false),
            ("ja-jp".into(), 1000, true, false, false)
        ]
    );
    w.work(|d, p| d.update(&id, p)).unwrap();
    is(&w.folder(0), &and(&game(1), &voice(JAPANESE, 1)), &[TOLD]);
    assert_eq!(told(), "Korean\nJapanese");
    assert_eq!(of(&w).update, None);
    assert_eq!(of(&w).art.icon.as_deref(), Some("https://x/icon1"));

    // only the voice is downloaded when only that changes
    w.server.pieces();
    w.with(|d| d.choose_voices(&id, &voices(&["ja-jp", "en-us"])))
        .unwrap();
    w.work(|d, p| d.update(&id, p)).unwrap();
    assert_eq!(w.server.pieces(), 2);

    // uninstalled: the player's pictures stay, and it can be installed there again
    write(&w.folder(0), &Files::from([(SHOT, b"me".to_vec())]));
    w.with(|d| d.uninstall(&id, None)).unwrap();
    let shot = Files::from([(SHOT, b"me".to_vec())]);
    is(&w.folder(0), &shot, &[]);
    let g = of(&w);
    assert_eq!((g.installed, g.install_dir, g.update), (false, None, None));
    let wanted: Vec<bool> = w
        .with(|d| d.voices(&id))
        .unwrap()
        .iter()
        .map(|v| v.wanted)
        .collect();
    assert_eq!(wanted, [true, true]);
    w.with(|d| d.choose_voices(&id, &[])).unwrap();
    w.work(|d, p| d.install(&id, &w.libraries[0], p)).unwrap();
    is(&w.folder(0), &and(&game(1), &shot), &[]);
}

#[test]
fn an_install_goes_on_in_another_library() {
    let mut w = World::new(0);
    let id = w.with(|d| d.add("hk4e_global")).unwrap();
    w.with(|d| d.choose_voices(&id, &[])).unwrap();
    assert_eq!(w.with(|d| d.leftover(&id)), None);
    w.server.stop_after = Some(200_000);
    let e = w.work(|d, p| d.install(&id, &w.libraries[0], p));
    assert_eq!(e.unwrap_err(), ludrift_core::STOPPED);
    let left = w.with(|d| d.leftover(&id)).unwrap();
    assert_eq!(left.folder, w.folder(0));
    assert!(left.bytes > 40_000, "{}", left.bytes);
    assert!(!w.games()[0].installed);
    w.server.stop_after = None;
    w.server.pieces();
    w.work(|d, p| d.install(&id, &w.libraries[1], p)).unwrap();
    is(&w.folder(1), &game(0), &[]);
    // not all of its nine pieces again
    assert!(w.server.pieces() < 9);
    assert!(!w.folder(0).exists());
    assert_eq!(w.with(|d| d.leftover(&id)), None);
}

#[test]
fn what_a_stopped_install_left_is_deleted() {
    let mut w = World::new(0);
    let id = w.with(|d| d.add("hk4e_global")).unwrap();
    write(&w.folder(0), &Files::from([(SHOT, b"me".to_vec())]));
    w.server.stop_after = Some(100_000);
    w.work(|d, p| d.install(&id, &w.libraries[0], p))
        .unwrap_err();
    w.with(|d| d.discard(&id)).unwrap();
    is(&w.folder(0), &Files::new(), &[SHOT]);
    assert_eq!(w.with(|d| d.leftover(&id)), None);
    // never an installed game
    w.server.stop_after = None;
    w.work(|d, p| d.install(&id, &w.libraries[0], p)).unwrap();
    w.with(|d| d.discard(&id)).unwrap_err();
    assert!(w.folder(0).join("GenshinImpact.exe").is_file());
}

#[test]
fn twintails_game_moves_and_is_uninstalled() {
    let w = World::new(0);
    let id = w.by_twintail(0);
    write(&w.folder(0), &Files::from([(SHOT, b"me".to_vec())]));
    // already in the library: it isn't added a second time
    assert_eq!(w.with(|d| d.add("hk4e_global")).unwrap(), id);
    w.work(|d, p| d.move_to(id, &w.libraries[1], p)).unwrap();
    assert!(!w.folder(0).exists());
    assert_eq!(w.row().unwrap().directory, w.folder(1));

    let was = w.games().remove(0);
    w.with(|d| d.uninstall(id, Some(&was))).unwrap();
    is(&w.folder(1), &Files::new(), &[SHOT]);
    assert!(w.row().is_none());
    // Ludrift has it now, as it was
    let g = w.games().remove(0);
    assert_eq!((g.id.as_str(), g.installed), (id, false));
    assert_eq!(
        (g.name, g.playtime_minutes, g.last_played, g.art),
        (was.name, 120, Some(1_800_000_000), was.art)
    );
    w.work(|d, p| d.install(id, &w.libraries[1], p)).unwrap();
    is(&w.folder(1), &game(0), &[SHOT]);
    assert!(w.games()[0].installed);
}

#[test]
fn a_game_elsewhere_isnt_deleted() {
    let w = World::new(0);
    let id = w.by_twintail(0);
    let conn = Connection::open(w.d.path().join("data/storage.db")).unwrap();
    let elsewhere = w.d.path().join("Documents");
    write(&elsewhere, &game(0));
    conn.execute(
        "UPDATE install SET directory = ?1",
        [elsewhere.display().to_string()],
    )
    .unwrap();
    let e = w.with(|d| d.uninstall(id, None)).unwrap_err();
    assert!(e.ends_with("isn't in one of Ludrift's libraries."), "{e}");
    is(&elsewhere, &game(0), &[]);
    assert!(w.row().is_some());
}

#[test]
fn a_version_is_downloaded_before_its_out() {
    let w = World::new(0);
    let id = w.by_twintail(0);
    assert_eq!(w.with(|d| d.ahead(id)).unwrap(), None);
    w.work(|d, p| d.prepare(id, p)).unwrap_err();
    w.offers(0, Some(1));
    assert_eq!(
        w.with(|d| d.ahead(id)).unwrap(),
        Some(("1.1".into(), false))
    );
    w.work(|d, p| d.prepare(id, p)).unwrap();
    assert_eq!(w.with(|d| d.ahead(id)).unwrap(), Some(("1.1".into(), true)));
    // the game is as it was, and still starts
    assert_eq!(
        (w.row().unwrap().version.as_str(), &w.games()[0].update),
        ("1.0", &None)
    );
    for (name, bytes) in game(0) {
        assert!(fs::read(w.folder(0).join(name)).unwrap() == bytes, "{name}");
    }
    // it's out: nothing is left to download
    w.offers(1, None);
    w.server.pieces();
    w.work(|d, p| d.update(id, p)).unwrap();
    assert_eq!(w.server.pieces(), 0);
    is(&w.folder(0), &game(1), &[]);
    assert!(!w.d.path().join("records/01a1-ff.json").exists());
}

#[test]
fn zenless_is_told_its_voices_twice() {
    let d = tempfile::tempdir().unwrap();
    let source = source("nap_global");
    let (en, both) = (voices(&["en-us"]), voices(&["en-us", "zh-cn"]));
    tell_voices(d.path(), &source, &[], &both).unwrap();
    let read = |f: &str| fs::read_to_string(d.path().join(f)).unwrap();
    let (long, short) = (voice_file(&source).unwrap(), ZENLESS_SHORT);
    assert_eq!(
        (read(long), read(short)),
        ("English(US)\nChinese".into(), "En\nCn".into())
    );
    tell_voices(d.path(), &source, &both, &en).unwrap();
    assert_eq!(
        (read(long), read(short)),
        ("English(US)".into(), "En".into())
    );
}

#[test]
fn the_voices_are_the_players_language() {
    for (set, voice) in [
        ("ja_JP.UTF-8", "ja-jp"),
        ("zh_TW.UTF-8", "zh-cn"),
        ("it_IT.UTF-8", "en-us"),
        ("C", "en-us"),
        ("", "en-us"),
    ] {
        assert_eq!(voice_for(set), voice, "{set}");
    }
}

#[test]
fn a_name_is_a_folders() {
    assert_eq!(folder_name("Honkai: Star Rail"), "Honkai Star Rail");
    let odd = json!({ "paths": { "screenshot_dir": "../../Pictures" } });
    assert_eq!(screenshots(&odd), Path::new("ScreenShot"));
}
