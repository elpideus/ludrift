//! Finding a game among hundreds, for the library column: names as people type and read them, the
//! filters, the order. All of it runs while the column is drawn, so what names need is worked out
//! once, as the games are listed ([`Listed`]), off the UI thread.

use crate::data::{Game, Sort, store_label};
use crate::i18n::{t, tf};
use crate::sift::Way;
use serde::Deserialize;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

// ---- names ----

/// A name as it's looked for and sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    /// How it reads; and with its numbers in figures ("dark souls 3" for "DARK SOULS™ III"), when
    /// that's another way.
    reads: Vec<Read>,
    /// What it's sorted by: without a leading "The" or "A", its numbers in order (2 before 10).
    pub(crate) order: String,
}

/// One way a name reads: its words in lower case, without accents and punctuation, and the first
/// letter of each ("gta5").
#[derive(Clone, Debug, Default, PartialEq)]
struct Read {
    words: String,
    initials: String,
}

impl Read {
    fn of(words: String) -> Read {
        let initials = words
            .split(' ')
            .map(|w| match w.starts_with(|c: char| c.is_ascii_digit()) {
                true => w,
                false => &w[..w.chars().next().map_or(0, char::len_utf8)],
            })
            .collect();
        Read { words, initials }
    }
}

impl Name {
    pub fn of(name: &str) -> Name {
        let words = plain(name);
        let figures = figures(&words);
        let mut order = padded(without_article(figures.as_ref().unwrap_or(&words)));
        if order.is_empty() {
            // all signs: as it's written
            order = name.to_lowercase();
        }
        Name {
            reads: std::iter::once(words)
                .chain(figures)
                .map(Read::of)
                .collect(),
            order,
        }
    }
}

/// Text in lower case, without accents, one space between its words. A sign inside a word
/// ("Assassin's", "Batman™") is left out; others part words.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let part = |out: &mut String| {
        if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    };
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\'' | '’' | '‘' | '´' | '`' | '™' | '®' | '©' | '℠' => {}
            // an accent written after its letter
            '\u{300}'..='\u{36f}' => {}
            '&' => {
                part(&mut out);
                out.push_str("and ");
            }
            c if c.is_alphanumeric() => match unaccented(c) {
                Some(letters) => out.push_str(letters),
                None => out.push(c),
            },
            _ => part(&mut out),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// The plain letters a (lower-case) letter with an accent is typed as.
fn unaccented(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// The Roman numerals games are numbered with, from 2: "I" is more often a word.
const ROMAN: [&str; 19] = [
    "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii", "xiii", "xiv", "xv",
    "xvi", "xvii", "xviii", "xix", "xx",
];

/// `words` with Roman numerals as figures; none when there are none. The first word is never a
/// number ("X-Men").
fn figures(words: &str) -> Option<String> {
    let mut any = false;
    let read: Vec<Cow<str>> = words
        .split(' ')
        .enumerate()
        .map(|(n, w)| match ROMAN.iter().position(|r| *r == w) {
            Some(at) if n > 0 => {
                any = true;
                Cow::Owned((at + 2).to_string())
            }
            _ => Cow::Borrowed(w),
        })
        .collect();
    any.then(|| read.join(" "))
}

/// `words` less a leading "the", "a" or "an", as catalogues sort titles.
fn without_article(words: &str) -> &str {
    ["the ", "a ", "an "]
        .iter()
        .find_map(|a| words.strip_prefix(a))
        .unwrap_or(words)
}

/// `words` with each number led by how many digits it has, so that numbers sort by their value.
fn padded(words: &str) -> String {
    let mut out = String::with_capacity(words.len() + 4);
    let mut rest = words;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        let end = from
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(from.len());
        let number = from[..end].trim_start_matches('0');
        // (from '0' on: before any letter)
        out.push(char::from(b'0' + number.len().min(40) as u8));
        out.push_str(number);
        rest = &from[end..];
    }
    out.push_str(rest);
    out
}

// ---- the search ----

/// What's typed in the search box, read as names are.
#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    words: String,
    /// The same without spaces.
    joined: String,
}

impl Search {
    /// `None`: nothing to look for.
    pub fn new(typed: &str) -> Option<Search> {
        let words = plain(typed);
        (!words.is_empty()).then(|| Search {
            joined: words.replace(' ', ""),
            words,
        })
    }

