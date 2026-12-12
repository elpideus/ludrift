//! Modules: each feature of Ludrift is one.
//!
//! A module is a type implementing [`Module`], usually in its own crate. When the engine is built,
//! it calls [`Module::register`], and the module adds its actions and event listeners through the
//! [`Registrar`]. The list of modules Ludrift uses lives in one place: the `ludrift-modules` crate.

use crate::action::Action;
use crate::event::{Event, Events};
use crate::store::Store;
use serde::Serialize;
use std::sync::Arc;

/// What a module is.
#[derive(Clone, Debug, Serialize)]
pub struct ModuleInfo {
    /// Short and lowercase: `settings`, `steam`, `downloads`. Its actions usually start with it.
    pub id: &'static str,
    /// Shown to people: "Game settings".
    pub name: &'static str,
    /// One plain sentence.
    pub summary: &'static str,
}

/// A feature of Ludrift.
pub trait Module: Send + Sync {
    fn info(&self) -> ModuleInfo;
    /// Adds the module's actions and listeners. Called once, when the engine is built.
    fn register(&self, r: &mut Registrar);
}

pub(crate) type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

/// What a module uses to plug itself in.
pub struct Registrar {
    pub(crate) module: &'static str,
    pub(crate) actions: Vec<Box<dyn Action>>,
    pub(crate) listeners: Vec<(String, Listener)>,
    pub(crate) stores: Vec<Arc<dyn Store>>,
    pub(crate) events: Events,
}

impl Registrar {
    pub(crate) fn new(module: &'static str, events: Events) -> Registrar {
        Registrar {
            module,
            actions: Vec::new(),
            listeners: Vec::new(),
            stores: Vec::new(),
            events,
        }
    }

    /// Adds an action. Its name must be unique across all modules; the engine refuses to build
    /// otherwise.
    pub fn action(&mut self, action: Box<dyn Action>) -> &mut Self {
        self.actions.push(action);
        self
    }

    /// Listens to a topic (`game.started`), or to a whole group when it ends with a dot (`game.`).
    pub fn on(
        &mut self,
        topic: &str,
        listener: impl Fn(&Event) + Send + Sync + 'static,
    ) -> &mut Self {
        self.listeners.push((topic.to_string(), Arc::new(listener)));
        self
    }

    /// Adds a store (Steam, Epic…). The library module reads every registered store.
    pub fn store(&mut self, store: impl Store + 'static) -> &mut Self {
        self.stores.push(Arc::new(store));
        self
    }

    /// Sends events from outside an action (a store's install, a background thread): kept by the
    /// module, it works once the engine is built.
    pub fn events(&self) -> Events {
        self.events.clone()
    }

    /// The id of the module being registered.
    pub fn module(&self) -> &'static str {
        self.module
    }
}
