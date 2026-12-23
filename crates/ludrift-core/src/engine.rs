//! The engine: holds every module's actions and listeners, and is the one door every front end
//! goes through ([`Engine::call`]). It also applies the rules for AI assistants.

use crate::action::{self, Action, ActionError, ActionInfo, Caller, Context, NoInput, Safety};
use crate::event::{Event, Events};
use crate::module::{Module, ModuleInfo, Registrar};
use crate::store::Store;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// What AI assistants may do. A user setting; the default is [`AiAccess::Ask`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AiAccess {
    /// No AI access at all: the MCP server offers nothing.
    Off,
    /// AI may look, never change.
    ReadOnly,
    /// AI may look; every change needs the user's approval.
    #[default]
    Ask,
    /// AI may look and change without asking (for the current session only).
    Allow,
}

/// A change an AI assistant wants to make, shown to the user for approval.
#[derive(Clone, Debug, Serialize)]
pub struct ApprovalRequest {
    pub action: ActionInfo,
    pub input: Value,
}

/// Asks the user to approve a change from an AI. Front ends provide it: the window shows a dialog,
/// the terminal asks a question. Without one, AI changes are refused.
pub trait Approver: Send + Sync {
    /// Blocks until the user answers. `true`: go ahead.
    fn approve(&self, request: &ApprovalRequest) -> bool;
}

/// Why the engine couldn't be built: a mistake in a module, found at startup.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error(
        "module “{module}”: “{name}” isn't a valid action name (use group.verb: lowercase letters, digits and -)"
    )]
    BadName { module: String, name: String },
    #[error("action “{name}” is registered by both “{first}” and “{second}”")]
    Duplicate {
        name: String,
        first: String,
        second: String,
    },
    #[error("two modules have the id “{0}”")]
    DuplicateModule(String),
    #[error("two stores have the id “{0}”")]
    DuplicateStore(String),
}

struct Registered {
    info: ActionInfo,
    action: Box<dyn Action>,
}

/// Ludrift's engine. Built once with [`Engine::builder`], then shared (it's `Send + Sync`).
pub struct Engine {
    modules: Vec<ModuleInfo>,
    actions: BTreeMap<String, Registered>,
    events: Events,
    stores: Vec<Arc<dyn Store>>,
    ai_access: RwLock<AiAccess>,
    approver: RwLock<Option<Arc<dyn Approver>>>,
}

/// Collects the modules, then builds the [`Engine`].
#[derive(Default)]
pub struct EngineBuilder {
    modules: Vec<Box<dyn Module>>,
}

impl EngineBuilder {
    /// Adds a module.
    pub fn module(mut self, module: impl Module + 'static) -> Self {
        self.modules.push(Box::new(module));
        self
    }

    /// Adds a module that is already boxed (for lists of modules).
    pub fn boxed(mut self, module: Box<dyn Module>) -> Self {
        self.modules.push(module);
        self
    }

    /// Registers every module (the engine's own `actions` module first) and checks their actions.
    pub fn build(self) -> Result<Engine, BuildError> {
        let mut engine = Engine {
            modules: Vec::new(),
            actions: BTreeMap::new(),
            events: Events::default(),
            stores: Vec::new(),
            ai_access: RwLock::new(AiAccess::default()),
            approver: RwLock::new(None),
        };
        let builtin: Box<dyn Module> = Box::new(EngineModule);
        for module in std::iter::once(builtin).chain(self.modules) {
            let info = module.info();
            if engine.modules.iter().any(|m| m.id == info.id) {
                return Err(BuildError::DuplicateModule(info.id.to_string()));
            }
            let mut r = Registrar::new(info.id, engine.events.clone());
            module.register(&mut r);
            for action in r.actions {
                let mut ai = action.info();
                ai.module = info.id.to_string();
                if !action::valid_name(&ai.name) {
                    return Err(BuildError::BadName {
                        module: info.id.into(),
                        name: ai.name,
                    });
                }
                if let Some(old) = engine.actions.get(&ai.name) {
                    return Err(BuildError::Duplicate {
                        name: ai.name.clone(),
                        first: old.info.module.clone(),
                        second: info.id.into(),
                    });
                }
                engine
                    .actions
                    .insert(ai.name.clone(), Registered { info: ai, action });
            }
            for (topic, listener) in r.listeners {
                engine.events.add(&topic, listener);
            }
            for store in r.stores {
                if engine.stores.iter().any(|s| s.id() == store.id()) {
                    return Err(BuildError::DuplicateStore(store.id().to_string()));
                }
                engine.stores.push(store);
            }
            engine.modules.push(info);
        }
        Ok(engine)
    }
}

