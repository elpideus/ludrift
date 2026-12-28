//! Reading and changing the library. Plain functions over a [`Connection`], so tests can run them
//! on a temporary database.

use crate::db::{self, now};
use crate::griddb::{Kept, Pictures, Rules, Shown};
use crate::model::*;
use crate::playtimes::{self, Edits, Record};
use crate::umu::is_windows_program;
use ludrift_core::prefs::LogoPlace;
use ludrift_core::{Art, Store, StoreGame};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Result<T> = std::result::Result<T, String>;

pub(crate) fn sql(e: rusqlite::Error) -> String {
    format!("the library database: {e}")
}

// ------------------------------------------------------------------------------------------ refresh

/// What a refresh found in one store.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct StoreReport {
    pub store: String,
    pub games: usize,
    /// Copies the library didn't have. One of a game it has on another store counts too.
    pub new: usize,
    /// The games that weren't in the library at all, by their ids.
    pub added: Vec<i64>,
    /// The games those copies are of, whether the library had them or not.
    #[serde(skip)]
    pub came: Vec<i64>,
    /// Nobody is signed in to it any more: the library has games of it.
    pub signed_out: bool,
    /// Set when the store couldn't be asked; the games it didn't tell about stay as they were.
    pub error: Option<String>,
}

/// What a store answered: its games, and why its account couldn't be asked.
struct Answer {
    games: std::result::Result<Vec<StoreGame>, String>,
    account: Option<String>,
}

/// Asks a store for its games; `anew`: its account too, not only what it kept.
fn ask(store: &dyn Store, anew: bool) -> Answer {
    let account = (anew && !store.signed_out())
        .then(|| store.ask_account().err())
        .flatten();
    let mut games = store.games();
    if let Ok(games) = &mut games {
        crate::versions::look(store, games);
    }
    Answer { games, account }
}

/// Puts a store's answer in the library.
fn save(conn: &Connection, store: &dyn Store, answer: Answer) -> Result<StoreReport> {
    let id = store.id();
    let report = StoreReport {
        store: id.into(),
        signed_out: store.signed_out() && has_copies(conn, id).map_err(sql)?,
        ..Default::default()
    };
    Ok(match answer.games {
        Ok(games) => {
            let (came, added) = save_store_games(conn, id, &games).map_err(sql)?;
            StoreReport {
                games: games.len(),
                new: came.len(),
                added,
                came,
                error: answer.account,
                ..report
            }
        }
        Err(e) => StoreReport {
            error: Some(answer.account.unwrap_or(e)),
            ..report
        },
    })
}

fn has_copies(conn: &Connection, store: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM entries WHERE store = ?1)",
        [store],
        |r| r.get(0),
    )
}

/// Reads every store and brings the library up to date. A game a store no longer lists stays in the
/// library (with your status, notes and playtime), marked not installed.
pub fn refresh(conn: &Connection, stores: &[Arc<dyn Store>]) -> Result<Vec<StoreReport>> {
    look_at_custom(conn).map_err(sql)?;
    stores
        .iter()
        .map(|s| save(conn, s.as_ref(), ask(s.as_ref(), false)))
        .collect()
}

/// The same with every store's account asked anew. All at the same time, since one can take a minute:
/// each one's games are saved as they come, and `saved` told.
pub fn reload(
    conn: &Connection,
    stores: &[Arc<dyn Store>],
    saved: &dyn Fn(&StoreReport),
) -> Result<Vec<StoreReport>> {
    look_at_custom(conn).map_err(sql)?;
    std::thread::scope(|scope| {
        let (tell, told) = std::sync::mpsc::channel();
        for store in stores {
            let tell = tell.clone();
            scope.spawn(move || tell.send((store, ask(store.as_ref(), true))));
        }
        drop(tell);
        told.into_iter()
            .map(|(store, answer)| {
                let report = save(conn, store.as_ref(), answer)?;
                saved(&report);
                Ok(report)
            })
            .collect()
    })
}

/// Gives the games new copies are of, one for each copy, and those of them the library didn't have.
fn save_store_games(
    conn: &Connection,
    store: &str,
    games: &[StoreGame],
) -> rusqlite::Result<(Vec<i64>, Vec<i64>)> {
    let tx = conn.unchecked_transaction()?;
    let (mut came, mut added) = (Vec::new(), Vec::new());
    for g in games {
        let known: bool = tx
            .query_row(
                "SELECT 1 FROM entries WHERE store = ?1 AND store_id = ?2",
                params![store, g.id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        let game = db::game_for_entry(&tx, store, &g.id, &g.name)?;
        if !known {
            came.push(game);
            // the game came with this copy when it has no other
            let there: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM entries WHERE game = ?1)",
                [game],
                |r| r.get(0),
            )?;
            if !there {
                added.push(game);
            }
        }
        tx.execute(
            "INSERT INTO entries (game, store, store_id, name, installed, install_dir, size_bytes,
                playtime_minutes, last_played, cover, hero, logo, icon, update_version, linux)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT (store, store_id) DO UPDATE SET
                name = excluded.name, installed = excluded.installed,
                install_dir = excluded.install_dir, size_bytes = excluded.size_bytes,
                playtime_minutes = excluded.playtime_minutes, last_played = excluded.last_played,
                cover = excluded.cover, hero = excluded.hero, logo = excluded.logo, icon = excluded.icon,
                update_version = excluded.update_version,
                linux = COALESCE(excluded.linux, linux)",
            params![
                game,
                store,
                g.id,
                g.name,
                g.installed,
                g.install_dir.as_ref().map(|p| p.display().to_string()),
                g.size_bytes.map(|s| s as i64),
                g.playtime_minutes as i64,
                g.last_played.map(|t| t as i64),
                g.art.cover,
                g.art.hero,
                g.art.logo,
                g.art.icon,
                g.update,
                g.linux,
            ],
        )?;
    }
    // copies the store didn't list this time: no longer installed
    let listed: Vec<&str> = games.iter().map(|g| g.id.as_str()).collect();
    let mut stmt = tx.prepare("SELECT store_id FROM entries WHERE store = ?1 AND installed = 1")?;
    let gone: Vec<String> = stmt
        .query_map([store], |r| r.get(0))?
        .filter_map(|r| r.ok())
        .filter(|id: &String| !listed.contains(&id.as_str()))
        .collect();
    drop(stmt);
    for id in gone {
        tx.execute(
            "UPDATE entries SET installed = 0, update_version = NULL WHERE store = ?1 AND store_id = ?2",
            params![store, id],
        )?;
    }
    tx.commit()?;
    Ok((came, added))
}

// ------------------------------------------------------------------------------------------ reading

struct Row {
    id: i64,
    name: String,
    favorite: bool,
    hidden: bool,
    status: Status,
    rating: Option<u8>,
    notes: String,
    added: i64,
    preferred_store: Option<String>,
    /// What the user edited of how it was played ([`Edits::read`]).
    played: Option<String>,
    logo_place: Option<LogoPlace>,
    name_with_logo: Option<bool>,
}

/// A logo's place as the database has it, by its name in Settings (one this Ludrift doesn't know:
/// none).
fn place_named(name: Option<String>) -> Option<LogoPlace> {
    serde_json::from_value(name?.into()).ok()
}

