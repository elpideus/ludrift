//! One download at a time: the line that games (an install, an update, a repair) and links stand in,
//! in the order the user gives them. The first that isn't paused works, the others wait.
//!
//! Pausing the one that works stops them all ("held"): the user wants their connection back, not the
//! next download. Going on with it, or starting another, ends that.
//!
//! The window's program keeps the line in a file ([`keep`]): what was in it when Ludrift was closed
//! goes on at the next start.

use crate::{Engine, Event};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// What stands in the line. Written `game:5`, `link:3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Item {
    /// Something done to a game's files, by the game's number in the library.
    Game(i64),
    /// A link or torrent, by its number in the downloads.
    Link(u64),
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Item::Game(id) => write!(f, "game:{id}"),
            Item::Link(id) => write!(f, "link:{id}"),
        }
    }
}

impl From<Item> for String {
    fn from(i: Item) -> String {
        i.to_string()
    }
}

impl TryFrom<String> for Item {
    type Error = String;
    fn try_from(s: String) -> Result<Item, String> {
        let bad = || format!("“{s}” isn't a download: write it as game:5 or link:3.");
        match s.split_once(':') {
            Some(("game", id)) => id.parse().map(Item::Game).map_err(|_| bad()),
            Some(("link", id)) => id.parse().map(Item::Link).map_err(|_| bad()),
            _ => Err(bad()),
        }
    }
}

/// A place in the line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub item: Item,
    pub name: String,
    /// By the user: it's passed over until they go on with it.
    #[serde(default)]
    pub paused: bool,
    /// The action that does it again after Ludrift was closed, and its input. (Links have a list of
    /// their own.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<(String, Value)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Line {
    places: Vec<Place>,
    /// The user paused what worked: nothing goes on until they say so.
    #[serde(default)]
    held: bool,
    /// What works now. One that lost its turn needs a moment to stop.
    #[serde(skip)]
    at_work: Option<Item>,
}

impl Line {
    const fn new() -> Line {
        Line {
            places: Vec::new(),
            held: false,
            at_work: None,
        }
    }

    fn at(&self, item: Item) -> Option<usize> {
        self.places.iter().position(|p| p.item == item)
    }

    /// Whose turn it is.
    fn now(&self) -> Option<Item> {
        let mut going = self.places.iter().filter(|p| !p.paused && !self.held);
        going.next().map(|p| p.item)
    }

    /// Takes the last place. Asked for while everything is held, it goes on at once, before what
    /// waited already: the user wants this one now.
    fn join(&mut self, place: Place) {
        match self.at(place.item) {
            Some(i) => {
                let paused = self.places[i].paused;
                self.places[i] = Place { paused, ..place };
            }
            None if self.held && !place.paused => {
                self.held = false;
                self.places.insert(0, place);
            }
            None => self.places.push(place),
        }
    }

    fn leave(&mut self, item: Item) {
        self.places.retain(|p| p.item != item);
        self.held &= !self.places.is_empty();
    }

    fn pause(&mut self, item: Item) {
        let works = self.now() == Some(item);
        let Some(i) = self.at(item) else { return };
        self.places[i].paused = true;
        if works {
            // it stays the one that's looked at
            self.held = true;
            let place = self.places.remove(i);
            self.places.insert(0, place);
        }
    }

    /// It goes on now, before all others.
    fn first(&mut self, item: Item) {
        let Some(i) = self.at(item) else { return };
        let mut place = self.places.remove(i);
        place.paused = false;
        self.places.insert(0, place);
        self.held = false;
    }

    /// To the place `before` another; none, or one that isn't there: the last.
    fn place(&mut self, item: Item, before: Option<Item>) {
        if before == Some(item) {
            return;
        }
        let Some(i) = self.at(item) else { return };
        let place = self.places.remove(i);
        let to = before.and_then(|b| self.at(b));
        self.places.insert(to.unwrap_or(self.places.len()), place);
    }

