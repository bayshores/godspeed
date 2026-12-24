//! One lesson turn as a background object whose views subscribe to typed `TurnStreamEvent`s.
//!
//! The turn keeps a compact replay log for views that attach later: each completed assistant
//! message as `MessageEnd`, errors as `Error`, and only the latest `MessageUpdate` for an
//! in-progress assistant message. Live updates go out at most once per flush window, and any
//! pending update flushes before the next settled agent event (such as a tool start).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gs_base::clock;
use gs_base::tasks::detach;
use gs_core::messages::native_messages::shown_text_of;
use gs_core::messages::role::Role;
use gs_core::session::tool_activity::{NoStepNames, ToolCategory, ToolRowEnd, format_tool_call, show_tool_inline, tool_row_end};
use gs_json::Json;
use parking_lot::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::events::AgentEvent;
use super::session_turn::SessionTurn;

/// Pre-formatted metadata for one inline tool call streamed to lesson views.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamToolCall {
	pub call_id: String,
	pub tool_name: String,
	pub category: ToolCategory,
	pub running_label: String,
	pub settled_label: String,
	pub input_preview: Option<String>,
	pub input_is_code: bool,
	pub copy_text: Option<String>,
}

/// One typed event sent from `TurnHandle::subscribe` to an attached lesson or terminal view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnStreamEvent {
	/// Full accumulated user-facing text of the current streaming assistant message so far.
	MessageUpdate(String),
	/// The active streaming text block paused or finished before a tool call or message end.
	TextEnd,
	/// Assistant message completed; carries its final user-facing text when non-empty.
	MessageEnd(String),
	/// An inline tool call started running.
	ToolStart(StreamToolCall),
	/// An inline tool call finished running.
	ToolEnd {
		call_id: String,
		is_error: bool,
		output_preview: Option<String>,
		output_trimmed: bool,
	},
	/// Turn could not start or failed to settle.
	Error(String),
	/// Stream closed once the turn settled.
	Done,
}

/// Formats one tool call `(call_id, tool_name, args, is_own, is_error)` into an inline stream row,
/// or returns `None` if the tool stays hidden.
pub type ToolFormatFn = Box<dyn Fn(&str, &str, &Json, bool, bool) -> Option<StreamToolCall> + Send + Sync>;

/// Default inline tool formatter using `NoStepNames` (for tests without a live `App`).
fn default_format_tool(call_id: &str, tool_name: &str, args: &Json, is_own: bool, is_error: bool) -> Option<StreamToolCall> {
	if !show_tool_inline(tool_name, is_own, is_error) {
		return None;
	}
	let copy = format_tool_call(tool_name, args, is_own, None, &NoStepNames);
	Some(StreamToolCall {
		call_id: call_id.to_owned(),
		tool_name: tool_name.to_owned(),
		category: copy.category,
		running_label: copy.running,
		settled_label: copy.settled,
		input_preview: copy.input_preview,
		input_is_code: copy.input_is_code,
		copy_text: copy.copy_text,
	})
}

/// Why a turn's settlement failed: the reply could not be saved (views are told so), or anything
/// else (views get a general message).
#[derive(Debug, PartialEq)]
pub enum SettleError {
	NotSaved,
	Other(String),
}

impl std::fmt::Display for SettleError {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			SettleError::NotSaved => f.write_str("The reply could not be saved."),
			SettleError::Other(message) => f.write_str(message),
		}
	}
}

impl From<String> for SettleError {
	fn from(message: String) -> SettleError {
		SettleError::Other(message)
	}
}

/// `on_settle_failure(error, reported_error_text)`.
type SettleFailureFn = Box<dyn Fn(&SettleError, Option<&str>) + Send + Sync>;

pub struct TurnSpec {
	/// The turn, built from the record.
	pub turn: Arc<SessionTurn>,
	/// The error text views see when the turn could not start.
	pub on_error: Box<dyn Fn(&str) -> String + Send + Sync>,
	/// The error text views see when `on_finish` failed.
	pub on_settle_error: Box<dyn Fn(&SettleError) -> String + Send + Sync>,
	/// Clean-up after a failed `on_finish`, with the error text already reported, if any.
	pub on_settle_failure: SettleFailureFn,
	/// Persist and finish: gets the turn's new messages.
	pub on_finish: Box<dyn Fn(Vec<Json>) -> Result<(), SettleError> + Send + Sync>,
	/// The live update window (100 ms in the app).
	pub update_flush_ms: i64,
	/// Optional label/input formatter for inline tool rows (backed by `AppStepNames` in services).
	pub format_tool: Option<ToolFormatFn>,
}

