//! A game's play record: how long it was played, how often, when first and last, and the sessions.
//! Each number is what was recorded (the stores' own, plus Ludrift's sessions) with your edits on it.
//!
//! What was recorded is never written over, so every edit can be undone:
//!
//! - An edited total is kept as how much more (or less) it is than what was recorded: what a store or
//!   a session adds later still adds up.
//! - An edited first or last start is kept with the one it stands instead of: it stands until an
//!   earlier first or a later last one is recorded.
//! - A session that's changed keeps its recorded times beside the new ones, and one that's removed
//!   only stops counting.
//!
//! The edits of a game are one text (`games.played`, JSON), synced like its status. Sessions go to the
//! other computers as they are now; only the computer that recorded one can change it.

use crate::db::now;
use crate::queries::sql;
use crate::{changed, failed, with_game};
use ludrift_core::{ActionError, Registrar, Safety, action, local, playing};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

type Result<T> = std::result::Result<T, String>;

/// A game's four numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Record {
    pub minutes: u64,
    /// Times launched. Only what Ludrift tracks is counted: Steam doesn't tell how often its games
    /// were started.
    pub launches: u64,
    /// Unix seconds, as `last_played`.
    pub first_played: Option<i64>,
    pub last_played: Option<i64>,
}

impl Record {
    /// With what the stores recorded: they tell how long and when last, not how often.
    pub(crate) fn with_stores(self, minutes: u64, last: Option<i64>) -> Record {
        Record {
            minutes: self.minutes + minutes,
            last_played: self.last_played.max(last),
            ..self
        }
    }
}

/// What you changed of a game's numbers. Nothing: they're as recorded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Edits {
    /// Minutes, and starts, more than recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    minutes: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launches: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first: Option<Moved>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<Moved>,
}

/// A date that stands instead of the one recorded then.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Moved {
    to: Option<i64>,
    was: Option<i64>,
}

impl Moved {
    /// An edit to `to`; none when that's what is recorded.
    fn new(to: Option<i64>, was: Option<i64>) -> Option<Moved> {
        (to != was).then_some(Moved { to, was })
    }

    /// The date now. One recorded since that is `past` both (earlier for the first, later for the
    /// last) is news the edit knew nothing of.
    fn now(&self, recorded: Option<i64>, past: fn(i64, i64) -> bool) -> Option<i64> {
        let news = recorded.filter(|r| {
            self.was.is_none_or(|w| past(*r, w)) && self.to.is_none_or(|t| past(*r, t))
        });
        news.or(self.to)
    }
}

impl Edits {
    /// As `games.played` keeps them. One this Ludrift can't read counts as none.
    pub(crate) fn read(text: Option<&str>) -> Edits {
        text.and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default()
    }

    /// What was recorded, with these edits.
    pub(crate) fn on(&self, recorded: &Record) -> Record {
        let more = |n: u64, by: Option<i64>| n.saturating_add_signed(by.unwrap_or(0));
        let date = |edit: &Option<Moved>, recorded, past| match edit {
            Some(m) => m.now(recorded, past),
            None => recorded,
        };
        Record {
            minutes: more(recorded.minutes, self.minutes),
            launches: more(recorded.launches, self.launches),
            first_played: date(&self.first, recorded.first_played, |new, old| new < old),
            last_played: date(&self.last, recorded.last_played, |new, old| new > old),
        }
    }

    /// The numbers that were edited.
    fn which(&self) -> Vec<Number> {
        [
            (Number::Total, self.minutes.is_some()),
            (Number::Launches, self.launches.is_some()),
            (Number::First, self.first.is_some()),
            (Number::Last, self.last.is_some()),
        ]
        .into_iter()
        .filter_map(|(n, on)| on.then_some(n))
        .collect()
    }

    fn undo(&mut self, number: Number) {
        match number {
            Number::Total => self.minutes = None,
            Number::Launches => self.launches = None,
            Number::First => self.first = None,
            Number::Last => self.last = None,
        }
    }
}

/// One of a game's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Number {
    /// The time played.
    Total,
    /// How often it was launched.
    Launches,
    /// When it was first launched.
    First,
    /// When it was last launched.
    Last,
}

