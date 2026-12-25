//! Pictures for what a game's stores don't have (most of Epic's games have no logo and no icon, some
//! of Steam's no logo): looked for on Steam, when it surely has the same game, then on SteamGridDB,
//! with the user's key. `art.look` does it.
//!
//! What's found is kept in the `art` table as a spare ([`crate::griddb::Role::Spare`]): a store's own
//! picture wins again as soon as there is one. That nothing was found is kept too, for [`AGAIN`].
//!
//! One search goes on at a time ([`LINE`]), slowly: the games someone looks at first, then every
//! other one that lacks a picture. Each game's answer is kept as it comes, so a search that was cut
//! off goes on where it was. It waits while a game runs.

use crate::db::{self, now};
use crate::griddb::{self, Kept, Role, Rules};
use crate::queries::{self, Lacking};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, String>;

/// A picture nobody had is looked for again after four weeks.
const AGAIN: i64 = 28 * 24 * 3600;
/// Between two games nobody waits for: a few hundred take half an hour, and no one notices.
const PAUSE: Duration = Duration::from_secs(3);
/// How often it's looked whether a running game has ended.
const PLAYING: Duration = Duration::from_secs(10);
/// So many games in a row whose sites don't answer: there's no network. The next search goes on.
const SILENT: usize = 4;
/// So many games wait to be looked at first: of a long list scrolled through, the rest take their
/// turn with the others.
const FIRST: usize = 40;
/// How many pictures of a kind are tried before it counts as having none.
const TRIED: usize = 3;

/// Who is asked, and when.
pub trait Sources {
    /// What Settings says.
    fn rules(&self) -> Rules;
    /// A game runs: nothing is asked meanwhile.
    fn playing(&self) -> bool {
        ludrift_core::playing::anyone()
    }
    /// Waits before a game nobody waits for, until someone does.
    fn pause(&self) {
        let until = Instant::now() + PAUSE;
        while Instant::now() < until && line().first.is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    /// The Steam app that is surely the game with this name.
    fn on_steam(&self, name: &str) -> Result<Option<String>>;
    /// Steam's own pictures of an app by kind, the best of each first.
    fn steam(&self, id: &str) -> Result<BTreeMap<String, Vec<String>>>;
    /// Whether SteamGridDB can be asked (there's a key).
    fn has_key(&self) -> bool;
    /// SteamGridDB's pictures of a kind, the best first.
    fn griddb(&self, name: &str, steam: Option<&str>, kind: &str) -> Result<Vec<String>>;
    /// Fetches a picture into the cache: its file; `None`: the address gives none.
    fn fetch(&self, url: &str) -> Result<Option<String>>;
}

/// A picture that was found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub game: i64,
    pub kind: &'static str,
    /// Its file.
    pub picture: String,
}

/// What a search did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Searched {
    /// The games looked at, and the pictures found.
    pub games: usize,
    pub found: usize,
    /// Another search goes on already: it looks at these games too.
    pub going: bool,
}

/// The games to look at.
struct Line {
    /// Those someone looks at now, in the order they were asked for.
    first: VecDeque<i64>,
    /// Then every game that lacks a picture.
    all: bool,
    going: bool,
    /// How many are left, for who asks.
    left: usize,
    /// Why SteamGridDB can't be asked, as the last search heard.
    trouble: Option<String>,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    first: VecDeque::new(),
    all: false,
    going: false,
    left: 0,
    trouble: None,
});

fn line() -> MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many games the search that goes on still has to look at, and why SteamGridDB couldn't be
/// asked.
pub fn state() -> (usize, Option<String>) {
    let line = line();
    (line.left, line.trouble.clone())
}

