//! Ludrift's download engine (SPEC.md section 14): pasted links, torrents, a store's installers, and
//! what other parts of Ludrift fetch. It drives aria2, with the settings of the user's adl. The
//! stores' own installs aren't its business: their tools download those.
//!
//! - [`manager`]: the list, and the loop that works on it. Ludrift's window program runs the loop
//!   (`downloads.host`); without it, a download added in the terminal is followed to its end there.
//! - [`item`]: one download, and the settings.
//! - [`aria2`]: the program, and talking to it.
//!
//! Downloads wait while a game runs and outside the user's hours ([`ludrift_core::waiting`]).

pub mod aria2;
pub mod item;
pub mod manager;

use item::{Item, Settings, Source, State};
use ludrift_core::line;
use ludrift_core::prefs::Prefs;
use ludrift_core::waiting::{self, Hours};
use ludrift_core::{ActionError, Context, Module, ModuleInfo, NoInput, Registrar, Safety, action};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddInput {
    /// A web or FTP link, a magnet link, or the full path of a .torrent file.
    link: String,
    /// The folder it goes in (default: the one in the settings).
    folder: Option<String>,
    /// Connections to its server, 1 to 16 (default: the settings').
    connections: Option<u8>,
    /// At most this many KiB a second.
    limit: Option<u64>,
    /// For a torrent: go on sending once it's complete (default: the settings').
    seed: Option<bool>,
    /// The game it's for, as a store names it (gog:1207660973).
    game: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WhichInput {
    /// The download's number, as `downloads list` shows it. Left out: all of them.
    id: Option<u64>,
    /// Or its place in the line, as `downloads line` shows it: `game:5`, `link:3`.
    item: Option<String>,
}

impl WhichInput {
    fn item(&self) -> Result<Option<line::Item>, String> {
        match &self.item {
            Some(i) => place(i).map(Some),
            None => Ok(self.id.map(line::Item::Link)),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlaceInput {
    /// What to put elsewhere, as `downloads line` shows it: `game:5`, `link:3`.
    item: String,
    /// The one it goes before. Left out: behind all of them.
    before: Option<String>,
}

/// Something that stands in the line.
fn place(text: &str) -> Result<line::Item, String> {
    let item = line::Item::try_from(text.to_string())?;
    line::has(item)
        .then_some(item)
        .ok_or_else(|| format!("{item} isn't in the line."))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OneInput {
    /// The download's number, as `downloads list` shows it.
    id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeInput {
    /// The download's number, as `downloads list` shows it.
    id: u64,
    /// Connections to its server, 1 to 16; 0: the settings'.
    connections: Option<u8>,
    /// At most this many KiB a second; 0: as fast as it goes.
    limit: Option<u64>,
    /// For a torrent: go on sending once it's complete.
    seed: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SettingsInput {
    /// Where downloads go when nothing else is said; empty: your Downloads folder.
    folder: Option<String>,
    /// Connections to one server, 1 to 16.
    connections: Option<u8>,
    /// All downloads together, in KiB a second; 0: as fast as it goes. (The stores' installs aren't
    /// counted.)
    limit: Option<u64>,
    /// Torrents go on sending once they're complete, until they've sent as much as they got.
    seed: Option<bool>,
    /// Only download between these hours, "23:30-07:00"; empty: at any time. For the stores' installs
    /// too.
    hours: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FetchInput {
    /// The file's https address.
    url: String,
    /// The folder it goes in.
    folder: String,
    /// What to call it while it downloads.
    name: String,
}

fn failed(e: String) -> ActionError {
    ActionError::Failed(e)
}

/// A folder the user typed.
fn folder(text: &str) -> Result<PathBuf, String> {
    let text = text.trim();
    let path = match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(text),
    };
    if !path.is_absolute() {
        return Err(format!("“{text}” isn't a folder's full path."));
    }
    std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

pub(crate) fn new_item(from: Source, folder: PathBuf) -> Item {
    Item {
        id: 0,
        name: from.name(),
        from,
        folder,
        state: State::Waiting,
        done: 0,
        total: 0,
        speed: 0,
        file: None,
        why: None,
        added: 0,
        finished: None,
        connections: None,
        fewer: None,
        limit: None,
        seed: None,
        game: None,
        quiet: false,
    }
}

/// Puts a download in the list. The window program works on it from there; without one, this follows
/// it to its end.
fn add(cx: &Context, i: AddInput) -> Result<Item, String> {
    let mut from = Source::parse(&i.link)?;
    if let Source::Torrent { file } = &from {
        from = Source::Torrent {
            file: manager::keep_torrent(file)?,
        };
    }
    if aria2::Aria2::installed().is_none() {
        return Err("Downloads need aria2: install it with your system.".into());
    }
    let folder = match i.folder.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(f) => folder(f)?,
        None => Settings::load().folder(),
    };
    let item = Item {
        name: match &from {
            Source::Torrent { .. } => Source::parse(&i.link)?.name(),
            _ => from.name(),
        },
        connections: i.connections.filter(|c| *c > 0).map(|c| c.min(16)),
        limit: i.limit.filter(|l| *l > 0),
        seed: i.seed,
        game: i.game,
        ..new_item(from.clone(), folder)
    };
    let id = manager::with(|l| {
        if let Some(there) = l
            .items
            .iter()
            .find(|o| o.from == from && o.state.active() && !o.quiet)
        {
            return Err(format!("{} is in the list already.", there.name));
        }
        Ok(l.add(item))
    })?;
    if !manager::hosting() {
        manager::host(cx, Some(id));
    }
    let item = manager::with(|l| l.get(id).cloned())?;
    match item.state {
        State::Failed => Err(item.why.unwrap_or_else(|| "It failed.".into())),
        _ => Ok(item),
    }
}

/// Downloads a file for another part of Ludrift and gives its path; it isn't in the list.
fn fetch(cx: &Context, i: FetchInput) -> Result<PathBuf, String> {
    if !i.url.starts_with("https://") {
        return Err("Not an https address.".into());
    }
    let item = Item {
        name: i.name,
        quiet: true,
        ..new_item(Source::Link { url: i.url }, folder(&i.folder)?)
    };
    let id = manager::with(|l| Ok(l.add(item)))?;
    if !manager::hosting() {
        manager::host(cx, Some(id));
    }
    let item = if manager::hosting() {
        manager::wait_for(id)
    } else {
        manager::with(|l| Ok(l.items.iter().find(|o| o.id == id).cloned()))
            .and_then(|i| i.ok_or_else(|| "It was taken out of the list.".into()))
    };
    manager::with(|l| {
        l.items.retain(|o| o.id != id);
        Ok(())
    })?;
    let item = item?;
    match (item.state, item.file) {
        (State::Done, Some(file)) => Ok(file),
        _ => Err(item.why.unwrap_or_else(|| "It didn't finish.".into())),
    }
}

fn settings_view() -> Value {
    let s = Settings::load();
    let hours = Prefs::load()
        .download_hours
        .map(|h| format!("{}-{}", waiting::clock(h.from), waiting::clock(h.to)));
    json!({
        "folder": s.folder(),
        "connections": s.connections,
        "limit": s.limit,
        "seed": s.seed,
        "hours": hours,
        "has_aria2": aria2::Aria2::installed().is_some(),
    })
}

fn set(i: SettingsInput) -> Result<Value, String> {
    let mut s = Settings::load();
    if let Some(f) = i.folder {
        s.folder = match f.trim() {
            "" => None,
            f => Some(folder(f)?.display().to_string()),
        };
    }
    if let Some(c) = i.connections {
        s.connections = c.clamp(1, 16);
    }
    s.limit = i.limit.unwrap_or(s.limit);
    s.seed = i.seed.unwrap_or(s.seed);
    if let Some(h) = i.hours {
        let hours = match h.trim() {
            "" => None,
            h => Some(
                Hours::parse(h)
                    .ok_or_else(|| format!("“{h}” isn't hours: write them as 23:30-07:00."))?,
            ),
        };
        let mut prefs = Prefs::load();
        prefs.download_hours = hours;
        prefs.save().map_err(|e| format!("not saved: {e}"))?;
    }
    s.save()?;
    manager::changed(None);
    Ok(settings_view())
}

/// Runs `f` on one download, or on every one that isn't over.
fn each(id: Option<u64>, f: impl Fn(&mut Item)) -> Result<usize, String> {
    manager::with(|l| match id {
        Some(id) => {
            f(l.get(id)?);
            Ok(1)
        }
        None => Ok(l
            .items
            .iter_mut()
            .filter(|i| !i.quiet && !i.state.over())
            .map(f)
            .count()),
    })
}

/// Pauses one of the line, or all of it. A link's own state says so too: it's kept with the link.
fn pause_in_line(cx: &Context, which: &WhichInput) -> Result<usize, String> {
    let item = which.item()?;
    let n = match item {
        Some(line::Item::Link(id)) => each(Some(id), pause)?,
        Some(_) => 1,
        None => {
            each(None, pause)?;
            line::places().len()
        }
    };
    match item {
        Some(i) => line::pause(i),
        None => line::pause_all(),
    }
    manager::wake();
    line::tell(cx.engine());
    Ok(n)
}

/// Goes on with one of the line now, before the others; or with all of it, in its order.
fn resume_in_line(cx: &Context, which: &WhichInput) -> Result<usize, String> {
    let item = which.item()?;
    let n = match item {
        Some(line::Item::Link(id)) => {
            let n = each(Some(id), resume)?;
            // a failed one left the line
            manager::with(|l| {
                manager::stand(&l.items);
                Ok(())
            })?;
            n
        }
        Some(_) => 1,
        None => {
            each(None, resume)?;
            line::places().len()
        }
    };
    match item {
        Some(i) => line::first(i),
        None => line::resume_all(),
    }
    manager::wake();
    line::tell(cx.engine());
    Ok(n)
}

fn pause(i: &mut Item) {
    if i.state == State::Seeding {
        // it's complete: no more sending
        i.state = State::Done;
    } else if i.state.active() {
        i.state = State::Paused;
    }
    i.speed = 0;
}

fn resume(i: &mut Item) {
    if matches!(i.state, State::Paused | State::Failed) {
        i.state = State::Waiting;
        i.why = None;
        i.fewer = None;
    }
}

/// The module.
pub struct DownloadsModule;

impl Module for DownloadsModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "downloads",
            name: "Downloads",
            summary: "Downloads links, torrents and installers, with many connections and resuming.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action(
            "downloads.list",
            "Lists Ludrift's downloads (links, torrents, installers), the newest first, with how far each is. The stores' installs aren't in it.",
            Safety::Reads,
            |_, _: NoInput| {
                manager::with(|l| Ok(manager::view(l, waiting::now()))).map_err(failed)
            },
        ));
        r.action(action(
            "downloads.add",
            "Downloads a web or FTP link, a magnet link or a .torrent file. With Ludrift open it goes on there; else this command follows it to its end.",
            Safety::Changes,
            |cx, i: AddInput| add(cx, i).map_err(failed),
        ));
        r.action(action(
            "downloads.pause",
            "Pauses a download (a link, or a game's install, update or repair), or all of them. What there is stays. When it's the one at work, the others don't go on either, until it's resumed or another is.",
            Safety::Changes,
            |cx, i: WhichInput| {
                pause_in_line(cx, &i)
                    .map(|n| json!({ "paused": n }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "downloads.resume",
            "Goes on with a paused, waiting or failed download now, before the others; or with all paused ones, in their order.",
            Safety::Changes,
            |cx, i: WhichInput| {
                resume_in_line(cx, &i)
                    .map(|n| json!({ "resumed": n }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "downloads.line",
            "Shows the line everything that downloads stands in, games and links: its order, which one works now, which are paused. One works at a time.",
            Safety::Reads,
            |_, _: NoInput| Ok(line::view()),
        ));
        r.action(action(
            "downloads.place",
            "Puts a download elsewhere in the line: before another, or behind all of them.",
            Safety::Changes,
            |cx, i: PlaceInput| {
                let item = place(&i.item).map_err(failed)?;
                let before = i.before.as_deref().map(place).transpose().map_err(failed)?;
                line::place(item, before);
                manager::wake();
                line::tell(cx.engine());
                Ok(line::view())
            },
        ));
        r.action(action(
            "downloads.change",
            "Changes one download: its connections, its speed limit, whether a torrent goes on sending.",
            Safety::Changes,
            |_, i: ChangeInput| {
                each(Some(i.id), |d| {
                    if let Some(c) = i.connections {
                        d.connections = (c > 0).then(|| c.min(16));
                        d.fewer = None;
                    }
                    if let Some(l) = i.limit {
                        d.limit = (l > 0).then_some(l);
                    }
                    d.seed = i.seed.or(d.seed);
                })
                .map_err(failed)?;
                manager::changed(Some(i.id));
                manager::with(|l| l.get(i.id).cloned()).map_err(failed)
            },
        ));
        r.action(action(
            "downloads.remove",
            "Takes a download out of the list. An unfinished one's files go; a finished one's stay.",
            Safety::Changes,
            |_, i: OneInput| {
                manager::remove(i.id)
                    .map(|d| json!({ "removed": d.name }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "downloads.clear",
            "Takes the finished downloads out of the list. Their files stay.",
            Safety::Changes,
            |_, _: NoInput| {
                manager::clear()
                    .map(|n| json!({ "cleared": n }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "downloads.settings",
            "Shows the download settings: the folder, connections, speed limit, sending torrents on, the hours.",
            Safety::Reads,
            |_, _: NoInput| Ok(settings_view()),
        ));
        r.action(action(
            "downloads.set",
            "Changes the download settings; what's left out stays as it is.",
            Safety::Changes,
            |_, i: SettingsInput| set(i).map_err(failed),
        ));
        r.action(action(
            "downloads.fetch",
            "Downloads one file for another part of Ludrift and gives its path; it isn't put in the list.",
            Safety::NeverForAi,
            |cx, i: FetchInput| {
                fetch(cx, i)
                    .map(|p| json!({ "path": p }))
                    .map_err(failed)
            },
        ));
        r.action(action(
            "downloads.host",
            "Works on the downloads until told to leave. Ludrift's window program does this by itself.",
            Safety::NeverForAi,
            |cx, _: NoInput| Ok(json!({ "worked": manager::host(cx, None) })),
        ));
        r.action(action(
            "downloads.leave",
            "Ends downloads host: what was downloaded stays, and goes on at the next start.",
            Safety::NeverForAi,
            |_, _: NoInput| {
                manager::leave();
                Ok(Value::Null)
            },
        ));
    }
}
