//! Another version of a game, and holding one, from the actions down to a made-up store: in the
//! library, the line of downloads, updates, repairs and starts. All of it in a temporary folder.

use ludrift_core::beside::Beside;
use ludrift_core::trade::{Trade, write_down};
use ludrift_core::versions::{self, Build, Can, Listed, Plan, Target, Versions, Wanted};
use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Progress, Registrar, Store, StoreGame,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the store did, in order.
static DID: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn did() -> Vec<String> {
    std::mem::take(&mut *DID.lock().unwrap())
}

fn note(what: impl Into<String>) {
    DID.lock().unwrap().push(what.into());
}

/// A store whose game is its version's name in a file.
struct Shop(PathBuf);

impl Shop {
    fn has(&self) -> Option<String> {
        std::fs::read_to_string(self.0.join("version")).ok()
    }
}

impl Store for Shop {
    fn id(&self) -> &'static str {
        "shop"
    }
    fn name(&self) -> &'static str {
        "Shop"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let has = self.has();
        Ok(vec![StoreGame {
            id: "7".into(),
            name: "Portal".into(),
            installed: has.is_some(),
            install_dir: has.is_some().then(|| self.0.clone()),
            update: has.filter(|v| v != "3").map(|_| "3".into()),
            ..Default::default()
        }])
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn before_start(
        &self,
        _: &str,
        _: &dyn Fn(&ludrift_core::Question) -> bool,
    ) -> Result<(), String> {
        note("starts");
        Err("not in a test".into())
    }
    fn update(&self, _: &str, _: &Progress) -> Result<(), String> {
        note("updates");
        std::fs::write(self.0.join("version"), "3").map_err(|e| e.to_string())
    }
    fn repair(&self, _: &str, _: &Progress) -> Result<(), String> {
        note("repairs");
        Ok(())
    }
    fn uninstall(&self, _: &str) -> Result<(), String> {
        std::fs::remove_dir_all(&self.0).map_err(|e| e.to_string())
    }
    fn versions(&self) -> Option<&dyn Versions> {
        Some(self)
    }
}

fn build(id: &str) -> Build {
    Build {
        id: id.into(),
        ..Default::default()
    }
}

impl Versions for Shop {
    fn now(&self, _: &str) -> Option<Build> {
        Some(build(&self.has()?))
    }
    fn list(&self, id: &str, _: Option<&str>) -> Result<Listed, String> {
        Ok(Listed {
            now: self.now(id),
            newest: Some(build("3")),
            builds: versions::record("shop", id).seen,
            can: Can {
                builds: true,
                ..Default::default()
            },
            ..Default::default()
        })
    }
    fn plan(&self, id: &str, wanted: &Wanted) -> Result<Plan, String> {
        Ok(Plan {
            from: self.now(id),
            to: match &wanted.to {
                Target::Build(b) => Some(build(b)),
                _ => None,
            },
            ..Default::default()
        })
    }
    fn switch(&self, id: &str, wanted: &Wanted, progress: &Progress) -> Result<(), String> {
        let trade = Trade {
            store: "shop",
            id,
            beside: Beside::of(&self.0)?,
            now: self.now(id).ok_or("It isn't installed.")?,
            record: Value::Null,
            keep: wanted.keep,
            write: &|_| Ok(()),
        };
        match &wanted.to {
            Target::Build(b) => trade.make(b, b != "3", progress, &|next| {
                note(format!("makes {b}, {:?}", wanted.password));
                std::fs::write(next.join("version"), b).map_err(|e| e.to_string())?;
                match b.as_str() {
                    "0" => Err("The shop is closed.".into()),
                    _ => Ok((build(b), Value::Null)),
                }
            }),
            Target::Kept(name) => {
                let kept = versions::record("shop", id).kept;
                let k = kept.into_iter().find(|k| k.name == *name).ok_or("gone")?;
                trade.back(k, true)
            }
            _ => Err("no".into()),
        }
    }
    fn left(&self, _: &str) -> Option<u64> {
        Beside::of(&self.0).ok()?.left()
    }
    fn discard(&self, _: &str) -> Result<(), String> {
        Beside::of(&self.0)?.drop_next();
        Ok(())
    }
    fn mend(&self, id: &str) -> Result<(), String> {
        note("mends");
        let no = Value::Null;
        Beside::of(&self.0)?.mend(&|then| write_down("shop", id, &|_| Ok(()), &no, then))
    }
}

struct Shops(PathBuf);

impl Module for Shops {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "shop",
            name: "Shop",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Shop(self.0.clone()));
    }
}

fn scratch(d: &Path) {
    // the only test in this program: nothing else reads them meanwhile
    for (name, at) in [
        ("LUDRIFT_LIBRARY", "library.db"),
        ("LUDRIFT_CONFIG_DIR", "config"),
        ("LUDRIFT_DATA_DIR", "data"),
        ("LUDRIFT_CACHE_DIR", "cache"),
        ("LUDRIFT_STATE_DIR", "state"),
        ("LUDRIFT_RUNTIME_DIR", "run"),
        ("LUDRIFT_FOLDER", "Ludrift"),
    ] {
        let at = d.join(at);
        if name.ends_with("_DIR") || name == "LUDRIFT_FOLDER" {
            std::fs::create_dir_all(&at).unwrap();
        }
        unsafe { std::env::set_var(name, at) };
    }
}

