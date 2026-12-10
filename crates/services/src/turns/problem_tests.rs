//! The test of a folder chat's coding problem, run on the learner's computer with no model call.
//! The learner's /test in the terminal runs it, and from then on so does each save of the
//! problem's file, while that terminal stays on the chat and the problem stays open. Nothing the
//! teacher wrote runs before the learner's /test.
//!
//! The teacher hears of a run twice at most: the problem's first pass wakes it, and the learner's
//! next message carries the latest run it has not heard of.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use gs_base::events::EventKind;
use gs_base::{clock, tasks};
use gs_core::session::jobs::steer_delivered;
use gs_core::session::problem_test::{ProblemTest, TestEnd, TestRun, new_test_passed_marker, open_test, test_note, test_passed_id};
use gs_json::{Json, json};
use gs_runtime::LineRun;
use notify::{Event, EventKind as NotifyKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::oneshot;

use crate::App;
use crate::app::agents::runtime;
use crate::jobs::deliver_job_result;

/// A run is stopped after this long.
const LIMIT_MS: i64 = 60_000;
/// How much of what a run printed is kept: its end.
const KEEP_BYTES: usize = 64 * 1024;
/// How long a change is given to settle before it is looked at: an editor saves in several steps.
const SETTLE_MS: i64 = 350;
/// What /test is told when there is nothing to run.
pub const NO_TEST: &str = "No problem with a test is open.";

/// The tests the terminals started, by chat.
#[derive(Default)]
pub(super) struct Tests {
	/// Counts the watches, so a newer /test on a chat takes the place of the older one.
	started: u64,
	watched: HashMap<String, Watched>,
}

/// When a file was last written and how long it is: a save changes one of the two. None while
/// there is no such file.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(file: &Path) -> Stamp {
	let about = std::fs::metadata(file).ok()?;
	Some((about.modified().ok()?, about.len()))
}

struct Watched {
	watch: u64,
	/// The pose's call id and its test: the watch is for this problem only.
	problem: (String, ProblemTest),
	/// The problem's file, in the chat's folder.
	file: PathBuf,
	folder: PathBuf,
	/// The file as the last run found it, so a change that saved nothing runs nothing.
	ran_on: Stamp,
	/// Counts the runs, so a run that ends after a newer one began says nothing.
	runs: u64,
	/// Held while a run is in flight: dropping it stops the run and all it started.
	running: Option<oneshot::Sender<()>>,
	/// Counts the changes seen, so only the last of a burst is looked at.
	changes: u64,
	/// The latest run that ended, by its number, until the teacher is told of it.
	news: Option<(u64, TestRun)>,
	/// The run whose pass woke the teacher: its own marker tells of it.
	woke: Option<u64>,
	/// Tells of changes in the file's folder. None when that folder could not be watched.
	_watcher: Option<RecommendedWatcher>,
}

/// A terminal's hold on its chat's test. Dropped with the terminal, it ends the watch and stops
/// the run in flight.
pub struct TestWatch {
	app: Arc<App>,
	chat_id: String,
	watch: u64,
}

impl Drop for TestWatch {
	fn drop(&mut self) {
		let mut tests = self.app.turns.tests.lock();
		let mine = tests.watched.get(&self.chat_id).is_some_and(|watched| watched.watch == self.watch);
		let ended = if mine { tests.watched.remove(&self.chat_id) } else { None };
		drop(tests);
		// With the tests let go: a watcher that ends waits for its thread, which may want them.
		drop(ended);
	}
}

/// The test of the chat's open problem, which the terminal shows with the problem.
pub fn open_problem_test(app: &App, chat_id: &str) -> Option<ProblemTest> {
	app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test).map(|(_, test)| test)
}

