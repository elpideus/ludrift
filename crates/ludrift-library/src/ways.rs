//! The ways a game can be started: what its store knows ([`ludrift_core::Store::ways`]: the game, its
//! editor, another graphics mode) and the user's own (other arguments, another program: a mod's
//! starter, a tool). One of them is what Play starts.
//!
//! An own program runs where the game runs: its folder, its prefix, its settings. A Steam game is
//! started by its Steam, through `ludrift-run`: that one puts the program or the arguments in, told by
//! [`PROGRAM`] and [`ARGS`].

use crate::model::Copy;
use crate::queries;
use ludrift_core::{Context, LaunchCommand};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The program a Steam game is started with instead of its own (`ludrift-run` reads it).
pub const PROGRAM: &str = "LUDRIFT_PLAY_PROGRAM";
/// Arguments added to it, as a shell writes them.
pub const ARGS: &str = "LUDRIFT_PLAY_ARGS";

/// One way to start a game.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Way {
    /// `store:with DirectX 11`, `own:3`.
    pub id: String,
    pub name: String,
    /// The program and its arguments, for people.
    pub detail: String,
    /// The user made it.
    pub own: bool,
    /// Play starts this one.
    pub default: bool,
    /// An own way's program, as kept, and its arguments: what changing it starts from.
    program: Option<PathBuf>,
    args: Vec<String>,
}

/// The ways of a game's copy, its store's first.
pub fn list(cx: &Context, conn: &Connection, game: i64, copy: &Copy) -> Result<Vec<Way>, String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let mut all: Vec<Way> = cx
        .engine()
        .store(&copy.store)
        .filter(|_| copy.installed)
        .map(|s| s.ways(&copy.store_id))
        .unwrap_or_default()
        .into_iter()
        .map(|w| Way {
            id: format!("store:{}", w.name),
            name: w.name,
            detail: w.detail,
            ..Way::default()
        })
        .collect();
    if all.is_empty() {
        // a store with one way has nothing to say about it
        all.push(Way {
            id: "store:".into(),
            name: "Play".into(),
            detail: String::new(),
            ..Way::default()
        });
    }
    let mut own = conn
        .prepare("SELECT id, name, program, args FROM ways WHERE game = ?1 ORDER BY id")
        .map_err(sql)?;
    let rows = own
        .query_map([game], |r| {
            let args: String = r.get(3)?;
            Ok(Way {
                id: format!("own:{}", r.get::<_, i64>(0)?),
                name: r.get(1)?,
                program: r.get::<_, Option<String>>(2)?.map(PathBuf::from),
                args: serde_json::from_str(&args).unwrap_or_default(),
                own: true,
                ..Way::default()
            })
        })
        .map_err(sql)?;
    for w in rows {
        let mut w = w.map_err(sql)?;
        let program = w.program.as_ref().map(|p| p.display().to_string());
        w.detail = program
            .into_iter()
            .chain((!w.args.is_empty()).then(|| quote(&w.args)))
            .collect::<Vec<_>>()
            .join(" ");
        all.push(w);
    }
    let chosen: Option<String> = conn
        .query_row("SELECT way FROM games WHERE id = ?1", [game], |r| r.get(0))
        .map_err(sql)?;
    let first = all
        .iter()
        .position(|w| Some(&w.id) == chosen.as_ref())
        .unwrap_or(0);
    all[first].default = true;
    Ok(all)
}

/// The way to start now: the one asked for (its id, or its name), else the one Play starts.
pub fn pick(
    cx: &Context,
    conn: &Connection,
    game: i64,
    copy: &Copy,
    asked: Option<&str>,
) -> Result<Way, String> {
    let mut all = list(cx, conn, game, copy)?;
    let i = match asked {
        None => all.iter().position(|w| w.default),
        Some(a) => all
            .iter()
            .position(|w| w.id == a)
            .or_else(|| all.iter().position(|w| w.name.eq_ignore_ascii_case(a))),
    };
    match i {
        Some(i) => Ok(all.swap_remove(i)),
        None => Err(format!(
            "It has no way to start called “{}” (see: ludrift ways list).",
            asked.unwrap_or_default()
        )),
    }
}

impl Way {
    /// The store's command for it, before the user's own words go in.
    pub fn command(
        &self,
        store: &dyn ludrift_core::Store,
        copy: &Copy,
    ) -> Result<LaunchCommand, String> {
        match self.id.strip_prefix("store:").filter(|n| !n.is_empty()) {
            // the first is what the store starts by itself
            Some(name)
                if store
                    .ways(&copy.store_id)
                    .first()
                    .is_some_and(|w| w.name != name) =>
            {
                store.launch_way(&copy.store_id, name)
            }
            _ => store.launch(&copy.store_id),
        }
    }