/// The running turn: `subscribe` for a view, `abort` for the remote kill, `turn` for steers.
#[derive(Clone)]
pub struct TurnHandle(Arc<Turn>);

struct Turn {
	spec: TurnSpec,
	wire: Mutex<Wire>,
}

#[derive(Default)]
struct Wire {
	settled: bool,
	reported_error: Option<String>,
	log: Vec<TurnStreamEvent>,
	/// The log index of the streaming message's latest `MessageUpdate`.
	update_slot: Option<usize>,
	/// The log index of a `TextEnd` appended after `update_slot` so late subscribers see the
	/// paused caret state without replaying a frozen cursor.
	text_end_slot: Option<usize>,
	/// The open step's text, as last shown.
	step_text: String,
	/// How much of the open step's text went out as `MessageEnd` above a tool row. The step stays
	/// open until a result comes, and only what follows this part shows below the row.
	ended_len: usize,
	/// Call ids whose `ToolStart` was emitted to views.
	emitted_tools: HashSet<String>,
	/// Started godspeed tool args remembered by `call_id` so a hidden godspeed tool that fails can
	/// still surface on `ToolExecutionEnd`.
	seen_tools: HashMap<String, Json>,
	/// The latest `MessageUpdate` not yet sent live.
	pending: Option<TurnStreamEvent>,
	/// The views still show words that are void, so the next ones go out even when the log holds
	/// them already.
	void_shown: bool,
	/// The flush timer's number while one is set.
	flush_armed: Option<u64>,
	flushes: u64,
	views: Vec<UnboundedSender<TurnStreamEvent>>,
}

fn assistant_text(message: &Json) -> Option<String> {
	if !Role::Assistant.is(message) {
		return None;
	}
	Some(shown_text_of(&message["content"], None).join("\n\n"))
}

/// What follows the first `ended` bytes of a step's text. Those can change a little once their row
/// began (a source mark that closed), so the cut moves on to the next whole letter.
fn below_row(text: &str, ended: usize) -> &str {
	(ended..text.len()).find_map(|at| text.get(at..)).unwrap_or_default().trim_start_matches('\n')
}

impl Wire {
	fn broadcast(&mut self, event: &TurnStreamEvent) {
		self.views.retain(|v| v.send(event.clone()).is_ok());
	}

	fn flush_pending(&mut self) {
		self.flush_armed = None;
		if let Some(event) = self.pending.take() {
			self.broadcast(&event);
		}
	}
}

/// Builds the turn without starting it: register the handle, then `start` it, so a turn that
/// settles at once cannot settle before it is registered.
pub fn run_pi_turn(spec: TurnSpec) -> TurnHandle {
	let turn = Arc::new(Turn { spec, wire: Mutex::new(Wire::default()) });
	let listener = Arc::downgrade(&turn);
	turn.spec.turn.subscribe(Arc::new(move |event: &AgentEvent| {
		if let Some(turn) = listener.upgrade() {
			turn.handle(event.clone());
		}
	}));
	TurnHandle(turn)
}

impl TurnHandle {
	/// Runs the turn in the background.
	pub fn start(&self) {
		let turn = self.0.clone();
		detach("turn", async move {
			let Err(err) = turn.spec.turn.run().await else { return };
			if turn.wire.lock().settled {
				eprintln!("[turn] error after settlement: {err}");
				return;
			}
			eprintln!("[turn] the turn could not start: {err}");
			let text = (turn.spec.on_error)(&err);
			turn.wire.lock().reported_error = Some(text.clone());
			turn.push_error(text);
			let messages = turn.spec.turn.messages();
			turn.settle(messages);
			turn.close_all();
		});
	}

	/// A new view: the whole log so far, then live events, ending with `TurnStreamEvent::Done`
	/// once the turn settles. Dropping the receiver detaches the view; the turn runs on.
	pub fn subscribe(&self) -> UnboundedReceiver<TurnStreamEvent> {
		let (tx, rx) = unbounded_channel();
		let mut wire = self.0.wire.lock();
		for event in &wire.log {
			let _ = tx.send(event.clone());
		}
		if wire.settled {
			let _ = tx.send(TurnStreamEvent::Done);
		} else {
			wire.views.push(tx);
		}
		rx
	}