fn rows(conn: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, favorite, hidden, status, rating, notes, added, preferred_store, played,
                logo_place, name_with_logo
         FROM games",
    )?;
    stmt.query_map([], |r| {
        Ok(Row {
            id: r.get(0)?,
            name: r.get(1)?,
            favorite: r.get(2)?,
            hidden: r.get(3)?,
            status: Status::from_key(&r.get::<_, String>(4)?),
            rating: r.get::<_, Option<i64>>(5)?.map(|v| v.clamp(0, 100) as u8),
            notes: r.get(6)?,
            added: r.get(7)?,
            preferred_store: r.get(8)?,
            played: r.get(9)?,
            logo_place: place_named(r.get(10)?),
            name_with_logo: r.get(11)?,
        })
    })?
    .collect()
}

/// The installed copies of games Ludrift starts itself, with the games' names.
pub fn installed_outside_steam(conn: &Connection) -> rusqlite::Result<Vec<(Copy, String)>> {
    let mut names = conn.prepare("SELECT name FROM games WHERE id = ?1")?;
    let mut out: Vec<(Copy, String)> = Vec::new();
    for (game, rows) in entries(conn)? {
        for e in rows {
            if e.copy.installed && e.copy.store != "steam" {
                let name = names.query_row([game], |r| r.get::<_, String>(0))?;
                out.push((e.copy, name));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

/// A program the user starts a game with: an own game's, or an own way to start one.
pub struct OwnProgram {
    /// The game's name.
    pub game: String,
    /// The game's folder: a program may be named as seen from there.
    pub folder: Option<PathBuf>,
    /// None: the game's own, with other arguments.
    pub program: Option<PathBuf>,
    /// As JSON.
    pub args: String,
}

/// The programs the user starts games with (a game with several copies: once for each).
pub fn own_programs(conn: &Connection) -> rusqlite::Result<Vec<OwnProgram>> {
    conn.prepare(
        "SELECT g.name, e.install_dir, w.program, w.args FROM ways w
         JOIN games g ON g.id = w.game LEFT JOIN entries e ON e.game = g.id
         UNION ALL
         SELECT COALESCE(g.name, c.program), e.install_dir, c.program, c.args FROM custom c
         LEFT JOIN entries e ON e.store = 'custom' AND e.store_id = c.store_id
         LEFT JOIN games g ON g.id = e.game",
    )?
    .query_map([], |r| {
        Ok(OwnProgram {
            game: r.get(0)?,
            folder: r.get::<_, Option<String>>(1)?.map(PathBuf::from),
            program: r.get::<_, Option<String>>(2)?.map(PathBuf::from),
            args: r.get(3)?,
        })
    })?
    .collect()
}

/// The folders of the installed games, with their sizes.
pub fn install_dirs(conn: &Connection) -> rusqlite::Result<Vec<(PathBuf, u64)>> {
    let mut stmt = conn.prepare(
        "SELECT install_dir, COALESCE(size_bytes, 0) FROM entries
         WHERE installed = 1 AND install_dir IS NOT NULL AND store != 'custom'",
    )?;
    stmt.query_map([], |r| {
        Ok((
            PathBuf::from(r.get::<_, String>(0)?),
            r.get::<_, i64>(1)?.max(0) as u64,
        ))
    })?
    .collect()
}

struct EntryRow {
    copy: Copy,
    art: Art,
}

fn entries(conn: &Connection) -> rusqlite::Result<HashMap<i64, Vec<EntryRow>>> {
    let mut stmt = conn.prepare(
        "SELECT game, store, store_id, installed, install_dir, size_bytes, playtime_minutes,
                last_played, cover, hero, logo, icon, update_version, linux
         FROM entries ORDER BY store, store_id",
    )?;
    let mut out: HashMap<i64, Vec<EntryRow>> = HashMap::new();
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            EntryRow {
                copy: Copy {
                    store: r.get(1)?,
                    store_id: r.get(2)?,
                    installed: r.get(3)?,
                    install_dir: r.get::<_, Option<String>>(4)?.map(PathBuf::from),
                    size_bytes: r.get::<_, Option<i64>>(5)?.map(|s| s.max(0) as u64),
                    playtime_minutes: r.get::<_, i64>(6)?.max(0) as u64,
                    last_played: r.get(7)?,
                    update: r.get(12)?,
                    linux: r.get(13)?,
                    cared_for: false,
                },
                art: Art {
                    cover: r.get(8)?,
                    hero: r.get(9)?,
                    logo: r.get(10)?,
                    icon: r.get(11)?,
                },
            },
        ))
    })? {
        let (game, entry) = row?;
        out.entry(game).or_default().push(entry);
    }
    Ok(out)
}

/// Where a game's picture of a kind comes from ([`crate::griddb::pick`]): of its stores, the
/// preferred one is asked first.
fn picture(
    kind: &str,
    rows: &[EntryRow],
    preferred: Option<&str>,
    mine: Option<&Pictures>,
    rules: &Rules,
) -> Shown {
    let mut ordered: Vec<&EntryRow> = rows.iter().collect();
    ordered.sort_by_key(|e| Some(e.copy.store.as_str()) != preferred);
    let stores = ordered.into_iter().filter_map(|e| {
        let art = match kind {
            "cover" => &e.art.cover,
            "hero" => &e.art.hero,
            "logo" => &e.art.logo,
            _ => &e.art.icon,
        };
        let p = art.clone().filter(|p| !p.is_empty())?;
        Some((e.copy.store.clone(), p))
    });
    crate::griddb::pick(kind, stores, mine.and_then(|m| m.get(kind)), rules)
}

/// The art to show for a game, and the kinds that were said to show none.
fn best_art(
    rows: &[EntryRow],
    preferred: Option<&str>,
    mine: Option<&Pictures>,
    rules: &Rules,
) -> (Art, Vec<String>) {
    let mut cleared = Vec::new();
    let mut of = |kind: &str| {
        let shown = picture(kind, rows, preferred, mine, rules);
        if shown.from == "none" {
            cleared.push(kind.to_string());
        }
        // web art becomes its local copy once it was fetched (art.fetch)
        crate::art::local(shown.picture)
    };
    let art = Art {
        cover: of("cover"),
        hero: of("hero"),
        logo: of("logo"),
        icon: of("icon"),
    };
    (art, cleared)
}

/// Where each of a game's pictures comes from now, kind by kind (web ones by their address, which
/// is how SteamGridDB's lists know them).
pub fn shown(conn: &Connection, id: i64) -> Result<BTreeMap<&'static str, Shown>> {
    let row = rows(conn).map_err(sql)?.into_iter().find(|r| r.id == id);
    let row = row.ok_or_else(|| format!("no game #{id}"))?;
    let own = entries(conn).map_err(sql)?.remove(&id).unwrap_or_default();
    let mine = crate::griddb::all(conn).map_err(sql)?.remove(&id);
    let (preferred, rules) = (row.preferred_store.as_deref(), Rules::now());
    Ok(crate::griddb::KINDS
        .into_iter()
        .map(|kind| (kind, picture(kind, &own, preferred, mine.as_ref(), &rules)))
        .collect())
}

/// A game some of whose pictures none of its stores has.
#[derive(Clone, Debug, PartialEq)]
pub struct Lacking {
    pub id: i64,
    /// What it's looked for by: its name, or what it was said to be.
    pub name: String,
    /// Its Steam app, when that's one of its copies.
    pub steam: Option<String>,
    pub kinds: Vec<&'static str>,
}

