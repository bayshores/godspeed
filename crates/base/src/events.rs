//! The event bus: every emitter announces a fact, and every subscriber gets it and reads what it
//! needs. Each subscriber has its own unbounded queue, so a slow one never loses or reorders events.

use std::sync::Arc;

use gs_json::Json;
use parking_lot::Mutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// The event names, as the window listens for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
	TurnStarted,
	TurnSettled,
	JobsChanged,
	ActivityChanged,
	ChatsChanged,
	SpacesChanged,
	RecordChanged,
	LearnerSent,
	AgentAction,
	RulesChanged,
	AgentNotesChanged,
	GraphChanged,
	MocksChanged,
	DeadlineRequestChanged,
	SpaceChecked,
	FilesAdded,
	FilesRemoved,
	VaultNotesChanged,
	TeacherWork,
	LessonWork,
	AgentHealth,
	AgentUpdate,
	FolderTreeChanged,
	ProposalsChanged,
	TestRun,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
	pub kind: EventKind,
	/// The event's fields without `type`, keys in the order the TypeScript emitter wrote them.
	pub payload: Json,
}

#[derive(Clone, Default)]
pub struct Events {
	subscribers: Arc<Mutex<Vec<UnboundedSender<Event>>>>,
}

impl Events {
	pub fn new() -> Events {
		Events::default()
	}

	/// Tells every subscriber; a subscriber that went away is dropped.
	pub fn emit(&self, kind: EventKind, payload: Json) {
		let event = Event { kind, payload };
		self.subscribers.lock().retain(|tx| tx.send(event.clone()).is_ok());
	}

	/// A new subscriber; dropping the receiver unsubscribes it.
	pub fn subscribe(&self) -> UnboundedReceiver<Event> {
		let (tx, rx) = unbounded_channel();
		self.subscribers.lock().push(tx);
		rx
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn subscribers_get_events_in_order_and_leave_cleanly() {
		let events = Events::new();
		let mut a = events.subscribe();
		let b = events.subscribe();
		drop(b);
		events.emit(EventKind::JobsChanged, gs_json::json!({ "chatId": "chat_x" }));
		events.emit(EventKind::ChatsChanged, gs_json::json!({}));
		assert_eq!(a.try_recv().unwrap(), Event { kind: EventKind::JobsChanged, payload: gs_json::json!({ "chatId": "chat_x" }) });
		assert_eq!(a.try_recv().unwrap(), Event { kind: EventKind::ChatsChanged, payload: gs_json::json!({}) });
		assert_eq!(events.subscribers.lock().len(), 1);
	}
}
