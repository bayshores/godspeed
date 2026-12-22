//! Who sent each input of the learner's: the window, or one terminal's view of the chat. The
//! services tell every view who sent an input (`learner-sent`) the moment they take it, so each
//! view knows its own from the window's and another terminal's by the input, never by its words.

use gs_base::events::EventKind;
use gs_json::{Json, json};

use crate::App;

/// Who sent an input of the learner's: the window, or one terminal's view of the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentFrom {
	Window,
	Terminal(u64),
}

/// The window, as `learner-sent` names it. A terminal's view is named by its number.
const WINDOW: &str = "window";

impl SentFrom {
	/// Who sent the input a `learner-sent` payload tells of.
	pub fn of(payload: &Json) -> Option<SentFrom> {
		match &payload["from"] {
			Json::Str(from) if from == WINDOW => Some(SentFrom::Window),
			from => from.as_i64().and_then(|view| u64::try_from(view).ok()).map(SentFrom::Terminal),
		}
	}

	fn to_json(self) -> Json {
		match self {
			SentFrom::Window => Json::from(WINDOW),
			SentFrom::Terminal(view) => Json::from(view),
		}
	}
}

/// Tells every view that `from` sent chat `chat_id` the input that added `messages`. The record
/// holds them by now, or gets them as the running turn ends when they `steer` it.
pub(crate) fn told_sent(app: &App, chat_id: &str, from: SentFrom, messages: &[Json], steer: bool) {
	app.events.emit(EventKind::LearnerSent, json!({ "chatId": chat_id, "from": from.to_json(), "messages": messages.to_vec(), "steer": steer }));
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::terminal_views::open_terminal_view;

	#[tokio::test]
	async fn each_view_sends_as_itself_and_the_event_names_it() {
		let root = scratch_dir("terminal-sent");
		let app = test_app(&root);
		let chat_id = app.stores.chats.create_chat("Loops", None, None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let (first, second) = (open_terminal_view(&app, &chat_id), open_terminal_view(&app, &chat_id));
		assert_ne!(first.sent_from(), second.sent_from(), "two terminals on one chat are two senders");
		assert_ne!(first.sent_from(), SentFrom::Window);
		let mut events = app.events.subscribe();
		for from in [first.sent_from(), SentFrom::Window] {
			told_sent(&app, &chat_id, from, &[json!({ "role": "user", "content": "yes" })], false);
			let told = events.try_recv().unwrap();
			assert_eq!((told.kind, told.payload["chatId"].as_str(), SentFrom::of(&told.payload)), (EventKind::LearnerSent, Some(chat_id.as_str()), Some(from)));
			assert_eq!(told.payload["messages"][0]["content"], json!("yes"));
		}
	}
}
