//! The agent's lifecycle events (pi-agent-core `AgentEvent`), as the turn stream sends them.

use std::sync::Arc;

use gs_json::Json;

/// An event listener; called in subscription order, outside the turn's locks.
pub type Listener = Arc<dyn Fn(&AgentEvent) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
	AgentStart,
	TurnStart,
	MessageStart(Json),
	/// The streaming assistant message so far. The provider's chunk event is not kept: nothing reads it.
	MessageUpdate(Json),
	MessageEnd(Json),
	ToolExecutionStart { tool_call_id: String, tool_name: String, args: Json },
	/// `duration_ms` is set for calls that ran (not for refused or failed-before-running ones).
	ToolExecutionEnd { tool_call_id: String, tool_name: String, result: Json, is_error: bool, duration_ms: Option<f64> },
	TurnEnd { message: Json, tool_results: Vec<Json> },
	AgentEnd { messages: Vec<Json> },
}
