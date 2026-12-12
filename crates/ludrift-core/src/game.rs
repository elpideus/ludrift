//! The game model shared by every module. First draft: it grows with milestone 1 (the library).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A game's identity in one store: which store, and that store's own id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StoreGameId {
    /// The store module's id: `steam`, `epic`, `gog`, `twintail`, `custom`.
    pub store: String,
    /// The id the store uses (Steam app id, Epic app name, GOG product id…).
    pub id: String,
}

/// A game in the library. A game owned on several stores is one `Game` with several ids.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub name: String,
    pub ids: Vec<StoreGameId>,
    /// Where it's installed, when it is.
    pub install_dir: Option<PathBuf>,
}
