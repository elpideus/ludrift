//! The trait every store module implements (Steam, Epic, GOG, Twintail…).
//!
//! First draft, to be shaped by milestone 1 (Steam) and 2 (Epic, GOG). Stores will register
//! themselves through the [`crate::Registrar`] once the library module exists.

use crate::game::Game;

/// A store: where games come from.
pub trait Store: Send + Sync {
    /// Lowercase id, also used in [`crate::game::StoreGameId::store`].
    fn id(&self) -> &'static str;
    /// Shown to people: "Steam".
    fn name(&self) -> &'static str;
    /// The games owned (and installed) in this store.
    fn library(&self) -> Result<Vec<Game>, String>;
}
