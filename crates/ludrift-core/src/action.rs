//! Actions: the single list of things a user (or an AI) can do with Ludrift.
//!
//! Every front end works from this list, so an action written once is available everywhere: in the
//! window, in the Ctrl+K palette, as a terminal command (`ludrift settings games`) and as an MCP
//! tool for AI assistants (`settings_games`).
//!
//! Most actions are made with [`action()`], from a plain function and a typed input. The input's JSON
//! Schema is generated from its type, which is how the terminal and MCP know what to ask for.

use crate::engine::Engine;
use crate::event::Event;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::marker::PhantomData;

/// How careful a caller must be with an action. This decides what an AI assistant may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Safety {
    /// Only looks: lists, details, logs. AI assistants may use it whenever AI access is on.
    Reads,
    /// Changes something (settings, installs, launching a game). An AI needs the user's approval.
    Changes,
    /// Never offered to AI assistants at all: logins, tokens, payments, deleting games or prefixes.
    NeverForAi,
}

/// Who is calling an action. Front ends say who they are, so the engine can apply the AI rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The GPUI window, including the Ctrl+K palette.
    Window,
    /// The `ludrift` terminal program, locally or over SSH.
    Terminal,
    /// An AI assistant through the MCP server.
    Ai,
}

/// What an action is, as every front end sees it.
#[derive(Clone, Debug, Serialize)]
pub struct ActionInfo {
    /// `group.verb`, for example `settings.games`. Lowercase letters, digits and `-`, joined by dots.
    /// The terminal shows it as `ludrift settings games`, MCP as `settings_games`.
    pub name: String,
    /// One plain sentence: what it does.
    pub summary: String,
    pub safety: Safety,
    /// JSON Schema of the input (always an object).
    pub input: Value,
    /// The id of the module that registered it. Filled in by the engine.
    pub module: String,
}

/// Why an action didn't run, or failed.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    #[error("no action called “{0}”")]
    NotFound(String),
    #[error("wrong input: {0}")]
    BadInput(String),
    #[error("not allowed: {0}")]
    Denied(String),
    #[error("{0}")]
    Failed(String),
}

impl ActionError {
    /// Shorthand for an action that ran and didn't work.
    pub fn failed(message: impl Into<String>) -> ActionError {
        ActionError::Failed(message.into())
    }
}

/// What an action gets when it runs.
pub struct Context<'a> {
    /// Who called it.
    pub caller: Caller,
    pub(crate) engine: &'a Engine,
}

impl<'a> Context<'a> {
    /// Calls another action, by name. This is how modules use each other without depending on each
    /// other's code. The original caller is kept, so the AI rules still apply.
    pub fn call(&self, name: &str, input: Value) -> Result<Value, ActionError> {
        self.engine.call(self.caller, name, input)
    }

    /// Tells every module listening that something happened.
    pub fn emit(&self, event: Event) {
        self.engine.emit(&event);
    }

    /// The engine itself: for the few built-in actions that describe it (`actions.list`).
    pub fn engine(&self) -> &Engine {
        self.engine
    }
}

/// An action. Usually made with [`action()`]; implement it by hand only for something unusual.
pub trait Action: Send + Sync {
    /// Name, summary, safety and input schema. `module` is filled in by the engine.
    fn info(&self) -> ActionInfo;
    /// Runs the action. `input` has already been checked to be a JSON object.
    fn run(&self, cx: &Context, input: Value) -> Result<Value, ActionError>;
}

/// The input of an action that takes none.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoInput {}

/// Makes an action from a function with a typed input and output.
///
/// ```
/// use ludrift_core::{NoInput, Safety, action};
///
/// let hello = action("demo.hello", "Says hello.", Safety::Reads, |_cx, _: NoInput| {
///     Ok("hello")
/// });
/// assert_eq!(hello.info().name, "demo.hello");
/// ```
pub fn action<I, O, F>(name: &str, summary: &str, safety: Safety, run: F) -> Box<dyn Action>
where
    I: DeserializeOwned + JsonSchema + 'static,
    O: Serialize + 'static,
    F: Fn(&Context, I) -> Result<O, ActionError> + Send + Sync + 'static,
{
    Box::new(FnAction {
        name: name.to_string(),
        summary: summary.to_string(),
        safety,
        run,
        types: PhantomData,
    })
}

struct FnAction<I, O, F> {
    name: String,
    summary: String,
    safety: Safety,
    run: F,
    types: PhantomData<fn(I) -> O>,
}

impl<I, O, F> Action for FnAction<I, O, F>
where
    I: DeserializeOwned + JsonSchema + 'static,
    O: Serialize + 'static,
    F: Fn(&Context, I) -> Result<O, ActionError> + Send + Sync + 'static,
{
    fn info(&self) -> ActionInfo {
        ActionInfo {
            name: self.name.clone(),
            summary: self.summary.clone(),
            safety: self.safety,
            input: input_schema::<I>(),
            module: String::new(),
        }
    }

    fn run(&self, cx: &Context, input: Value) -> Result<Value, ActionError> {
        let input: I =
            serde_json::from_value(input).map_err(|e| ActionError::BadInput(e.to_string()))?;
        let output = (self.run)(cx, input)?;
        serde_json::to_value(output).map_err(|e| ActionError::failed(e.to_string()))
    }
}

/// The JSON Schema of an input type, cleaned up for front ends: always an object, without the
/// `$schema` and `title` keys that MCP clients don't need.
fn input_schema<I: JsonSchema>() -> Value {
    let mut schema = serde_json::to_value(schemars::schema_for!(I)).unwrap_or(Value::Null);
    if let Some(map) = schema.as_object_mut() {
        map.remove("$schema");
        map.remove("title");
        map.entry("type").or_insert_with(|| Value::from("object"));
        map.entry("properties")
            .or_insert_with(|| Value::Object(Default::default()));
        return schema;
    }
    serde_json::json!({ "type": "object", "properties": {} })
}

/// Whether `name` is a valid action name: `group.verb`, lowercase letters, digits and `-`.
/// Underscores are not allowed, because MCP shows the dots as underscores.
pub fn valid_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() >= 2
        && parts.iter().all(|p| {
            p.starts_with(|c: char| c.is_ascii_lowercase())
                && p.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_name("settings.games"));
        assert!(valid_name("game.launch-test"));
        assert!(!valid_name("settings"));
        assert!(!valid_name("Settings.games"));
        assert!(!valid_name("settings.list_games"));
        assert!(!valid_name("settings..games"));
    }

    #[test]
    fn schema_of_no_input_is_an_empty_object() {
        let s = input_schema::<NoInput>();
        assert_eq!(s["type"], "object");
        assert!(s.get("$schema").is_none());
    }
}