/// A play session.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Session {
    /// To change it by. None: another computer recorded it, and it's changed there.
    pub session: Option<i64>,
    /// The store copy that was played.
    pub store: Option<String>,
    /// Unix seconds, as `ended`.
    pub started: i64,
    /// None: it runs now, or its end was never recorded.
    pub ended: Option<i64>,
    pub minutes: u64,
    pub running: bool,
    /// Added by hand.
    pub by_hand: bool,
    /// It doesn't count any more.
    pub removed: bool,
    /// Its times as recorded, when they were changed.
    pub was_started: Option<i64>,
    pub was_ended: Option<i64>,
}

/// Everything about how a game was played (`playtime.show`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Played {
    pub game: String,
    #[serde(flatten)]
    pub now: Record,
    /// The numbers you edited; `recorded` has what they'd be without.
    pub edited: Vec<Number>,
    pub recorded: Record,
    /// The newest first, removed ones too.
    pub sessions: Vec<Session>,
    /// How many sessions there are, listed or not.
    pub all_sessions: usize,
}

// ------------------------------------------------------------------------------------------ reading

/// Every game's sessions, added up: this computer's own, and the others' ([`crate::sync`]: the game
/// each is here was found when they came in). One that's also here, in a library copied from there,
/// counts once, as it is here.
pub(crate) fn tracked(conn: &Connection) -> rusqlite::Result<HashMap<i64, Record>> {
    let mut stmt = conn.prepare(
        "SELECT game, COUNT(*), COALESCE(SUM(MAX(COALESCE(ended, started) - started, 0)), 0) / 60,
                MIN(started), MAX(started)
         FROM (
            SELECT game, started, ended FROM sessions WHERE NOT removed
            UNION ALL
            SELECT r.local, r.started, r.ended FROM remote_sessions r
            WHERE r.local IS NOT NULL AND NOT EXISTS (SELECT 1 FROM sessions s
                WHERE s.game = r.local AND r.started IN (s.started, s.was_started))
         ) GROUP BY game",
    )?;
    stmt.query_map([], |r| {
        Ok((
            r.get(0)?,
            Record {
                launches: r.get::<_, i64>(1)?.max(0) as u64,
                minutes: r.get::<_, i64>(2)?.max(0) as u64,
                first_played: r.get(3)?,
                last_played: r.get(4)?,
            },
        ))
    })?
    .collect()
}

/// What was recorded of a game.
fn recorded(conn: &Connection, game: i64) -> Result<Record> {
    let sessions = tracked(conn).map_err(sql)?.remove(&game);
    let (minutes, last) = conn
        .query_row(
            "SELECT COALESCE(SUM(MAX(playtime_minutes, 0)), 0), MAX(last_played)
             FROM entries WHERE game = ?1",
            [game],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)),
        )
        .map_err(sql)?;
    Ok(sessions.unwrap_or_default().with_stores(minutes, last))
}

fn edits(conn: &Connection, game: i64) -> Result<Edits> {
    let text: Option<String> = conn
        .query_row("SELECT played FROM games WHERE id = ?1", [game], |r| {
            r.get(0)
        })
        .optional()
        .map_err(sql)?
        .ok_or_else(|| format!("no game #{game}"))?;
    Ok(Edits::read(text.as_deref()))
}

/// A game's sessions, the newest first.
fn sessions(conn: &Connection, game: i64) -> Result<Vec<Session>> {
    let plays = is_playing(game);
    let mut stmt = conn
        .prepare(
            "SELECT id, store, started, ended, by_hand, removed, was_started, was_ended
             FROM sessions WHERE game = ?1
             UNION ALL
             SELECT NULL, NULL, r.started, r.ended, 0, 0, NULL, NULL FROM remote_sessions r
             WHERE r.local = ?1 AND NOT EXISTS (SELECT 1 FROM sessions s
                WHERE s.game = r.local AND r.started IN (s.started, s.was_started))
             ORDER BY 3 DESC",
        )
        .map_err(sql)?;
    stmt.query_map([game], |r| {
        let (started, ended): (i64, Option<i64>) = (r.get(2)?, r.get(3)?);
        Ok(Session {
            session: r.get(0)?,
            store: r.get(1)?,
            started,
            ended,
            minutes: ended.map_or(0, |e| (e - started).max(0) as u64 / 60),
            running: ended.is_none() && plays,
            by_hand: r.get(4)?,
            removed: r.get(5)?,
            was_started: r.get(6)?,
            was_ended: r.get(7)?,
        })
    })
    .map_err(sql)?
    .collect::<rusqlite::Result<_>>()
    .map_err(sql)
}