    fn all(&mut self, paused: bool) {
        self.places.iter_mut().for_each(|p| p.paused = paused);
        self.held = paused && !self.places.is_empty();
    }

    fn view(&self) -> Value {
        let places: Vec<Value> = self
            .places
            .iter()
            .map(|p| json!({ "item": p.item, "name": p.name, "paused": p.paused }))
            .collect();
        json!({ "items": places, "held": self.held, "now": self.now() })
    }
}

struct Shared {
    line: Line,
    /// It's kept in its file.
    kept: bool,
    told: Option<Value>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    line: Line::new(),
    kept: false,
    told: None,
});
static CHANGED: Condvar = Condvar::new();

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn file() -> PathBuf {
    crate::dirs::state().join("line.json")
}

/// Changes the line, keeps it, and wakes who waits for a turn.
fn with(f: impl FnOnce(&mut Line)) {
    let mut s = shared();
    let before = s.line.view();
    f(&mut s.line);
    if s.kept && s.line.view() != before {
        let file = file();
        let part = file.with_extension("part");
        // not kept, it only starts empty next time
        let _ = serde_json::to_string(&s.line)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, &file));
    }
    CHANGED.notify_all();
}

/// The right to work, until it's dropped.
#[derive(Debug)]
pub struct Turn(Item);

impl Drop for Turn {
    fn drop(&mut self) {
        with(|l| {
            if l.at_work == Some(self.0) {
                l.at_work = None;
            }
        });
    }
}

/// Takes a place in the line, the last one; one it has already stays.
pub fn join(place: Place) {
    with(|l| l.join(place));
}

pub fn leave(item: Item) {
    with(|l| l.leave(item));
}

/// Whether it's this one's turn. One that works stops when it no longer is.
pub fn turn(item: Item) -> bool {
    shared().line.now() == Some(item)
}

/// Begins to work, when it's this one's turn and what worked before has stopped.
pub fn take(item: Item) -> Option<Turn> {
    let mut s = shared();
    if s.line.now() != Some(item) || s.line.at_work.is_some() {
        return None;
    }
    s.line.at_work = Some(item);
    Some(Turn(item))
}

/// Whether the user paused this one.
pub fn paused(item: Item) -> bool {
    let s = shared();
    s.line.places.iter().any(|p| p.item == item && p.paused)
}

/// Whether the user paused what worked, and nothing goes on.
pub fn held() -> bool {
    shared().line.held
}

/// Whether this one stands in the line.
pub fn has(item: Item) -> bool {
    shared().line.at(item).is_some()
}

/// Everything in the line, in its order.
pub fn places() -> Vec<Place> {
    shared().line.places.clone()
}

/// Pauses one. When it's the one that works, the others don't go on either.
pub fn pause(item: Item) {
    with(|l| l.pause(item));
}

/// Goes on with one now, before all others.
pub fn first(item: Item) {
    with(|l| l.first(item));
}

/// Puts one before another (none: behind all).
pub fn place(item: Item, before: Option<Item>) {
    with(|l| l.place(item, before));
}

pub fn pause_all() {
    with(|l| l.all(true));
}

pub fn resume_all() {
    with(|l| l.all(false));
}

/// Waits until the line changes, or `at_most`.
pub fn wait(at_most: Duration) {
    drop(CHANGED.wait_timeout(shared(), at_most));
}

/// The line as front ends get it: `items` in their order, whether it's `held`, and whose turn it is
/// `now`.
pub fn view() -> Value {
    shared().line.view()
}

/// Tells front ends (event `downloads.line`) when the line changed.
pub fn tell(engine: &Engine) {
    let view = {
        let mut s = shared();
        let view = s.line.view();
        if s.told.as_ref() == Some(&view) {
            return;
        }
        s.told = Some(view.clone());
        view
    };
    engine.emit(&Event::new("downloads.line", view));
}