	/// The remote kill: the turn's `agent_end` settles it as usual.
	pub fn abort(&self) {
		if !self.0.wire.lock().settled {
			self.0.spec.turn.abort();
		}
	}

	pub fn turn(&self) -> &Arc<SessionTurn> {
		&self.0.spec.turn
	}
}

impl Turn {
	fn handle(self: &Arc<Self>, event: AgentEvent) {
		if self.wire.lock().settled {
			return;
		}
		match event {
			AgentEvent::MessageStart(message) | AgentEvent::MessageUpdate(message) => {
				if let Some(text) = assistant_text(&message)
					&& !text.is_empty()
				{
					self.push_update(&text);
				}
			}
			AgentEvent::TextEnd => {
				self.push_text_end();
			}
			AgentEvent::TextRestart(message) => self.push_restart(&assistant_text(&message).unwrap_or_default()),
			AgentEvent::MessageEnd(message) => {
				if let Some(text) = assistant_text(&message) {
					self.push_message_end(&text);
				}
			}
			AgentEvent::ToolExecutionStart { tool_call_id, tool_name, args } => {
				self.push_tool_start(tool_call_id, tool_name, args, false);
			}
			AgentEvent::ToolExecutionEnd { tool_call_id, tool_name, output, is_error } => {
				self.push_tool_end(tool_call_id, tool_name, output, false, is_error);
			}
			AgentEvent::OwnToolStart { call_id, name, input } => {
				self.push_tool_start(call_id, name, input, true);
			}
			AgentEvent::OwnToolEnd { call_id, name, output, is_error } => {
				self.push_tool_end(call_id, name, output, true, is_error);
			}
			AgentEvent::AgentEnd { messages } => {
				self.flush_pending();
				self.settle(messages);
				self.close_all();
			}
			AgentEvent::TurnEnd => {
				self.flush_pending();
			}
		}
	}

	fn format_tool(&self, call_id: &str, tool_name: &str, args: &Json, is_own: bool, is_error: bool) -> Option<StreamToolCall> {
		match &self.spec.format_tool {
			Some(formatter) => formatter(call_id, tool_name, args, is_own, is_error),
			None => default_format_tool(call_id, tool_name, args, is_own, is_error),
		}
	}

