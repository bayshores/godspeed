//! The permission questions background jobs wait on. Each shows as the lessons' Allow / Deny card in
//! the lesson that started its job until the learner answers or the job ends. Jobs nobody watches
//! get no `Approve`, so the agent's own requests are denied.

use std::sync::{Arc, Weak};

use gs_base::ids::uuid_hex;
use gs_engine::turn::job_session::Approve;
use gs_engine::turn::session_turn::ask_json;
use gs_json::Json;
use gs_runtime::{Ask, Verdict};
use parking_lot::Mutex;
use tokio::sync::oneshot;

use crate::App;
use crate::turns::turn_work::{approval_view, lesson_work_changed};

struct Waiting {
	id: String,
	/// The lesson it shows in, by its chat's id.
	chat_id: String,
	card: Json,
	reply: oneshot::Sender<Verdict>,
}

/// The questions waiting, oldest first.
#[derive(Default)]
pub(crate) struct JobAsks(Mutex<Vec<Waiting>>);

const DENY: Verdict = Verdict { allow: false, message: None };

/// A job's `approve`: its questions wait in the lesson `chat_id` for the learner's answer.
pub(crate) fn approve_on(app: &Arc<App>, chat_id: String) -> Approve {
	let app = Arc::downgrade(app);
	Arc::new(move |ask: Ask| {
		let (app, chat_id) = (app.clone(), chat_id.clone());
		Box::pin(async move {
			let Some(strong) = app.upgrade() else { return DENY };
			let id = uuid_hex("approval", 12);
			let (reply, answer) = oneshot::channel();
			let card = approval_view(&strong, &id, &ask_json(&ask));
			strong.jobs.asks.0.lock().push(Waiting { id: id.clone(), chat_id: chat_id.clone(), card, reply });
			lesson_work_changed(&strong, &chat_id);
			drop(strong);
			// A job that ends first takes its question off the page.
			let _gone = Gone { app, id, chat_id };
			answer.await.unwrap_or(DENY)
		})
	})
}

struct Gone {
	app: Weak<App>,
	id: String,
	chat_id: String,
}

impl Drop for Gone {
	fn drop(&mut self) {
		let Some(app) = self.app.upgrade() else { return };
		if take(&app, &self.chat_id, &self.id).is_some() {
			lesson_work_changed(&app, &self.chat_id);
		}
	}
}

fn take(app: &App, chat_id: &str, id: &str) -> Option<Waiting> {
	let mut asks = app.jobs.asks.0.lock();
	let at = asks.iter().position(|w| w.id == id && w.chat_id == chat_id)?;
	Some(asks.remove(at))
}

/// The learner's answer to a job's question in the lesson `chat_id`; false when none waits there by
/// that id.
pub(crate) fn answer_job_ask(app: &App, chat_id: &str, id: &str, allow: bool, message: Option<String>) -> bool {
	let Some(waiting) = take(app, chat_id, id) else { return false };
	let _ = waiting.reply.send(Verdict { allow, message });
	lesson_work_changed(app, chat_id);
	true
}

/// The cards of the questions waiting in the lesson `chat_id`, oldest first.
pub(crate) fn asks_on(app: &App, chat_id: &str) -> Vec<Json> {
	app.jobs.asks.0.lock().iter().filter(|w| w.chat_id == chat_id).map(|w| w.card.clone()).collect()
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use gs_json::json;
	use gs_runtime::{Ask, Verdict};

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};

	fn bash(command: &str) -> Ask {
		Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": command }) }
	}

	#[tokio::test]
	async fn a_question_shows_in_its_lesson_until_the_learner_answers() {
		let root = scratch_dir("job-asks");
		let app = test_app(&root);
		let asked = gs_base::tasks::spawn("test", approve_on(&app, "chat_1".to_owned())(bash("latexmk notes.tex")));
		while asks_on(&app, "chat_1").is_empty() {
			tokio::task::yield_now().await;
		}
		assert!(asks_on(&app, "chat_2").is_empty(), "another lesson shows nothing");
		let id = asks_on(&app, "chat_1")[0]["id"].str_or_empty().to_owned();
		assert!(!answer_job_ask(&app, "chat_2", &id, true, None), "answered only where it shows");
		assert!(answer_job_ask(&app, "chat_1", &id, true, None));
		assert_eq!(asked.await.unwrap(), Verdict { allow: true, message: None });
		assert!(asks_on(&app, "chat_1").is_empty());
	}

	#[tokio::test]
	async fn a_job_that_ends_takes_its_question_off_the_page() {
		let root = scratch_dir("job-asks-gone");
		let app: Arc<App> = test_app(&root);
		let asked = gs_base::tasks::spawn("test", approve_on(&app, "chat_1".to_owned())(bash("curl example.com")));
		while asks_on(&app, "chat_1").is_empty() {
			tokio::task::yield_now().await;
		}
		asked.abort();
		let _ = asked.await;
		assert!(asks_on(&app, "chat_1").is_empty());
	}
}