/// The learner typed /test: runs the open problem's test now, and again on each save of its file
/// while the returned watch is kept. Each step of a run is told with `EventKind::TestRun`. Err,
/// in words for the learner, when no problem with a test is open.
pub fn start_test(app: &Arc<App>, chat_id: &str) -> Result<TestWatch, String> {
	let record = app.stores.chats.get_chat(chat_id);
	let (Some(folder), Some(problem)) = (record.as_ref().and_then(|record| record["folder"].as_str()).map(PathBuf::from), record.as_ref().and_then(open_test)) else {
		return Err(NO_TEST.to_owned());
	};
	let watch = {
		let mut tests = app.turns.tests.lock();
		tests.started += 1;
		tests.started
	};
	let file = folder.join(&problem.1.file);
	let watcher = watch_changes(app, chat_id, watch, &file);
	let watched = Watched { watch, problem, file, folder, ran_on: None, runs: 0, running: None, changes: 0, news: None, woke: None, _watcher: watcher };
	let earlier = app.turns.tests.lock().watched.insert(chat_id.to_owned(), watched);
	// With the tests let go, as in the watch's own end.
	drop(earlier);
	run(app, chat_id, watch);
	Ok(TestWatch { app: app.clone(), chat_id: chat_id.to_owned(), watch })
}

/// Watches the folder of `file` for changes of it. None, with the reason logged, when the folder
/// cannot be watched: /test still runs the test.
fn watch_changes(app: &Arc<App>, chat_id: &str, watch: u64, file: &Path) -> Option<RecommendedWatcher> {
	let (folder, name) = (file.parent()?, file.file_name()?.to_owned());
	let (app, chat) = (app.clone(), chat_id.to_owned());
	let told = move |told: notify::Result<Event>| match told {
		// An editor may save by writing another file and giving it this one's name, so any change
		// that names the file counts.
		Ok(event) if !matches!(event.kind, NotifyKind::Access(_)) && event.paths.iter().any(|path| path.file_name() == Some(name.as_os_str())) => change_seen(&app, &chat, watch),
		Ok(_) => {}
		Err(err) => eprintln!("[problem test] {chat}: the watch of its file failed: {err}"),
	};
	let watching = notify::recommended_watcher(told).and_then(|mut watcher| watcher.watch(folder, RecursiveMode::NonRecursive).map(|()| watcher));
	watching.map_err(|err| eprintln!("[problem test] {chat_id}: saves of {} are not seen, so only /test runs its test: {err}", file.display())).ok()
}

/// A change that names the watched file: it is looked at once the changes settle.
fn change_seen(app: &Arc<App>, chat_id: &str, watch: u64) {
	let change = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.watch == watch) else { return };
		watched.changes += 1;
		watched.changes
	};
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	tasks::detach("problem test", async move {
		clock::sleep(SETTLE_MS).await;
		let settled = app.turns.tests.lock().watched.get(&chat_id).is_some_and(|watched| watched.watch == watch && watched.changes == change);
		if settled {
			saved(&app, &chat_id, watch);
		}
	});
}

/// A settled change: runs the test when the file was saved since its last run, while its problem
/// is still the open one. A problem that ended ends the watch.
fn saved(app: &Arc<App>, chat_id: &str, watch: u64) {
	let open = app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test);
	let ended = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get(chat_id).filter(|watched| watched.watch == watch) else { return };
		if open.as_ref() == Some(&watched.problem) {
			let now = stamp(&watched.file);
			// No file: the editor is between the steps of a save, and its next step tells again.
			if now.is_none() || now == watched.ran_on {
				return;
			}
			None
		} else {
			tests.watched.remove(chat_id)
		}
	};
	if ended.is_none() {
		run(app, chat_id, watch);
	}
}

