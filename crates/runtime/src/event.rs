//! What a session tells godspeed while a turn runs, the same for both agents, and the answers
//! godspeed gives back.

use gs_core::session::tool_activity::TOOL_REFUSED;
use gs_json::Json;
use tokio::sync::oneshot;

/// Maximum UTF-8 byte size kept for an agent-owned tool's result payload.
pub const OWN_TOOL_OUTPUT_MAX: usize = 16 * 1024;

/// Truncates `text` to at most `max_bytes` on a UTF-8 character boundary.
pub fn cap_utf8(text: &str, max_bytes: usize) -> String {
	if text.len() <= max_bytes {
		return text.to_owned();
	}
	let mut end = max_bytes;
	while end > 0 && !text.is_char_boundary(end) {
		end -= 1;
	}
	text[..end].to_owned()
}

/// A piece of what godspeed sends: the learner's words, a picture, or a tool's result.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
	Text(String),
	Image { mime: String, base64: String },
}

/// One call of a godspeed tool. `id` is the agent's own id for the call.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
	pub id: String,
	pub name: String,
	pub args: Json,
}

/// godspeed's answer to a tool call. `ends_turn` ends the turn right after the agent has the
/// result, as a question for the learner does.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolReply {
	pub content: Vec<Part>,
	pub is_error: bool,
	pub ends_turn: bool,
}

/// What the agent hears when godspeed drops a tool call's reply without answering it.
const TOOL_DROPPED: &str = "godspeed stopped before this tool finished.";

impl ToolReply {
	/// The reply to a call godspeed dropped without answering.
	pub(crate) fn dropped() -> ToolReply {
		ToolReply { content: vec![Part::Text(TOOL_DROPPED.to_owned())], is_error: true, ends_turn: false }
	}
}

/// What the agent asks permission for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
	/// One of Claude Code's own tools (Bash, Edit, ...), with what it would run or change.
	Tool { name: String, input: Json },
	/// A shell command Codex wants to run.
	Command { command: String, cwd: String, reason: Option<String> },
	/// Files Codex wants to change.
	FileChange { reason: Option<String> },
	/// More file system or network access for Codex.
	Permissions { reason: Option<String>, permissions: Json },
	/// Questions Codex wants the learner to answer; an allowing verdict's message is the answer.
	Question { questions: Json },
	/// Input an MCP server asks for through Codex.
	Elicitation { server: String, message: String },
}

/// The learner's answer to an `Ask`. A refusal's message goes to the agent with it when
/// `Session::hears_refusals`; otherwise the learner's own words go as new input.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
	pub allow: bool,
	pub message: Option<String>,
}

impl Verdict {
	/// A refusal that says no more than that the learner did not allow it.
	pub(crate) fn refused() -> Verdict {
		Verdict { allow: false, message: Some(TOOL_REFUSED.to_owned()) }
	}
}

/// One model call's tokens: everything it read (cached reads and cache writes included), the
/// cached read part, the cache write part, and what it generated.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
	pub input: u64,
	pub cached: u64,
	pub written: u64,
	pub output: u64,
}

/// A token count as an agent's wire sends it: a missing or negative one counts as 0.
pub(crate) fn token_count(value: &Json) -> u64 {
	value.as_f64().map_or(0, |n| n.max(0.0) as u64)
}

/// How a turn ended. A turn ended by a tool reply's `ends_turn` counts as completed.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
	Completed,
	Interrupted,
	Failed(String),
}

/// What `Session::set_model` and `Session::set_effort` change in an open session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
	Model,
	Effort,
}

#[derive(Debug)]
pub enum SessionEvent {
	TurnStarted,
	TextDelta(String),
	/// The message being written was cut off and comes again from its start: the words of its
	/// deltas so far are void. Sent right before the first `TextDelta` of the new writing.
	TextRestart,
	/// The active text block finished streaming (e.g. before a tool call or message end).
	TextBlockEnd,
	/// The whole text of one message, after its deltas, or of several when the agent went on with a
	/// text it was cut off in.
	TextDone(String),
	/// The agent dropped messages that were already whole and writes again: their texts, as their
	/// `TextDone` gave them, and the ids of their `Calls`. The words that take their place may have
	/// begun. Also said of the first half of a text that goes on after a cut: its words then come
	/// again, and its rest after them.
	TakenBack { texts: Vec<String>, calls: Vec<String> },
	/// One of the agent's own tools (a command, a file edit, a web search), when it starts and
	/// when it is done. `name` and `input` are the agent's own: Claude Code's tool name and input,
	/// or Codex's item type and item. `output` and `is_error` are populated when `done` is true.
	OwnTool { id: String, name: String, input: Json, done: bool, output: Option<Json>, is_error: bool },
	/// Every godspeed call of one model step, before any of them runs, so godspeed can check them
	/// together. Claude Code says a step's calls first; Codex never does.
	Calls(Vec<ToolCall>),
	/// A godspeed tool call; the turn waits until `reply` is answered.
	ToolCall { call: ToolCall, reply: oneshot::Sender<ToolReply> },
	/// A permission question; the agent waits until `reply` is answered.
	Approval { ask: Ask, reply: oneshot::Sender<Verdict> },
	Usage(Usage),
	Compacted,
	Ended(End),
}
