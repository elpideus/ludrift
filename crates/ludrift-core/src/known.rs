//! Which game an action is about (`game.copies`), and what's found about one that no store of the
//! user's has a page of: one of their own, one straight from its maker or Epic's (`lookup.find`).

use crate::store::GameDetails;
use serde::{Deserialize, Serialize};

/// The game an action is about: one in the library, or one it doesn't have, named by a store's id
/// (`steam:46500`, a game in the Store).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Subject {
    /// Its library id, when it's in the library.
    pub id: Option<i64>,
    pub name: String,
    /// The store you picked for it, when you did.
    pub preferred_store: Option<String>,
    /// Its copies: (store, the store's id).
    pub copies: Vec<(String, String)>,
    /// What it's called where it was looked up, when no store it's from has a page of it
    /// ("SilverPalace" is "Silver Palace").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known_as: Option<String>,
    /// The Steam game it was found to be. Not a copy: the account may not have it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_steam: Option<String>,
}

impl Subject {
    /// The name to look for it by elsewhere.
    pub fn title(&self) -> &str {
        self.known_as.as_deref().unwrap_or(&self.name)
    }

    /// Its Steam app id: its Steam copy's, else the Steam game it was found to be.
    pub fn steam_id(&self) -> Option<&str> {
        self.copies
            .iter()
            .find(|(store, _)| store == "steam")
            .map(|(_, id)| id.as_str())
            .or(self.on_steam.as_deref())
    }
}

/// A game's page on a site.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SitePage {
    /// The site: "App Store", "PCGamingWiki".
    pub name: String,
    pub url: String,
}

/// A game found by its name (`lookup.find`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Known {
    /// What it's called there.
    pub title: String,
    /// Its Steam app id, when Steam has it: Steam's page tells the rest, and `details` is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_steam: Option<String>,
    /// What the other sites tell, for one Steam doesn't have.
    pub details: GameDetails,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steam_copy_comes_before_the_game_it_was_found_to_be() {
        let mut s = Subject {
            name: "SilverPalace".into(),
            copies: vec![("custom".into(), "custom-1".into())],
            ..Default::default()
        };
        assert_eq!((s.title(), s.steam_id()), ("SilverPalace", None));
        s.known_as = Some("Silver Palace".into());
        s.on_steam = Some("7".into());
        assert_eq!((s.title(), s.steam_id()), ("Silver Palace", Some("7")));
        s.copies.push(("steam".into(), "8".into()));
        assert_eq!(s.steam_id(), Some("8"));
    }
}
