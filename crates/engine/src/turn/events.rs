//! Internal lifecycle events emitted to `SessionTurn` listeners (`ui_stream`, `turn_work`, and
//! turn usage/notes tracking).

use std::sync::Arc;

use gs_json::Json;

/// An event listener; called in subscription order, outside the turn's locks.
pub type Listener = Arc<dyn Fn(&AgentEvent) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
	MessageStart(Json),
	/// The streaming assistant message so far. The provider's chunk event is not kept: nothing reads it.
	MessageUpdate(Json),
	MessageEnd(Json),
	ToolExecutionStart { tool_call_id: String, tool_name: String, args: Json },
	ToolExecutionEnd { tool_name: String, is_error: bool },
	TurnEnd,
	AgentEnd { messages: Vec<Json> },
}