/// Puts games in line (`None`: all that lack a picture). Gives whether the caller is the one to look
/// at them: else a search goes on, and gets to them.
fn join(games: Option<&[i64]>) -> bool {
    let mut line = line();
    match games {
        None => line.all = true,
        Some(games) => {
            // the ones asked for last are on screen now
            line.first.retain(|g| !games.contains(g));
            for g in games.iter().rev() {
                line.first.push_front(*g);
            }
            if line.first.len() > FIRST {
                line.first.truncate(FIRST);
                line.all = true;
            }
        }
    }
    !std::mem::replace(&mut line.going, true)
}

/// The next game to look at, and whether someone waits for it. `None`: the search is over.
fn next(rest: &mut VecDeque<i64>, list: &dyn Fn() -> Result<Vec<i64>>) -> Option<(i64, bool)> {
    let mut line = line();
    if std::mem::take(&mut line.all) {
        *rest = list().unwrap_or_default().into();
    }
    let next = match line.first.pop_front() {
        Some(id) => Some((id, true)),
        None => rest.pop_front().map(|id| (id, false)),
    };
    line.left = line.first.len() + rest.len() + usize::from(next.is_some());
    line.going = next.is_some();
    next
}

/// Ends the search with games still in line: the next one gets to them.
fn stop() {
    let mut line = line();
    line.first.clear();
    line.all = false;
    line.left = 0;
    line.going = false;
}

/// Whether to look for a picture none of its stores has: not one that was looked for lately, unless
/// there's now a key that SteamGridDB wasn't asked with.
fn due(kept: &Kept, has_key: bool) -> bool {
    kept.spare.as_ref().is_none_or(|s| {
        s.picture.is_some() || now() - s.at > AGAIN || (has_key && s.source != "steamgriddb")
    })
}

/// The turn at searching. However it ends, another can begin.
struct Turn {
    over: bool,
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.over {
            stop();
        }
    }
}

/// Looks for the pictures `games` lack (`None`: every game) in the library at `library`. `told` hears
/// of each one found.
pub fn look(
    games: Option<&[i64]>,
    library: &Path,
    from: &dyn Sources,
    told: &dyn Fn(&Found),
) -> Result<Searched> {
    let going = Searched {
        going: true,
        ..Searched::default()
    };
    if !join(games) {
        return Ok(going);
    }
    let mut turn = Turn { over: false };
    let conn = db::open(library).map_err(queries::sql)?;
    // nor does another Ludrift (the terminal's own) search the same library (one here that just
    // ended lets go in a moment)
    let lock = library.with_extension("art.lock");
    let asked = Instant::now();
    let held = || asked.elapsed() > Duration::from_secs(2);
    let Some(_one) = ludrift_core::files::lock(&lock, &held)? else {
        return Ok(going);
    };
    let mut rest = VecDeque::new();
    let mut done = Searched::default();
    let mut silent = 0;
    // it says no to every game: Steam alone is asked from there on
    let mut refused: Option<String> = None;
    line().trouble = None;
    let list = || {
        let due = |k: &Kept| due(k, from.has_key());
        let all = queries::lacking(&conn, None, &from.rules(), &due)?;
        Ok(all.into_iter().map(|l| l.id).collect())
    };
    loop {
        while from.playing() {
            std::thread::sleep(PLAYING);
        }
        let rules = from.rules();
        if !rules.elsewhere {
            break;
        }
        let Some((id, waited_for)) = next(&mut rest, &list) else {
            // (another may have begun already)
            turn.over = true;
            break;
        };
        // (as it is now: a refresh may have brought it since)
        let due = |k: &Kept| due(k, from.has_key());
        let lacking = queries::lacking(&conn, Some(id), &rules, &due)?;
        let Some(game) = lacking.into_iter().next() else {
            continue;
        };
        let answers = find(&game, from, &mut refused);
        done.games += 1;
        silent = if answers.is_empty() { silent + 1 } else { 0 };
        for a in answers {
            let picture = a.found.as_ref().map(|(url, _)| url.as_str());
            griddb::keep(&conn, id, a.kind, Role::Spare, picture, Some(a.source))?;
            if let Some((_, file)) = a.found {
                done.found += 1;
                told(&Found {
                    game: id,
                    kind: a.kind,
                    picture: file,
                });
            }
        }
        line().trouble = refused.clone();
        if silent >= SILENT {
            break;
        }
        if !waited_for {
            from.pause();
        }
    }
    Ok(done)
}

