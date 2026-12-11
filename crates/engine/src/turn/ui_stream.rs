//! One lesson turn as a background object whose views subscribe to typed `TurnStreamEvent`s.
//!
//! The turn keeps a compact replay log for views that attach later: each completed assistant
//! message as `MessageEnd`, errors as `Error`, and only the latest `MessageUpdate` for an
//! in-progress assistant message. Live updates go out at most once per flush window, and any
//! pending update flushes before the next settled agent event (such as a tool start).

use std::sync::Arc;

use gs_base::clock;
use gs_base::tasks::detach;
use gs_core::messages::native_messages::user_facing_text_of;
use gs_core::messages::role::Role;
use gs_json::Json;
use parking_lot::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::events::AgentEvent;
use super::session_turn::SessionTurn;

/// One typed event sent from `TurnHandle::subscribe` to an attached lesson or terminal view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnStreamEvent {
	/// Full accumulated user-facing text of the current streaming assistant message so far.
	MessageUpdate(String),
	/// Assistant message completed; carries its final user-facing text when non-empty.
	MessageEnd(String),
	/// Turn could not start or failed to settle.
	Error(String),
	/// Stream closed once the turn settled.
	Done,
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
}

/// The running turn: `subscribe` for a view, `abort` for the remote kill, `turn` for steers and
/// answers to permission questions.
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
	/// The latest `MessageUpdate` not yet sent live.
	pending: Option<TurnStreamEvent>,
	/// The flush timer's number while one is set.
	flush_armed: Option<u64>,
	flushes: u64,
	views: Vec<UnboundedSender<TurnStreamEvent>>,
}

fn assistant_text(message: &Json) -> Option<String> {
	if !Role::Assistant.is(message) {
		return None;
	}
	Some(user_facing_text_of(&message["content"], None).join("\n\n"))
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
					self.push_update(text);
				}
			}
			AgentEvent::MessageEnd(message) => {
				if let Some(text) = assistant_text(&message) {
					self.push_message_end(text);
				}
			}
			AgentEvent::AgentEnd { messages } => {
				self.flush_pending();
				self.settle(messages);
				self.close_all();
			}
			AgentEvent::AgentStart
			| AgentEvent::TurnStart
			| AgentEvent::ToolExecutionStart { .. }
			| AgentEvent::ToolExecutionEnd { .. }
			| AgentEvent::TurnEnd { .. } => {
				self.flush_pending();
			}
		}
	}

	fn push_update(self: &Arc<Self>, text: String) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		let event = TurnStreamEvent::MessageUpdate(text);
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

	fn push_message_end(&self, text: String) {
		let mut wire = self.wire.lock();
		if wire.settled {
			return;
		}
		let slot = wire.update_slot.take();
		// MessageEnd already carries the complete final text, so any un-flushed update for this
		// message is superseded instead of sent twice.
		wire.pending = None;
		wire.flush_armed = None;
		if text.is_empty() && slot.is_none() {
			return;
		}
		let event = TurnStreamEvent::MessageEnd(text);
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
	use crate::turn::session_turn::SessionTurnSpec;
	use crate::turn::tool_host::ToolHost;

	fn dummy_handle(update_flush_ms: i64) -> TurnHandle {
		let turn = SessionTurn::new(SessionTurnSpec {
			open: Box::new(|_| Box::pin(async { Err("unused".to_owned()) })),
			host: ToolHost::new(Vec::new(), HashSet::new()),
			check_text: Box::new(str::to_owned),
			model: agent_model(),
			used_tool_call_ids: Vec::new(),
			refuse_asks: None,
			allow_asks: None,
		});
		run_pi_turn(TurnSpec {
			turn,
			on_error: Box::new(str::to_owned),
			on_settle_error: Box::new(ToString::to_string),
			on_settle_failure: Box::new(|_, _| {}),
			on_finish: Box::new(|_| Ok(())),
			update_flush_ms,
		})
	}

	fn assistant(text: &str) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "text", "text": text }] })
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
		handle.0.handle(AgentEvent::ToolExecutionStart { tool_call_id: "c1".to_owned(), tool_name: "read".to_owned(), args: json!({}) });
		assert_eq!(live.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello world.".to_owned())));
		assert_eq!(late_mid.try_recv().ok(), Some(TurnStreamEvent::MessageUpdate("Hello world.".to_owned())));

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
}
