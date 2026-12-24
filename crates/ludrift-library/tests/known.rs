//! A game no store has a page of (your own, one straight from its maker, Epic's): looked up by its name, or by
//! what you say it is (`game.known-as`), in the library or offered by a store (`direct.games`). One test: the
//! folders are the process's.

use ludrift_core::{
    ActionError, Caller, Direct, Engine, GameDetails, Known, LaunchCommand, Module, ModuleInfo,
    News, Registrar, Safety, SitePage, Store, StoreGame, StoreItem, action,
};
use ludrift_library::LibraryModule;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

/// Steam with one game, a store that gets its games from their makers and has no pages of them, and Epic,
/// which has a line about each.
struct Pretend(&'static str);

/// Whether the makers' second game was taken.
static TAKEN: AtomicBool = AtomicBool::new(false);

impl Store for Pretend {
    fn id(&self) -> &'static str {
        self.0
    }
    fn name(&self) -> &'static str {
        self.0
    }
    fn games(&self) -> Result<Vec<StoreGame>, String> {
        let names: &[&str] = match self.0 {
            "steam" => &["Owned"],
            "epic" => &["Sold", "Bare", "Exclusive", "Offline"],
            _ if TAKEN.load(Ordering::Relaxed) => &["Gacha", "Fresh", "Sold"],
            _ => &["Gacha"],
        };
        Ok(names
            .iter()
            .zip(1..)
            .map(|(name, id)| StoreGame {
                id: id.to_string(),
                name: name.to_string(),
                ..Default::default()
            })
            .collect())
    }
    fn has_pages(&self) -> bool {
        self.0 == "steam"
    }
    fn details(&self, id: &str) -> Result<Option<GameDetails>, String> {
        if self.0 == "epic" {
            return Ok(Some(GameDetails {
                title: Some("Epic's".into()),
                description: Some("Epic's line.".into()),
                developers: vec!["Epic's maker".into()],
                ..Default::default()
            }));
        }
        if self.0 != "steam" {
            return Ok((id == "2").then(|| GameDetails {
                title: Some("Fresh".into()),
                ..Default::default()
            }));
        }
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
    fn offers(&self) -> Vec<StoreItem> {
        let games = match self.0 {
            "twintail" => vec![("1", "Gacha"), ("2", "Fresh")],
            _ => Vec::new(),
        };
        let item = |(id, name): (&str, &str)| StoreItem {
            name: name.into(),
            direct: Some(Direct {
                game: format!("{}:{id}", self.0),
                maker: "Maker".into(),
            }),
            ..Default::default()
        };
        games.into_iter().map(item).collect()
    }
    fn take(&self, game: &str) -> Result<String, String> {
        match (self.0, game) {
            ("twintail", "1" | "2" | "3") => {
                TAKEN.fetch_or(game == "2", Ordering::Relaxed);
                Ok(game.into())
            }
            _ => Err("no such game".into()),
        }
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
        r.store(Pretend("epic"));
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
                    // a site that knows who made it, and no more
                    "Bare" => {
                        let mut known = site("Bare");
                        known.details.developers = vec!["The site's maker".into()];
                        Some(known)
                    }
                    "Offline" => return Err(ActionError::Failed("no site answers".into())),
                    "Sold" | "Fresh" => Some(Known {
                        title: i.name.clone(),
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

    // your own, by its name; one from its maker too; one nobody knows; one a store tells about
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

    // Epic's: Steam's page; what the sites tell, with Epic's line where they have none; only that line
    assert_eq!(ask("game.details", "Sold")["title"], "Steam's 7");
    assert_eq!(ask("game.news", "Sold")[0]["title"], "News of 7");
    let bare = ask("game.details", "Bare");
    assert_eq!(bare["description"], "Epic's line.");
    assert_eq!(bare["developers"], json!(["The site's maker"]));
    assert_eq!(bare["pages"][0]["name"], "Site");
    for name in ["Exclusive", "Offline"] {
        assert_eq!(ask("game.details", name)["description"], "Epic's line.");
    }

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

    // offered, and not in the library yet: its page all the same
    let offered = call(&engine, "direct.games", Value::Null).unwrap();
    assert_eq!(offered[1]["direct"]["game"], "twintail:2");
    assert_eq!(offered.as_array().unwrap().len(), 2);
    assert_eq!(ask("game.details", "twintail:2")["title"], "Steam's 7");
    let copies = ask("game.copies", "twintail:2");
    assert_eq!(
        (&copies["name"], &copies["on_steam"]),
        (&json!("Fresh"), &json!("7"))
    );
    assert_eq!(copies["id"], Value::Null);
    let count = || {
        let all = call(&engine, "library.list", json!({})).unwrap();
        all.as_array().unwrap().len()
    };
    let before = count();

    // got: it's in the library once, however often
    let id = ask("direct.add", "twintail:2")["id"].clone();
    assert_eq!(ask("game.info", "Fresh")["id"], id);
    assert_eq!(ask("direct.add", "twintail:2")["id"], id);
    let had = ask("game.info", "Gacha")["id"].clone();
    assert_eq!(ask("direct.add", "twintail:1")["id"], had);
    assert_eq!(count(), before + 1);
    assert_eq!(ask("game.info", "Fresh")["preferred_store"], Value::Null);

    // Epic has it as well: one game, and what's installed is the maker's
    ask("direct.add", "twintail:3");
    let sold = ask("game.info", "Sold");
    assert_eq!(sold["copies"].as_array().unwrap().len(), 2);
    assert_eq!(sold["preferred_store"], "twintail");
    assert_eq!(count(), before + 1);
    for wrong in ["twintail:4", "steam:1", "nowhere:1", "Gacha"] {
        call(&engine, "direct.add", json!({ "game": wrong })).unwrap_err();
    }
}
