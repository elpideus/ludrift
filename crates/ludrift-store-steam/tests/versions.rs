//! Another build of a game put in its place, on a made-up Steam folder: no Steam runs, and nothing
//! is downloaded, because all that's needed is there already.

use ludrift_core::versions::{self, Build, Target, Wanted};
use ludrift_core::{Progress, Store};
use ludrift_steam::installed_build;
use ludrift_store_steam::SteamStore;
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const OLD: &str = "2800000000000000001";
const NEW: &str = "2900000000000000001";

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        out.push(if n > 0 { b | 0x80 } else { b });
        if n == 0 {
            return out;
        }
    }
}

fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
    [varint(field << 3 | 2), varint(b.len() as u64), b.to_vec()].concat()
}

fn number(field: u64, n: u64) -> Vec<u8> {
    [varint(field << 3), varint(n)].concat()
}

/// A depot's list of files, as Steam keeps it.
fn manifest(root: &Path, manifest: &str, date: u64, files: &[(&str, &str)]) {
    let entry = |(name, inside): &(&str, &str)| {
        let all = [
            bytes(1, name.replace('/', "\\").as_bytes()),
            number(2, inside.len() as u64),
            number(3, 0),
            bytes(5, &Sha1::digest(inside)),
        ];
        bytes(1, &all.concat())
    };
    let section = |what: u32, b: &[u8]| {
        [
            &what.to_le_bytes()[..],
            &(b.len() as u32).to_le_bytes()[..],
            b,
        ]
        .concat()
    };
    let list: Vec<u8> = files.iter().flat_map(entry).collect();
    let about = [
        number(1, 1002),
        number(2, manifest.parse().unwrap()),
        number(3, date),
        number(4, 0),
    ]
    .concat();
    let all = [
        section(0x71F6_17D0, &list),
        section(0x1F48_12BE, &about),
        0x32C4_15AB_u32.to_le_bytes().to_vec(),
    ]
    .concat();
    put(root, &format!("depotcache/1002_{manifest}.manifest"), all);
}

fn put(root: &Path, at: &str, inside: impl AsRef<[u8]>) {
    let p = root.join(at);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, inside).unwrap();
}

fn record() -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"1001\"\n\t\"name\"\t\t\"A Game\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"A Game\"\n\t\"buildid\"\t\t\"9\"\n\t\"InstalledDepots\"\n\t{{\n\t\t\"1002\"\n\t\t{{\n\t\t\t\"manifest\"\t\t\"{NEW}\"\n\t\t\t\"size\"\t\t\"20\"\n\t\t}}\n\t}}\n}}\n"
    )
}

struct Pc {
    root: PathBuf,
    game: PathBuf,
}

impl Pc {
    fn read(&self, at: &str) -> Option<String> {
        std::fs::read_to_string(self.game.join(at)).ok()
    }

    fn acf(&self) -> PathBuf {
        self.root.join("steamapps/appmanifest_1001.acf")
    }

    fn told(&self) -> ludrift_steam::Installed {
        installed_build(&std::fs::read_to_string(self.acf()).unwrap()).unwrap()
    }
}

/// A Steam with a game at build 9, and what download_depot left of build 8.
fn pc(at: &Path) -> Pc {
    let root = at.join("Steam");
    let game = root.join("steamapps/common/A Game");
    put(&root, "steamapps/appmanifest_1001.acf", record());
    put(&game, "game.exe", "nine");
    put(&game, "data/new.pak", "only in nine");
    put(&game, "data/same.pak", "same");
    put(&game, "saves/slot1", "a save");
    let nine = [
        ("game.exe", "nine"),
        ("data/new.pak", "only in nine"),
        ("data/same.pak", "same"),
    ];
    let eight = [
        ("game.exe", "eight"),
        ("data/old.pak", "only in eight"),
        ("data/same.pak", "same"),
    ];
    manifest(&root, NEW, 1_700_000_900, &nine);
    manifest(&root, OLD, 1_700_000_800, &eight);
    let depot = root.join("steamrt64/steamapps/content/app_1001/depot_1002");
    put(&depot, "game.exe", "eight");
    put(&depot, "data/old.pak", "only in eight");
    Pc { root, game }
}

fn wanted(to: Target, keep: bool) -> Wanted {
    Wanted {
        to,
        password: None,
        keep,
    }
}

