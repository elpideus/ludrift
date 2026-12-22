//! A game no store has a page of (your own, Twintail's): looked up by its name, or by what you say it
//! is (`game.known-as`). One test: the folders are the process's.

use ludrift_core::{
    Caller, Engine, GameDetails, Known, LaunchCommand, Module, ModuleInfo, News, Registrar, Safety,
    SitePage, Store, StoreGame, action,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};

/// Steam with one game, and a launcher that has no pages of its games.
struct Pretend(&'static str);

impl Store for Pretend {
    fn id(&self) -> &'static str {
        self.0
    }
    fn name(&self) -> &'static str {
        self.0
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let name = if self.0 == "steam" { "Owned" } else { "Gacha" };
        Ok(vec![StoreGame {
            id: "1".into(),
            name: name.into(),
            ..Default::default()
        }])
    }
    fn has_pages(&self) -> bool {
        self.0 == "steam"
    }
    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        assert_eq!(self.0, "steam", "it has no pages");
        Ok(Some(GameDetails {
            title: Some(format!("Steam's {id}")),
            ..Default::default()
        }))
    }
    fn news(&self, id: &str) -> Result<Vec<News>, String> {
        Ok(match self.0 {
            "steam" => vec![News {
                title: format!("News of {id}"),
                ..Default::default()
            }],
            _ => Vec::new(),
        })
    }
    fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
        Ok(LaunchCommand::new("/bin/true"))
    }
}

struct PretendModule;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct FindInput {
    name: String,
}

impl Module for PretendModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "pretend",
            name: "",
            summary: "",
        }
    }
    fn register(&self, r: &mut Registrar) {
        r.store(Pretend("steam"));
        r.store(Pretend("twintail"));
        r.action(action(
            "lookup.find",
            "Finds a pretend game.",
            Safety::Reads,
            |_, i: FindInput| {
                let site = |title: &str| Known {
                    title: title.into(),
                    on_steam: None,
                    details: GameDetails {
                        title: Some(title.into()),
                        pages: vec![SitePage {
                            name: "Site".into(),
                            url: "https://example.com/".into(),
                        }],
                        ..Default::default()
                    },
                };
                Ok(match i.name.as_str() {
                    "SilverPalace" => Some(site("Silver Palace")),
                    "Gacha" => Some(site("Gacha!")),
                    "Sold" => Some(Known {
                        title: "Sold".into(),
                        on_steam: Some("7".into()),
                        ..Default::default()
                    }),
                    // a link has no name in it
                    "https://store.steampowered.com/app/8/" => Some(Known {
                        on_steam: Some("8".into()),
                        ..Default::default()
                    }),
                    "Owned" => panic!("Steam has its page"),
                    _ => None,
                })
            },
        ));
    }
}

fn call(engine: &Engine, name: &str, input: Value) -> Result<Value, String> {
    engine
        .call(Caller::Window, name, input)
        .map_err(|e| e.to_string())
}

#[test]
fn a_game_without_a_stores_page_is_looked_up() {
    let d = tempfile::tempdir().unwrap();
    for what in ["CONFIG", "DATA", "CACHE", "STATE"] {
        unsafe { std::env::set_var(format!("LUDRIFT_{what}_DIR"), d.path().join(what)) };
    }
    unsafe { std::env::set_var("LUDRIFT_FOLDER", d.path().join("Games")) };
    let engine = Engine::builder()
        .boxed(Box::new(LibraryModule))
        .boxed(Box::new(PretendModule))
        .build()
        .unwrap();
    let ask = |action: &str, game: &str| call(&engine, action, json!({ "game": game })).unwrap();
    let say = |name: Option<&str>| {
        call(
            &engine,
            "game.known-as",
            json!({ "game": "SilverPalace", "name": name }),
        )
    };
    call(&engine, "library.refresh", Value::Null).unwrap();
    for name in ["SilverPalace", "My Script"] {
        call(
            &engine,
            "game.add",
            json!({ "name": name, "program": "/bin/true" }),
        )
        .unwrap();
    }

    // your own, by its name; Twintail's too; one nobody knows; one a store tells about
    assert_eq!(
        ask("game.details", "SilverPalace")["title"],
        "Silver Palace"
    );
    assert_eq!(
        ask("game.copies", "SilverPalace")["known_as"],
        "Silver Palace"
    );
    assert_eq!(ask("game.details", "Gacha")["title"], "Gacha!");
    assert_eq!(ask("game.details", "My Script"), Value::Null);
    assert_eq!(ask("game.copies", "My Script").get("known_as"), None);
    assert_eq!(ask("game.details", "Owned")["title"], "Steam's 1");
    assert_eq!(ask("game.news", "SilverPalace"), json!([]));

    // said to be a game Steam sells: Steam's page and news, but no copy of it
    let said = say(Some(" Sold ")).unwrap();
    assert_eq!(said["found"], "Sold");
    assert_eq!(said["pages"][0]["name"], "Steam");
    assert_eq!(ask("game.info", "SilverPalace")["known_as"], "Sold");
    assert_eq!(ask("game.details", "SilverPalace")["title"], "Steam's 7");
    assert_eq!(ask("game.news", "SilverPalace")[0]["title"], "News of 7");
    let copies = ask("game.copies", "SilverPalace");
    assert_eq!(copies["on_steam"], "7");
    assert_eq!(copies["copies"].as_array().unwrap().len(), 1);

    // by a link: its name is the page's
    let said = say(Some("https://store.steampowered.com/app/8/")).unwrap();
    assert_eq!(said["found"], "Steam's 8");

    // nothing by that name: refused, what was said before stays
    assert!(say(Some("Nobody")).unwrap_err().contains("Nothing found"));
    assert_eq!(ask("game.details", "SilverPalace")["title"], "Steam's 8");

    // not looked up at all, then by its own name again
    assert_eq!(say(Some("")).unwrap()["found"], Value::Null);
    assert_eq!(ask("game.details", "SilverPalace"), Value::Null);
    assert_eq!(say(None).unwrap()["found"], "Silver Palace");
    assert_eq!(ask("game.info", "SilverPalace").get("known_as"), None);

    // a store tells about this one
    let refused = call(
        &engine,
        "game.known-as",
        json!({ "game": "Owned", "name": "Sold" }),
    );
    assert!(refused.unwrap_err().contains("from its store"));
}