    /// How well a name answers, the best first: it's what was typed (0), it starts so (1), its words
    /// do (2), its initials do (3), it has it somewhere (4), or has it written apart ([`APART`]).
    /// `None`: it doesn't answer.
    pub fn rank(&self, name: &Name) -> Option<u8> {
        name.reads.iter().filter_map(|r| self.answers(r)).min()
    }

    fn answers(&self, name: &Read) -> Option<u8> {
        let text = &name.words;
        if *text == self.words {
            return Some(0);
        }
        if text.starts_with(&self.words) || without_article(text).starts_with(&self.words) {
            return Some(1);
        }
        let parts = || self.words.split(' ');
        let starts = |part: &str| text.split(' ').any(|w| w.starts_with(part));
        if parts().all(starts) {
            return Some(2);
        }
        // "gta 5", or "gta" with words of the name after it
        let first = parts().next().unwrap_or_default();
        if initials(&self.joined, name) || (initials(first, name) && parts().skip(1).all(starts)) {
            return Some(3);
        }
        if parts().all(|p| text.contains(p)) {
            return Some(4);
        }
        parts()
            .all(|p| text.contains(p) || apart(p, text))
            .then_some(APART)
    }
}

/// The answer that counts only when there's no better one: "souls" is Titan Souls, not a "Soul
/// Suspect"; "halflife" is Half-Life.
const APART: u8 = 5;

/// Whether the name's initials start with these letters; two letters must be all of them ("ds" is
/// Dark Souls, but not every game with a D and an S).
fn initials(letters: &str, name: &Read) -> bool {
    match letters.chars().count() {
        0 | 1 => false,
        2 => name.initials == letters,
        _ => name.initials.starts_with(letters),
    }
}

/// Whether `part` is there written over several words, from the start of one: "halflife" for "half
/// life", "stalker" for "s t a l k e r".
fn apart(part: &str, text: &str) -> bool {
    if part.chars().count() < 4 {
        return false;
    }
    let mut starts = std::iter::once(0).chain(text.match_indices(' ').map(|(at, _)| at + 1));
    starts.any(|at| {
        let mut letters = text[at..].chars().filter(|c| *c != ' ');
        part.chars().all(|c| letters.next() == Some(c))
    })
}

// ---- filters ----

/// One thing to show games by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    Installed,
    NotInstalled,
    Favourite,
    NeverPlayed,
    Update,
    /// With a version for Linux: not one that only runs well through Proton.
    Linux,
    /// Came in the last days ([`Index::is_new`]).
    New,
    /// The hidden ones: only this filter and a search show them.
    Hidden,
    /// In this store (its id).
    Store(String),
    /// Its status (its key).
    Status(String),
    /// In this collection.
    Collection(String),
    /// Rated this much by you, or more.
    Rated(u8),
    NotRated,
}

impl Filter {
    /// Its words, in the menu and on its chip.
    pub fn label(&self) -> String {
        match self {
            Filter::Installed => t("data-heading-installed").into(),
            Filter::NotInstalled => t("data-heading-not-installed").into(),
            Filter::Favourite => t("data-heading-favourites").into(),
            Filter::NeverPlayed => t("data-never-played").into(),
            Filter::Update => t("data-update-available").into(),
            Filter::Linux => t("pages-native-linux").into(),
            Filter::New => t("data-new").into(),
            Filter::Hidden => t("data-hidden").into(),
            Filter::Store(id) => store_label(id),
            Filter::Status(key) => crate::shell::STATUSES
                .iter()
                .find(|(k, _)| k == key)
                .map_or_else(|| key.clone(), |(_, label)| t(label).into()),
            Filter::Collection(name) => name.clone(),
            Filter::Rated(from) => tf("data-rated-from", &[("rating", (*from).into())]),
            Filter::NotRated => t("data-not-rated").into(),
        }
    }