/// Starts a run of the watched test, in place of the one in flight.
fn run(app: &Arc<App>, chat_id: &str, watch: u64) {
	let (number, problem, folder, stopped) = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.watch == watch) else { return };
		watched.runs += 1;
		watched.ran_on = stamp(&watched.file);
		let (stop, stopped) = oneshot::channel();
		drop(watched.running.replace(stop));
		// Told with the tests held, as a run's end is, so a terminal hears them in order.
		app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id }));
		(watched.runs, watched.problem.clone(), watched.folder.clone(), stopped)
	};
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	tasks::detach("problem test", async move {
		let agent = runtime(&app);
		let line = tokio::select! {
			line = agent.run_line(&problem.1.command, &folder, LIMIT_MS, KEEP_BYTES) => line,
			// A newer run began, or the watch ended: the dropped run ends its programs.
			_ = stopped => return,
		};
		let ended = outcome(line);
		// The problem's first pass wakes the teacher, while the problem is still the open one.
		let record = app.stores.chats.get_chat(&chat_id);
		let wakes = ended.end == TestEnd::Passed && record.as_ref().is_some_and(|record| open_test(record).as_ref() == Some(&problem) && !steer_delivered(record["messages"].items(), &test_passed_id(&problem.0)));
		{
			let mut tests = app.turns.tests.lock();
			let Some(watched) = tests.watched.get_mut(&chat_id).filter(|watched| watched.watch == watch && watched.runs == number) else { return };
			watched.running = None;
			app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id.as_str(), "run": ended.to_json() }));
			if wakes {
				watched.woke = Some(number);
			}
			watched.news = Some((number, ended.clone()));
		}
		if wakes {
			deliver_job_result(&app, new_test_passed_marker(&chat_id, &problem.0, &problem.1, &ended));
		}
	});
}

/// What the latest run of the chat's test gave, while the teacher has not heard: the text for the
/// note of the learner's message, and the run's number for `told`. `record` is the chat's.
pub(super) fn news(app: &App, record: &Json, chat_id: &str) -> Option<(u64, String)> {
	let tests = app.turns.tests.lock();
	let watched = tests.watched.get(chat_id)?;
	let (number, run) = watched.news.as_ref()?;
	if open_test(record).as_ref() != Some(&watched.problem) {
		return None;
	}
	// The pass that woke the teacher is told by its own marker, once that is in the record.
	let woke = watched.woke == Some(*number) && steer_delivered(record["messages"].items(), &test_passed_id(&watched.problem.0));
	(!woke).then(|| (*number, test_note(&watched.problem.1, run)))
}