    /// Puts the user's own program or arguments in.
    pub fn apply(&self, mut cmd: LaunchCommand, copy: &Copy) -> Result<LaunchCommand, String> {
        if !self.own {
            return Ok(cmd);
        }
        let program = self
            .program
            .as_ref()
            .map(|p| in_folder(p, copy.install_dir.as_deref()))
            .transpose()?;
        if copy.store == "steam" {
            if let Some(p) = program {
                cmd.env.insert(PROGRAM.into(), p.display().to_string());
            }
            if !self.args.is_empty() {
                cmd.env.insert(ARGS.into(), quote(&self.args));
            }
            return Ok(cmd);
        }
        if let Some(p) = program {
            // the game's own arguments are the game's
            cmd.working_dir = p.parent().map(Path::to_path_buf);
            cmd.args.clear();
            cmd.program = p;
        }
        cmd.args.extend(self.args.iter().cloned());
        Ok(cmd)
    }
}

/// A program the user gave: where it is, or in the game's folder.
fn in_folder(program: &Path, folder: Option<&Path>) -> Result<PathBuf, String> {
    let p = match (program.is_absolute(), folder) {
        (false, Some(f)) => f.join(program),
        _ => program.to_path_buf(),
    };
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("{} isn't there.", p.display()))
    }
}

