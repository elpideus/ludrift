//! Modules: each feature of Ludrift is one.
//!
//! A module is a type implementing [`Module`], usually in its own crate. When the engine is built,
//! it calls [`Module::register`], and the module adds its actions and event listeners through the
//! [`Registrar`]. The list of modules Ludrift uses lives in one place: the `ludrift-modules` crate.

use crate::action::Action;
use crate::event::Event;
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
}

impl Registrar {
    pub(crate) fn new(module: &'static str) -> Registrar {
        Registrar {
            module,
            actions: Vec::new(),
            listeners: Vec::new(),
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

    /// The id of the module being registered.
    pub fn module(&self) -> &'static str {
        self.module
    }
}
