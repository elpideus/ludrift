//! Ludrift's engine: the part every feature plugs into, with no user interface in it.
//!
//! Three ideas keep Ludrift easy to change:
//!
//! - **A feature is a module** ([`Module`]). Each module is its own crate. When the engine is built,
//!   the module registers what it brings: its actions, and the events it listens to.
//! - **Everything a user can do is an action** ([`action`]): a name like `settings.games`, a
//!   one-line summary, typed input with a JSON Schema, and a [`Safety`] level.
//! - **Front ends only call actions.** The window, the Ctrl+K palette, the `ludrift` terminal program
//!   and the MCP server for AI assistants all go through [`Engine::call`]. A new action shows up in
//!   all of them without touching any of them.
//!
//! Modules never use each other directly: they call each other's actions through
//! [`Context::call`], and react to each other through [`Event`]s. So a module can be replaced or
//! removed without touching the others.
//!
//! See `docs/architecture.md` for how to add, change or remove a module.

pub mod action;
pub mod beside;
pub mod buying;
pub mod codes;
pub mod dirs;
pub mod engine;
pub mod event;
pub mod files;
pub mod known;
pub mod line;
pub mod local;
pub mod module;
pub mod playing;
pub mod prefs;
pub mod protondb;
pub mod rich;
pub mod runner;
pub mod store;
pub mod text;
pub mod trade;
pub mod versions;
pub mod waiting;

pub use action::{Action, ActionError, ActionInfo, Caller, Context, NoInput, Safety, action};
pub use buying::{
    Critics, PlayerPoint, Players, PriceHistory, PricePoint, Score, TimeToBeat, Video, VideoStream,
};
pub use codes::{Redeemed, Redeems};
pub use engine::{AiAccess, ApprovalRequest, Approver, BuildError, Engine, EngineBuilder};
pub use event::{Event, Events, Notification};
pub use known::{Known, SitePage, Subject};
pub use module::{Module, ModuleInfo, Registrar};
pub use protondb::{ProtonFault, ProtonNote, ProtonReport, ProtonReports, ProtonSummary};
pub use rich::{Block, Span};
pub use runner::LaunchCommand;
pub use store::{
    Art, Direct, Dlc, GameDetails, Leftover, LogoSpot, News, Offer, Prices, Progress, Question,
    Rating, Review, ReviewPage, ReviewQuery, STOPPED, Speeds, Store, StoreGame, StoreWay, Trailer,
    Voice,
};
pub use store::{StoreCategory, StoreHome, StoreItem, StoreSection};