/// The games that lack pictures now, those looked at most first: installed, favourites, the last
/// played. `due` says whether to look (again) for one that was looked for before. `only`: of this
/// game alone; else the hidden ones are left out.
pub fn lacking(
    conn: &Connection,
    only: Option<i64>,
    rules: &Rules,
    due: &dyn Fn(&Kept) -> bool,
) -> Result<Vec<Lacking>> {
    let mut entries = entries(conn).map_err(sql)?;
    let pictures = crate::griddb::all(conn).map_err(sql)?;
    let mut out = Vec::new();
    for row in rows(conn).map_err(sql)? {
        if only.map_or(row.hidden, |id| id != row.id) {
            continue;
        }
        let own = entries.remove(&row.id).unwrap_or_default();
        let mine = pictures.get(&row.id);
        let lacks = |kind: &&'static str| {
            let shown = picture(kind, &own, row.preferred_store.as_deref(), mine, rules);
            let kept = mine.and_then(|m| m.get(*kind));
            shown.picture.is_none() && shown.from != "none" && kept.is_none_or(due)
        };
        let kinds: Vec<&'static str> = crate::griddb::KINDS.into_iter().filter(lacks).collect();
        if kinds.is_empty() {
            continue;
        }
        let name = match known_as(conn, row.id)? {
            // it was said not to be looked up
            Some(n) if n.is_empty() => continue,
            said => said.unwrap_or_else(|| row.name.clone()),
        };
        let installed = own.iter().any(|e| e.copy.installed);
        let played = own.iter().filter_map(|e| e.copy.last_played).max();
        let steam = own.iter().find(|e| e.copy.store == "steam");
        out.push((
            (
                !installed,
                !row.favorite,
                std::cmp::Reverse(played),
                row.name,
            ),
            Lacking {
                id: row.id,
                name,
                steam: steam.map(|e| e.copy.store_id.clone()),
                kinds,
            },
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out.into_iter().map(|(_, l)| l).collect())
}

struct Loaded {
    summary: GameSummary,
    row: Row,
    copies: Vec<Copy>,
    /// What Ludrift tracked of it.
    tracked: Record,
}

fn load(conn: &Connection) -> rusqlite::Result<Vec<Loaded>> {
    let mut entries = entries(conn)?;
    let mut sessions = playtimes::tracked(conn)?;
    let pictures = crate::griddb::all(conn)?;
    let rules = Rules::now();
    Ok(rows(conn)?
        .into_iter()
        .map(|row| {
            let own = entries.remove(&row.id).unwrap_or_default();
            let tracked = sessions.remove(&row.id).unwrap_or_default();
            let played = Edits::read(row.played.as_deref()).on(&tracked.clone().with_stores(
                own.iter().map(|e| e.copy.playtime_minutes).sum(),
                own.iter().filter_map(|e| e.copy.last_played).max(),
            ));
            let mut stores: Vec<String> = own.iter().map(|e| e.copy.store.clone()).collect();
            stores.dedup();
            let preferred = row.preferred_store.as_deref();
            let (art, cleared) = best_art(&own, preferred, pictures.get(&row.id), &rules);
            let summary = GameSummary {
                id: row.id,
                name: row.name.clone(),
                stores,
                installed: own.iter().any(|e| e.copy.installed),
                update: own.iter().find_map(|e| e.copy.update.clone()),
                linux: own.iter().any(|e| e.copy.linux == Some(true)),
                playtime_minutes: played.minutes,
                last_played: played.last_played,
                status: row.status,
                favorite: row.favorite,
                hidden: row.hidden,
                rating: row.rating,
                added: row.added,
                size_bytes: own
                    .iter()
                    .filter(|e| e.copy.installed)
                    .filter_map(|e| e.copy.size_bytes)
                    .reduce(|a, b| a + b),
                in_collections: Vec::new(),
                art,
                cleared,
                logo_place: row.logo_place,
                name_with_logo: row.name_with_logo,
            };
            Loaded {
                summary,
                copies: own.into_iter().map(|e| e.copy).collect(),
                tracked,
                row,
            }
        })
        .collect())
}

fn collection(conn: &Connection, name: &str) -> Result<Option<Members>> {
    let found: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT id, rules FROM collections WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(sql)?;
    let Some((id, rules)) = found else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare("SELECT game FROM collection_games WHERE collection = ?1")
        .map_err(sql)?;
    let games = stmt
        .query_map([id], |r| r.get(0))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    Ok(Some(Members {
        name: name.into(),
        rules: rules.and_then(|r| serde_json::from_str::<Filter>(&r).ok()),
        games,
    }))
}

/// A collection: a smart one is its rules, a manual one its games.
struct Members {
    name: String,
    rules: Option<Filter>,
    games: HashSet<i64>,
}

impl Members {
    fn has(&self, l: &Loaded) -> bool {
        match &self.rules {
            Some(rules) => matches(l, rules),
            None => self.games.contains(&l.summary.id),
        }
    }
}

fn memberships(conn: &Connection) -> Result<Vec<Members>> {
    let mut names = conn
        .prepare("SELECT name FROM collections ORDER BY name")
        .map_err(sql)?;
    let names: Vec<String> = names
        .query_map([], |r| r.get(0))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    let mut all = Vec::new();
    for name in names {
        all.extend(collection(conn, &name)?);
    }
    Ok(all)
}

fn matches(l: &Loaded, f: &Filter) -> bool {
    let s = &l.summary;
    if s.hidden && !f.include_hidden {
        return false;
    }
    if let Some(words) = &f.search {
        let name = s.name.to_lowercase();
        if !words
            .to_lowercase()
            .split_whitespace()
            .all(|w| name.contains(w))
        {
            return false;
        }
    }
    f.installed.is_none_or(|i| s.installed == i)
        && f.favorite.is_none_or(|v| s.favorite == v)
        && f.linux.is_none_or(|v| s.linux == v)
        && f.status.is_none_or(|v| s.status == v)
        && f.store
            .as_ref()
            .is_none_or(|st| s.stores.iter().any(|x| x == st))
}

fn sort(list: &mut [GameSummary], sort: Sort) {
    match sort {
        Sort::Name => list.sort_by_key(|g| g.name.to_lowercase()),
        Sort::LastPlayed => list.sort_by_key(|g| std::cmp::Reverse(g.last_played)),
        Sort::Playtime => list.sort_by_key(|g| std::cmp::Reverse(g.playtime_minutes)),
        Sort::Added => list.sort_by_key(|g| std::cmp::Reverse(g.added)),
    }
}

/// The games matching a filter.
pub fn list(conn: &Connection, filter: &Filter) -> Result<Vec<GameSummary>> {
    let mut all = load(conn).map_err(sql)?;
    let collections = memberships(conn)?;
    for l in &mut all {
        l.summary.in_collections = collections
            .iter()
            .filter(|c| c.has(l))
            .map(|c| c.name.clone())
            .collect();
    }
    let collection = match &filter.collection {
        Some(name) => Some(
            collections
                .iter()
                .find(|c| c.name == *name)
                .ok_or_else(|| {
                    format!("no collection called “{name}” (see: ludrift collections list)")
                })?,
        ),
        None => None,
    };
    let mut out: Vec<GameSummary> = all
        .into_iter()
        .filter(|l| matches(l, filter))
        .filter(|l| collection.is_none_or(|c| c.has(l)))
        .map(|l| l.summary)
        .collect();
    sort(&mut out, filter.sort);
    if let Some(n) = filter.limit {
        out.truncate(n);
    }
    Ok(out)
}

/// Finds a game from what someone typed: `#12` or `12` (its id), its exact name, or words that
/// match only one game's name.
pub fn find(conn: &Connection, reference: &str) -> Result<i64> {
    let reference = reference.trim();
    // a store's own id: steam:46500, gog:1207658924
    if let Some((store, store_id)) = reference.split_once(':')
        && !store.is_empty()
        && store.chars().all(|c| c.is_ascii_lowercase())
        && let Ok(id) = conn.query_row(
            "SELECT game FROM entries WHERE store = ?1 AND store_id = ?2",
            [store, store_id.trim()],
            |r| r.get::<_, i64>(0),
        )
    {
        return Ok(id);
    }
    let all = rows(conn).map_err(sql)?;
    let by_id = reference.strip_prefix('#').unwrap_or(reference);
    if let Ok(id) = by_id.parse::<i64>()
        && all.iter().any(|r| r.id == id)
    {
        return Ok(id);
    }
    let lower = reference.to_lowercase();
    if let Some(r) = all.iter().find(|r| r.name.to_lowercase() == lower) {
        return Ok(r.id);
    }
    let key = db::match_key(reference);
    if !key.is_empty()
        && let Some(r) = all.iter().find(|r| db::match_key(&r.name) == key)
    {
        return Ok(r.id);
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let candidates: Vec<&Row> = all
        .iter()
        .filter(|r| {
            let n = r.name.to_lowercase();
            !words.is_empty() && words.iter().all(|w| n.contains(w))
        })
        .collect();
    match candidates.as_slice() {
        [one] => Ok(one.id),
        [] => Err(format!(
            "no game matches “{reference}” (see: ludrift library list)"
        )),
        many => Err(format!(
            "“{reference}” matches several games: {}. Use the full name or the #id.",
            many.iter()
                .take(8)
                .map(|r| format!("{} (#{})", r.name, r.id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Everything about one game.
pub fn info(conn: &Connection, id: i64) -> Result<GameInfo> {
    let l = load(conn)
        .map_err(sql)?
        .into_iter()
        .find(|l| l.summary.id == id)
        .ok_or_else(|| format!("no game #{id}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT c.name FROM collections c JOIN collection_games g ON g.collection = c.id
             WHERE g.game = ?1 ORDER BY c.name",
        )
        .map_err(sql)?;
    let collections = stmt
        .query_map([id], |r| r.get(0))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    Ok(GameInfo {
        summary: l.summary,
        notes: l.row.notes,
        preferred_store: l.row.preferred_store,
        copies: l.copies,
        collections,
        sessions: l.tracked.launches,
        tracked_minutes: l.tracked.minutes,
        own: own(conn, id)?,
        known_as: known_as(conn, id)?,
    })
}

/// What you said a game is, to look it up by: a name, or a link to its page. Empty: it isn't looked
/// up. `None`: by its own name.
fn known_as(conn: &Connection, id: i64) -> Result<Option<String>> {
    conn.query_row("SELECT known_as FROM games WHERE id = ?1", [id], |r| {
        r.get(0)
    })
    .map_err(sql)
}

// ------------------------------------------------------------------------------------------ changes

/// Says what a game is, to look it up by (see [`GameInfo::known_as`]).
pub fn set_known_as(conn: &Connection, id: i64, name: Option<&str>) -> Result<()> {
    match conn
        .execute(
            "UPDATE games SET known_as = ?1 WHERE id = ?2",
            params![name, id],
        )
        .map_err(sql)?
    {
        0 => Err(format!("no game #{id}")),
        _ => Ok(()),
    }
}

/// Sets one of a game's own fields.
pub fn set(conn: &Connection, id: i64, field: Field) -> Result<()> {
    let name = field.name();
    let n = match field {
        Field::Status(s) => conn.execute(
            "UPDATE games SET status = ?1 WHERE id = ?2",
            params![s.key(), id],
        ),
        Field::Rating(r) => conn.execute(
            "UPDATE games SET rating = ?1 WHERE id = ?2",
            params![r.map(|v| v.min(100) as i64), id],
        ),
        Field::Notes(n) => {
            conn.execute("UPDATE games SET notes = ?1 WHERE id = ?2", params![n, id])
        }
        Field::Favorite(f) => conn.execute(
            "UPDATE games SET favorite = ?1 WHERE id = ?2",
            params![f, id],
        ),
        Field::Hidden(h) => {
            conn.execute("UPDATE games SET hidden = ?1 WHERE id = ?2", params![h, id])
        }
        Field::PreferredStore(s) => conn.execute(
            "UPDATE games SET preferred_store = ?1 WHERE id = ?2",
            params![s, id],
        ),
        Field::LogoPlace(p) => {
            let name = p.and_then(|p| serde_json::to_value(p).ok());
            conn.execute(
                "UPDATE games SET logo_place = ?1 WHERE id = ?2",
                params![name.as_ref().and_then(|v| v.as_str()), id],
            )
        }
        Field::NameWithLogo(on) => conn.execute(
            "UPDATE games SET name_with_logo = ?1 WHERE id = ?2",
            params![on, id],
        ),
    }
    .map_err(sql)?;
    if n == 0 {
        return Err(format!("no game #{id}"));
    }
    // for the other computers (a game without a store copy has nothing to sync by)
    let _ = crate::sync::note_game(conn, id, name);
    Ok(())
}

/// A field of a game that's yours to set.
pub enum Field {
    Status(Status),
    Rating(Option<u8>),
    Notes(String),
    Favorite(bool),
    Hidden(bool),
    PreferredStore(Option<String>),
    /// None: as Settings says.
    LogoPlace(Option<LogoPlace>),
    /// None: as Settings says.
    NameWithLogo(Option<bool>),
}

impl Field {
    /// Its name, as syncing knows it.
    fn name(&self) -> &'static str {
        match self {
            Field::Status(_) => "status",
            Field::Rating(_) => "score",
            Field::Notes(_) => "notes",
            Field::Favorite(_) => "favorite",
            Field::Hidden(_) => "hidden",
            Field::PreferredStore(_) => "preferred_store",
            Field::LogoPlace(_) => "logo_place",
            Field::NameWithLogo(_) => "name_with_logo",
        }
    }
}

// ------------------------------------------------------------------------------------------ custom games

/// Adds one of your own games. Returns its id.
pub fn add_custom(
    conn: &Connection,
    name: &str,
    program: &str,
    args: &[String],
    working_dir: Option<&str>,
) -> Result<i64> {
    let name = name.trim();
    if name.is_empty() || program.trim().is_empty() {
        return Err("a game needs a name and a program".into());
    }
    let game = match uninstalled_custom(conn, name)? {
        Some(game) => {
            crate::care::busy(game, name)?;
            game
        }
        None => new_custom(conn, name)?,
    };
    let own = own(conn, game)?.ok_or("it wasn't added")?;
    set_installer(conn, &own.store_id, None)?;
    set_program(
        conn,
        &own.store_id,
        Path::new(program),
        args,
        working_dir.map(Path::new),
    )?;
    let folder = folder_of(Path::new(program));
    set_place(conn, &own.store_id, folder.as_deref(), None)?;
    Ok(game)
}

/// The game of your own with this name, when it was uninstalled: adding it again brings that one
/// back, with its playtime and its settings. One whose drive isn't there is not uninstalled.
pub fn uninstalled_custom(conn: &Connection, name: &str) -> Result<Option<i64>> {
    let Some(game) = db::game_called(conn, name).map_err(sql)? else {
        return Ok(None);
    };
    let program: Option<String> = conn
        .query_row(
            "SELECT c.program FROM entries e JOIN custom c ON c.store_id = e.store_id
             WHERE e.game = ?1 AND e.store = 'custom'
             AND e.install_dir IS NULL AND c.folder IS NULL",
            [game],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    Ok(program
        .filter(|p| p.is_empty() || !is_there(Path::new(p)))
        .map(|_| game))
}

/// A game of your own without a program yet. Returns its id.
pub fn new_custom(conn: &Connection, name: &str) -> Result<i64> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    // from the time, so a removed game's id is never another's: settings are kept by it
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let next: i64 = tx
        .query_row(
            "SELECT MAX(?1, COALESCE(MAX(CAST(SUBSTR(store_id, 8) AS INTEGER)), 0) + 1) FROM custom",
            [now],
            |r| r.get(0),
        )
        .map_err(sql)?;
    let store_id = format!("custom-{next}");
    let game = db::game_for_entry(&tx, "custom", &store_id, name).map_err(sql)?;
    let has: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM entries WHERE game = ?1 AND store = 'custom')",
            [game],
            |r| r.get(0),
        )
        .map_err(sql)?;
    if has {
        return Err(format!(
            "You already added a game called {name}. Give this one another name."
        ));
    }
    tx.execute(
        "INSERT INTO entries (game, store, store_id, name, installed) VALUES (?1, 'custom', ?2, ?3, 0)",
        params![game, store_id, name],
    )
    .map_err(sql)?;
    tx.execute(
        "INSERT INTO custom (store_id, program) VALUES (?1, '')",
        [&store_id],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(game)
}

/// The folder of a game that is only a program: the one it's in, unless that holds more than the
/// game (the home, Downloads, the system's programs).
fn folder_of(program: &Path) -> Option<PathBuf> {
    let dir = program.parent().filter(|d| d.is_absolute())?;
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let shared = [
        "Desktop",
        "Downloads",
        "Documents",
        "Applications",
        "bin",
        ".local/bin",
    ];
    let system = ["/usr", "/bin", "/sbin", "/tmp"];
    (!home.starts_with(dir)
        && !shared.iter().any(|s| home.join(s) == dir)
        && !system.iter().any(|s| dir.starts_with(s))
        && dir.components().count() > 2)
        .then(|| dir.to_path_buf())
}

/// Sets what starts one of your own games.
pub fn set_program(
    conn: &Connection,
    store_id: &str,
    program: &Path,
    args: &[String],
    working_dir: Option<&Path>,
) -> Result<()> {
    let changed = conn
        .execute(
            "UPDATE custom SET program = ?2, args = ?3, working_dir = ?4 WHERE store_id = ?1",
            params![
                store_id,
                program.display().to_string(),
                serde_json::to_string(args).unwrap_or_default(),
                working_dir.map(|d| d.display().to_string()),
            ],
        )
        .map_err(sql)?;
    if changed == 0 {
        return Err(format!("no custom game “{store_id}”"));
    }
    conn.execute(
        "UPDATE entries SET installed = ?2, linux = ?3 WHERE store = 'custom' AND store_id = ?1",
        params![store_id, is_there(program), !is_windows_program(program)],
    )
    .map_err(sql)?;
    Ok(())
}

/// Whether a game's program is there; a command on the PATH is taken to be.
fn is_there(program: &Path) -> bool {
    program.exists() || program.components().count() == 1
}

/// Sets where one of your own games is on disk, and its size.
pub fn set_place(
    conn: &Connection,
    store_id: &str,
    folder: Option<&Path>,
    size: Option<u64>,
) -> Result<()> {
    conn.execute(
        "UPDATE entries SET install_dir = ?2, size_bytes = ?3 WHERE store = 'custom' AND store_id = ?1",
        params![
            store_id,
            folder.map(|f| f.display().to_string()),
            size.map(|s| s as i64)
        ],
    )
    .map(|_| ())
    .map_err(sql)
}

/// Sets the size of one of your own games, measured in `folder`. Gives whether it changed: not when
/// the game isn't in that folder any more.
pub fn set_size(conn: &Connection, store_id: &str, folder: &Path, size: u64) -> Result<bool> {
    conn.execute(
        "UPDATE entries SET size_bytes = ?3
         WHERE store = 'custom' AND store_id = ?1 AND install_dir = ?2 AND size_bytes IS NOT ?3",
        params![store_id, folder.display().to_string(), size as i64],
    )
    .map(|changed| changed > 0)
    .map_err(sql)
}

/// Keeps which installer one of your own games came in (JSON, [`crate::own::Installer`]).
pub fn set_installer(conn: &Connection, store_id: &str, installer: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE custom SET installer = ?2 WHERE store_id = ?1",
        params![store_id, installer],
    )
    .map(|_| ())
    .map_err(sql)
}

/// The installer one of your own games came in, as it was kept.
pub fn installer(conn: &Connection, store_id: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT installer FROM custom WHERE store_id = ?1",
        [store_id],
        |r| r.get(0),
    )
    .optional()
    .map(Option::flatten)
    .map_err(sql)
}

/// An installer filled this folder (none: it's gone, and the game isn't installed any more).
pub fn set_folder(conn: &Connection, store_id: &str, folder: Option<&Path>) -> Result<()> {
    conn.execute(
        "UPDATE custom SET folder = ?2 WHERE store_id = ?1",
        params![store_id, folder.map(|f| f.display().to_string())],
    )
    .map_err(sql)?;
    if folder.is_none() {
        conn.execute(
            "UPDATE entries SET installed = 0, install_dir = NULL, size_bytes = NULL
             WHERE store = 'custom' AND store_id = ?1",
            [store_id],
        )
        .map_err(sql)?;
    }
    Ok(())
}

/// What Ludrift keeps about one of your own games; `None` for a store's.
pub fn own(conn: &Connection, game: i64) -> Result<Option<Own>> {
    conn.query_row(
        "SELECT c.store_id, c.program, c.args, c.working_dir, c.installer, c.folder
         FROM custom c JOIN entries e ON e.store = 'custom' AND e.store_id = c.store_id
         WHERE e.game = ?1",
        [game],
        |r| {
            let path = |i: usize| -> rusqlite::Result<Option<PathBuf>> {
                Ok(r.get::<_, Option<String>>(i)?
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from))
            };
            Ok(Own {
                store_id: r.get(0)?,
                program: path(1)?,
                args: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
                working_dir: path(3)?,
                installer: r
                    .get::<_, Option<String>>(4)?
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                    .and_then(|v| v["file"].as_str().map(PathBuf::from)),
                folder: path(5)?,
            })
        },
    )
    .optional()
    .map_err(sql)
}

/// Looks again whether your own games' programs are there (a folder deleted, a drive unplugged).
fn look_at_custom(conn: &Connection) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("SELECT store_id, program FROM custom WHERE program != ''")?;
    let all: Vec<(String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, program) in all {
        let program = Path::new(&program);
        conn.execute(
            "UPDATE entries SET installed = ?2, linux = ?3
             WHERE store = 'custom' AND store_id = ?1 AND (installed != ?2 OR linux IS NOT ?3)",
            params![id, is_there(program), !is_windows_program(program)],
        )?;
    }
    Ok(())
}

/// How one of your own games starts.
pub fn custom_command(conn: &Connection, store_id: &str) -> Result<ludrift_core::LaunchCommand> {
    let (program, args, dir): (String, String, Option<String>) = conn
        .query_row(
            "SELECT program, args, working_dir FROM custom WHERE store_id = ?1",
            [store_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(sql)?
        .ok_or_else(|| format!("no custom game “{store_id}”"))?;
    if program.is_empty() {
        return Err(
            "Ludrift doesn't know which program starts it. Choose it in its settings.".into(),
        );
    }
    let program = PathBuf::from(program);
    Ok(ludrift_core::LaunchCommand {
        args: serde_json::from_str(&args).unwrap_or_default(),
        env: BTreeMap::new(),
        // most games look for their files where they are started
        working_dir: dir
            .map(PathBuf::from)
            .or_else(|| Some(program.parent()?.to_path_buf()).filter(|d| d.is_absolute())),
        program,
        is_game_process: true,
        wrapper: Vec::new(),
    })
}

/// Removes your own copy of a game; the game goes too when it has no copy left.
pub fn remove_custom(conn: &Connection, id: i64) -> Result<()> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    let ids: Vec<String> = {
        let mut stmt = tx
            .prepare("SELECT store_id FROM entries WHERE game = ?1 AND store = 'custom'")
            .map_err(sql)?;
        stmt.query_map([id], |r| r.get(0))
            .map_err(sql)?
            .filter_map(|r| r.ok())
            .collect()
    };
    if ids.is_empty() {
        return Err("only your own games can be removed; hide a store's game instead".into());
    }
    for s in &ids {
        tx.execute("DELETE FROM custom WHERE store_id = ?1", [s])
            .map_err(sql)?;
        tx.execute(
            "DELETE FROM entries WHERE store = 'custom' AND store_id = ?1",
            [s],
        )
        .map_err(sql)?;
    }
    let left: i64 = tx
        .query_row("SELECT COUNT(*) FROM entries WHERE game = ?1", [id], |r| {
            r.get(0)
        })
        .map_err(sql)?;
    if left == 0 {
        tx.execute("DELETE FROM games WHERE id = ?1", [id])
            .map_err(sql)?;
    }
    tx.commit().map_err(sql)
}

// ------------------------------------------------------------------------------------------ sessions

pub fn start_session(conn: &Connection, game: i64, store: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO sessions (game, store, started) VALUES (?1, ?2, ?3)",
        params![game, store, now()],
    )
    .map_err(sql)?;
    Ok(conn.last_insert_rowid())
}

pub fn end_session(conn: &Connection, session: i64) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET ended = ?1 WHERE id = ?2",
        params![now(), session],
    )
    .map_err(sql)?;
    Ok(())
}

// ------------------------------------------------------------------------------------------ collections

pub fn collections(conn: &Connection) -> Result<Vec<CollectionInfo>> {
    let mut stmt = conn
        .prepare(
            "SELECT c.name, c.rules, (SELECT COUNT(*) FROM collection_games g WHERE g.collection = c.id)
             FROM collections c ORDER BY c.name",
        )
        .map_err(sql)?;
    let found: Vec<(String, Option<String>, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(sql)?
        .filter_map(|r| r.ok())
        .collect();
    found
        .into_iter()
        .map(|(name, rules, members)| {
            let rules = rules.and_then(|r| serde_json::from_str::<Filter>(&r).ok());
            let games = match &rules {
                Some(r) => list(conn, r)?.len(),
                None => members.max(0) as usize,
            };
            Ok(CollectionInfo {
                smart: rules.is_some(),
                name,
                rules,
                games,
            })
        })
        .collect()
}

pub fn create_collection(conn: &Connection, name: &str, rules: Option<&Filter>) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a collection needs a name".into());
    }
    if let Some(r) = rules
        && r.collection.is_some()
    {
        return Err("a smart collection can't be built from another collection".into());
    }
    conn.execute(
        "INSERT INTO collections (name, rules) VALUES (?1, ?2)",
        params![
            name,
            rules.map(|r| serde_json::to_string(r).unwrap_or_default())
        ],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(f, _)
            if f.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            format!("there's already a collection called “{name}”")
        }
        e => sql(e),
    })?;
    let key = crate::sync::collection_key(name);
    let rules = rules.map(|r| serde_json::to_string(r).unwrap_or_default());
    crate::sync::note(conn, &key, "name", Some(name))?;
    crate::sync::note(conn, &key, "rules", rules.as_deref())?;
    crate::sync::note(conn, &key, "deleted", Some("0"))?;
    Ok(())
}