/// Everything about how a game was played, with at most `limit` sessions.
pub fn show(conn: &Connection, game: i64, limit: Option<usize>) -> Result<Played> {
    let name = conn
        .query_row("SELECT name FROM games WHERE id = ?1", [game], |r| r.get(0))
        .optional()
        .map_err(sql)?
        .ok_or_else(|| format!("no game #{game}"))?;
    let (recorded, edits) = (recorded(conn, game)?, edits(conn, game)?);
    let mut sessions = sessions(conn, game)?;
    let all_sessions = sessions.len();
    sessions.truncate(limit.unwrap_or(usize::MAX));
    Ok(Played {
        game: name,
        now: edits.on(&recorded),
        edited: edits.which(),
        recorded,
        sessions,
        all_sessions,
    })
}

// ------------------------------------------------------------------------------------------ editing

/// What a game's numbers are to be; none: as they are. A date that is `Some(None)` is "never".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub minutes: Option<u64>,
    pub launches: Option<u64>,
    pub first: Option<Option<i64>>,
    pub last: Option<Option<i64>>,
}

/// Sets a game's numbers.
pub fn set(conn: &Connection, game: i64, wanted: Wanted) -> Result<()> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    let (recorded, mut edits) = (recorded(&tx, game)?, edits(&tx, game)?);
    let more = |to: u64, from: u64| Some(to as i64 - from as i64).filter(|by| *by != 0);
    if let Some(n) = wanted.minutes {
        edits.minutes = more(n, recorded.minutes);
    }
    if let Some(n) = wanted.launches {
        edits.launches = more(n, recorded.launches);
    }
    for date in [wanted.first, wanted.last].into_iter().flatten().flatten() {
        not_later(date)?;
    }
    if let Some(d) = wanted.first {
        edits.first = Moved::new(d, recorded.first_played);
    }
    if let Some(d) = wanted.last {
        edits.last = Moved::new(d, recorded.last_played);
    }
    if wanted.first.is_some() || wanted.last.is_some() {
        let now = edits.on(&recorded);
        if let (Some(first), Some(last)) = (now.first_played, now.last_played)
            && first > last
        {
            return Err(format!(
                "First launched ({}) is after last launched ({}).",
                local::of(first),
                local::of(last)
            ));
        }
    }
    save(&tx, game, &edits)?;
    tx.commit().map_err(sql)
}

/// Undoes the edit of one of a game's numbers; none: everything, its sessions too.
pub fn as_recorded(conn: &Connection, game: i64, number: Option<Number>) -> Result<()> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    let mut edits = edits(&tx, game)?;
    match number {
        Some(n) => edits.undo(n),
        None => {
            edits = Edits::default();
            tx.execute(
                "UPDATE sessions SET removed = by_hand, started = COALESCE(was_started, started),
                    ended = CASE WHEN was_started IS NULL THEN ended ELSE was_ended END,
                    was_started = NULL, was_ended = NULL
                 WHERE game = ?1",
                [game],
            )
            .map_err(sql)?;
        }
    }
    save(&tx, game, &edits)?;
    tx.commit().map_err(sql)
}

fn save(conn: &Connection, game: i64, edits: &Edits) -> Result<()> {
    let text = match edits.which().is_empty() {
        true => None,
        false => Some(serde_json::to_string(edits).map_err(|e| e.to_string())?),
    };
    conn.execute(
        "UPDATE games SET played = ?1 WHERE id = ?2",
        params![text, game],
    )
    .map_err(sql)?;
    // for the other computers (a game without a store copy has nothing to sync by)
    let _ = crate::sync::note_game(conn, game, "played");
    Ok(())
}

/// Adds a session by hand. Its id.
pub fn add_session(conn: &Connection, game: i64, started: i64, ended: i64) -> Result<i64> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    in_order(started, Some(ended))?;
    alone(&tx, game, None, started)?;
    let store: String = tx
        .query_row(
            "SELECT e.store FROM entries e JOIN games g ON g.id = e.game WHERE g.id = ?1
             ORDER BY e.store IS NOT g.preferred_store, NOT e.installed LIMIT 1",
            [game],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?
        .unwrap_or_default();
    tx.execute(
        "INSERT INTO sessions (game, store, started, ended, by_hand) VALUES (?1, ?2, ?3, ?4, 1)",
        params![game, store, started, ended],
    )
    .map_err(sql)?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(sql)?;
    Ok(id)
}