/// Keeps the line in its file from now on. Gives what was in it when Ludrift was closed: whoever asks
/// does it again. For the window's program, before anything downloads.
pub fn keep() -> Vec<Place> {
    let was: Line = std::fs::read_to_string(file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let _ = std::fs::create_dir_all(crate::dirs::state());
    let mut s = shared();
    s.kept = true;
    if s.line.places.is_empty() {
        s.line = was;
    }
    s.line.places.clone()
}

/// The file stays as it is from now on: Ludrift closes, and what leaves the line goes on at the next
/// start.
pub fn settle() {
    shared().kept = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(items: &[i64]) -> Line {
        let mut l = Line::new();
        items.iter().for_each(|i| l.join(place(*i)));
        l
    }

    fn place(id: i64) -> Place {
        Place {
            item: Item::Game(id),
            name: format!("Game {id}"),
            paused: false,
            again: None,
        }
    }

    fn order(l: &Line) -> Vec<String> {
        l.places.iter().map(|p| p.item.to_string()).collect()
    }

    const A: Item = Item::Game(1);
    const B: Item = Item::Game(2);
    const C: Item = Item::Game(3);

    #[test]
    fn the_first_works_and_the_next_follows() {
        let mut l = line(&[1, 2]);
        assert_eq!(l.now(), Some(A));
        // asked for again, it keeps its place
        l.join(place(1));
        assert_eq!(order(&l), ["game:1", "game:2"]);
        l.leave(A);
        assert_eq!(l.now(), Some(B));
        l.leave(B);
        assert_eq!(l.now(), None);
    }

    #[test]
    fn pausing_what_works_stops_them_all() {
        let mut l = line(&[1, 2, 3]);
        l.pause(A);
        assert_eq!((l.now(), l.held), (None, true));
        // another is started: the paused one stays paused, and is passed over from then on
        l.first(B);
        assert_eq!((l.now(), l.held), (Some(B), false));
        assert_eq!(order(&l), ["game:2", "game:1", "game:3"]);
        l.leave(B);
        assert_eq!(l.now(), Some(C));
        // going on with it takes the turn back
        l.first(A);
        assert_eq!(l.now(), Some(A));
        // one that waits is only passed over
        l.pause(C);
        assert_eq!((l.now(), l.held), (Some(A), false));
        l.leave(A);
        assert_eq!(l.now(), None);
        // an empty line isn't held: the next download just starts
        l.pause(C);
        l.leave(C);
        assert!(!l.held);
    }

    #[test]
    fn one_asked_for_while_all_is_paused_goes_on_at_once() {
        let mut l = line(&[1, 2]);
        l.pause(A);
        l.join(place(3));
        assert_eq!(l.now(), Some(C));
        assert_eq!(order(&l), ["game:3", "game:1", "game:2"]);
        l.leave(C);
        assert_eq!(l.now(), Some(B));
        l.all(true);
        assert_eq!(l.now(), None);
        l.all(false);
        assert_eq!(l.now(), Some(A));
    }

    #[test]
    fn places_change() {
        let mut l = line(&[1, 2, 3]);
        l.place(C, Some(B));
        assert_eq!(order(&l), ["game:1", "game:3", "game:2"]);
        l.place(A, None);
        assert_eq!(order(&l), ["game:3", "game:2", "game:1"]);
        l.place(B, Some(B));
        l.place(Item::Link(9), None);
        assert_eq!(order(&l), ["game:3", "game:2", "game:1"]);
        // put before the one that works, it works instead
        l.place(A, Some(C));
        assert_eq!(l.now(), Some(A));
    }

    #[test]
    fn items_are_written_short() {
        for i in [Item::Game(5), Item::Link(3)] {
            assert_eq!(Item::try_from(i.to_string()), Ok(i));
        }
        for bad in ["", "5", "game:", "link:x", "song:1"] {
            assert!(Item::try_from(bad.to_string()).is_err(), "{bad}");
        }
        let kept = r#"{"places":[{"item":"game:5","name":"Syberia","again":["game.install",{}]}],"held":true}"#;
        let l: Line = serde_json::from_str(kept).unwrap();
        assert_eq!((l.places[0].item, l.held), (Item::Game(5), true));
    }
}