pub fn delete_collection(conn: &Connection, name: &str) -> Result<()> {
    if conn
        .execute("DELETE FROM collections WHERE name = ?1", [name])
        .map_err(sql)?
        == 0
    {
        return Err(format!("no collection called “{name}”"));
    }
    crate::sync::note(
        conn,
        &crate::sync::collection_key(name),
        "deleted",
        Some("1"),
    )?;
    // its games are out of it too: one made again with its name starts empty everywhere
    crate::sync::note_emptied(conn, name)
}

/// Puts a game in a manual collection (`add`), or takes it out.
pub fn collect(conn: &Connection, collection: &str, game: i64, add: bool) -> Result<()> {
    let (id, rules): (i64, Option<String>) = conn
        .query_row(
            "SELECT id, rules FROM collections WHERE name = ?1",
            [collection],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(sql)?
        .ok_or_else(|| format!("no collection called “{collection}”"))?;
    if rules.is_some() {
        return Err(format!(
            "“{collection}” is a smart collection: it fills itself from its rules"
        ));
    }
    let sql_text = if add {
        "INSERT OR IGNORE INTO collection_games (collection, game) VALUES (?1, ?2)"
    } else {
        "DELETE FROM collection_games WHERE collection = ?1 AND game = ?2"
    };
    conn.execute(sql_text, params![id, game]).map_err(sql)?;
    if let Ok(keys) = crate::sync::member_keys(conn, collection, game) {
        crate::sync::note_all(conn, &keys, "in", Some(if add { "1" } else { "0" }))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::LaunchCommand;

    struct FakeStore(Vec<StoreGame>);
    impl Store for FakeStore {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn name(&self) -> &'static str {
            "Fake"
        }
        fn games(&self) -> std::result::Result<Vec<StoreGame>, String> {
            Ok(self.0.clone())
        }
        fn launch(&self, _: &str) -> std::result::Result<LaunchCommand, String> {
            Ok(LaunchCommand::new("/bin/true"))
        }
    }

    fn game(id: &str, name: &str, minutes: u64) -> StoreGame {
        StoreGame {
            id: id.into(),
            name: name.into(),
            installed: true,
            playtime_minutes: minutes,
            ..Default::default()
        }
    }

    fn library() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = db::open(&dir.path().join("lib.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn refresh_keeps_your_data_and_marks_uninstalled_games() {
        let (_d, conn) = library();
        let stores: Vec<Arc<dyn Store>> = vec![Arc::new(FakeStore(vec![
            game("1", "Syberia", 90),
            game("2", "Warframe", 600),
        ]))];
        let r = refresh(&conn, &stores).unwrap();
        assert_eq!((r[0].games, r[0].new), (2, 2));
        let syberia = find(&conn, "syberia").unwrap();
        set(&conn, syberia, Field::Status(Status::Playing)).unwrap();

        // Warframe uninstalled from the store
        let stores: Vec<Arc<dyn Store>> = vec![Arc::new(FakeStore(vec![game("1", "Syberia", 95)]))];
        let r = refresh(&conn, &stores).unwrap();
        assert_eq!((r[0].games, r[0].new), (1, 0));
        let all = list(&conn, &Filter::default()).unwrap();
        assert_eq!(all.len(), 2);
        let s = all.iter().find(|g| g.name == "Syberia").unwrap();
        assert_eq!(
            (s.status, s.playtime_minutes, s.installed),
            (Status::Playing, 95, true)
        );
        assert!(!all.iter().find(|g| g.name == "Warframe").unwrap().installed);
        assert_eq!(
            list(
                &conn,
                &Filter {
                    installed: Some(true),
                    ..Default::default()
                }
            )
            .unwrap()
            .len(),
            1
        );
    }

    /// A store that lists what it kept until its account is asked.
    struct Account {
        id: &'static str,
        kept: std::sync::Mutex<Vec<StoreGame>>,
        account: std::result::Result<Vec<StoreGame>, &'static str>,
        signed_out: bool,
    }
    impl Store for Account {
        fn id(&self) -> &'static str {
            self.id
        }
        fn name(&self) -> &'static str {
            self.id
        }
        fn games(&self) -> std::result::Result<Vec<StoreGame>, String> {
            Ok(self.kept.lock().unwrap().clone())
        }
        fn ask_account(&self) -> std::result::Result<(), String> {
            assert!(!self.signed_out, "nobody to ask for");
            *self.kept.lock().unwrap() = self.account.clone()?;
            Ok(())
        }
        fn signed_out(&self) -> bool {
            self.signed_out
        }
        fn launch(&self, _: &str) -> std::result::Result<LaunchCommand, String> {
            Ok(LaunchCommand::new("/bin/true"))
        }
    }

    #[test]
    fn a_reload_asks_the_accounts_and_tells_what_came() {
        let (_d, conn) = library();
        let store = |id, kept: &[StoreGame], account, signed_out| -> Arc<dyn Store> {
            Arc::new(Account {
                id,
                kept: std::sync::Mutex::new(kept.to_vec()),
                account,
                signed_out,
            })
        };
        let syberia = game("1", "Syberia", 90);
        let bought = vec![syberia.clone(), game("2", "Cuphead", 0)];
        let stores = [
            store("steam", std::slice::from_ref(&syberia), Ok(bought), false),
            store("epic", &[], Ok(vec![game("s", "Syberia", 0)]), false),
            store("gog", &[game("w", "Warframe", 5)], Err("No answer."), false),
            // never signed in to, with nothing in the library
            store("twintail", &[], Ok(vec![]), true),
        ];
        // a refresh takes what the stores kept
        let r = refresh(&conn, &stores).unwrap();
        assert_eq!(r.iter().map(|r| r.new).collect::<Vec<_>>(), [1, 0, 1, 0]);
        let id = find(&conn, "syberia").unwrap();
        set(&conn, id, Field::Status(Status::Playing)).unwrap();

        // a reload asks: the game just bought is there, a second copy joins its game
        let told = std::cell::RefCell::new(Vec::new());
        let r = reload(&conn, &stores, &|r| told.borrow_mut().push(r.store.clone())).unwrap();
        assert_eq!(
            told.borrow().len(),
            4,
            "each store's games are told as they come"
        );
        let of = |store: &str| r.iter().find(|r| r.store == store).unwrap();
        let cuphead = find(&conn, "cuphead").unwrap();
        assert_eq!((of("steam").new, &of("steam").added), (1, &vec![cuphead]));
        assert_eq!((of("epic").new, of("epic").added.len()), (1, 0));
        // the store that couldn't be asked says why, and keeps its games
        assert_eq!(of("gog").error.as_deref(), Some("No answer."));
        assert_eq!(of("gog").games, 1);
        assert!(!of("twintail").signed_out);
        assert_eq!(info(&conn, id).unwrap().summary.status, Status::Playing);

        // signed out since: said, as the library has games of it
        let out = [store("epic", &[], Err("not asked"), true)];
        let r = reload(&conn, &out, &|_| {}).unwrap();
        assert!(r[0].signed_out && r[0].error.is_none());
    }

    #[test]
    fn a_list_tells_sizes_and_collections() {
        let (_d, conn) = library();
        let on_disk = StoreGame {
            size_bytes: Some(5 << 30),
            ..game("1", "Syberia", 90)
        };
        let gone = StoreGame {
            installed: false,
            size_bytes: Some(1 << 30),
            ..game("2", "Warframe", 0)
        };
        refresh(&conn, &[Arc::new(FakeStore(vec![on_disk, gone])) as _]).unwrap();
        create_collection(&conn, "Adventures", None).unwrap();
        collect(&conn, "Adventures", find(&conn, "syberia").unwrap(), true).unwrap();
        let here = Filter {
            installed: Some(true),
            ..Default::default()
        };
        create_collection(&conn, "On this PC", Some(&here)).unwrap();
        let all = list(&conn, &Filter::default()).unwrap();
        let of = |name: &str| all.iter().find(|g| g.name == name).unwrap();
        assert_eq!(of("Syberia").size_bytes, Some(5 << 30));
        assert_eq!(of("Syberia").in_collections, ["Adventures", "On this PC"]);
        assert_eq!(of("Warframe").size_bytes, None, "it isn't on the disk");
        assert!(of("Warframe").in_collections.is_empty());
    }

    #[test]
    fn games_with_a_linux_version_are_told_apart() {
        let (_d, conn) = library();
        let says = |id: &str, name: &str, linux| StoreGame {
            linux,
            ..game(id, name, 0)
        };
        let refresh = |games| refresh(&conn, &[Arc::new(FakeStore(games)) as _]).unwrap();
        refresh(vec![
            says("1", "Portal 2", Some(true)),
            says("2", "Syberia", Some(false)),
            says("3", "Mafia", None),
        ]);
        add_custom(&conn, "Mine", "/games/mine/mine.x86_64", &[], None).unwrap();
        add_custom(&conn, "Theirs", "/games/theirs/Theirs.exe", &[], None).unwrap();
        let names = |linux| -> Vec<String> {
            let only = Filter {
                linux: Some(linux),
                ..Default::default()
            };
            let games = list(&conn, &only).unwrap();
            games.into_iter().map(|g| g.name).collect()
        };
        assert_eq!(names(true), ["Mine", "Portal 2"]);
        assert_eq!(names(false), ["Mafia", "Syberia", "Theirs"]);
        // a store that can't tell for once doesn't take back what it said; one that says no does
        refresh(vec![says("1", "Portal 2", None)]);
        assert_eq!(names(true), ["Mine", "Portal 2"]);
        refresh(vec![says("1", "Portal 2", Some(false))]);
        assert_eq!(names(true), ["Mine"]);
        // own games from before Ludrift asked
        conn.execute("UPDATE entries SET linux = NULL", []).unwrap();
        refresh(vec![]);
        assert_eq!(names(true), ["Mine"]);
    }

    #[test]
    fn find_by_id_name_or_words() {
        let (_d, conn) = library();
        let stores: Vec<Arc<dyn Store>> = vec![Arc::new(FakeStore(vec![
            game("1", "The Elder Scrolls: Arena", 0),
            game("2", "Syberia", 0),
            game("3", "Syberia II", 0),
        ]))];
        refresh(&conn, &stores).unwrap();
        let arena = find(&conn, "elder arena").unwrap();
        assert_eq!(find(&conn, &format!("#{arena}")).unwrap(), arena);
        assert_eq!(
            find(&conn, "SYBERIA").unwrap(),
            find(&conn, "Syberia").unwrap()
        );
        assert!(find(&conn, "syb").unwrap_err().contains("several"));
        assert!(find(&conn, "zelda").unwrap_err().contains("no game"));
        // a store's own id
        assert_eq!(
            find(&conn, "fake:3").unwrap(),
            find(&conn, "Syberia II").unwrap()
        );
        assert!(find(&conn, "fake:99").is_err());
    }

    #[test]
    fn hidden_favorites_search_and_sort() {
        let (_d, conn) = library();
        let stores: Vec<Arc<dyn Store>> = vec![Arc::new(FakeStore(vec![
            game("1", "Alpha", 10),
            game("2", "Beta", 50),
            game("3", "Gamma", 30),
        ]))];
        refresh(&conn, &stores).unwrap();
        let beta = find(&conn, "beta").unwrap();
        set(&conn, beta, Field::Hidden(true)).unwrap();
        let gamma = find(&conn, "gamma").unwrap();
        set(&conn, gamma, Field::Favorite(true)).unwrap();
        let names = |f: &Filter| {
            list(&conn, f)
                .unwrap()
                .into_iter()
                .map(|g| g.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&Filter::default()), ["Alpha", "Gamma"]);
        assert_eq!(
            names(&Filter {
                include_hidden: true,
                sort: Sort::Playtime,
                ..Default::default()
            }),
            ["Beta", "Gamma", "Alpha"]
        );
        assert_eq!(
            names(&Filter {
                favorite: Some(true),
                ..Default::default()
            }),
            ["Gamma"]
        );
        assert_eq!(
            names(&Filter {
                search: Some("AL".into()),
                ..Default::default()
            }),
            ["Alpha"]
        );
    }

    #[test]
    fn collections_manual_and_smart() {
        let (_d, conn) = library();
        let stores: Vec<Arc<dyn Store>> = vec![Arc::new(FakeStore(vec![
            game("1", "Alpha", 0),
            game("2", "Beta", 0),
        ]))];
        refresh(&conn, &stores).unwrap();
        let alpha = find(&conn, "alpha").unwrap();
        create_collection(&conn, "Co-op", None).unwrap();
        collect(&conn, "co-op", alpha, true).unwrap();
        assert!(
            create_collection(&conn, "CO-OP", None)
                .unwrap_err()
                .contains("already")
        );
        create_collection(
            &conn,
            "Unplayed",
            Some(&Filter {
                status: Some(Status::NotPlayed),
                ..Default::default()
            }),
        )
        .unwrap();
        let beta = find(&conn, "beta").unwrap();
        set(&conn, beta, Field::Status(Status::Beaten)).unwrap();
        let in_coll = |c: &str| {
            list(
                &conn,
                &Filter {
                    collection: Some(c.into()),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect::<Vec<_>>()
        };
        assert_eq!(in_coll("Co-op"), ["Alpha"]);
        assert_eq!(in_coll("Unplayed"), ["Alpha"]);
        assert!(
            collect(&conn, "Unplayed", beta, true)
                .unwrap_err()
                .contains("smart")
        );
        let c = collections(&conn).unwrap();
        assert_eq!(
            c.iter()
                .map(|c| (c.name.as_str(), c.games, c.smart))
                .collect::<Vec<_>>(),
            [("Co-op", 1, false), ("Unplayed", 1, true)]
        );
        assert_eq!(info(&conn, alpha).unwrap().collections, ["Co-op"]);
    }

    #[test]
    fn custom_games_and_sessions() {
        let (_d, conn) = library();
        let id = add_custom(&conn, "My Game", "/bin/true", &["--fast".into()], None).unwrap();
        let store_id = |id| own(&conn, id).unwrap().unwrap().store_id;
        let cmd = custom_command(&conn, &store_id(id)).unwrap();
        assert_eq!(cmd.args, ["--fast"]);
        assert!(cmd.is_game_process);
        let s = start_session(&conn, id, "custom").unwrap();
        conn.execute(
            "UPDATE sessions SET started = started - 600 WHERE id = ?1",
            [s],
        )
        .unwrap();
        end_session(&conn, s).unwrap();
        let i = info(&conn, id).unwrap();
        assert_eq!(
            (i.sessions, i.tracked_minutes, i.summary.playtime_minutes),
            (1, 10, 10)
        );
        let other = add_custom(&conn, "Other", "/bin/false", &[], None).unwrap();
        assert_ne!(other, id);
        assert_eq!(
            custom_command(&conn, &store_id(other)).unwrap().program,
            PathBuf::from("/bin/false")
        );
        // measured where it is, not where it was
        let (here, there) = (Path::new("/g/Here"), Path::new("/g/There"));
        set_place(&conn, &store_id(id), Some(here), Some(5)).unwrap();
        assert!(!set_size(&conn, &store_id(id), here, 5).unwrap());
        assert!(set_size(&conn, &store_id(id), here, 6).unwrap());
        assert!(!set_size(&conn, &store_id(id), there, 7).unwrap());
        assert_eq!(info(&conn, id).unwrap().copies[0].size_bytes, Some(6));
        remove_custom(&conn, id).unwrap();
        assert!(info(&conn, id).is_err());
        // one that's there keeps its name; one that was uninstalled comes back as it was
        let taken = add_custom(&conn, "other", "/bin/true", &[], None).unwrap_err();
        assert!(taken.contains("already added"), "{taken}");
        assert_eq!(uninstalled_custom(&conn, "Other").unwrap(), None);
        let kept = store_id(other);
        set_installer(&conn, &kept, Some("{}")).unwrap();
        set_program(&conn, &kept, Path::new("/gone/other.exe"), &[], None).unwrap();
        set_place(&conn, &kept, Some(Path::new("/gone")), None).unwrap();
        // its drive may only be unplugged
        assert_eq!(uninstalled_custom(&conn, "Other").unwrap(), None);
        set_folder(&conn, &kept, None).unwrap();
        assert_eq!(uninstalled_custom(&conn, "OTHER™").unwrap(), Some(other));
        assert_eq!(uninstalled_custom(&conn, "Nobody").unwrap(), None);
        let again = add_custom(&conn, "OTHER", "/bin/false", &[], None).unwrap();
        assert_eq!((again, store_id(again)), (other, kept.clone()));
        assert_eq!(installer(&conn, &kept).unwrap(), None);
        assert!(info(&conn, other).unwrap().copies[0].installed);
        // a removed game's id isn't the next one's: its settings aren't either
        let removed = store_id(other);
        remove_custom(&conn, other).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let next = add_custom(&conn, "Next", "/bin/true", &[], None).unwrap();
        assert_ne!(store_id(next), removed);
    }
}
