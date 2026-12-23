//! Another version of a game from a store whose own tool changes a folder in place (gogdl,
//! legendary): the tool works on a copy, and the copy takes the game's place once it's whole
//! ([`crate::beside`]). The tool's record of the game changes with it.

use crate::beside::{self, Beside};
use crate::store::Progress;
use crate::versions::{self, After, Build, Kept};
use serde_json::Value;
use std::path::Path;

/// Writes a store's own record of a game (what its tool keeps of an install).
pub type Write<'a> = &'a dyn Fn(&Value) -> Result<(), String>;
/// Has the store's tool make the wanted version in this folder: gives the build it made, and the
/// tool's record of it, as it's to be once the folder is in the game's place.
pub type Tool<'a> = &'a dyn Fn(&Path) -> Result<(Build, Value), String>;

/// A game about to change its version.
pub struct Trade<'a> {
    pub store: &'a str,
    pub id: &'a str,
    pub beside: Beside,
    /// The build that's there, and its store's own record of it.
    pub now: Build,
    pub record: Value,
    /// The version that's there is kept.
    pub keep: bool,
    pub write: Write<'a>,
}

impl Trade<'_> {
    /// Has `tool` make another version, and puts it in place. `stay`: the game stays on it. Stopped,
    /// what the tool did stays for the next time.
    pub fn make(
        &self,
        to: &str,
        stay: bool,
        progress: &Progress,
        tool: Tool,
    ) -> Result<(), String> {
        let what = format!("{} to {to}", self.now.id);
        let next = self.beside.copy(&what, progress)?;
        let (now, record) = tool(&next)?;
        let known = versions::record(self.store, self.id);
        let since = self.beside.since();
        let after = After {
            stay,
            now,
            record,
            kept: self.keep.then(|| self.kept()),
            ..Default::default()
        };
        self.swap(after, &|_, when| known.is_players(when, since))
    }

    /// Puts a kept version in place again.
    pub fn back(&self, kept: Kept, stay: bool) -> Result<(), String> {
        self.beside.take_kept(&kept.folder, &kept.name)?;
        let known = versions::record(self.store, self.id);
        let since = kept.since();
        let after = After {
            stay,
            now: kept.build,
            record: kept.record,
            kept: self.keep.then(|| self.kept()),
            taken: Some(kept.name),
            ..Default::default()
        };
        match self.swap(after, &|_, when| known.is_players(when, since)) {
            Ok(()) => {
                let _ = beside::delete_kept(&kept.folder);
                Ok(())
            }
            Err(e) => {
                self.beside.drop_next();
                Err(e)
            }
        }
    }

    fn kept(&self) -> Kept {
        let name = self.beside.new_name();
        Kept {
            folder: self.beside.kept(&name),
            name,
            build: self.now.clone(),
            bytes: self.beside.own_bytes(),
            at: versions::unix_now(),
            record: self.record.clone(),
        }
    }

    fn swap(&self, after: After, mine: beside::Mine) -> Result<(), String> {
        let name = after.kept.as_ref().map(|k| k.name.clone());
        let then = serde_json::to_value(after).map_err(|e| e.to_string())?;
        self.beside.swap(name.as_deref(), mine, then, &|then| {
            write_down(self.store, self.id, self.write, &self.record, then)
        })
    }
}

/// Writes down that another version is in place: the store's record and Ludrift's, both or none.
/// `was`: the store's record until now.
pub fn write_down(
    store: &str,
    id: &str,
    write: Write,
    was: &Value,
    then: Value,
) -> Result<(), String> {
    let after: After = serde_json::from_value(then).map_err(|e| e.to_string())?;
    write(&after.record)?;
    versions::change(store, id, |r| after.apply(r)).inspect_err(|_| {
        let _ = write(was);
    })
}