/// Adds a way of the user's own: another program, other arguments, or both. One in the game's folder
/// is kept as seen from there, so it stays right when the game moves.
pub fn add(
    conn: &Connection,
    game: i64,
    copy: &Copy,
    name: &str,
    program: Option<&str>,
    args: &[String],
) -> Result<(), String> {
    let (name, program, args) = checked(copy, name, program, args)?;
    conn.execute(
        "INSERT INTO ways (game, name, program, args) VALUES (?1, ?2, ?3, ?4)",
        params![game, name, program, args],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Changes one of the user's own ways: what it's called, its program and its arguments. It stays the
/// one Play starts if it was.
pub fn change(
    conn: &Connection,
    game: i64,
    copy: &Copy,
    way: &Way,
    name: &str,
    program: Option<&str>,
    args: &[String],
) -> Result<(), String> {
    let id = own_id(way, "Only your own can be changed.")?;
    let (name, program, args) = checked(copy, name, program, args)?;
    conn.execute(
        "UPDATE ways SET name = ?1, program = ?2, args = ?3 WHERE id = ?4 AND game = ?5",
        params![name, program, args, id, game],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A way of one's own as it's kept: its name, program and arguments.
fn checked(
    copy: &Copy,
    name: &str,
    program: Option<&str>,
    args: &[String],
) -> Result<(String, Option<String>, String), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("It needs a name.".into());
    }
    let program = program.map(str::trim).filter(|p| !p.is_empty());
    if program.is_none() && args.is_empty() {
        return Err("Give it a program, or arguments.".into());
    }
    let program = program
        .map(|p| {
            let p = in_folder(Path::new(p), copy.install_dir.as_deref())?;
            let inside = copy
                .install_dir
                .as_ref()
                .and_then(|d| p.strip_prefix(d).ok().map(Path::to_path_buf));
            Ok::<_, String>(inside.unwrap_or(p).display().to_string())
        })
        .transpose()?;
    let args = serde_json::to_string(args).unwrap_or_default();
    Ok((name.to_string(), program, args))
}

/// The number of one of the user's own ways; `not`: what to say of a store's.
fn own_id(way: &Way, not: &str) -> Result<i64, String> {
    way.id
        .strip_prefix("own:")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| not.to_string())
}

/// Takes one of the user's own ways away.
pub fn remove(conn: &Connection, game: i64, way: &Way) -> Result<(), String> {
    let id = own_id(way, "Only your own can be removed.")?;
    conn.execute("DELETE FROM ways WHERE id = ?1 AND game = ?2", [id, game])
        .and_then(|_| {
            conn.execute(
                "UPDATE games SET way = NULL WHERE id = ?1 AND way = ?2",
                params![game, way.id],
            )
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Play starts this one from now on.
pub fn set_default(conn: &Connection, game: i64, way: &Way) -> Result<(), String> {
    conn.execute(
        "UPDATE games SET way = ?1 WHERE id = ?2",
        params![way.id, game],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The copy of a game its ways are about: the one Play starts, else any.
pub fn copy_of(conn: &Connection, game: i64, store: Option<&str>) -> Result<Copy, String> {
    let info = queries::info(conn, game)?;
    crate::launch::pick_copy(&info, store).or_else(|e| {
        info.copies
            .iter()
            .find(|c| store.is_none_or(|s| s == c.store))
            .cloned()
            .ok_or(e)
    })
}

/// Words as a shell writes them.
fn quote(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            let plain = !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_=./:+,%@".contains(c));
            if plain {
                w.clone()
            } else {
                format!("'{}'", w.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::{Engine, Store, StoreGame, StoreWay};
    use std::sync::Arc;

    struct Shop;
    impl Store for Shop {
        fn id(&self) -> &'static str {
            "shop"
        }
        fn name(&self) -> &'static str {
            "Shop"
        }
        fn games(&self) -> Result<Vec<StoreGame>, String> {
            Ok(Vec::new())
        }
        fn launch(&self, _: &str) -> Result<LaunchCommand, String> {
            Ok(LaunchCommand::new("/g/game.exe").arg("-first"))
        }
        fn ways(&self, _: &str) -> Vec<StoreWay> {
            ["Play", "Editor"]
                .map(|n| StoreWay {
                    name: n.into(),
                    detail: format!("{n}.exe"),
                })
                .into()
        }
        fn launch_way(&self, _: &str, way: &str) -> Result<LaunchCommand, String> {
            Ok(LaunchCommand::new(format!("/g/{way}.exe")))
        }
    }
    struct Module;
    impl ludrift_core::Module for Module {
        fn info(&self) -> ludrift_core::ModuleInfo {
            ludrift_core::ModuleInfo {
                id: "shop",
                name: "",
                summary: "",
            }
        }
        fn register(&self, r: &mut ludrift_core::Registrar) {
            r.store(Shop);
            r.action(ludrift_core::action(
                "shop.run",
                "Runs the test with a context.",
                ludrift_core::Safety::Reads,
                |cx, _: ludrift_core::NoInput| {
                    check(cx);
                    Ok(true)
                },
            ));
        }
    }

    fn check(cx: &Context) {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&d.path().join("l.db")).unwrap();
        let game = crate::db::game_for_entry(&conn, "shop", "1", "Game").unwrap();
        let folder = d.path().join("Game");
        std::fs::create_dir_all(folder.join("mods")).unwrap();
        std::fs::write(folder.join("mods/loader.exe"), "MZ").unwrap();
        let copy = Copy {
            store: "shop".into(),
            store_id: "1".into(),
            installed: true,
            install_dir: Some(folder.clone()),
            ..Copy::default()
        };
        let names = |all: &[Way]| all.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
        let all = list(cx, &conn, game, &copy).unwrap();
        assert_eq!(names(&all), ["Play", "Editor"]);
        assert!(all[0].default && !all[1].default);

        // one's own: a program in the game's folder, and only other arguments
        let inside = folder.join("mods/loader.exe").display().to_string();
        add(
            &conn,
            game,
            &copy,
            "With mods",
            Some(&inside),
            &["-x y".into()],
        )
        .unwrap();
        add(&conn, game, &copy, "No intro", None, &["-skipintro".into()]).unwrap();
        assert!(add(&conn, game, &copy, "Nothing", None, &[]).is_err());
        assert!(add(&conn, game, &copy, "Gone", Some("/nowhere.exe"), &[]).is_err());
        let all = list(cx, &conn, game, &copy).unwrap();
        assert_eq!(names(&all), ["Play", "Editor", "With mods", "No intro"]);
        assert_eq!(all[2].detail, "mods/loader.exe '-x y'");

        let run = |asked: Option<&str>, copy: &Copy| {
            let w = pick(cx, &conn, game, copy, asked)?;
            w.apply(w.command(&Shop, copy)?, copy)
        };
        assert_eq!(run(None, &copy).unwrap().args, ["-first"]);
        let editor = run(Some("editor"), &copy).unwrap();
        assert_eq!(editor.program, Path::new("/g/Editor.exe"));
        let mods = run(Some("With mods"), &copy).unwrap();
        assert_eq!(mods.program, folder.join("mods/loader.exe"));
        assert_eq!(mods.args, ["-x y"]);
        assert_eq!(mods.working_dir, Some(folder.join("mods")));
        assert_eq!(
            run(Some("No intro"), &copy).unwrap().args,
            ["-first", "-skipintro"]
        );
        assert!(run(Some("No such"), &copy).is_err());

        // what Play starts, until it's removed
        set_default(&conn, game, &all[3]).unwrap();
        assert_eq!(run(None, &copy).unwrap().args, ["-first", "-skipintro"]);
        // changed, it stays the one Play starts; a store's can't be changed
        let change =
            |way: &Way, args: &[String]| change(&conn, game, &copy, way, "Straight in", None, args);
        change(&all[3], &["-nointro".into()]).unwrap();
        assert_eq!(run(None, &copy).unwrap().args, ["-first", "-nointro"]);
        assert_eq!(list(cx, &conn, game, &copy).unwrap()[3].name, "Straight in");
        assert!(change(&all[0], &["-x".into()]).is_err());
        assert!(change(&all[3], &[]).is_err());
        assert!(remove(&conn, game, &all[0]).is_err());
        remove(&conn, game, &all[3]).unwrap();
        let all = list(cx, &conn, game, &copy).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].default);

        // Steam starts its games itself: ludrift-run puts the program in
        let steam = Copy {
            store: "steam".into(),
            ..copy.clone()
        };
        let cmd = all[2].apply(LaunchCommand::new("ludrift"), &steam).unwrap();
        assert_eq!(cmd.program, Path::new("ludrift"));
        assert_eq!(cmd.env[PROGRAM], inside);
        assert_eq!(cmd.env[ARGS], "'-x y'");
    }

    #[test]
    fn the_stores_ways_and_ones_own() {
        let engine = Arc::new(Engine::builder().boxed(Box::new(Module)).build().unwrap());
        engine
            .call(
                ludrift_core::Caller::Window,
                "shop.run",
                serde_json::Value::Null,
            )
            .unwrap();
    }
}