    /// Filters of one kind add up; those of different kinds narrow each other.
    fn kind(&self) -> u8 {
        match self {
            Filter::Installed | Filter::NotInstalled => 0,
            Filter::Favourite => 1,
            Filter::NeverPlayed => 2,
            Filter::Update => 3,
            Filter::New => 4,
            Filter::Hidden => 5,
            Filter::Store(_) => 6,
            Filter::Status(_) => 7,
            Filter::Collection(_) => 8,
            Filter::Rated(_) | Filter::NotRated => 9,
            Filter::Linux => 10,
        }
    }

    fn passes(&self, g: &Game, index: &Index) -> bool {
        match self {
            Filter::Installed => g.installed,
            Filter::NotInstalled => !g.installed,
            Filter::Favourite => g.favorite,
            Filter::NeverPlayed => g.playtime_minutes == 0,
            Filter::Update => g.update.is_some(),
            Filter::Linux => g.linux,
            Filter::New => index.is_new(g),
            Filter::Hidden => g.hidden,
            Filter::Store(id) => g.stores.contains(id),
            Filter::Status(key) => g.status() == key,
            Filter::Collection(name) => g.in_collections.contains(name),
            Filter::Rated(from) => g.rating.is_some_and(|r| r >= *from),
            Filter::NotRated => g.rating.is_none(),
        }
    }
}

/// The filters in use, in the order they were chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters(Vec<Filter>);

impl Filters {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Filter> {
        self.0.iter()
    }

    pub fn has(&self, f: &Filter) -> bool {
        self.0.contains(f)
    }

    /// Puts it in use, or takes it away.
    pub fn toggle(&mut self, f: Filter) {
        match self.0.iter().position(|o| *o == f) {
            Some(at) => {
                self.0.remove(at);
            }
            None => self.0.push(f),
        }
    }

    /// The stores it's narrowed to; none: all.
    pub fn stores(&self) -> Vec<&str> {
        self.0
            .iter()
            .filter_map(|f| match f {
                Filter::Store(id) => Some(id.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Whether a game passes: one filter of each kind lets it through.
    fn pass(&self, g: &Game, index: &Index) -> bool {
        self.0.iter().all(|f| {
            let mut same = self.0.iter().filter(|o| o.kind() == f.kind());
            same.any(|o| o.passes(g, index))
        })
    }
}

// ---- the games ----

/// How long a game counts as new: a week.
const NEW_FOR: i64 = 7 * 24 * 60 * 60;
/// More games than this added within [`AT_ONCE`] seconds: a store was signed in to, not games
/// bought.
const FEW: usize = 10;
const AT_ONCE: i64 = 10 * 60;

/// What finding games needs to know of them.
#[derive(Clone, Debug, Default)]
pub struct Index {
    names: HashMap<i64, Name>,
    new: HashSet<i64>,
}

impl Index {
    pub fn of(games: &[Game], now: i64) -> Index {
        let mut times: Vec<i64> = games.iter().map(|g| g.added).collect();
        times.sort_unstable();
        // how many came around a time
        let around = |at: i64| {
            times.partition_point(|t| *t <= at + AT_ONCE)
                - times.partition_point(|t| *t < at - AT_ONCE)
        };
        Index {
            names: games.iter().map(|g| (g.id, Name::of(&g.name))).collect(),
            new: games
                .iter()
                .filter(|g| g.playtime_minutes == 0 && g.added > now - NEW_FOR)
                .filter(|g| around(g.added) <= FEW)
                .map(|g| g.id)
                .collect(),
        }
    }

    fn name(&self, g: &Game) -> Cow<'_, Name> {
        match self.names.get(&g.id) {
            Some(n) => Cow::Borrowed(n),
            None => Cow::Owned(Name::of(&g.name)),
        }
    }

    /// Counts these games as new, however many they are, played or not: the last reload brought
    /// them.
    pub fn mark_new<'a>(&mut self, games: impl Iterator<Item = &'a Game>) {
        self.new.extend(games.map(|g| g.id));
    }

    /// Whether it came with the last reload, or in the last days and wasn't played yet.
    pub fn is_new(&self, g: &Game) -> bool {
        self.new.contains(&g.id)
    }
}

/// The games `library.list` returned, with what finding them needs.
#[derive(Debug, Default, Deserialize)]
#[serde(from = "Vec<Game>")]
pub struct Listed {
    pub games: Vec<Game>,
    pub index: Index,
}

impl From<Vec<Game>> for Listed {
    fn from(games: Vec<Game>) -> Listed {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Listed {
            index: Index::of(&games, now),
            games,
        }
    }
}

/// Of these games, those the search and the filters let through, in order: while something is
/// looked for, the best answers first.
pub fn find<'a>(
    games: impl Iterator<Item = &'a Game>,
    index: &Index,
    search: Option<&Search>,
    filters: &Filters,
    (sort, way): (Sort, Way),
) -> Vec<&'a Game> {
    let mut found: Vec<(u8, &Game, Cow<Name>)> = games
        .filter(|g| filters.pass(g, index))
        .filter_map(|g| {
            let name = index.name(g);
            let rank = match search {
                Some(s) => s.rank(&name)?,
                None => 0,
            };
            Some((rank, g, name))
        })
        .collect();
    if found.iter().any(|(rank, ..)| *rank < APART) {
        found.retain(|(rank, ..)| *rank < APART);
    }
    found.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| by(a.1, b.1, (&a.2, &b.2), sort, way))
            .then_with(|| a.2.order.cmp(&b.2.order))
    });
    found.into_iter().map(|(_, g, _)| g).collect()
}