#[test]
fn an_older_build_and_back() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        // the only test in this program: nothing else reads them meanwhile
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Ludrift")) };
    let quiet = Progress::new(&|_, _| {}, &|| false);
    let pc = pc(d.path());
    let store = SteamStore::at(&pc.root);
    let all = store.versions().unwrap();

    let now = all.now("1001").unwrap();
    assert_eq!((now.id.as_str(), now.parts[&1002].as_str()), ("9", NEW));
    assert_eq!(all.date("1001", &now), 1_700_000_900);
    versions::change("steam", "1001", |r| {
        r.saw(&Build {
            id: "8".into(),
            parts: BTreeMap::from([(1002, OLD.to_string())]),
            ..Default::default()
        });
        r.saw(&now)
    })
    .unwrap();
    let list = all.list("1001", None).unwrap();
    let ids: Vec<_> = list
        .builds
        .iter()
        .map(|b| (b.id.as_str(), b.date))
        .collect();
    assert_eq!(ids, [("9", 1_700_000_900), ("8", 1_700_000_800)]);
    assert_eq!(
        list.depots[0].page,
        "https://steamdb.info/depot/1002/manifests/"
    );
    assert!(list.problem.is_some());

    // what it comes to
    let eight = || Target::Build("8".into());
    let plan = all.plan("1001", &wanted(eight(), true)).unwrap();
    assert!(plan.holds && !plan.same);
    assert_eq!((plan.files, plan.download), (Some(3), Some(18)));
    assert_eq!(pc.read("game.exe").as_deref(), Some("nine"));

    // to build 8, by its manifest; build 9 is kept
    let parts = Target::Parts(BTreeMap::from([(1002, OLD.to_string())]));
    all.switch("1001", &wanted(parts, true), &quiet).unwrap();
    assert_eq!(pc.read("game.exe").as_deref(), Some("eight"));
    assert_eq!(pc.read("data/old.pak").as_deref(), Some("only in eight"));
    assert_eq!(pc.read("data/new.pak"), None);
    assert_eq!(pc.read("saves/slot1").as_deref(), Some("a save"));
    // Steam takes it for build 9, Ludrift doesn't
    assert_eq!((pc.told().build.as_str(), pc.told().flags), ("9", 4));
    assert_eq!(pc.told().parts()[&1002], NEW);
    assert_eq!(all.now("1001").unwrap().id, "8");
    let r = versions::record("steam", "1001");
    assert!(r.stay && r.kept.len() == 1);
    assert_eq!(r.kept[0].build.id, "9");
    assert_eq!(r.seen[0].id, "8");
    assert_eq!(store.games().unwrap()[0].update, None);
    // what was downloaded is used up
    assert!(
        !pc.root
            .join("steamrt64/steamapps/content/app_1001")
            .exists()
    );

    // played meanwhile, then back: the kept one, with today's save
    std::thread::sleep(std::time::Duration::from_millis(1100));
    put(&pc.game, "saves/slot1", "a later save");
    put(&pc.game, "saves/slot2", "another");
    let newest = Target::Build("9".into());
    assert_eq!(
        all.plan("1001", &wanted(newest.clone(), false))
            .unwrap()
            .download,
        Some(0)
    );
    all.switch("1001", &wanted(newest, false), &quiet).unwrap();
    assert_eq!(pc.read("game.exe").as_deref(), Some("nine"));
    assert_eq!(pc.read("data/new.pak").as_deref(), Some("only in nine"));
    assert_eq!(pc.read("data/old.pak"), None);
    assert_eq!(pc.read("saves/slot1").as_deref(), Some("a later save"));
    assert_eq!(pc.read("saves/slot2").as_deref(), Some("another"));
    let r = versions::record("steam", "1001");
    assert!(r.kept.is_empty() && r.on.is_none());
    assert_eq!(all.now("1001").unwrap().id, "9");
    assert!(!pc.root.join("steamapps/common/.ludrift-versions").exists());

    // a file that didn't come as it should: the game and both records are as they were
    let depot = pc
        .root
        .join("steamrt64/steamapps/content/app_1001/depot_1002");
    put(&depot, "game.exe", "eighT");
    put(&depot, "data/old.pak", "only in eight");
    let (before, was) = (
        std::fs::read_to_string(pc.acf()).unwrap(),
        versions::record("steam", "1001"),
    );
    let no = all.switch("1001", &wanted(eight(), false), &quiet);
    assert!(no.is_err());
    assert_eq!(pc.read("game.exe").as_deref(), Some("nine"));
    assert_eq!(std::fs::read_to_string(pc.acf()).unwrap(), before);
    assert_eq!(versions::record("steam", "1001"), was);

    // switched by hand before: nothing is downloaded, and the player's files stay
    put(&pc.game, "game.exe", "eight");
    put(&pc.game, "data/old.pak", "only in eight");
    std::fs::remove_file(pc.game.join("data/new.pak")).unwrap();
    all.switch("1001", &wanted(eight(), false), &quiet).unwrap();
    assert_eq!(all.now("1001").unwrap().id, "8");
    assert_eq!(pc.read("game.exe").as_deref(), Some("eight"));
    assert_eq!(pc.read("saves/slot2").as_deref(), Some("another"));

    // it doesn't stay any more: Steam sees what is there, and will update it
    versions::change("steam", "1001", |r| r.stay = false).unwrap();
    all.stays("1001");
    assert_eq!((pc.told().build.as_str(), pc.told().flags), ("8", 6));
    assert_eq!(pc.told().parts()[&1002], OLD);
    assert!(store.games().unwrap()[0].update.is_some());
    assert_eq!(all.now("1001").unwrap().id, "8");
}
