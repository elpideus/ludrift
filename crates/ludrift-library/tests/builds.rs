//! The Proton build a game's store asks for, and what the store wants done once in the game's prefix.
//! One test: the folders are the process's. umu and the builds are stand-ins, nothing is downloaded.

use ludrift_core::{
    Caller, Engine, LaunchCommand, Module, ModuleInfo, Registrar, Safety, Store, StoreGame, action,
};
use ludrift_library::{LibraryModule, umu};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Two games that ask for a build and a component: one with a prefix its store made, one without.
struct Asks(PathBuf);

impl Store for Asks {
    fn id(&self) -> &'static str {
        "asks"
    }
    fn name(&self) -> &'static str {
        "Asks"
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let game = |id: &str, name: &str| StoreGame {
            id: id.into(),
            name: name.into(),
            installed: true,
            ..Default::default()
        };
        Ok(vec![game("own", "With One"), game("none", "Without")])
    }
    fn launch(&self, id: &str) -> Result<LaunchCommand, String> {
        let mut cmd = LaunchCommand::new("/games/game.exe");
        if id == "own" {
            cmd.env
                .insert("WINEPREFIX".into(), self.0.display().to_string());
        }
        Ok(cmd)
    }
    fn runtime(&self, _: &str) -> Option<String> {
        let none = self.0.with_file_name("missing").exists();
        (!none).then(|| "asked-1".into())
    }
    fn setup_key(&self, _: &str, _: bool) -> Option<String> {
        Some("fonts".into())
    }
    fn setup(&self, _: &str, _: bool) -> Result<Vec<LaunchCommand>, String> {
        Ok(vec![LaunchCommand::new("winetricks").arg("corefonts")])
    }
}

/// The builds here, and a umu that writes down what it's asked.
struct Builds(PathBuf);

impl Module for Builds {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "builds",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Asks(self.0.join("stores prefix")));
        let build = |n: &str| json!({ "id": n, "name": n, "path": format!("/builds/{n}") });
        r.action(action(
            "runtimes.list",
            "",
            Safety::Reads,
            move |_, _: Value| {
                Ok(json!([
                    build("Asked 1"),
                    build("Picked 2"),
                    build("Default 3")
                ]))
            },
        ));
        let missing = self.0.join("missing");
        r.action(action(
            "runtimes.default",
            "",
            Safety::Reads,
            move |_, _: Value| {
                let missing = missing.exists().then_some("a-source");
                Ok(json!({ "runtime": build("Default 3"), "missing": missing }))
            },
        ));
        for name in ["runtimes.ensure", "runtimes.named"] {
            r.action(action(name, "", Safety::Reads, move |_, i: Value| {
                let name = match i["name"].as_str().unwrap_or_default() {
                    "asked-1" => "Asked 1",
                    "a-source" => "Its Newest 4",
                    name => name,
                };
                Ok(build(name))
            }));
        }
        r.action(action("prefix.new", "", Safety::Reads, |_, i: Value| {
            let folder = PathBuf::from(i["folder"].as_str().unwrap_or_default());
            std::fs::create_dir_all(folder.join("drive_c")).unwrap();
            Ok(Value::Null)
        }));
        let umu = self.0.join("umu-run");
        r.action(action(
            "runtimes.umu",
            "",
            Safety::Reads,
            move |_, _: Value| Ok(json!({ "path": umu, "env": {} })),
        ));
    }
}

#[test]
fn a_game_gets_the_build_and_the_setup_its_store_asks_for() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE", "RUNTIME"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let log = d.path().join("asked");
    let script = d.path().join("umu-run");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$PROTONPATH|$WINEPREFIX|$*\" >> '{}'\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let stores = d.path().join("stores prefix");
    std::fs::create_dir_all(stores.join("drive_c")).unwrap();

    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .boxed(Box::new(ludrift_settings::module::SettingsModule))
        .boxed(Box::new(Builds(d.path().to_path_buf())))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| {
        engine
            .call(Caller::Window, name, input)
            .map_err(|e| e.to_string())
            .unwrap()
    };
    // what umu was asked since the last look
    let asked = || {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        text.lines().map(str::to_string).collect::<Vec<_>>()
    };
    call("library.refresh", Value::Null);
    let ran = |build: &str, prefix: &std::path::Path| {
        vec![format!(
            "/builds/{build}|{}|winetricks corefonts",
            prefix.display()
        )]
    };

    // the build it asks for, and its component once, also in a prefix the store made
    assert_eq!(
        call("game.default-build", json!({ "game": "With One" })),
        json!({ "name": "Asked 1", "build": "asked-1" })
    );
    call("game.prepare", json!({ "game": "With One" }));
    assert_eq!(asked(), ran("Asked 1", &stores));
    call("game.prepare", json!({ "game": "With One" }));
    assert!(asked().is_empty(), "once");

    // in Ludrift's own prefix when the store made none
    let ours = umu::prefix_dir("Without");
    assert!(ours.starts_with(d.path()));
    call("game.prepare", json!({ "game": "Without" }));
    assert_eq!(asked(), ran("Asked 1", &ours));

    assert_eq!(
        call("game.builds", Value::Null),
        json!({ "asked-1": ["With One", "Without"] })
    );

    // the player's choice comes first
    call(
        "settings.set",
        json!({ "store": "asks", "store_id": "own", "name": "With One",
            "values": { "runtime": "Picked 2" } }),
    );
    std::fs::remove_file(stores.join(".ludrift-setup")).unwrap();
    call("game.prepare", json!({ "game": "With One" }));
    assert_eq!(asked(), ran("Picked 2", &stores));
    assert_eq!(
        call("game.builds", Value::Null),
        json!({ "asked-1": ["Without"] })
    );

    // what the user's own ways to start a game point to counts, in their scripts too
    let start = d.path().join("start.sh");
    let runs = "#!/bin/sh\nexec /g/Runtimes/GE-Proton9-1/proton run mod.exe\n";
    std::fs::write(&start, runs).unwrap();
    call(
        "ways.add",
        json!({ "game": "With One", "name": "Mods", "program": start,
            "args": ["--with", "/g/Runtimes/GE-Proton9-2/files/bin/wine"] }),
    );
    assert_eq!(
        call("game.builds", json!({ "whole": true })),
        json!({ "asked-1": ["Without"], "GE-Proton9-1": ["With One"], "GE-Proton9-2": ["With One"] })
    );

    // it asks for none any more, and the default is a source's latest that isn't here: it's fetched
    std::fs::write(d.path().join("missing"), "").unwrap();
    std::fs::remove_file(ours.join(".ludrift-setup")).unwrap();
    call("game.prepare", json!({ "game": "Without" }));
    assert_eq!(asked(), ran("Its Newest 4", &ours));
}