/// Two games in the order asked for. A game without what it's sorted by (never played, not rated,
/// no size) comes after those with it, whichever way.
fn by(a: &Game, b: &Game, names: (&Name, &Name), sort: Sort, way: Way) -> Ordering {
    let known = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (Some(a), Some(b)) => way.apply(a.cmp(&b)),
        (a, b) => b.is_some().cmp(&a.is_some()),
    };
    let time = |t: Option<i64>| t.and_then(|t| u64::try_from(t).ok()).filter(|t| *t > 0);
    match sort {
        Sort::Name => way.apply(names.0.order.cmp(&names.1.order)),
        Sort::LastPlayed => known(time(a.last_played), time(b.last_played)),
        Sort::Playtime => {
            let played = |g: &Game| Some(g.playtime_minutes).filter(|m| *m > 0);
            known(played(a), played(b))
        }
        Sort::Added => known(time(Some(a.added)), time(Some(b.added))),
        Sort::Rating => known(a.rating.map(u64::from), b.rating.map(u64::from)),
        Sort::Size => known(a.size_bytes, b.size_bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(id: i64, name: &str, more: serde_json::Value) -> Game {
        let mut g = json!({ "id": id, "name": name, "last_played": null, "rating": null });
        for (k, v) in more.as_object().into_iter().flatten() {
            g[k] = v.clone();
        }
        serde_json::from_value(g).unwrap()
    }

    fn named(names: &[&str]) -> Vec<Game> {
        let games = names.iter().enumerate();
        games
            .map(|(n, name)| game(n as i64, name, json!({})))
            .collect()
    }

    fn found(games: &[Game], typed: &str, filters: &Filters, sort: (Sort, Way)) -> Vec<String> {
        let index = Index::of(games, 1_000_000_000);
        let search = Search::new(typed);
        find(games.iter(), &index, search.as_ref(), filters, sort)
            .into_iter()
            .map(|g| g.name.clone())
            .collect()
    }

    fn typed(names: &[&str], typed: &str) -> Vec<String> {
        found(
            &named(names),
            typed,
            &Filters::default(),
            (Sort::Name, Way::Up),
        )
    }

    #[test]
    fn names_are_found_as_people_type_them() {
        let all = [
            "Pokémon Uranium",
            "Batman™: Arkham City",
            "Grand Theft Auto V Enhanced",
            "Grand Theft Auto: San Andreas",
            "DARK SOULS™ III",
            "Assassin's Creed® Odyssey",
            "S.T.A.L.K.E.R.: Shadow of Chernobyl",
            "Half-Life 2",
            "Ratchet & Clank",
            "Red Island",
        ];
        let one = |t: &str| {
            let mut f = typed(&all, t);
            assert_eq!(f.len(), 1, "{t}: {f:?}");
            f.remove(0)
        };
        assert_eq!(one("pokemon"), all[0]);
        assert_eq!(one("batman arkham"), all[1]);
        assert_eq!(one("  Arkham   BATMAN "), all[1]);
        assert_eq!(one("gta 5"), all[2]);
        assert_eq!(one("gtav"), all[2]);
        assert_eq!(one("gta san"), all[3]);
        assert_eq!(typed(&all, "gta").len(), 2);
        assert_eq!(one("dark souls 3"), all[4]);
        assert_eq!(one("dark souls iii"), all[4]);
        assert_eq!(one("assassins creed"), all[5]);
        assert_eq!(one("assassin's"), all[5]);
        assert_eq!(one("stalker"), all[6]);
        assert_eq!(one("stalker chernobyl"), all[6]);
        assert_eq!(one("halflife"), all[7]);
        assert_eq!(one("ratchet and clank"), all[8]);
        assert_eq!(one("ratchet clank"), all[8]);
        // letters that only meet across two words are no answer
        assert!(typed(&all, "dis").is_empty());
        let souls = ["Murdered: Soul Suspect", "Titan Souls"];
        assert_eq!(typed(&souls, "souls"), ["Titan Souls"]);
        // two letters are initials only when they're all of them
        assert!(typed(&["Sea of Thieves"], "so").is_empty());
        assert_eq!(
            typed(&["Dark Souls", "Sea of Thieves"], "ds"),
            ["Dark Souls"]
        );
        // only signs: nothing is looked for
        assert_eq!(typed(&all, " ? ").len(), all.len());
    }

    #[test]
    fn the_best_answers_come_first() {
        let all = [
            "A Minecraft Tale",
            "Minecraft Dungeons",
            "Minecraft",
            "StarCraft II",
            "The Craft",
            "Warcraft",
            "Craftopia",
        ];
        assert_eq!(
            typed(&all, "minecraft"),
            ["Minecraft", "Minecraft Dungeons", "A Minecraft Tale"]
        );
        assert_eq!(
            typed(&all, "craft"),
            [
                "The Craft",
                "Craftopia",
                "Minecraft",
                "Minecraft Dungeons",
                "A Minecraft Tale",
                "StarCraft II",
                "Warcraft"
            ]
        );
    }

    #[test]
    fn names_sort_as_people_read_them() {
        let sorted = |way| {
            let all = [
                "Portal 10",
                "zombies",
                "The Witcher 3",
                "Portal 2",
                "Élan",
                "A Way Out",
                "Final Fantasy X",
                "Portal",
                "Final Fantasy IX",
                "Thief",
                "Eden",
                "112 Operator",
                "7 Days to Die",
            ];
            found(&named(&all), "", &Filters::default(), (Sort::Name, way))
        };
        let up = [
            "7 Days to Die",
            "112 Operator",
            "Eden",
            "Élan",
            "Final Fantasy IX",
            "Final Fantasy X",
            "Portal",
            "Portal 2",
            "Portal 10",
            "Thief",
            "A Way Out",
            "The Witcher 3",
            "zombies",
        ];
        assert_eq!(sorted(Way::Up), up);
        let mut down = up;
        down.reverse();
        assert_eq!(sorted(Way::Down), down);
    }

    #[test]
    fn what_a_game_lacks_comes_last_either_way() {
        let games = [
            game(
                1,
                "B",
                json!({ "rating": 40, "size_bytes": 5, "added": 10 }),
            ),
            game(2, "None", json!({ "last_played": 0 })),
            game(
                3,
                "A",
                json!({ "rating": 90, "size_bytes": 7, "added": 30,
                "last_played": 100, "playtime_minutes": 12 }),
            ),
        ];
        let sorted = |s, w| found(&games, "", &Filters::default(), (s, w));
        for sort in [Sort::Rating, Sort::Size, Sort::Added] {
            assert_eq!(sorted(sort, Way::Down), ["A", "B", "None"], "{sort:?}");
            assert_eq!(sorted(sort, Way::Up), ["B", "A", "None"], "{sort:?}");
        }
        // the ones that lack it go by name
        for sort in [Sort::LastPlayed, Sort::Playtime] {
            assert_eq!(sorted(sort, Way::Down), ["A", "B", "None"], "{sort:?}");
            assert_eq!(sorted(sort, Way::Up), ["A", "B", "None"], "{sort:?}");
        }
    }

    #[test]
    fn filters_of_a_kind_add_up_and_kinds_narrow() {
        let games = [
            game(
                1,
                "One",
                json!({ "stores": ["steam"], "installed": true, "rating": 85, "linux": true }),
            ),
            game(
                2,
                "Two",
                json!({ "stores": ["epic", "gog"], "installed": true, "favorite": true,
                "in_collections": ["Cosy"] }),
            ),
            game(
                3,
                "Three",
                json!({ "stores": ["gog"], "status": "playing", "rating": 60,
                "playtime_minutes": 5, "update": "2" }),
            ),
        ];
        let shown = |f: &[Filter]| {
            let mut filters = Filters::default();
            f.iter().cloned().for_each(|f| filters.toggle(f));
            found(&games, "", &filters, (Sort::Name, Way::Up))
        };
        let store = |s: &str| Filter::Store(s.into());
        assert_eq!(shown(&[]), ["One", "Three", "Two"]);
        assert_eq!(shown(&[store("steam"), store("epic")]), ["One", "Two"]);
        assert_eq!(shown(&[store("gog"), Filter::Installed]), ["Two"]);
        assert_eq!(shown(&[Filter::Installed, Filter::NotInstalled]).len(), 3);
        assert_eq!(shown(&[Filter::Rated(80)]), ["One"]);
        assert_eq!(
            shown(&[Filter::Rated(80), Filter::NotRated]),
            ["One", "Two"]
        );
        assert_eq!(shown(&[Filter::Status("playing".into())]), ["Three"]);
        // no status yet is "Not played"
        assert_eq!(
            shown(&[Filter::Status("not-played".into())]),
            ["One", "Two"]
        );
        assert_eq!(shown(&[Filter::Collection("Cosy".into())]), ["Two"]);
        assert_eq!(shown(&[Filter::Favourite, Filter::Update]), [""; 0]);
        assert_eq!(shown(&[Filter::NeverPlayed]), ["One", "Two"]);
        assert_eq!(shown(&[Filter::Linux]), ["One"]);
        assert_eq!(shown(&[Filter::Linux, store("gog")]), [""; 0]);
        // chosen again: taken away
        assert_eq!(shown(&[store("gog"), store("gog")]).len(), 3);
    }

    #[test]
    fn games_that_came_by_the_hundred_arent_new() {
        let now = 2_000_000_000;
        let mut games = vec![
            game(1, "Bought today", json!({ "added": now - 60 })),
            game(
                2,
                "Bought and played",
                json!({ "added": now - 60, "playtime_minutes": 3 }),
            ),
            game(
                3,
                "Bought last month",
                json!({ "added": now - 30 * 86_400 }),
            ),
        ];
        // a store signed in to yesterday
        for n in 0..50 {
            games.push(game(100 + n, "Many", json!({ "added": now - 86_400 + n })));
        }
        let index = Index::of(&games, now);
        let new: Vec<i64> = games
            .iter()
            .filter(|g| index.is_new(g))
            .map(|g| g.id)
            .collect();
        assert_eq!(new, [1]);
    }

    /// It runs while the column is drawn: thousands of games must take no time to speak of.
    #[test]
    fn thousands_of_games_are_found_at_once() {
        let words = [
            "Dark", "Souls", "Half", "Life", "City", "Quest", "The", "War",
        ];
        let games: Vec<Game> = (0..5000usize)
            .map(|n| {
                let name = format!(
                    "{} {} {}: {} {n}",
                    words[n % 8],
                    words[n / 8 % 8],
                    words[n / 64 % 8],
                    words[n / 512 % 8]
                );
                game(n as i64, &name, json!({ "added": n }))
            })
            .collect();
        let index = Index::of(&games, 0);
        let filters = Filters::default();
        for typed in ["", "s", "souls 12", "gta"] {
            let search = Search::new(typed);
            let mut best = std::time::Duration::MAX;
            for _ in 0..5 {
                let began = std::time::Instant::now();
                let by = (Sort::Name, Way::Up);
                let n = find(games.iter(), &index, search.as_ref(), &filters, by).len();
                best = best.min(began.elapsed());
                std::hint::black_box(n);
            }
            eprintln!("{typed:?}: {best:?}");
            // (a tenth of this built for release)
            assert!(best.as_millis() < 100, "{typed:?} took {best:?}");
        }
    }
}