impl Engine {
    pub fn builder() -> EngineBuilder {
        EngineBuilder::default()
    }

    /// The modules, in the order they were added.
    pub fn modules(&self) -> &[ModuleInfo] {
        &self.modules
    }

    /// Every action, sorted by name.
    pub fn actions(&self) -> impl Iterator<Item = &ActionInfo> {
        self.actions.values().map(|r| &r.info)
    }

    /// Every registered store, in the order their modules were added.
    pub fn stores(&self) -> &[Arc<dyn Store>] {
        &self.stores
    }

    /// The store with this id.
    pub fn store(&self, id: &str) -> Option<&Arc<dyn Store>> {
        self.stores.iter().find(|s| s.id() == id)
    }

    pub fn action(&self, name: &str) -> Option<&ActionInfo> {
        self.actions.get(name).map(|r| &r.info)
    }

    pub fn ai_access(&self) -> AiAccess {
        *self.ai_access.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_ai_access(&self, access: AiAccess) {
        *self.ai_access.write().unwrap_or_else(|e| e.into_inner()) = access;
    }

    /// Sets who asks the user about AI changes (the window or the terminal).
    pub fn set_approver(&self, approver: Option<Arc<dyn Approver>>) {
        *self.approver.write().unwrap_or_else(|e| e.into_inner()) = approver;
    }

    /// Whether someone (the window) can approve AI changes right now.
    pub fn has_approver(&self) -> bool {
        self.approver
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Whether an AI assistant is offered this action at all, with the current AI access.
    pub fn offered_to_ai(&self, info: &ActionInfo) -> bool {
        !matches!(
            (self.ai_access(), info.safety),
            (_, Safety::NeverForAi) | (AiAccess::Off, _) | (AiAccess::ReadOnly, Safety::Changes)
        )
    }

    /// Runs an action. Every front end goes through here.
    ///
    /// `input` must be a JSON object (`null` counts as `{}`). For an AI caller, the AI rules apply
    /// first: see [`AiAccess`] and [`Safety`].
    pub fn call(&self, caller: Caller, name: &str, input: Value) -> Result<Value, ActionError> {
        let registered = self
            .actions
            .get(name)
            .ok_or_else(|| ActionError::NotFound(name.to_string()))?;
        let input = match input {
            Value::Null => Value::Object(Default::default()),
            Value::Object(_) => input,
            other => {
                return Err(ActionError::BadInput(format!(
                    "expected an object, got {other}"
                )));
            }
        };
        if caller == Caller::Ai {
            self.check_ai(&registered.info, &input)?;
        }
        let cx = Context {
            caller,
            engine: self,
        };
        registered.action.run(&cx, input)
    }

    fn check_ai(&self, info: &ActionInfo, input: &Value) -> Result<(), ActionError> {
        if !self.offered_to_ai(info) {
            return Err(ActionError::Denied(format!(
                "AI assistants can't use “{}” (AI access: {:?})",
                info.name,
                self.ai_access()
            )));
        }
        if info.safety == Safety::Changes && self.ai_access() == AiAccess::Ask {
            let approver = self
                .approver
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let request = ApprovalRequest {
                action: info.clone(),
                input: input.clone(),
            };
            let Some(approver) = approver else {
                return Err(ActionError::Denied(format!(
                    "“{}” needs approval. Open the Ludrift window to approve AI changes.",
                    info.name
                )));
            };
            if !approver.approve(&request) {
                return Err(ActionError::Denied(format!(
                    "“{}” rejected by the user.",
                    info.name
                )));
            }
        }
        Ok(())
    }

    /// Sends an event to every module (and front end) listening to its topic.
    pub fn emit(&self, event: &Event) {
        self.events.emit(event);
    }

    /// Listens to a topic while the engine runs (front ends: the window, the socket). A topic
    /// ending with a dot hears its whole group (`library.`); `""` hears everything.
    pub fn subscribe(&self, topic: &str, listener: impl Fn(&Event) + Send + Sync + 'static) {
        self.events.add(topic, std::sync::Arc::new(listener));
    }

    /// Whether someone listens to exactly this topic.
    pub fn heard(&self, topic: &str) -> bool {
        self.events.heard(topic)
    }
}

/// The engine's own module: describes Ludrift itself, so every front end (and AI) can discover it.
struct EngineModule;

/// Takes a main folder from the setup: a full path (/… or ~/…); empty keeps the current one.
fn set_folder(prefs: &mut crate::prefs::Prefs, folder: Option<String>) -> Result<(), ActionError> {
    if let Some(f) = folder
        .map(|f| f.trim().to_string())
        .filter(|f| !f.is_empty())
    {
        if !(f.starts_with('/') || f.starts_with("~/")) {
            return Err(ActionError::BadInput(format!(
                "“{f}”: give a full path (/… or ~/…)"
            )));
        }
        prefs.folder = Some(f);
    }
    Ok(())
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Finish {
    /// The main Ludrift folder (launchers, games, prefixes, runtimes, clips): /… or ~/…
    folder: Option<String>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Emit {
    /// What happened, as `group.what`: `library.changed`, `game.stopped`.
    topic: String,
    /// Details, as the event's topic defines them.
    #[serde(default)]
    data: Value,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAccess {
    /// off: nothing; read_only: look, never change; ask: changes need your approval; allow: look
    /// and change without asking, until Ludrift closes.
    access: AiAccess,
}

#[derive(Serialize)]
struct ActionSummary {
    name: String,
    summary: String,
    safety: Safety,
    module: String,
}

impl Module for EngineModule {
    fn info(&self) -> ModuleInfo {
        ModuleInfo {
            id: "engine",
            name: "Engine",
            summary: "Describes Ludrift itself: its modules and actions.",
        }
    }

    fn register(&self, r: &mut Registrar) {
        r.action(action::action(
            "actions.list",
            "Lists every action Ludrift has, with what it does and how safe it is.",
            Safety::Reads,
            |cx, _: NoInput| {
                Ok(cx
                    .engine()
                    .actions()
                    .map(|a| ActionSummary {
                        name: a.name.clone(),
                        summary: a.summary.clone(),
                        safety: a.safety,
                        module: a.module.clone(),
                    })
                    .collect::<Vec<_>>())
            },
        ));
        r.action(action::action(
            "notification.show",
            "Shows one of Ludrift's notifications (its toast in the screen's corner, and the Alerts panel), as Steam's notifications are shown; clicking it opens Ludrift, at the game's page when `game` (steam:268910) is given.",
            // Ludrift's own voice to the user: an assistant could make it say anything
            Safety::NeverForAi,
            |cx, n: crate::event::Notification| {
                if n.title.trim().is_empty() {
                    return Err(ActionError::failed("A notification needs a title."));
                }
                cx.emit(n.event());
                Ok(serde_json::json!({ "shown": true }))
            },
        ));
        r.action(action::action(
            "modules.list",
            "Lists the modules (features) built into this Ludrift.",
            Safety::Reads,
            |cx, _: NoInput| Ok(cx.engine().modules().to_vec()),
        ));
        r.action(action::action(
            "ai.access",
            "Shows what AI assistants may do: off, read_only, ask (changes need approval) or allow.",
            Safety::Reads,
            |cx, _: NoInput| {
                let engine = cx.engine();
                let offered = engine.actions().filter(|a| engine.offered_to_ai(a)).count();
                Ok(serde_json::json!({
                    "access": engine.ai_access(),
                    "offered_actions": offered,
                    "approver": engine.has_approver(),
                }))
            },
        ));
        r.action(action::action(
            "ai.set-access",
            "Sets what AI assistants may do. off, read_only and ask are saved; allow lasts until Ludrift closes.",
            Safety::NeverForAi,
            |cx, input: SetAccess| {
                cx.engine().set_ai_access(input.access);
                let mut prefs = crate::prefs::Prefs::load();
                if input.access != AiAccess::Allow {
                    prefs.ai_access = input.access;
                    prefs
                        .save()
                        .map_err(|e| ActionError::Failed(format!("preferences not saved: {e}")))?;
                }
                Ok(serde_json::json!({ "access": input.access }))
            },
        ));
        r.action(action::action(
            "setup.status",
            "Shows whether the first-start setup is done, and the main Ludrift folder.",
            Safety::Reads,
            |_, _: NoInput| {
                let prefs = crate::prefs::Prefs::load();
                Ok(serde_json::json!({
                    "done": prefs.setup_done,
                    "folder": prefs.folder().display().to_string(),
                }))
            },
        ));
        r.action(action::action(
            "setup.finish",
            "Finishes the first-start setup, optionally with another main Ludrift folder.",
            Safety::Changes,
            |_, input: Finish| {
                let mut prefs = crate::prefs::Prefs::load();
                set_folder(&mut prefs, input.folder)?;
                prefs.setup_done = true;
                prefs
                    .save()
                    .map_err(|e| ActionError::Failed(format!("preferences not saved: {e}")))?;
                Ok(serde_json::json!({ "folder": prefs.folder().display().to_string() }))
            },
        ));
        r.action(action::action(
            "setup.folder",
            "Sets the main Ludrift folder (launchers, games, prefixes, runtimes, clips) before anything is installed in it.",
            Safety::Changes,
            |_, input: Finish| {
                let mut prefs = crate::prefs::Prefs::load();
                set_folder(&mut prefs, input.folder)?;
                prefs
                    .save()
                    .map_err(|e| ActionError::Failed(format!("preferences not saved: {e}")))?;
                Ok(serde_json::json!({ "folder": prefs.folder().display().to_string() }))
            },
        ));
        r.action(action::action(
            "events.emit",
            "Announces an event to everything listening. Other Ludrift processes use it to tell the window what changed.",
            Safety::NeverForAi,
            |cx, input: Emit| {
                cx.emit(Event::new(input.topic, input.data));
                Ok(Value::Null)
            },
        ));
        r.action(action::action(
            "ludrift.version",
            "Shows Ludrift's version.",
            Safety::Reads,
            |_, _: NoInput| Ok(env!("CARGO_PKG_VERSION")),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action;
    use crate::event::Notification;
    use schemars::JsonSchema;
    use serde::Deserialize;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Demo;

    #[derive(Deserialize, JsonSchema)]
    struct Name {
        name: String,
    }

    impl Module for Demo {
        fn info(&self) -> ModuleInfo {
            ModuleInfo {
                id: "demo",
                name: "Demo",
                summary: "For tests.",
            }
        }
        fn register(&self, r: &mut Registrar) {
            r.action(action::action(
                "demo.greet",
                "Greets.",
                Safety::Reads,
                |_, i: Name| Ok(format!("hello {}", i.name)),
            ));
            r.action(action::action(
                "demo.change",
                "Changes.",
                Safety::Changes,
                |_, _: NoInput| Ok(true),
            ));
            r.action(action::action(
                "demo.secret",
                "Secret.",
                Safety::NeverForAi,
                |_, _: NoInput| Ok(true),
            ));
        }
    }

    fn engine() -> Engine {
        Engine::builder().module(Demo).build().unwrap()
    }

    #[test]
    fn calls_with_typed_input() {
        let e = engine();
        let out = e
            .call(
                Caller::Terminal,
                "demo.greet",
                serde_json::json!({"name": "Ludrift"}),
            )
            .unwrap();
        assert_eq!(out, "hello Ludrift");
        assert!(matches!(
            e.call(Caller::Terminal, "demo.greet", Value::Null),
            Err(ActionError::BadInput(_))
        ));
        assert!(matches!(
            e.call(Caller::Terminal, "demo.nope", Value::Null),
            Err(ActionError::NotFound(_))
        ));
    }

    #[test]
    fn built_in_actions_describe_the_engine() {
        let e = engine();
        let list = e
            .call(Caller::Terminal, "actions.list", Value::Null)
            .unwrap();
        assert!(
            list.as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == "demo.greet")
        );
        assert_eq!(e.action("demo.greet").unwrap().module, "demo");
    }

    #[test]
    fn ai_rules() {
        struct Count(AtomicUsize, bool);
        impl Approver for Count {
            fn approve(&self, _: &ApprovalRequest) -> bool {
                self.0.fetch_add(1, Ordering::SeqCst);
                self.1
            }
        }
        let e = engine();
        let input = || serde_json::json!({});
        // reads are fine, changes need an approver, secrets are never offered
        assert!(e.call(Caller::Ai, "actions.list", input()).is_ok());
        assert!(e.call(Caller::Ai, "demo.change", input()).is_err());
        assert!(e.call(Caller::Ai, "demo.secret", input()).is_err());
        assert!(e.call(Caller::Terminal, "demo.secret", input()).is_ok());

        let yes = Arc::new(Count(AtomicUsize::new(0), true));
        e.set_approver(Some(yes.clone()));
        assert!(e.call(Caller::Ai, "demo.change", input()).is_ok());
        assert_eq!(yes.0.load(Ordering::SeqCst), 1);

        e.set_ai_access(AiAccess::ReadOnly);
        assert!(e.call(Caller::Ai, "demo.change", input()).is_err());
        e.set_ai_access(AiAccess::Off);
        assert!(e.call(Caller::Ai, "actions.list", input()).is_err());
        e.set_ai_access(AiAccess::Allow);
        assert!(e.call(Caller::Ai, "demo.change", input()).is_ok());
        assert_eq!(yes.0.load(Ordering::SeqCst), 1, "Allow doesn't ask");
    }

    #[test]
    fn refuses_bad_and_duplicate_names() {
        struct Bad;
        impl Module for Bad {
            fn info(&self) -> ModuleInfo {
                ModuleInfo {
                    id: "bad",
                    name: "Bad",
                    summary: "",
                }
            }
            fn register(&self, r: &mut Registrar) {
                r.action(action::action(
                    "Bad_name",
                    "",
                    Safety::Reads,
                    |_, _: NoInput| Ok(()),
                ));
            }
        }
        assert!(matches!(
            Engine::builder().module(Bad).build(),
            Err(BuildError::BadName { .. })
        ));
        assert!(matches!(
            Engine::builder().module(Demo).module(Demo).build(),
            Err(BuildError::DuplicateModule(_))
        ));
    }

    #[test]
    fn events_reach_listeners() {
        struct Listens(Arc<AtomicUsize>);
        impl Module for Listens {
            fn info(&self) -> ModuleInfo {
                ModuleInfo {
                    id: "listens",
                    name: "",
                    summary: "",
                }
            }
            fn register(&self, r: &mut Registrar) {
                let n = self.0.clone();
                r.on("game.", move |_| {
                    n.fetch_add(1, Ordering::SeqCst);
                });
            }
        }
        let n = Arc::new(AtomicUsize::new(0));
        let e = Engine::builder()
            .module(Listens(n.clone()))
            .build()
            .unwrap();
        e.emit(&Event::new("game.started", Value::Null));
        e.emit(&Event::new("download.done", Value::Null));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_module_sends_events_outside_its_actions() {
        struct Sends(std::sync::Mutex<Option<Events>>);
        impl Module for Sends {
            fn info(&self) -> ModuleInfo {
                ModuleInfo {
                    id: "sends",
                    name: "",
                    summary: "",
                }
            }
            fn register(&self, r: &mut Registrar) {
                *self.0.lock().unwrap() = Some(r.events());
            }
        }
        let sends = Arc::new(Sends(std::sync::Mutex::new(None)));
        struct Shared(Arc<Sends>);
        impl Module for Shared {
            fn info(&self) -> ModuleInfo {
                self.0.info()
            }
            fn register(&self, r: &mut Registrar) {
                self.0.register(r)
            }
        }
        let e = Engine::builder()
            .module(Shared(sends.clone()))
            .build()
            .unwrap();
        let heard = Arc::new(AtomicUsize::new(0));
        let h = heard.clone();
        e.subscribe(Notification::TOPIC, move |ev| {
            assert_eq!(ev.data["title"], "Achievement: Won a race");
            h.fetch_add(1, Ordering::SeqCst);
        });
        let events = sends.0.lock().unwrap().clone().unwrap();
        events.emit(
            &Notification {
                title: "Achievement: Won a race".into(),
                ..Default::default()
            }
            .event(),
        );
        assert_eq!(heard.load(Ordering::SeqCst), 1);
    }
}