#[test]
fn a_game_changes_its_version_and_stays_on_it() {
    let d = tempfile::tempdir().unwrap();
    scratch(d.path());
    let folder = d.path().join("Shop/Portal");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("version"), "2").unwrap();
    let engine = Engine::builder()
        .module(ludrift_library::LibraryModule)
        .module(Shops(folder.clone()))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
    };
    let game = json!({ "game": "Portal" });
    let version = || std::fs::read_to_string(folder.join("version")).unwrap();
    let update = || call("game.info", game.clone()).unwrap()["update"].clone();
    call("library.refresh", json!({})).unwrap();
    assert_eq!(update(), "3");

    // the build a refresh found is remembered, and updated from
    call("game.update", game.clone()).unwrap();
    assert_eq!(did(), ["mends", "updates"]);
    let list = call("versions.list", game.clone()).unwrap();
    assert_eq!(
        (&list["now"]["id"], &list["stay"]),
        (&json!("3"), &json!(false))
    );
    let seen: Vec<_> = list["builds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].clone())
        .collect();
    assert_eq!(seen, ["3", "2"]);

    // a store that fails: the game is as it was, and what was begun can be deleted
    let ask = |v: Value| {
        let mut all = game.clone();
        all.as_object_mut()
            .unwrap()
            .extend(v.as_object().unwrap().clone());
        all
    };
    let no = call("versions.switch", ask(json!({ "build": "0" }))).unwrap_err();
    assert!(no.contains("The shop is closed."), "{no}");
    assert_eq!(version(), "3");
    let left = || call("versions.list", game.clone()).unwrap()["left"].clone();
    assert!(left().as_u64().is_some());
    call("versions.delete", game.clone()).unwrap();
    assert_eq!(left(), Value::Null);
    did();

    // an older build: the game stays on it, and the answer says so
    let plan = call("versions.plan", ask(json!({ "build": "2" }))).unwrap();
    assert_eq!(
        (&plan["from"]["id"], &plan["to"]["id"]),
        (&json!("3"), &json!("2"))
    );
    assert_eq!(did(), Vec::<String>::new());
    let older = ask(json!({ "build": "2", "keep": true, "password": "secret" }));
    let done = call("versions.switch", older).unwrap();
    assert_eq!(
        (&done["done"], &done["stays"]),
        (&json!("switch"), &json!(true))
    );
    assert_eq!(did(), ["mends", "makes 2, Some(\"secret\")"]);
    assert_eq!((version().as_str(), update()), ("2", Value::Null));
    // the password is nowhere
    let data = std::fs::read_to_string(d.path().join("data/versions/shop-7.json")).unwrap();
    assert!(!data.contains("secret"));

    // held: no update, neither now nor when the store says there's one; it still starts
    let no = call("game.update", game.clone()).unwrap_err();
    assert!(no.contains("stays on its version"), "{no}");
    call("library.refresh", json!({})).unwrap();
    assert_eq!(update(), Value::Null);
    let starts = call("game.launch", game.clone()).unwrap_err();
    assert!(starts.contains("not in a test"), "{starts}");
    assert_eq!(did(), ["mends", "starts"]);
    // its files can be checked, until that's held too
    call("game.repair", game.clone()).unwrap();
    call("versions.hold", ask(json!({ "unchecked": true }))).unwrap();
    let no = call("game.repair", game.clone()).unwrap_err();
    assert!(no.contains("aren't checked"), "{no}");
    assert_eq!(did(), ["mends", "repairs"]);

    // the kept one comes back
    let list = call("versions.list", game.clone()).unwrap();
    assert_eq!(list["kept"][0]["build"]["id"], "3");
    assert_eq!(list["unchecked"], true);
    let kept = list["kept"][0]["name"].clone();
    call(
        "versions.switch",
        ask(json!({ "kept": kept, "keep": true })),
    )
    .unwrap();
    assert_eq!(version(), "3");
    // let go of: the store may update it again
    let free = call(
        "versions.hold",
        ask(json!({ "stay": false, "unchecked": false })),
    )
    .unwrap();
    assert_eq!(free, json!({ "stay": false, "unchecked": false }));
    call("game.update", game.clone()).unwrap();

    // uninstalled, nothing of it stays beside it; its builds are still known
    let kept = call("versions.list", game.clone()).unwrap()["kept"].clone();
    assert_eq!(kept.as_array().unwrap().len(), 1);
    call("game.uninstall", game.clone()).unwrap();
    assert!(!d.path().join("Shop/.ludrift-versions").exists());
    assert_eq!(versions::record("shop", "7").seen.len(), 2);
    let away = call("versions.list", game.clone()).unwrap();
    assert_eq!(away["unsupported"], "away");
}
