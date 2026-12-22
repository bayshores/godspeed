//! Who sent each input of the learner's: the window, or one terminal's view of the chat. The
//! services tell every view who sent an input (`learner-sent`) the moment they take it, so each
//! view knows its own from the window's and another terminal's by the input, never by its words.

use std::sync::Arc;
use std::time::Instant;

use gs_base::events::EventKind;
use gs_json::{Json, json};
use parking_lot::Mutex;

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

/// The words of an input on their way to the chat. They end up in one place: the services save
/// them, or the app takes them back as it quits, whichever comes first.
#[derive(Clone, Default)]
pub struct OnTheirWay(Arc<Mutex<bool>>);

impl OnTheirWay {
	/// Runs `save` unless the words were taken back. They are saved once it succeeds.
	pub fn save(&self, save: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
		let mut done = self.0.lock();
		if *done {
			return Err("its words were taken back as the app quits".to_owned());
		}
		save()?;
		*done = true;
		Ok(())
	}

	/// Whether the words are no longer on their way: saved, or taken back.
	pub(crate) fn arrived(&self) -> bool {
		*self.0.lock()
	}

	/// Takes the words back, or answers false when they are saved already. It waits for a save
	/// under way until `deadline`, then takes them back all the same: words that may be there twice
	/// are better than words that may be lost.
	pub fn take_back(&self, deadline: Instant) -> bool {
		let Some(mut done) = self.0.try_lock_until(deadline) else {
			eprintln!("[chat] an input is still being saved as the app quits, so its words are kept as a draft too");
			return true;
		};
		!std::mem::replace(&mut *done, true)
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

	#[test]
	fn words_are_saved_or_taken_back_and_never_both() {
		let saved = OnTheirWay::default();
		assert_eq!(saved.save(|| Err("the disk is full".to_owned())), Err("the disk is full".to_owned()));
		assert!(!saved.arrived(), "a save that failed left the words on their way");
		assert_eq!(saved.save(|| Ok(())), Ok(()));
		assert!(saved.arrived() && !saved.take_back(Instant::now()), "saved words were taken back too");

		let back = OnTheirWay::default();
		assert!(back.take_back(Instant::now()));
		assert!(back.save(|| panic!("words taken back were saved too")).is_err());
		assert!(!back.take_back(Instant::now()), "the words were taken back twice");
	}

	#[test]
	fn a_save_that_does_not_end_gives_the_words_back_and_never_holds_up_the_quit() {
		let way = OnTheirWay::default();
		let quitting = way.clone();
		let took = way.save(|| std::thread::spawn(move || quitting.take_back(Instant::now())).join().unwrap().then_some(()).ok_or_else(|| "kept".to_owned()));
		assert_eq!(took, Ok(()), "words that may not be saved were left behind");
	}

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
