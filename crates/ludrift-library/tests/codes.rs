//! Redeeming codes through the engine, on stores of the test's own.

use ludrift_core::{
    ActionError, Caller, Engine, LaunchCommand, Module, ModuleInfo, Question, Redeemed, Redeems,
    Registrar, Store, StoreGame,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// A store that takes one code.
struct Shop {
    id: &'static str,
    redeems: Option<Redeems>,
    games: Mutex<Vec<StoreGame>>,
}

impl Shop {
    fn gives(&self, id: &str, name: &str) {
        self.games.lock().unwrap().push(StoreGame {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        });
    }
}

struct Shared(Arc<Shop>);

impl Store for Shared {
    fn id(&self) -> &'static str {
        self.0.id
    }
    fn name(&self) -> &'static str {
        self.0.id
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        Ok(self.0.games.lock().unwrap().clone())
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
    fn redeems(&self) -> Option<Redeems> {
        self.0.redeems
    }
    fn redeem(&self, code: &str, ask: &dyn Fn(&Question) -> bool) -> Result<Redeemed, String> {
        if self.0.redeems == Some(Redeems::Page) {
            return Ok(Redeemed::on_page(format!("https://{}/{code}", self.0.id)));
        }
        match code {
            "GOODA-GOODA-GOODA" => self.0.gives("7", "Syberia"),
            // it did work, but nobody heard
            "QUIET-QUIET-QUIET" => self.0.gives("8", "Cuphead"),
            "LOSTA-LOSTA-LOSTA" => {}
            // nobody listens for questions here
            "ASKSA-ASKSA-ASKSA" => {
                assert!(!ask(&Question::default()));
                return Err("Not accepted.".into());
            }
            _ => return Err("Nobody knows this code.".into()),
        }
        Ok(Redeemed {
            items: match code {
                "GOODA-GOODA-GOODA" => vec!["Syberia".into()],
                _ => vec![],
            },
            unsure: code != "GOODA-GOODA-GOODA",
            ..Default::default()
        })
    }
}

struct Shops(Vec<Arc<Shop>>);

impl Module for Shops {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "shops",
            name: "Shops",
            summary: "For tests.",
        }
    }
    fn register(&self, r: &mut Registrar) {
        for s in &self.0 {
            r.store(Shared(s.clone()));
        }
    }
}

#[test]
fn a_code_brings_its_game_to_the_library() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: this program's one test, before it starts anything
    unsafe {
        for dir in [
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
        ] {
            std::env::set_var(dir, home.path());
        }
    }
    let shop = |id, redeems| {
        Arc::new(Shop {
            id,
            redeems,
            games: Mutex::default(),
        })
    };
    let steam = shop("steam", Some(Redeems::Here));
    let stores = vec![
        steam.clone(),
        shop("gog", Some(Redeems::Page)),
        shop("twintail", None),
    ];
    let engine = Engine::builder()
        .module(ludrift_library::LibraryModule)
        .module(Shops(stores))
        .build()
        .unwrap();
    let call = |name: &str, input: Value| engine.call(Caller::Window, name, input);
    let redeem = |code: &str| call("codes.redeem", json!({ "code": code }));

    // those without codes aren't named
    let listed = call("codes.stores", json!({})).unwrap();
    let ids: Vec<&str> = (listed.as_array().unwrap().iter())
        .map(|s| s["store"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["steam", "gog"]);
    assert_eq!(listed[0]["redeems"], "here");
    assert_eq!(listed[1]["redeems"], "page");

    // its shape says it's Steam's; the game is in the library at once
    let got = redeem(" GOODA-GOODA-GOODA\n").unwrap();
    assert_eq!(got["store"], "steam");
    assert_eq!(got["items"], json!(["Syberia"]));
    assert_eq!(got["games"][0]["name"], "Syberia");
    let id = got["games"][0]["id"].as_i64().unwrap();
    let game = call("game.info", json!({ "game": format!("#{id}") })).unwrap();
    assert_eq!(game["name"], "Syberia");

    // no answer, but the game came: it worked
    let got = redeem("QUIET-QUIET-QUIET").unwrap();
    assert_eq!(got["unsure"], false);
    assert_eq!(got["games"].as_array().unwrap().len(), 1);
    let got = redeem("LOSTA-LOSTA-LOSTA").unwrap();
    assert_eq!((&got["unsure"], &got["games"]), (&json!(true), &json!([])));

    // what goes wrong is said
    let why = |r: Result<Value, ActionError>| r.unwrap_err().to_string();
    assert!(why(redeem("WRONG-WRONG-WRONG")).contains("Nobody knows this code."));
    assert!(why(redeem("ASKSA-ASKSA-ASKSA")).contains("Not accepted."));
    assert!(why(redeem("https://example.com")).contains("isn't a code"));
    assert!(why(redeem("SUMMER2026")).contains("store=steam, gog"));
    let from = |store: &str| {
        call(
            "codes.redeem",
            json!({ "code": "SUMMER2026", "store": store }),
        )
    };
    assert!(why(from("twintail")).contains("isn't one of these"));

    // a store's own page: nothing is asked of it here
    let got = from("gog").unwrap();
    assert_eq!(got["page"], "https://gog/SUMMER2026");
    assert_eq!(got["games"], json!([]));

    // an assistant never spends a code
    let ai = engine.call(
        Caller::Ai,
        "codes.redeem",
        json!({ "code": "GOODA-GOODA-GOODA" }),
    );
    assert!(ai.is_err());
    assert_eq!(steam.games.lock().unwrap().len(), 2);
}