/// What was found out about one kind of picture of a game.
#[derive(Debug, PartialEq)]
struct Answer {
    kind: &'static str,
    /// Its address and its file; `None`: nobody has it.
    found: Option<(String, String)>,
    /// Where it's from, or who was asked last.
    source: &'static str,
}

/// Asks for the pictures a game lacks. A kind someone didn't answer about isn't in the answers: it's
/// asked for again. `refused`: why SteamGridDB is asked no more.
fn find(game: &Lacking, from: &dyn Sources, refused: &mut Option<String>) -> Vec<Answer> {
    let mut steam_silent = false;
    let steam_id = game.steam.clone().or_else(|| {
        from.on_steam(&game.name).unwrap_or_else(|_| {
            steam_silent = true;
            None
        })
    });
    let on_steam = steam_id.as_ref().map(|id| from.steam(id));
    let on_steam = on_steam.unwrap_or_else(|| Ok(BTreeMap::new()));
    let on_steam = on_steam.unwrap_or_else(|_| {
        steam_silent = true;
        BTreeMap::new()
    });
    let mut out = Vec::new();
    for &kind in &game.kinds {
        let mut silent = steam_silent;
        // the first one that is there
        let mut first = |list: &[String]| {
            list.iter()
                .take(TRIED)
                .find_map(|url| match from.fetch(url) {
                    Ok(file) => Some((url.clone(), file?)),
                    Err(_) => {
                        silent = true;
                        None
                    }
                })
        };
        let mut source = "steam";
        let mut found = first(on_steam.get(kind).map_or(&[][..], Vec::as_slice));
        if found.is_none() && from.has_key() && refused.is_none() {
            match from.griddb(&game.name, steam_id.as_deref(), kind) {
                Ok(list) => {
                    found = first(&list);
                    source = "steamgriddb";
                }
                Err(e) => {
                    silent = true;
                    if griddb::stops_all(&e) {
                        *refused = Some(e);
                    }
                }
            }
        }
        if found.is_some() || !silent {
            out.push(Answer {
                kind,
                found,
                source,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Sources that know a few games, and note what they were asked.
    #[derive(Default)]
    struct Known {
        off: Cell<bool>,
        key: Cell<bool>,
        /// What SteamGridDB says instead of answering.
        refuses: RefCell<Option<String>>,
        /// Steam's sites don't answer.
        silent: Cell<bool>,
        asked: RefCell<Vec<String>>,
    }

    impl Known {
        fn note(&self, what: String) {
            self.asked.borrow_mut().push(what);
        }
        fn asked(&self) -> Vec<String> {
            self.asked.take()
        }
    }

    impl Sources for Known {
        fn rules(&self) -> Rules {
            Rules {
                first: Vec::new(),
                elsewhere: !self.off.get(),
            }
        }
        fn playing(&self) -> bool {
            false
        }
        fn pause(&self) {}
        fn on_steam(&self, name: &str) -> Result<Option<String>> {
            self.note(format!("find {name}"));
            match self.silent.get() {
                true => Err("Steam didn't answer".into()),
                false => Ok((name == "Portal").then(|| "400".into())),
            }
        }
        fn steam(&self, id: &str) -> Result<BTreeMap<String, Vec<String>>> {
            self.note(format!("steam {id}"));
            if self.silent.get() {
                return Err("Steam didn't answer".into());
            }
            let all = [("400", "logo"), ("400", "icon"), ("7", "hero")];
            Ok(all
                .into_iter()
                .filter(|(app, _)| *app == id)
                .map(|(_, kind)| {
                    let at = |n: &str| format!("https://steam/{id}/{kind}{n}");
                    (kind.to_string(), vec![at("-gone"), at("")])
                })
                .collect())
        }
        fn has_key(&self) -> bool {
            self.key.get()
        }
        fn griddb(&self, name: &str, steam: Option<&str>, kind: &str) -> Result<Vec<String>> {
            self.note(format!("griddb {name} {} {kind}", steam.unwrap_or("-")));
            match &*self.refuses.borrow() {
                Some(e) => Err(e.clone()),
                None if name == "Nobody's" => Ok(Vec::new()),
                None => Ok(vec![format!("https://griddb/{kind}")]),
            }
        }
        fn fetch(&self, url: &str) -> Result<Option<String>> {
            Ok(
                (!url.ends_with("-gone"))
                    .then(|| format!("/cache/{}", url.replace("https://", ""))),
            )
        }
    }

    fn game(steam: Option<&str>, name: &str, kinds: &[&'static str]) -> Lacking {
        Lacking {
            id: 1,
            name: name.into(),
            steam: steam.map(Into::into),
            kinds: kinds.into(),
        }
    }

    /// (kind, address, where from) of each answer.
    fn told(answers: Vec<Answer>) -> Vec<(&'static str, Option<String>, &'static str)> {
        let one = |a: Answer| (a.kind, a.found.map(|(url, _)| url), a.source);
        answers.into_iter().map(one).collect()
    }

    #[test]
    fn steam_is_asked_first_and_steamgriddb_for_the_rest() {
        let from = Known::default();
        from.key.set(true);
        let got = find(&game(None, "Portal", &["cover", "logo"]), &from, &mut None);
        assert_eq!(
            told(got),
            [
                ("cover", Some("https://griddb/cover".into()), "steamgriddb"),
                // the larger one's address gives nothing: the next
                ("logo", Some("https://steam/400/logo".into()), "steam"),
            ]
        );
        assert_eq!(
            from.asked(),
            ["find Portal", "steam 400", "griddb Portal 400 cover"]
        );
        // one of Steam's own is known by its id
        find(&game(Some("7"), "Zuma", &["hero"]), &from, &mut None);
        assert_eq!(from.asked(), ["steam 7"]);
        // without a key Steam is all there is
        from.key.set(false);
        let got = find(&game(None, "Rime", &["logo"]), &from, &mut None);
        assert_eq!(told(got), [("logo", None, "steam")]);
        assert_eq!(from.asked(), ["find Rime"]);
    }

    #[test]
    fn who_didnt_answer_is_asked_again() {
        let from = Known::default();
        from.silent.set(true);
        assert!(find(&game(None, "Portal", &["logo"]), &from, &mut None).is_empty());
        // what the other one has is taken
        from.key.set(true);
        let got = find(&game(None, "Portal", &["logo"]), &from, &mut None);
        assert_eq!(told(got)[0].2, "steamgriddb");
        // a key it doesn't take: it's asked once, Steam goes on
        from.silent.set(false);
        from.asked();
        let no = "SteamGridDB doesn't accept your SteamGridDB key. Give another in Settings.";
        from.refuses.replace(Some(no.into()));
        let mut refused = None;
        let got = find(
            &game(None, "Portal", &["cover", "hero", "logo"]),
            &from,
            &mut refused,
        );
        assert_eq!(refused.as_deref(), Some(no));
        let asked = from.asked();
        let griddb = asked.iter().filter(|a| a.starts_with("griddb"));
        assert_eq!(griddb.count(), 1);
        assert!(
            told(got)
                .iter()
                .any(|(k, p, _)| *k == "logo" && p.is_some())
        );
    }

    #[test]
    fn nothing_found_is_remembered_for_a_while() {
        let none = |source: &str, at: i64| Kept {
            spare: Some(griddb::Spare {
                picture: None,
                source: source.into(),
                at,
            }),
            ..Kept::default()
        };
        assert!(due(&Kept::default(), false));
        assert!(!due(&none("steam", now()), false));
        assert!(due(&none("steam", now()), true), "a key was given since");
        assert!(!due(&none("steamgriddb", now()), true));
        assert!(due(&none("steamgriddb", now() - AGAIN - 5), true));
    }

    /// The whole search, in a library with a game that has everything, two Epic games without a logo,
    /// one hidden and one whose logo was cleared. (One test: a program has one line of games.)
    #[test]
    fn a_search_fills_what_the_stores_lack() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("library.db");
        let conn = db::open(&p).unwrap();
        conn.execute_batch(
            "INSERT INTO games (id, name, added, hidden) VALUES
                (1, 'Whole', 0, 0), (2, 'Portal', 0, 0), (3, 'Nobody''s', 0, 0), (4, 'Hidden', 0, 1),
                (5, 'Bare', 0, 0);
             INSERT INTO entries (game, store, store_id, name, cover, hero, logo, icon) VALUES
                (1, 'steam', '1', 'Whole', '/c', '/h', '/l', '/i'),
                (2, 'epic', 'p', 'Portal', '/c', '/h', NULL, '/i'),
                (3, 'epic', 'n', 'Nobody''s', '/c', '/h', NULL, '/i'),
                (4, 'epic', 'h', 'Hidden', '/c', '/h', NULL, '/i'),
                (5, 'epic', 'b', 'Bare', '/c', '/h', NULL, '/i');",
        )
        .unwrap();
        griddb::clear(&conn, 5, "logo").unwrap();
        let from = Known::default();
        let found = RefCell::new(Vec::new());
        let told = |f: &Found| found.borrow_mut().push((f.game, f.kind, f.picture.clone()));
        let search = |games: Option<&[i64]>| look(games, &p, &from, &told).unwrap();
        let logo = |id| queries::info(&conn, id).unwrap().summary.art.logo;

        // the setting is off: nobody is asked
        from.off.set(true);
        assert_eq!(search(None), Searched::default());
        assert!(from.asked().is_empty());
        from.off.set(false);

        let done = search(None);
        assert_eq!((done.games, done.found, done.going), (2, 1, false));
        assert_eq!(
            found.take(),
            [(2, "logo", "/cache/steam/400/logo".to_string())]
        );
        let mut asked = from.asked();
        asked.sort();
        assert_eq!(asked, ["find Nobody's", "find Portal", "steam 400"]);
        // what was found or not is known now
        assert_eq!(search(None).games, 0);
        assert!(from.asked().is_empty());
        // a hidden one is looked at when someone opens it
        assert_eq!(search(Some(&[4])).games, 1);
        from.asked();

        // with a key, SteamGridDB hasn't been asked yet about those
        from.key.set(true);
        assert_eq!((search(None).games, found.take()), (1, vec![]));
        assert_eq!(from.asked(), ["find Nobody's", "griddb Nobody's - logo"]);
        assert_eq!(search(None).games, 0);

        // the store has one now: it wins; and it's gone again: the one found is still there
        let mine = griddb::all(&conn).unwrap();
        let spare = mine[&2]["logo"].spare.clone().unwrap();
        assert_eq!(spare.picture.as_deref(), Some("https://steam/400/logo"));
        let rules = from.rules();
        let shown = |store: Option<&str>| {
            let store = store.map(|p| ("epic".to_string(), p.to_string()));
            griddb::pick("logo", store, mine[&2].get("logo"), &rules)
        };
        assert_eq!(shown(Some("/l")).picture.as_deref(), Some("/l"));
        assert!(shown(None).spare);
        // the cleared one stays cleared, and says so
        assert_eq!(logo(5), None);
        assert_eq!(queries::info(&conn, 5).unwrap().summary.cleared, ["logo"]);
        // a search that ended lets the next one begin
        assert!(!line().going);
    }
}