/// The teacher was told of run `number` of the chat's test.
pub(super) fn told(app: &App, chat_id: &str, number: u64) {
	let mut tests = app.turns.tests.lock();
	if let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.news.as_ref().is_some_and(|(latest, _)| *latest == number)) {
		watched.news = None;
	}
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

	use gs_core::messages::input_events::{ChatInput, TurnInput};
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use super::*;
	use crate::app::agent_folder::set_folder_agent;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::chat_handler::handle_chat_input;
	use crate::turns::folder_chats::create_folder_chat;
	use crate::turns::turn_liveness::is_turn_running;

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

	/// True when no test event waits, of any chat.
	fn no_test_event(events: &mut UnboundedReceiver<Event>) -> bool {
		std::iter::from_fn(|| events.try_recv().ok()).all(|event| event.kind != EventKind::TestRun)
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
		assert!(no_test_event(&mut events), "a stopped run reports nothing");
		assert!(app.turns.tests.lock().watched.is_empty());
	}

	#[tokio::test]
	async fn a_saved_file_runs_the_test_again_until_the_problem_ends() {
		let root = scratch_dir("problem-tests-save");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt");
		let write = |name: &str, text: &str| gs_base::fsx::write_text_atomic(&folder.join(name), text).unwrap();
		let mut events = app.events.subscribe();
		write("answer.txt", "41\n");
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		assert_eq!(next_run(&mut events, &chat_id).await.map(|run| run.end), Some(TestEnd::Failed));

		// The watcher's thread tells of a change, which is looked at once the changes settle. That
		// look is taken here, since no runtime is stored for the watcher's thread in these tests.
		let settled = || saved(&app, &chat_id, watch.watch);
		write("notes.txt", "another file of the folder");
		settled();
		assert!(no_test_event(&mut events), "a change that left the file as it was runs nothing");

		write("answer.txt", "40\n");
		settled();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		let again = next_run(&mut events, &chat_id).await.unwrap();
		assert_eq!((again.end, again.output.as_str()), (TestEnd::Failed, ""));
		settled();
		assert!(no_test_event(&mut events), "a save is run once");

		let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
		messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": {} }] }));
		messages.push(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "isError": false }));
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		write("answer.txt", "42\n");
		settled();
		assert!(no_test_event(&mut events), "a concluded problem's file is saved without a run");
		assert!(app.turns.tests.lock().watched.is_empty(), "and its watch has ended");
	}

	/// The chat's saved messages as text, once `wanted` is in them and no turn runs.
	async fn record_with(app: &Arc<App>, chat_id: &str, wanted: &str) -> String {
		for _ in 0..400 {
			let saved = app.stores.chats.get_chat(chat_id).map(|record| gs_json::stringify(&record["messages"])).unwrap_or_default();
			if saved.contains(wanted) && !is_turn_running(app, chat_id) {
				return saved;
			}
			clock::sleep(50).await;
		}
		panic!("the chat never held {wanted:?}");
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_problems_first_pass_wakes_the_teacher_once() {
		let root = scratch_dir("problem-tests-wake");
		let app = test_app(&root);
		let teacher = FakeAgent::new(vec![vec![FakeStep::Text("It passes. Now the empty list.".into())]]).runtime();
		set_folder_agent(&app, teacher.agent()).unwrap();
		use_runtime(&app, teacher);
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "42\n").unwrap();
		let mut events = app.events.subscribe();
		let watch = start_test(&app, &chat_id).unwrap();

		let woken = record_with(&app, &chat_id, "It passes. Now the empty list.").await;
		assert!(woken.contains("\"id\":\"steer_test_p1\"") && woken.contains("on answer.txt passed. The learner typed nothing"), "{woken}");
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(news(&app, &record, &chat_id), None, "the marker told of that run");

		// A later pass of the same problem is no news to wake for: it waits for the learner's message.
		while next_run(&mut events, &chat_id).await.is_none() {}
		run(&app, &chat_id, watch.watch);
		while next_run(&mut events, &chat_id).await.is_none() {}
		clock::sleep(2_000).await;
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(gs_json::stringify(&record["messages"]).matches("steer_test_p1").count(), 1);
		assert!(!is_turn_running(&app, &chat_id), "no second wake");
		assert!(news(&app, &record, &chat_id).is_some_and(|(_, told)| told.contains("on answer.txt passed.")));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn the_learners_next_message_carries_the_latest_run_once() {
		let root = scratch_dir("problem-tests-note");
		let app = test_app(&root);
		let teacher = FakeAgent::new(vec![vec![FakeStep::Text("Look at line 1.".into())], vec![FakeStep::Text("Yes.".into())]]).runtime();
		set_folder_agent(&app, teacher.agent()).unwrap();
		use_runtime(&app, teacher);
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41\n").unwrap();
		let mut events = app.events.subscribe();
		let _watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}

		let text = |words: &str| TurnInput::Chat(ChatInput::Text { text: words.to_owned(), attachments: None, about: None });
		assert!(handle_chat_input(&app, &chat_id, text("Why does it fail?")).await.ok());
		let asked = record_with(&app, &chat_id, "Look at line 1.").await;
		let told = "[Test] The latest run of `grep -x 42 answer.txt` on answer.txt failed.";
		assert!(asked.find(told).is_some_and(|note| note < asked.find("Why does it fail?").unwrap()), "the note rides ahead of the message: {asked}");
		assert!(handle_chat_input(&app, &chat_id, text("Is that all?")).await.ok());
		assert_eq!(record_with(&app, &chat_id, "Yes.").await.matches(told).count(), 1, "a run is told once");
	}

	#[test]
	fn a_run_passes_only_on_exit_code_zero_within_the_limit() {
		let line = |code: Option<i32>, timed_out: bool| Ok(LineRun { code, timed_out, output: "out".to_owned(), ms: 7 });
		let end = |line: Result<LineRun, String>| outcome(line).end;
		assert_eq!((end(line(Some(0), false)), end(line(Some(1), false)), end(line(None, false)), end(line(None, true))), (TestEnd::Passed, TestEnd::Failed, TestEnd::Failed, TestEnd::TimedOut));
		assert_eq!(outcome(Err("cannot start /bin/sh".to_owned())), TestRun { end: TestEnd::Failed, ms: 0, output: "cannot start /bin/sh".to_owned() });
	}
}