	fn push_update(self: &Arc<Self>, step_text: &str) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		let text = below_row(step_text, wire.ended_len);
		if text.is_empty() {
			return;
		}
		wire.step_text = step_text.to_owned();
		// Ignore redundant updates with identical text (such as a toolCall attaching to the
		// current assistant message after TextEnd already paused the caret).
		if !std::mem::take(&mut wire.void_shown)
			&& let Some(i) = wire.update_slot
			&& matches!(wire.log.get(i), Some(TurnStreamEvent::MessageUpdate(prev)) if prev == text)
		{
			return;
		}
		if let Some(end_slot) = wire.text_end_slot.take()
			&& end_slot < wire.log.len()
			&& wire.log[end_slot] == TurnStreamEvent::TextEnd
		{
			wire.log.remove(end_slot);
		}
		let event = TurnStreamEvent::MessageUpdate(text.to_owned());
		match wire.update_slot {
			Some(i) => wire.log[i] = event.clone(),
			None => {
				wire.update_slot = Some(wire.log.len());
				wire.log.push(event.clone());
			}
		}
		wire.pending = Some(event);
		self.arm_flush(&mut wire);
	}

	/// The message goes on after `kept`: its words past them are void. A view goes straight from
	/// those to the new ones, unless a row comes first: it ends the message as `kept`. Void words
	/// that ended above a row stay there, and the new ones show whole below it.
	fn push_restart(&self, kept: &str) {
		let mut wire = self.wire.lock();
		let above = wire.step_text.get(..wire.ended_len).unwrap_or(&wire.step_text);
		let stands = |(shown, kept): &(&str, &str)| shown == kept;
		wire.ended_len = if kept.starts_with(above) {
			above.len()
		} else {
			above.split("\n\n").zip(kept.split("\n\n")).take_while(stands).map(|(shown, _)| shown.len() + 2).sum::<usize>().min(kept.len())
		};
		wire.step_text = kept.to_owned();
		wire.pending = None;
		if let Some(slot) = wire.update_slot {
			wire.log[slot] = TurnStreamEvent::MessageUpdate(below_row(kept, wire.ended_len).to_owned());
			wire.void_shown = true;
		}
	}

	fn push_text_end(&self) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		// Always flush pending text before signaling TextEnd so views never receive a late
		// MessageUpdate that re-arms the caret after TextEnd finished it.
		wire.flush_pending();
		if wire.update_slot.is_some() && wire.text_end_slot.is_none() {
			wire.text_end_slot = Some(wire.log.len());
			wire.log.push(TurnStreamEvent::TextEnd);
			wire.broadcast(&TurnStreamEvent::TextEnd);
		}
	}

	fn finalize_open_text_for_tool(wire: &mut Wire) {
		wire.flush_pending();
		if let Some(end_slot) = wire.text_end_slot.take()
			&& end_slot < wire.log.len()
			&& wire.log[end_slot] == TurnStreamEvent::TextEnd
		{
			wire.log.remove(end_slot);
		}
		if let Some(slot) = wire.update_slot.take()
			&& let Some(TurnStreamEvent::MessageUpdate(text)) = wire.log.get(slot).cloned()
		{
			let event = TurnStreamEvent::MessageEnd(text);
			wire.log[slot] = event.clone();
			wire.ended_len = wire.step_text.len();
			wire.broadcast(&event);
		}
	}

	fn push_tool_start(&self, call_id: String, tool_name: String, args: Json, is_own: bool) {
		let formatted = self.format_tool(&call_id, &tool_name, &args, is_own, false);
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		if !is_own {
			wire.seen_tools.insert(call_id.clone(), args);
		}
		let Some(call) = formatted else {
			// Non-inline tool still flushes pending text and pauses the caret.
			wire.flush_pending();
			if wire.update_slot.is_some() && wire.text_end_slot.is_none() {
				wire.text_end_slot = Some(wire.log.len());
				wire.log.push(TurnStreamEvent::TextEnd);
				wire.broadcast(&TurnStreamEvent::TextEnd);
			}
			return;
		};
		Self::finalize_open_text_for_tool(&mut wire);
		wire.emitted_tools.insert(call_id);
		let event = TurnStreamEvent::ToolStart(call);
		wire.log.push(event.clone());
		wire.broadcast(&event);
	}

	fn push_tool_end(&self, call_id: String, tool_name: String, output: Option<Json>, is_own: bool, is_error: bool) {
		let ToolRowEnd { output_preview, output_trimmed, is_error } = tool_row_end(&tool_name, is_own, output.as_ref().unwrap_or(&Json::Null), is_error, None);
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		wire.flush_pending();
		let seen_args = wire.seen_tools.remove(&call_id);
		if !wire.emitted_tools.contains(&call_id) {
			// A normally hidden godspeed tool that failed surfaces inline on error.
			if is_error && !is_own {
				let args = seen_args.as_ref().unwrap_or(&Json::Null);
				if let Some(call) = self.format_tool(&call_id, &tool_name, args, false, true) {
					Self::finalize_open_text_for_tool(&mut wire);
					wire.emitted_tools.insert(call_id.clone());
					let start = TurnStreamEvent::ToolStart(call);
					wire.log.push(start.clone());
					wire.broadcast(&start);
				} else {
					return;
				}
			} else {
				return;
			}
		}
		let event = TurnStreamEvent::ToolEnd { call_id, is_error, output_preview, output_trimmed };
		wire.log.push(event.clone());
		wire.broadcast(&event);
	}

	fn push_message_end(&self, step_text: &str) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		if let Some(end_slot) = wire.text_end_slot.take()
			&& end_slot < wire.log.len()
			&& wire.log[end_slot] == TurnStreamEvent::TextEnd
		{
			wire.log.remove(end_slot);
		}
		let slot = wire.update_slot.take();
		// MessageEnd already carries the complete final text, so any un-flushed update for this
		// message is superseded instead of sent twice.
		wire.pending = None;
		wire.flush_armed = None;
		let text = below_row(step_text, std::mem::take(&mut wire.ended_len));
		if text.is_empty() && slot.is_none() {
			return;
		}
		let event = TurnStreamEvent::MessageEnd(text.to_owned());
		match slot {
			Some(i) => wire.log[i] = event.clone(),
			None => wire.log.push(event.clone()),
		}
		wire.broadcast(&event);
	}

	fn push_error(&self, text: String) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		wire.flush_pending();
		let event = TurnStreamEvent::Error(text);
		wire.broadcast(&event);
		wire.log.push(event);
	}

	fn flush_pending(&self) {
		let mut wire = self.wire.lock();
		if !wire.settled {
			wire.flush_pending();
		}
	}

	fn arm_flush(self: &Arc<Self>, wire: &mut Wire) {
		if wire.flush_armed.is_some() {
			return;
		}
		wire.flushes += 1;
		let number = wire.flushes;
		wire.flush_armed = Some(number);
		let turn = Arc::downgrade(self);
		let delay = self.spec.update_flush_ms;
		detach("turn", async move {
			clock::sleep(delay).await;
			if let Some(turn) = turn.upgrade() {
				let mut wire = turn.wire.lock();
				if wire.flush_armed == Some(number) {
					wire.flush_pending();
				}
			}
		});
	}

	/// The settle seam: `on_finish` gets the turn's own messages.
	fn settle(self: &Arc<Self>, messages: Vec<Json>) {
		let Err(err) = (self.spec.on_finish)(messages) else { return };
		eprintln!("[turn] settlement failed: {err}");
		let reported = self.wire.lock().reported_error.clone();
		(self.spec.on_settle_failure)(&err, reported.as_deref());
		if reported.is_none() {
			let text = (self.spec.on_settle_error)(&err);
			self.wire.lock().reported_error = Some(text.clone());
			self.push_error(text);
		}
	}

	fn close_all(&self) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		wire.flush_pending();
		wire.settled = true;
		for view in std::mem::take(&mut wire.views) {
			let _ = view.send(TurnStreamEvent::Done);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::collections::HashSet;

	use gs_json::json;

	use super::*;
	use crate::turn::messages::agent_model;
	use crate::turn::record::TranscriptBuilder;
	use crate::turn::session_turn::SessionTurnSpec;
	use crate::turn::tool_host::ToolHost;

	fn dummy_handle(update_flush_ms: i64) -> TurnHandle {
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(|text: &str, _| text.to_owned()),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
			approve: None,
		});
		run_pi_turn(TurnSpec {
			turn,
			on_error: Box::new(str::to_owned),
			on_settle_error: Box::new(ToString::to_string),
			on_settle_failure: Box::new(|_, _| {}),
			on_finish: Box::new(|_| Ok(())),
			update_flush_ms,
			format_tool: None,
		})
	}

	fn assistant(text: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "text", "text": text }] })
	}

	/// The window draws a source mark as a chip to click, so it needs the mark itself.
	#[tokio::test]
	async fn a_source_mark_reaches_the_views_as_written() {
		let handle = dummy_handle(25);
		let mut live = handle.subscribe();
		let cited = "Sets hold no order[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]].";
		handle.0.handle(AgentEvent::MessageUpdate(assistant(cited)));
		clock::sleep(60).await;
		handle.0.handle(AgentEvent::MessageEnd(assistant(cited)));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate(cited.to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageEnd(cited.to_owned())));
	}

	#[tokio::test]
	async fn coalesces_updates_within_flush_window_and_flushes_on_timer_and_tool_start() {
		let handle = dummy_handle(25);
		let mut live = handle.subscribe();

		handle.0.handle(AgentEvent::MessageStart(assistant("Hel")));
		handle.0.handle(AgentEvent::MessageUpdate(assistant("Hello")));
		assert!(live.try_recv().is_err(), "updates wait for the flush window");

		// A mid-turn late subscriber still sees the latest buffered update right away.
		let mut late_mid = handle.subscribe();
		assert_eq!(late_mid.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello".to_owned())));

		clock::sleep(60).await;
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello".to_owned())));
		assert_eq!(late_mid.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello".to_owned())));
		assert!(live.try_recv().is_err());
		assert!(late_mid.try_recv().is_err());

		// A tool start flushes pending text immediately without waiting for the timer.
		handle.0.handle(AgentEvent::MessageUpdate(assistant("Hello world.")));
		handle.0.handle(AgentEvent::ToolExecutionStart { tool_call_id: "c1".to_owned(), tool_name: "echo".to_owned(), args: json!({}) });
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello world.".to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::TextEnd));
		assert_eq!(late_mid.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello world.".to_owned())));
		assert_eq!(late_mid.try_recv().ok(), Some(TurnStreamEvent::TextEnd));

		// Finishing replaces the replay log slot with MessageEnd and ignores toolResult messages.
		handle.0.handle(AgentEvent::MessageEnd(assistant("Hello world.")));
		handle.0.handle(AgentEvent::MessageStart(json!({ "role": "toolResult", "content": [{ "type": "text", "text": "raw" }] })));
		handle.0.handle(AgentEvent::MessageEnd(json!({ "role": "toolResult", "content": [{ "type": "text", "text": "raw" }] })));
		handle.0.handle(AgentEvent::MessageEnd(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c2", "name": "read", "arguments": {} }] })));
		handle.0.handle(AgentEvent::AgentEnd { messages: Vec::new() });

		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageEnd("Hello world.".to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::Done));
		assert!(live.try_recv().is_err());

		let mut after = handle.subscribe();
		let mut replayed = Vec::new();
		while let Some(ev) = after.recv().await {
			replayed.push(ev);
		}
		assert_eq!(replayed, vec![TurnStreamEvent::MessageEnd("Hello world.".to_owned()), TurnStreamEvent::Done]);
	}

	#[tokio::test]
	async fn text_end_flushes_pending_first_and_inline_tools_do_not_duplicate_preceding_paragraph() {
		let handle = dummy_handle(50);
		let mut live = handle.subscribe();

		// TextEnd flushes buffered MessageUpdate before broadcasting TextEnd and records it in wire.log.
		handle.0.handle(AgentEvent::MessageStart(assistant("Paragraph 1.")));
		handle.0.handle(AgentEvent::TextEnd);
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Paragraph 1.".to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::TextEnd));

		let mut late_paused = handle.subscribe();
		assert_eq!(late_paused.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Paragraph 1.".to_owned())));
		assert_eq!(late_paused.try_recv().ok(), Some(TurnStreamEvent::TextEnd));

		// Inline godspeed tool finalizes P1 before ToolStart and suppresses duplicate MessageEnd on tool_result.
		handle.0.handle(AgentEvent::ToolExecutionStart { tool_call_id: "t1".into(), tool_name: "read_space".into(), args: json!({}) });
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageEnd("Paragraph 1.".to_owned())));
		assert!(matches!(live.try_recv().ok(), Some(TurnStreamEvent::ToolStart(c)) if c.call_id == "t1"));

		handle.0.handle(AgentEvent::ToolExecutionEnd {
			tool_call_id: "t1".into(),
			tool_name: "read_space".into(),
			output: Some(json!({ "content": [{ "type": "text", "text": "space details" }] })),
			is_error: false,
		});
		assert!(matches!(live.try_recv().ok(), Some(TurnStreamEvent::ToolEnd { call_id, is_error: false, .. }) if call_id == "t1"));

		// Closing the step via tool_result must NOT emit a second MessageEnd("Paragraph 1.").
		handle.0.handle(AgentEvent::MessageEnd(assistant("Paragraph 1.")));
		assert!(live.try_recv().is_err(), "duplicate MessageEnd after inline tool must be suppressed");

		// Paragraph 2 streams below the inline tool row.
		handle.0.handle(AgentEvent::MessageStart(assistant("Paragraph 2.")));
		handle.0.handle(AgentEvent::MessageEnd(assistant("Paragraph 2.")));
		handle.0.handle(AgentEvent::AgentEnd { messages: Vec::new() });
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageEnd("Paragraph 2.".to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::Done));

		// Late subscriber gets the exact interleaved sequence with zero duplicates.
		let mut after = handle.subscribe();
		let mut replayed = Vec::new();
		while let Some(ev) = after.recv().await {
			replayed.push(ev);
		}
		assert_eq!(replayed.len(), 5, "{replayed:?}");
		assert_eq!(replayed[0], TurnStreamEvent::MessageEnd("Paragraph 1.".to_owned()));
		assert!(matches!(&replayed[1], TurnStreamEvent::ToolStart(c) if c.call_id == "t1"));
		assert!(matches!(&replayed[2], TurnStreamEvent::ToolEnd { call_id, .. } if call_id == "t1"));
		assert_eq!(replayed[3], TurnStreamEvent::MessageEnd("Paragraph 2.".to_owned()));
		assert_eq!(replayed[4], TurnStreamEvent::Done);
	}

	fn tool_starts(handle: &TurnHandle, id: &str) {
		handle.0.handle(AgentEvent::ToolExecutionStart { tool_call_id: id.to_owned(), tool_name: "read_space".to_owned(), args: json!({}) });
	}

	/// What a view that attaches now reads: each text, and each row's call.
	fn replay(handle: &TurnHandle) -> Vec<String> {
		heard(&mut handle.subscribe())
	}

	/// What a view has got since it was last asked.
	fn heard(view: &mut UnboundedReceiver<TurnStreamEvent>) -> Vec<String> {
		std::iter::from_fn(|| view.try_recv().ok())
			.map(|event| match event {
				TurnStreamEvent::MessageUpdate(text) => format!("update {text}"),
				TurnStreamEvent::MessageEnd(text) => format!("end {text}"),
				TurnStreamEvent::ToolStart(call) => format!("row {}", call.call_id),
				other => format!("{other:?}"),
			})
			.collect()
	}

	/// The teacher writes on in the same step while its lookups run, and one ends in the middle of
	/// a paragraph.
	#[tokio::test]
	async fn words_written_while_lookups_run_show_once_below_their_rows() {
		let handle = dummy_handle(25);
		let mut live = handle.subscribe();
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.text_done("One.".to_owned(), &mut emit);
		record.tool_call("c1", "read_space", &json!({}), &mut emit);
		tool_starts(&handle, "c1");
		record.delta("Two", None, &mut emit);
		clock::sleep(60).await;
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("One.".to_owned())));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageEnd("One.".to_owned())));
		assert!(matches!(live.try_recv().ok(), Some(TurnStreamEvent::ToolStart(call)) if call.call_id == "c1"));
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Two".to_owned())), "the first paragraph has ended above the row");

		record.text_done("Two.".to_owned(), &mut emit);
		record.tool_call("c2", "read_space", &json!({}), &mut emit);
		tool_starts(&handle, "c2");
		record.delta("Thr", None, &mut emit);
		record.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), &mut emit);
		assert_eq!(replay(&handle), ["end One.", "row c1", "end Two.", "row c2", "update Thr"]);
		record.text_done("Three.".to_owned(), &mut emit);
		record.delta("Four.", None, &mut emit);
		assert_eq!(replay(&handle), ["end One.", "row c1", "end Two.", "row c2", "end Three.", "update Four."], "the next step shows whole");
	}

	#[tokio::test]
	async fn a_paragraph_written_again_shows_whole_below_its_row() {
		let handle = dummy_handle(25);
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.text_done("One.".to_owned(), &mut emit);
		record.delta("The answer is th", None, &mut emit);
		record.tool_call("c1", "read_space", &json!({}), &mut emit);
		tool_starts(&handle, "c1");
		record.restart_text(&mut emit);
		record.delta("Three", None, &mut emit);
		record.text_done("Three.".to_owned(), &mut emit);
		assert_eq!(replay(&handle), ["end One.\n\nThe answer is th", "row c1", "update Three."]);
	}

	#[tokio::test]
	async fn words_put_in_place_of_void_ones_above_a_row_show_from_their_start() {
		let handle = dummy_handle(25);
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.text_done("Old text here.".to_owned(), &mut emit);
		record.tool_call("c1", "read_space", &json!({}), &mut emit);
		tool_starts(&handle, "c1");
		record.delta("New words are", None, &mut emit);
		record.take_back(&["Old text here.".to_owned()], &[], &mut emit);
		record.text_done("New words are here.".to_owned(), &mut emit);
		assert_eq!(replay(&handle), ["end Old text here.", "row c1", "update New words are here."]);
	}

	#[tokio::test]
	async fn a_row_that_comes_after_void_words_ends_the_message_without_them() {
		let handle = dummy_handle(25);
		let mut live = handle.subscribe();
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.text_done("One.".to_owned(), &mut emit);
		record.text_done("Lists.".to_owned(), &mut emit);
		clock::sleep(60).await;
		record.take_back(&["Lists.".to_owned()], &[], &mut emit);
		record.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), &mut emit);
		record.text_done("Groups are sets.".to_owned(), &mut emit);
		clock::sleep(60).await;
		assert_eq!(heard(&mut live), ["update One.\n\nLists.", "end One.", "row r1", "update Groups are sets."]);

		// All the words are void, and the new ones are shorter.
		record.take_back(&["Groups are sets.".to_owned()], &[], &mut emit);
		record.own_tool_start("r2", "Read", &json!({ "file_path": "b.rs" }), &mut emit);
		record.text_done("Sets.".to_owned(), &mut emit);
		clock::sleep(60).await;
		assert_eq!(heard(&mut live), ["end ", "row r2", "update Sets."]);
		assert_eq!(replay(&handle), ["end One.", "row r1", "end ", "row r2", "update Sets."]);
	}

	/// The reply left over is what a view that shows the void words has to go back to.
	#[tokio::test]
	async fn a_call_after_void_words_shows_the_ones_that_are_left() {
		let handle = dummy_handle(25);
		let mut live = handle.subscribe();
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.text_done("One.".to_owned(), &mut emit);
		record.text_done("Lists.".to_owned(), &mut emit);
		clock::sleep(60).await;
		record.take_back(&["Lists.".to_owned()], &[], &mut emit);
		clock::sleep(60).await;
		assert_eq!(heard(&mut live), ["update One.\n\nLists."], "the void words go with the next ones, never through a gap");
		record.announce_call("c1", "quiz", &json!({}), &mut emit);
		clock::sleep(60).await;
		assert_eq!(heard(&mut live), ["update One."]);
	}

	#[tokio::test]
	async fn a_paragraph_begun_before_its_row_goes_on_below_it() {
		let handle = dummy_handle(25);
		handle.0.handle(AgentEvent::MessageUpdate(assistant("One.\n\nTwo beg")));
		tool_starts(&handle, "c1");
		handle.0.handle(AgentEvent::MessageUpdate(assistant("One.\n\nTwo began.")));
		handle.0.handle(AgentEvent::MessageEnd(assistant("One.\n\nTwo began.")));
		assert_eq!(replay(&handle), ["end One.\n\nTwo beg", "row c1", "end an."]);
	}

	/// The same through the record, where one of the agent's own tools starts inside a paragraph.
	#[tokio::test]
	async fn a_paragraph_that_an_own_tool_starts_in_goes_on_below_its_row() {
		let handle = dummy_handle(25);
		let mut record = TranscriptBuilder::new(json!({}), []);
		let mut emit = |event: AgentEvent| handle.0.handle(event);
		record.delta("Two beg", None, &mut emit);
		record.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), &mut emit);
		record.delta("an.", None, &mut emit);
		record.text_done("Two began.".to_owned(), &mut emit);
		record.delta("Three", None, &mut emit);
		record.text_done("Three.".to_owned(), &mut emit);
		assert_eq!(replay(&handle), ["end Two beg", "row r1", "end an.", "update Three."]);
	}

	/// A source mark cut by its row can change length once it closes, so the row's place in the
	/// words may fall inside a letter, or past their end.
	#[tokio::test]
	async fn words_that_changed_above_a_row_never_break_the_ones_below_it() {
		let handle = dummy_handle(25);
		handle.0.handle(AgentEvent::MessageUpdate(assistant("See [[a")));
		tool_starts(&handle, "c1");
		handle.0.handle(AgentEvent::MessageUpdate(assistant("See")));
		assert_eq!(replay(&handle), ["end See [[a", "row c1"]);
		handle.0.handle(AgentEvent::MessageEnd(assistant("See \u{E9}\u{E9}\u{E9}t\u{E9}.")));
		assert_eq!(replay(&handle), ["end See [[a", "row c1", "end \u{E9}t\u{E9}."]);
	}

	#[tokio::test]
	async fn a_live_background_job_row_never_shows_the_note_for_the_teacher() {
		let handle = dummy_handle(50);
		let mut live = handle.subscribe();
		handle.0.handle(AgentEvent::ToolExecutionStart { tool_call_id: "r1".into(), tool_name: "research".into(), args: json!({ "question": "What is a limit?" }) });
		assert!(matches!(live.try_recv().ok(), Some(TurnStreamEvent::ToolStart(c)) if c.call_id == "r1"));
		handle.0.handle(AgentEvent::ToolExecutionEnd {
			tool_call_id: "r1".into(),
			tool_name: "research".into(),
			output: Some(json!({ "content": [{ "type": "text", "text": "Dispatched (job job_1). This call is fire-and-forget: continue your turn." }] })),
			is_error: false,
		});
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::ToolEnd { call_id: "r1".into(), is_error: false, output_preview: None, output_trimmed: false }));
	}
}