/// Changes when a session started or ended (none: as it is). Its game.
pub fn change_session(
    conn: &Connection,
    session: i64,
    started: Option<i64>,
    ended: Option<i64>,
) -> Result<i64> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    let (game, s) = kept(&tx, session)?;
    let (start, end) = (started.unwrap_or(s.started), ended.or(s.ended));
    in_order(start, end)?;
    alone(&tx, game, Some(session), start)?;
    // what was recorded: kept at the first change, and nothing to keep once it's back to that. One
    // added by hand was never recorded
    let was = match s.was_started {
        Some(w) => (w, s.was_ended),
        None => (s.started, s.ended),
    };
    let was = Some(was).filter(|w| !s.by_hand && *w != (start, end));
    tx.execute(
        "UPDATE sessions SET started = ?1, ended = ?2, was_started = ?3, was_ended = ?4
         WHERE id = ?5",
        params![start, end, was.map(|w| w.0), was.and_then(|w| w.1), session],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(game)
}

/// A session doesn't count any more; [`put_back`] undoes it. Its game.
pub fn remove_session(conn: &Connection, session: i64) -> Result<i64> {
    let (game, _) = kept(conn, session)?;
    conn.execute("UPDATE sessions SET removed = 1 WHERE id = ?1", [session])
        .map_err(sql)?;
    Ok(game)
}

/// A removed session counts again; one that was changed is as recorded again. Its game.
pub fn put_back(conn: &Connection, session: i64) -> Result<i64> {
    let tx = conn.unchecked_transaction().map_err(sql)?;
    let (game, s) = kept(&tx, session)?;
    let (start, end) = match s.was_started {
        // removed after it was changed: first it only comes back
        Some(w) if !s.removed => (w, s.was_ended),
        _ => (s.started, s.ended),
    };
    alone(&tx, game, Some(session), start)?;
    tx.execute(
        "UPDATE sessions SET removed = 0, started = ?1, ended = ?2,
            was_started = CASE WHEN removed THEN was_started END,
            was_ended = CASE WHEN removed THEN was_ended END
         WHERE id = ?3",
        params![start, end, session],
    )
    .map_err(sql)?;
    tx.commit().map_err(sql)?;
    Ok(game)
}

/// A session of this computer, that isn't running now, and its game.
fn kept(conn: &Connection, session: i64) -> Result<(i64, Session)> {
    let game: i64 = conn
        .query_row("SELECT game FROM sessions WHERE id = ?1", [session], |r| {
            r.get(0)
        })
        .optional()
        .map_err(sql)?
        .ok_or_else(|| format!("no session {session} on this computer"))?;
    let s = sessions(conn, game)?
        .into_iter()
        .find(|s| s.session == Some(session))
        .ok_or_else(|| format!("no session {session} on this computer"))?;
    if s.running {
        return Err("That session is running: change it once the game is closed.".into());
    }
    Ok((game, s))
}

fn is_playing(game: i64) -> bool {
    playing::sessions().iter().any(|s| s.game == Some(game))
}

/// A session ends after it starts, and not in the future.
fn in_order(started: i64, ended: Option<i64>) -> Result<()> {
    not_later(ended.unwrap_or(started))?;
    not_later(started)?;
    match ended {
        Some(e) if e <= started => Err(format!(
            "It ends ({}) before it starts ({}).",
            local::of(e),
            local::of(started)
        )),
        _ => Ok(()),
    }
}

fn not_later(date: i64) -> Result<()> {
    match date > now() {
        true => Err(format!("{} is in the future.", local::of(date))),
        false => Ok(()),
    }
}

/// No other session of the game starts at the same second: other computers know a session by its
/// start.
fn alone(conn: &Connection, game: i64, session: Option<i64>, started: i64) -> Result<()> {
    let taken: Option<i64> = conn
        .query_row(
            "SELECT id FROM sessions
             WHERE game = ?1 AND started = ?2 AND id IS NOT ?3 AND NOT removed",
            params![game, started, session],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql)?;
    match taken {
        Some(_) => Err(format!("Another session starts at {}.", local::of(started))),
        None => Ok(()),
    }
}

