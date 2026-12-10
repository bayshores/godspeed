//! The test of a folder chat's coding problem, run on the learner's computer with no model call.
//! The learner's /test in the terminal runs it. Nothing the teacher wrote runs before that.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::tasks;
use gs_core::session::problem_test::{TestEnd, TestRun, open_test};
use gs_json::json;
use gs_runtime::LineRun;
use tokio::sync::oneshot;

use crate::App;
use crate::app::agents::runtime;

/// A run is stopped after this long.
const LIMIT_MS: i64 = 60_000;
/// How much of what a run printed is kept: its end.
const KEEP_BYTES: usize = 64 * 1024;
/// What /test is told when there is nothing to run.
pub const NO_TEST: &str = "No problem with a test is open.";

/// The tests the terminals started, by chat.
#[derive(Default)]
pub(super) struct Tests {
	/// Counts the watches, so a newer /test on a chat takes the place of the older one.
	started: u64,
	watched: HashMap<String, Watched>,
}

struct Watched {
	watch: u64,
	command: String,
	folder: PathBuf,
	/// Counts the runs, so a run that ends after a newer one began says nothing.
	runs: u64,
	/// Held while a run is in flight: dropping it stops the run and all it started.
	running: Option<oneshot::Sender<()>>,
}

/// A terminal's hold on its chat's test. Dropped with the terminal, it stops the run in flight.
pub struct TestWatch {
	app: Arc<App>,
	chat_id: String,
	watch: u64,
}

impl Drop for TestWatch {
	fn drop(&mut self) {
		let mut tests = self.app.turns.tests.lock();
		if tests.watched.get(&self.chat_id).is_some_and(|watched| watched.watch == self.watch) {
			tests.watched.remove(&self.chat_id);
		}
	}
}

/// The learner typed /test: runs the open problem's test now. Each step of the run is told with
/// `EventKind::TestRun`. Err, in words for the learner, when no problem with a test is open.
pub fn start_test(app: &Arc<App>, chat_id: &str) -> Result<TestWatch, String> {
	let record = app.stores.chats.get_chat(chat_id);
	let (Some(folder), Some((_, test))) = (record.as_ref().and_then(|record| record["folder"].as_str()), record.as_ref().and_then(open_test)) else {
		return Err(NO_TEST.to_owned());
	};
	let watch = {
		let mut tests = app.turns.tests.lock();
		tests.started += 1;
		let watch = tests.started;
		tests.watched.insert(chat_id.to_owned(), Watched { watch, command: test.command, folder: PathBuf::from(folder), runs: 0, running: None });
		watch
	};
	run(app, chat_id, watch);
	Ok(TestWatch { app: app.clone(), chat_id: chat_id.to_owned(), watch })
}

/// Starts a run of the watched test, in place of the one in flight.
fn run(app: &Arc<App>, chat_id: &str, watch: u64) {
	let (number, command, folder, stopped) = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.watch == watch) else { return };
		watched.runs += 1;
		let (stop, stopped) = oneshot::channel();
		drop(watched.running.replace(stop));
		// Told with the tests held, as a run's end is, so a terminal hears them in order.
		app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id }));
		(watched.runs, watched.command.clone(), watched.folder.clone(), stopped)
	};
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	tasks::detach("problem test", async move {
		let agent = runtime(&app);
		let line = tokio::select! {
			line = agent.run_line(&command, &folder, LIMIT_MS, KEEP_BYTES) => line,
			// A newer run began, or the terminal left: the dropped run ends its programs.
			_ = stopped => return,
		};
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(&chat_id).filter(|watched| watched.watch == watch && watched.runs == number) else { return };
		watched.running = None;
		app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id.as_str(), "run": outcome(line).to_json() }));
	});
}

/// What a run of the test's command gave. One that could not be started failed, and says why.
fn outcome(line: Result<LineRun, String>) -> TestRun {
	match line {
		Ok(LineRun { timed_out: true, output, ms, .. }) => TestRun { end: TestEnd::TimedOut, ms, output },
		Ok(LineRun { code, output, ms, .. }) => TestRun { end: if code == Some(0) { TestEnd::Passed } else { TestEnd::Failed }, ms, output },
		Err(why) => TestRun { end: TestEnd::Failed, ms: 0, output: why },
	}
}

