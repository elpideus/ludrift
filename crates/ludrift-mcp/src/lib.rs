//! Ludrift's MCP server: AI assistants (Claude, and anything else that speaks MCP) get Ludrift's
//! actions as tools, so they can help users debug and configure their games.
//!
//! Nothing here is written per feature: the tools are the engine's actions, so every new action is
//! offered automatically. Which ones an AI sees, and whether a change needs the user's approval,
//! comes from each action's [`Safety`] and the user's [`ludrift_core::AiAccess`] setting, both
//! enforced by the engine itself ([`Engine::call`] with [`Caller::Ai`]).
//!
//! Tool names are action names with the dots as underscores (`settings.games` → `settings_games`),
//! because many AI apps don't accept dots in tool names. Action names never contain underscores, so
//! the two always map back.

use ludrift_core::{ActionError, ActionInfo, Caller, Engine, Safety};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeResult, JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler, ServiceExt};
use serde_json::Value;
use std::sync::Arc;

/// What the AI app is told about Ludrift when it connects.
const INSTRUCTIONS: &str = "\
Ludrift is a game launcher for Linux. These tools let you help the user with their games: find out \
why a game doesn't start or runs badly, and suggest or make better settings.

Start by looking: system_info (the PC, desktop and graphics drivers), settings_games (games with \
settings), settings_show (one game's settings) and actions_list (everything Ludrift can do). Read a \
game's settings before suggesting changes.

Tools that change something need the user's approval in Ludrift. If a change is refused, explain what \
you wanted to change and why, so the user can do it or allow it.";

/// The MCP server, over a shared engine.
#[derive(Clone)]
pub struct LudriftMcp {
    engine: Arc<Engine>,
    /// Calls go to an open Ludrift window when there is one.
    forward: bool,
}

impl LudriftMcp {
    pub fn new(engine: Arc<Engine>) -> LudriftMcp {
        LudriftMcp {
            engine,
            forward: true,
        }
    }

    /// A server that runs every call on its own engine, never an open window's (tests).
    pub fn local(engine: Arc<Engine>) -> LudriftMcp {
        LudriftMcp {
            engine,
            forward: false,
        }
    }

    /// The tools an AI is offered right now (depends on the AI access setting).
    pub fn tools(&self) -> Vec<Tool> {
        self.engine
            .actions()
            .filter(|a| self.engine.offered_to_ai(a))
            .map(tool)
            .collect()
    }

    /// Runs a tool. A failure the AI should see (refused, wrong input, didn't work) is a tool
    /// result marked as an error, so the AI can explain it to the user.
    pub fn call(
        &self,
        tool_name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, ErrorData> {
        let name = action_name(tool_name);
        let input = arguments.map(Value::Object).unwrap_or(Value::Null);
        // with a window open, its engine runs the call, so the change shows there and can be
        // approved in a dialog
        let result = if self.forward {
            ludrift_ipc::call(&self.engine, Caller::Ai, &name, input)
        } else {
            self.engine.call(Caller::Ai, &name, input)
        };
        Ok(match result {
            Ok(output) => CallToolResult::success(vec![ContentBlock::text(pretty(&output))]),
            Err(ActionError::NotFound(_)) => {
                return Err(ErrorData::invalid_params(
                    format!("Ludrift has no tool called “{tool_name}”"),
                    None,
                ));
            }
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
        })
    }
}

/// The MCP tool name of an action: `settings.games` → `settings_games`.
pub fn tool_name(action: &str) -> String {
    action.replace('.', "_")
}

/// The action behind an MCP tool name: `settings_games` → `settings.games`.
pub fn action_name(tool: &str) -> String {
    tool.replace('_', ".")
}

fn tool(info: &ActionInfo) -> Tool {
    let schema: JsonObject = info.input.as_object().cloned().unwrap_or_default();
    let mut tool = Tool::new(tool_name(&info.name), info.summary.clone(), schema);
    tool.annotations = Some(
        ToolAnnotations::new()
            .read_only(info.safety == Safety::Reads)
            .destructive(false),
    );
    tool
}

fn pretty(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
    }
}

impl ServerHandler for LudriftMcp {
    fn get_info(&self) -> InitializeResult {
        InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("ludrift", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // actions are ordinary (blocking) code: run them off the async threads
        let server = self.clone();
        let name = request.name.to_string();
        let arguments = request.arguments;
        tokio::task::spawn_blocking(move || server.call(&name, arguments))
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))?
            .map(CallToolResponse::from)
    }
}

/// Serves MCP over stdin/stdout until the AI app disconnects.
pub async fn serve_stdio(engine: Arc<Engine>) -> Result<(), String> {
    let running = LudriftMcp::new(engine)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?;
    running.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}

/// [`serve_stdio`] on its own runtime, for programs that aren't async (the `ludrift` command).
pub fn run_stdio(engine: Arc<Engine>) -> Result<(), String> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(serve_stdio(engine))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ludrift_core::AiAccess;

    // local: an open Ludrift window (the developer's own) must not answer the tests
    fn server() -> LudriftMcp {
        LudriftMcp::local(Arc::new(ludrift_modules::engine().unwrap()))
    }

    #[test]
    fn names_map_both_ways() {
        assert_eq!(tool_name("settings.games"), "settings_games");
        assert_eq!(action_name("settings_games"), "settings.games");
    }

    #[test]
    fn every_action_is_a_tool_with_an_object_schema() {
        let s = server();
        let tools = s.tools();
        assert!(tools.iter().any(|t| t.name == "system_info"));
        assert!(
            tools
                .iter()
                .all(|t| t.input_schema.get("type").is_some_and(|v| v == "object"))
        );
    }

    #[test]
    fn calls_reach_the_engine() {
        let s = server();
        let r = s.call("ludrift_version", None).unwrap();
        assert_eq!(r.is_error, Some(false));
        assert!(s.call("nope_nope", None).is_err());
    }

    #[test]
    fn access_off_offers_nothing() {
        let s = server();
        s.engine.set_ai_access(AiAccess::Off);
        assert!(s.tools().is_empty());
        assert_eq!(
            s.call("ludrift_version", None).unwrap().is_error,
            Some(true)
        );
    }
}