// ------------------------------------------------------------------------------------------ actions

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The most sessions to list, the newest first (default: all).
    sessions: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The whole time it was played, in minutes.
    minutes: Option<u32>,
    /// How often it was launched.
    launches: Option<u32>,
    /// When it was first launched: a day, or a day and time here (`2026-12-23 21:10`). Empty: never.
    first: Option<String>,
    /// When it was last launched, the same way.
    last: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct UndoInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// The number to undo. Left out: all of them, and every session that was changed, removed or
    /// added.
    number: Option<Number>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewSessionInput {
    /// The game: `#12`, its name, words matching only its name, or a store id (`steam:46500`).
    game: String,
    /// When it started: a day and time here (`2026-12-23 21:10`).
    started: String,
    /// When it ended, the same way.
    ended: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SessionInput {
    /// The session, by its number in `playtime show`.
    session: i64,
    /// When it started: a day and time here (`2026-12-23 21:10`; default: as it is).
    started: Option<String>,
    /// When it ended, the same way.
    ended: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SessionRef {
    /// The session, by its number in `playtime show`.
    session: i64,
}

/// The time typed in an input.
fn time(text: &str) -> std::result::Result<i64, ActionError> {
    local::parse(text).ok_or_else(|| {
        ActionError::BadInput(format!(
            "“{}” isn't a date and time. Write it like {}.",
            text.trim(),
            local::of(now())
        ))
    })
}

/// A date typed in an input; empty: never.
fn date(text: &str) -> std::result::Result<Option<i64>, ActionError> {
    match text.trim().is_empty() {
        true => Ok(None),
        false => time(text).map(Some),
    }
}

/// How the game was played, once `f` changed it.
fn edited(
    cx: &ludrift_core::Context,
    f: impl FnOnce(&Connection) -> std::result::Result<i64, ActionError>,
) -> std::result::Result<Played, ActionError> {
    let conn = crate::open()?;
    let game = f(&conn)?;
    changed(cx, Some(game));
    show(&conn, game, None).map_err(failed)
}

fn game(conn: &Connection, reference: &str) -> std::result::Result<i64, ActionError> {
    crate::queries::find(conn, reference).map_err(failed)
}

pub(crate) fn register(r: &mut Registrar) {
    r.action(action(
        "playtime.show",
        "Shows how a game was played: the total time, how often, when first and last, and its sessions, with what you edited and what was recorded.",
        Safety::Reads,
        |_, i: ShowInput| with_game(&i.game, |conn, id| show(conn, id, i.sessions)),
    ));
    r.action(action(
        "playtime.set",
        "Sets a game's total time, times launched, or when it was first or last launched. What was recorded is kept (playtime.as-recorded), and what's played later still adds up.",
        Safety::Changes,
        |cx, i: SetInput| {
            let wanted = Wanted {
                minutes: i.minutes.map(u64::from),
                launches: i.launches.map(u64::from),
                first: i.first.as_deref().map(date).transpose()?,
                last: i.last.as_deref().map(date).transpose()?,
            };
            if wanted == Wanted::default() {
                return Err(ActionError::BadInput(
                    "say what to set: minutes, launches, first or last".into(),
                ));
            }
            edited(cx, |conn| {
                let id = game(conn, &i.game)?;
                set(conn, id, wanted).map_err(failed)?;
                Ok(id)
            })
        },
    ));
    r.action(action(
        "playtime.as-recorded",
        "Undoes your edits of how a game was played: one number, or everything.",
        Safety::Changes,
        |cx, i: UndoInput| {
            edited(cx, |conn| {
                let id = game(conn, &i.game)?;
                as_recorded(conn, id, i.number).map_err(failed)?;
                Ok(id)
            })
        },
    ));
    r.action(action(
        "playtime.add-session",
        "Adds a play session to a game by hand. Its length counts in the total.",
        Safety::Changes,
        |cx, i: NewSessionInput| {
            let (started, ended) = (time(&i.started)?, time(&i.ended)?);
            edited(cx, |conn| {
                let id = game(conn, &i.game)?;
                add_session(conn, id, started, ended).map_err(failed)?;
                Ok(id)
            })
        },
    ));
    r.action(action(
        "playtime.change-session",
        "Changes when a play session started or ended.",
        Safety::Changes,
        |cx, i: SessionInput| {
            let started = i.started.as_deref().map(time).transpose()?;
            let ended = i.ended.as_deref().map(time).transpose()?;
            edited(cx, |conn| {
                change_session(conn, i.session, started, ended).map_err(failed)
            })
        },
    ));
    r.action(action(
        "playtime.remove-session",
        "Removes a play session: it doesn't count any more. playtime.put-back undoes it.",
        Safety::Changes,
        |cx, i: SessionRef| edited(cx, |conn| remove_session(conn, i.session).map_err(failed)),
    ));
    r.action(action(
        "playtime.put-back",
        "Makes a removed play session count again, or a changed one as it was recorded.",
        Safety::Changes,
        |cx, i: SessionRef| edited(cx, |conn| put_back(conn, i.session).map_err(failed)),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, queries};

    const HOUR: i64 = 3600;

    /// A library with a game on Steam (100 minutes, last a week ago), and its id.
    fn library() -> (tempfile::TempDir, Connection, i64) {
        let d = tempfile::tempdir().unwrap();
        let conn = db::open(&d.path().join("library.db")).unwrap();
        let id = db::game_for_entry(&conn, "steam", "1", "Tide").unwrap();
        conn.execute(
            "INSERT INTO entries (game, store, store_id, name, installed) VALUES (?1, 'steam', '1',
             'Tide', 1)",
            [id],
        )
        .unwrap();
        refresh(&conn, 100, week_ago());
        (d, conn, id)
    }

    /// What Steam tells at a refresh.
    fn refresh(conn: &Connection, minutes: i64, last: i64) {
        conn.execute(
            "UPDATE entries SET playtime_minutes = ?1, last_played = ?2 WHERE store = 'steam'",
            [minutes, last],
        )
        .unwrap();
    }

    fn week_ago() -> i64 {
        now() - 7 * 24 * HOUR
    }

    /// A session Ludrift tracked: `hours` long, `ago` seconds back.
    fn tracked(conn: &Connection, game: i64, ago: i64, hours: i64) -> i64 {
        let id = queries::start_session(conn, game, "steam").unwrap();
        let start = now() - ago;
        conn.execute(
            "UPDATE sessions SET started = ?1, ended = ?2 WHERE id = ?3",
            [start, start + hours * HOUR, id],
        )
        .unwrap();
        id
    }

    /// The numbers as the window's page and the edits' own window have them: always the same.
    fn numbers(conn: &Connection, game: i64) -> Record {
        let played = show(conn, game, None).unwrap();
        let info = queries::info(conn, game).unwrap().summary;
        assert_eq!(
            (info.playtime_minutes, info.last_played),
            (played.now.minutes, played.now.last_played)
        );
        played.now
    }

    fn total(minutes: u64) -> Wanted {
        Wanted {
            minutes: Some(minutes),
            ..Wanted::default()
        }
    }

    #[test]
    fn an_edited_total_stays_and_later_play_adds_up() {
        let (_d, conn, id) = library();
        set(&conn, id, total(500)).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 500);
        // the same from Steam again, then an hour more, then a session of Ludrift's
        refresh(&conn, 100, week_ago());
        assert_eq!(numbers(&conn, id).minutes, 500);
        refresh(&conn, 160, now());
        assert_eq!(numbers(&conn, id).minutes, 560);
        tracked(&conn, id, 3 * HOUR, 2);
        assert_eq!(numbers(&conn, id).minutes, 680);
        // less than recorded, and never under nothing
        set(&conn, id, total(0)).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 0);
        refresh(&conn, 100, now());
        assert_eq!(numbers(&conn, id).minutes, 0);
        let played = show(&conn, id, None).unwrap();
        assert_eq!(played.edited, [Number::Total]);
        assert_eq!(played.recorded.minutes, 220);
        as_recorded(&conn, id, Some(Number::Total)).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 220);
    }

    #[test]
    fn an_edit_to_what_is_recorded_is_none() {
        let (_d, conn, id) = library();
        set(&conn, id, total(500)).unwrap();
        let recorded = show(&conn, id, None).unwrap().recorded;
        let same = Wanted {
            minutes: Some(recorded.minutes),
            launches: Some(recorded.launches),
            first: Some(recorded.first_played),
            last: Some(recorded.last_played),
        };
        set(&conn, id, same).unwrap();
        assert_eq!(show(&conn, id, None).unwrap().edited, []);
        let kept: Option<String> = conn
            .query_row("SELECT played FROM games", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, None);
    }

    #[test]
    fn launches_count_on_from_the_edited_number() {
        let (_d, conn, id) = library();
        assert_eq!(numbers(&conn, id).launches, 0);
        let wanted = Wanted {
            launches: Some(40),
            ..Wanted::default()
        };
        set(&conn, id, wanted).unwrap();
        tracked(&conn, id, 2 * HOUR, 1);
        assert_eq!(numbers(&conn, id).launches, 41);
    }

    #[test]
    fn an_edited_date_stands_until_news() {
        let (_d, conn, id) = library();
        let (day, recorded) = (24 * HOUR, week_ago());
        refresh(&conn, 100, recorded);
        let last = |to| Wanted {
            last: Some(to),
            ..Wanted::default()
        };
        // earlier than recorded: it stands through a refresh, and gives way to a later play
        set(&conn, id, last(Some(recorded - day))).unwrap();
        refresh(&conn, 100, recorded);
        assert_eq!(numbers(&conn, id).last_played, Some(recorded - day));
        refresh(&conn, 130, recorded + day);
        assert_eq!(numbers(&conn, id).last_played, Some(recorded + day));
        // later than recorded: a play in between is no news
        refresh(&conn, 100, recorded);
        set(&conn, id, last(Some(recorded + 3 * day))).unwrap();
        refresh(&conn, 130, recorded + day);
        assert_eq!(numbers(&conn, id).last_played, Some(recorded + 3 * day));
        // never
        set(&conn, id, last(None)).unwrap();
        assert_eq!(numbers(&conn, id).last_played, None);
        refresh(&conn, 131, recorded + 2 * day);
        assert_eq!(numbers(&conn, id).last_played, Some(recorded + 2 * day));
        as_recorded(&conn, id, Some(Number::Last)).unwrap();
        assert_eq!(show(&conn, id, None).unwrap().edited, []);
    }

    #[test]
    fn the_first_start_gives_way_to_an_earlier_one_only() {
        let (_d, conn, id) = library();
        let first = |to| Wanted {
            first: Some(Some(to)),
            ..Wanted::default()
        };
        let long_ago = now() - 1000 * HOUR;
        set(&conn, id, first(long_ago)).unwrap();
        tracked(&conn, id, 2 * HOUR, 1);
        assert_eq!(numbers(&conn, id).first_played, Some(long_ago));
        let older = tracked(&conn, id, 2000 * HOUR, 1);
        assert_eq!(
            numbers(&conn, id).first_played,
            Some(show(&conn, id, None).unwrap().sessions[1].started)
        );
        remove_session(&conn, older).unwrap();
        assert_eq!(numbers(&conn, id).first_played, Some(long_ago));
    }

    #[test]
    fn dates_that_cant_be_are_refused() {
        let (_d, conn, id) = library();
        let dates = |first, last| Wanted {
            first,
            last,
            ..Wanted::default()
        };
        let future = now() + HOUR;
        let e = set(&conn, id, dates(None, Some(Some(future)))).unwrap_err();
        assert!(e.contains("in the future"), "{e}");
        // after the last start as it is now
        let e = set(&conn, id, dates(Some(Some(now() - HOUR)), None)).unwrap_err();
        assert!(e.contains("is after last launched"), "{e}");
        assert_eq!(show(&conn, id, None).unwrap().edited, []);
        set(
            &conn,
            id,
            dates(Some(Some(now() - 2 * HOUR)), Some(Some(now() - HOUR))),
        )
        .unwrap();
        assert!(set(&conn, 99, total(1)).is_err());
    }

    #[test]
    fn a_session_is_added_changed_removed_and_put_back() {
        let (_d, conn, id) = library();
        let recorded = tracked(&conn, id, 10 * HOUR, 2);
        assert_eq!(numbers(&conn, id).minutes, 220);
        let s = |n: usize| show(&conn, id, None).unwrap().sessions[n].clone();
        let was = s(0);

        // changed: its recorded times are kept, however often it changes
        change_session(&conn, recorded, None, Some(was.started + HOUR)).unwrap();
        change_session(&conn, recorded, Some(was.started - HOUR), None).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 220);
        assert_eq!(
            (s(0).was_started, s(0).was_ended),
            (Some(was.started), was.ended)
        );
        // back to what it was, by hand: nothing is changed any more
        change_session(&conn, recorded, Some(was.started), was.ended).unwrap();
        assert_eq!(s(0), was);

        // removed after a change: it comes back changed, then as recorded
        change_session(&conn, recorded, None, Some(was.started + HOUR)).unwrap();
        remove_session(&conn, recorded).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 100);
        assert!(s(0).removed);
        put_back(&conn, recorded).unwrap();
        assert_eq!((numbers(&conn, id).minutes, s(0).minutes), (160, 60));
        put_back(&conn, recorded).unwrap();
        assert_eq!(s(0), was);

        // by hand
        let start = now() - 5 * HOUR;
        let mine = add_session(&conn, id, start, start + HOUR).unwrap();
        assert_eq!((numbers(&conn, id).minutes, s(0).by_hand), (280, true));
        assert_eq!(s(0).store.as_deref(), Some("steam"));
        change_session(&conn, mine, None, Some(start + 2 * HOUR)).unwrap();
        assert_eq!((numbers(&conn, id).minutes, s(0).was_started), (340, None));

        // everything as recorded: what was added stops counting
        change_session(&conn, recorded, None, Some(was.started + HOUR)).unwrap();
        set(&conn, id, total(5)).unwrap();
        as_recorded(&conn, id, None).unwrap();
        assert_eq!((s(0).removed, s(1)), (true, was));
        let played = show(&conn, id, None).unwrap();
        assert_eq!(
            (played.now.clone(), played.edited),
            (played.recorded, vec![])
        );
        assert_eq!(played.now.minutes, 220);
    }

    #[test]
    fn sessions_that_cant_be_are_refused() {
        let (_d, conn, id) = library();
        let one = tracked(&conn, id, 10 * HOUR, 2);
        let start = now() - 5 * HOUR;
        for (from, to, why) in [
            (start, start, "before it starts"),
            (start, start - 60, "before it starts"),
            (start, now() + HOUR, "in the future"),
            (now() + HOUR, now() + 2 * HOUR, "in the future"),
        ] {
            let e = add_session(&conn, id, from, to).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        let taken = show(&conn, id, None).unwrap().sessions[0].started;
        let e = add_session(&conn, id, taken, taken + 60).unwrap_err();
        assert!(e.contains("Another session starts"), "{e}");
        let e = change_session(&conn, one, Some(now() - HOUR), None).unwrap_err();
        assert!(e.contains("before it starts"), "{e}");
        assert!(remove_session(&conn, 99).is_err());
        // a removed one gives its place, and can't take it back
        remove_session(&conn, one).unwrap();
        add_session(&conn, id, taken, taken + 60).unwrap();
        assert!(put_back(&conn, one).is_err());
    }

    #[test]
    fn a_session_whose_end_was_lost_can_be_given_one() {
        let (_d, conn, id) = library();
        let s = queries::start_session(&conn, id, "steam").unwrap();
        conn.execute("UPDATE sessions SET started = started - 7200", [])
            .unwrap();
        let lost = show(&conn, id, None).unwrap().sessions[0].clone();
        assert_eq!((lost.ended, lost.running, lost.minutes), (None, false, 0));
        change_session(&conn, s, None, Some(lost.started + HOUR)).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 160);
        put_back(&conn, s).unwrap();
        assert_eq!(show(&conn, id, None).unwrap().sessions[0], lost);
    }

    #[test]
    fn another_computers_session_counts_once_and_isnt_changed_here() {
        let (_d, conn, id) = library();
        let theirs = |started: i64| {
            conn.execute(
                "INSERT INTO remote_sessions (computer, game, started, ended, local)
                 VALUES ('b', 'steam:1', ?1, ?2, ?3)",
                [started, started + HOUR, id],
            )
            .unwrap();
        };
        theirs(now() - 50 * HOUR);
        // one of this library's own, that came back from a computer it was copied to
        let mine = tracked(&conn, id, 10 * HOUR, 1);
        let started = show(&conn, id, None).unwrap().sessions[0].started;
        theirs(started);
        let counted = |conn: &Connection| {
            let n = numbers(conn, id);
            (n.launches, n.minutes)
        };
        assert_eq!(counted(&conn), (2, 220));
        change_session(&conn, mine, Some(started - HOUR), None).unwrap();
        assert_eq!(counted(&conn), (2, 280));
        remove_session(&conn, mine).unwrap();
        assert_eq!(counted(&conn), (1, 160));
        let all = show(&conn, id, None).unwrap().sessions;
        assert_eq!(
            all.iter().map(|s| s.session).collect::<Vec<_>>(),
            [Some(mine), None]
        );
    }

    #[test]
    fn only_so_many_sessions_are_listed() {
        let (_d, conn, id) = library();
        for n in 1..=4 {
            tracked(&conn, id, n * 10 * HOUR, 1);
        }
        let played = show(&conn, id, Some(3)).unwrap();
        assert_eq!((played.sessions.len(), played.all_sessions), (3, 4));
        assert!(played.sessions[0].started > played.sessions[2].started);
    }

    #[test]
    fn edits_that_cant_be_read_count_as_none() {
        let (_d, conn, id) = library();
        conn.execute("UPDATE games SET played = '{\"minutes\": \"many\"}'", [])
            .unwrap();
        assert_eq!(numbers(&conn, id).minutes, 100);
        set(&conn, id, total(7)).unwrap();
        assert_eq!(numbers(&conn, id).minutes, 7);
    }
}