#[cfg(all(test, unix))]
mod tests {
	use gs_base::clock;
	use gs_base::events::Event;
	use tokio::sync::mpsc::UnboundedReceiver;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::folder_chats::create_folder_chat;

	/// A folder chat whose open problem is checked by `command`, and the chat's folder.
	fn posed(app: &App, root: &std::path::Path, command: &str) -> (String, PathBuf) {
		let folder = root.join("code");
		std::fs::create_dir_all(&folder).unwrap();
		let chat = create_folder_chat(app, "Two sum", None, &folder.to_string_lossy()).unwrap();
		let chat_id = chat["id"].as_str().unwrap().to_owned();
		let pose = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "s", "file": "answer.txt", "test": command } }] });
		let went_through = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false });
		app.stores.chats.save_messages(&chat_id, &[pose, went_through]).unwrap();
		(chat_id, folder)
	}

	/// The next test event of the chat: None for a run that began, its outcome for one that ended.
	async fn next_run(events: &mut UnboundedReceiver<Event>, chat_id: &str) -> Option<TestRun> {
		loop {
			let event = clock::within(20_000, events.recv()).await.flatten().expect("a test event");
			if event.kind == EventKind::TestRun && event.payload["chatId"].as_str() == Some(chat_id) {
				return TestRun::from_json(&event.payload["run"]);
			}
		}
	}

	#[tokio::test]
	async fn the_learners_test_word_runs_the_open_problems_test_in_the_folder() {
		let root = scratch_dir("problem-tests-run");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "cat answer.txt; test \"$(cat answer.txt)\" = 42");
		let mut events = app.events.subscribe();

		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41").unwrap();
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None, "the run is told as it begins");
		let failed = next_run(&mut events, &chat_id).await.unwrap();
		assert_eq!((failed.end, failed.output.as_str()), (TestEnd::Failed, "41"));

		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "42").unwrap();
		let again = start_test(&app, &chat_id).unwrap();
		drop(watch);
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		assert_eq!(next_run(&mut events, &chat_id).await.map(|run| run.end), Some(TestEnd::Passed), "the older watch, dropped, left the newer one running");
		drop(again);
		assert!(app.turns.tests.lock().watched.is_empty());
	}

	#[tokio::test]
	async fn nothing_runs_without_an_open_problem_that_carries_a_test() {
		let root = scratch_dir("problem-tests-none");
		let app = test_app(&root);
		let (chat_id, _) = posed(&app, &root, "true");
		let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
		messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": {} }] }));
		messages.push(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "isError": false }));
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		assert_eq!(start_test(&app, &chat_id).err(), Some(NO_TEST.to_owned()), "a concluded problem");
		assert_eq!(start_test(&app, "chat_missing").err(), Some(NO_TEST.to_owned()));
	}

	#[tokio::test]
	async fn a_newer_run_and_a_terminal_that_leaves_stop_the_run_in_flight() {
		let root = scratch_dir("problem-tests-stop");
		let app = test_app(&root);
		let (chat_id, _) = posed(&app, &root, "sleep 30");
		let mut events = app.events.subscribe();
		let first = start_test(&app, &chat_id).unwrap();
		let second = start_test(&app, &chat_id).unwrap();
		drop(first);
		assert_eq!((next_run(&mut events, &chat_id).await, next_run(&mut events, &chat_id).await), (None, None), "both began");
		drop(second);
		clock::sleep(500).await;
		assert!(events.try_recv().is_err(), "a stopped run reports nothing");
		assert!(app.turns.tests.lock().watched.is_empty());
	}

	#[test]
	fn a_run_passes_only_on_exit_code_zero_within_the_limit() {
		let line = |code: Option<i32>, timed_out: bool| Ok(LineRun { code, timed_out, output: "out".to_owned(), ms: 7 });
		let end = |line: Result<LineRun, String>| outcome(line).end;
		assert_eq!((end(line(Some(0), false)), end(line(Some(1), false)), end(line(None, false)), end(line(None, true))), (TestEnd::Passed, TestEnd::Failed, TestEnd::Failed, TestEnd::TimedOut));
		assert_eq!(outcome(Err("cannot start /bin/sh".to_owned())), TestRun { end: TestEnd::Failed, ms: 0, output: "cannot start /bin/sh".to_owned() });
	}
}
