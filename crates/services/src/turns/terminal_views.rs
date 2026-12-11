//! Which chats a terminal shows now, through the terminal command (`godspeed chat`). A terminal
//! holds a `TerminalView` of its chat while it shows it, and sends as that view (`SentFrom`). A
//! reply that settles while a terminal shows its chat was read there (`inTerminal` on the chat's
//! summary), and the Activity panel hears when that changes. The learner's sitting in a chat ends
//! when neither a terminal nor the window shows it (`chat_left`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gs_base::events::EventKind;
use gs_base::tasks;
use gs_json::json;
use parking_lot::Mutex;

use super::learner_sent::SentFrom;
use crate::App;
use crate::vault::chat_left;

/// The chats the terminals show, each with how many terminals show it.
#[derive(Default)]
pub(crate) struct TerminalViews {
	shown: Mutex<HashMap<String, usize>>,
	/// The last view's number.
	last: AtomicU64,
}

/// A terminal's view of one chat, from the moment it shows the chat until it leaves.
pub struct TerminalView {
	app: Arc<App>,
	chat_id: String,
	number: u64,
}

/// A terminal shows chat `chat_id` from now until the returned view is dropped.
pub fn open_terminal_view(app: &Arc<App>, chat_id: &str) -> TerminalView {
	let views = &app.turns.terminal_views;
	let first = {
		let mut shown = views.shown.lock();
		let count = shown.entry(chat_id.to_owned()).or_default();
		*count += 1;
		*count == 1
	};
	if first {
		told_in_front(app);
	}
	TerminalView { app: app.clone(), chat_id: chat_id.to_owned(), number: views.last.fetch_add(1, Ordering::Relaxed) + 1 }
}

impl TerminalView {
	pub fn chat_id(&self) -> &str {
		&self.chat_id
	}

	/// What the learner sends from this terminal is sent from this view.
	pub fn sent_from(&self) -> SentFrom {
		SentFrom::Terminal(self.number)
	}
}

impl Drop for TerminalView {
	fn drop(&mut self) {
		let last = {
			let mut shown = self.app.turns.terminal_views.shown.lock();
			let left = shown.get_mut(&self.chat_id).map(|views| {
				*views -= 1;
				*views
			});
			if left == Some(0) {
				shown.remove(&self.chat_id);
			}
			left == Some(0)
		};
		if !last {
			return;
		}
		told_in_front(&self.app);
		// Off the terminal's task: the queue reads the chat and its space.
		let (app, chat_id) = (self.app.clone(), self.chat_id.clone());
		tasks::detach("terminal view", async move {
			let left = tasks::spawn_blocking("terminal view", move || chat_left(&app, &chat_id));
			if let Err(err) = left.await {
				eprintln!("[terminal view] the chat's answers were not queued for the notes: {err}");
			}
		});
	}
}

/// A chat's first terminal opened or its last one left: the Activity panel reads again which
/// chats are in front of the learner, so a card that waits in one needs the learner at once.
fn told_in_front(app: &App) {
	app.events.emit(EventKind::ActivityChanged, json!({}));
}

/// True while a terminal shows chat `chat_id`.
pub(crate) fn in_terminal(app: &App, chat_id: &str) -> bool {
	app.turns.terminal_views.shown.lock().contains_key(chat_id)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::workspace::all_sessions;

	#[tokio::test]
	async fn a_chat_is_in_a_terminal_until_its_last_terminal_leaves() {
		let root = scratch_dir("terminal-views");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Loops", None, None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let listed = || all_sessions(&app).iter().find(|chat| chat["id"].as_str() == Some(chat_id.as_str())).map(|chat| chat["inTerminal"].clone());
		assert_eq!(listed(), Some(gs_json::Json::Bool(false)));

		let first = open_terminal_view(&app, &chat_id);
		let second = open_terminal_view(&app, &chat_id);
		assert!(in_terminal(&app, &chat_id));
		assert_eq!(listed(), Some(gs_json::Json::Bool(true)), "the summary the Activity panel reads says so");
		drop(first);
		assert!(in_terminal(&app, &chat_id), "a second terminal still shows it");
		drop(second);
		assert!(!in_terminal(&app, &chat_id));
		assert_eq!(listed(), Some(gs_json::Json::Bool(false)));
	}

	#[tokio::test]
	async fn the_activity_panel_hears_when_a_chats_first_terminal_opens_and_its_last_leaves() {
		use gs_base::events::EventKind;

		let root = scratch_dir("terminal-views-told");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Loops", None, None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let mut events = app.events.subscribe();
		let mut told = || std::iter::from_fn(|| events.try_recv().ok()).filter(|event| event.kind == EventKind::ActivityChanged).count();

		let first = open_terminal_view(&app, &chat_id);
		let second = open_terminal_view(&app, &chat_id);
		assert_eq!(told(), 1, "the panel hides the chat the terminal shows");
		drop(first);
		assert_eq!(told(), 0, "a second terminal still shows it");
		drop(second);
		assert_eq!(told(), 1, "so a permission card that waits in it needs the learner again at once");
	}
}
