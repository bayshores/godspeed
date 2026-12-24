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
	/// The active streaming text block finished before a tool call or message end.
	TextEnd,
	/// The text block being written is void and comes again: the assistant message without it.
	TextRestart(Json),
	MessageEnd(Json),
	ToolExecutionStart { tool_call_id: String, tool_name: String, args: Json },
	ToolExecutionEnd { tool_call_id: String, tool_name: String, output: Option<Json>, is_error: bool },
	/// An agent-owned tool (Bash, Read, WebSearch, external MCP, etc.) started.
	OwnToolStart { call_id: String, name: String, input: Json },
	/// An agent-owned tool finished.
	OwnToolEnd { call_id: String, name: String, output: Option<Json>, is_error: bool },
	TurnEnd,
	AgentEnd { messages: Vec<Json> },
}
