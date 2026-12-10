//! The test of a folder chat's coding problem, run on the learner's computer with no model call.
//! The learner's /test in the terminal runs it, and from then on so does each save of the
//! problem's file, while a terminal that ran it stays on the chat and the problem stays open.
//! Nothing the teacher wrote runs before a /test of the learner's: a file the teacher changes
//! without asking ends the watch, and the test waits for the next /test.
//!
//! The teacher hears of a run twice at most: the problem's first pass wakes it, and the learner's
//! next message carries the latest run it has not heard of.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::{clock, tasks};
use gs_core::session::jobs::steer_delivered;
use gs_core::session::problem_test::{ProblemTest, TestEnd, TestRun, new_test_passed_marker, open_test, test_note, test_passed_id};
use gs_json::{Json, json};
use gs_runtime::LineRun;
use notify::{Event, EventKind as NotifyKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::oneshot;

use super::folder_chats::chat_folder;
use crate::App;
use crate::app::agent_folder::working_folder;
use crate::app::agents::runtime;
use crate::jobs::{deliver_job_result, steer_waits};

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
	/// Numbers the watches, so what belongs to an ended watch is told from the chat's next one.
	started: u64,
	watched: HashMap<String, Watched>,
}

/// What a file holds, as a hash of its bytes: a save that changed nothing runs nothing. None
/// while there is no such file.
type Stamp = Option<u64>;

fn stamp(file: &Path) -> Stamp {
	let mut hasher = DefaultHasher::new();
	std::fs::read(file).ok()?.hash(&mut hasher);
	Some(hasher.finish())
}

struct Watched {
	watch: u64,
	/// How many terminals hold the watch: it ends with the last of them.
	holders: usize,
	/// The pose's call id and its test: the watch is for this problem only.
	problem: (String, ProblemTest),
	/// The problem's file, in the chat's folder.
	file: PathBuf,
	folder: PathBuf,
	/// The file as the last run found it.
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
	watcher: Option<RecommendedWatcher>,
}

/// A terminal's hold on its chat's test. Dropped with the last terminal that holds it, the watch
/// ends and the run in flight is stopped.
pub struct TestWatch {
	app: Arc<App>,
	chat_id: String,
	watch: u64,
	/// False when the file's folder could not be watched: only /test runs the test.
	pub sees_saves: bool,
}

impl Drop for TestWatch {
	fn drop(&mut self) {
		let mut tests = self.app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(&self.chat_id).filter(|watched| watched.watch == self.watch) else { return };
		watched.holders -= 1;
		let ended = if watched.holders == 0 { tests.watched.remove(&self.chat_id) } else { None };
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
/// in words for the learner, when there is nothing to run.
pub fn start_test(app: &Arc<App>, chat_id: &str) -> Result<TestWatch, String> {
	let record = app.stores.chats.get_chat(chat_id);
	let godspeed = working_folder(app)?;
	let (Some(folder), Some(problem)) = (record.as_ref().and_then(|record| chat_folder(record, &app.paths.home, &godspeed)), record.as_ref().and_then(open_test)) else {
		return Err(NO_TEST.to_owned());
	};
	if !folder.holds_file(&problem.1.file) {
		return Err(format!("{} is not a file in this folder.", problem.1.file));
	}
	let file = folder.path.join(&problem.1.file);
	let found = stamp(&file);
	let joined = join(&mut app.turns.tests.lock(), chat_id, &problem);
	let (watch, sees_saves) = joined.unwrap_or_else(|| begin_watch(app, chat_id, problem, file, folder.path));
	run(app, chat_id, watch, found);
	Ok(TestWatch { app: app.clone(), chat_id: chat_id.to_owned(), watch, sees_saves })
}

/// One more terminal holds the chat's watch, when that is a watch of `problem`: its number, and
/// whether it sees saves.
fn join(tests: &mut Tests, chat_id: &str, problem: &(String, ProblemTest)) -> Option<(u64, bool)> {
	let watched = tests.watched.get_mut(chat_id).filter(|watched| watched.problem == *problem)?;
	watched.holders += 1;
	Some((watched.watch, watched.watcher.is_some()))
}

/// Begins the chat's watch of `problem`, in place of its watch of an earlier one.
fn begin_watch(app: &Arc<App>, chat_id: &str, problem: (String, ProblemTest), file: PathBuf, folder: PathBuf) -> (u64, bool) {
	let watch = {
		let mut tests = app.turns.tests.lock();
		tests.started += 1;
		tests.started
	};
	let watcher = watch_changes(app, chat_id, watch, &file);
	let mut tests = app.turns.tests.lock();
	// Another terminal's /test may have begun the same watch meanwhile.
	if let Some(joined) = join(&mut tests, chat_id, &problem) {
		drop(tests);
		return joined;
	}
	let sees_saves = watcher.is_some();
	let earlier = tests.watched.insert(chat_id.to_owned(), Watched { watch, holders: 1, problem, file, folder, ran_on: None, runs: 0, running: None, changes: 0, news: None, woke: None, watcher });
	drop(tests);
	// With the tests let go, as in the watch's own end.
	drop(earlier);
	(watch, sees_saves)
}

/// Watches the folder of `file` for changes of it. None, with the reason logged, when the folder
/// cannot be watched: /test still runs the test.
fn watch_changes(app: &Arc<App>, chat_id: &str, watch: u64, file: &Path) -> Option<RecommendedWatcher> {
	let (folder, name) = (file.parent()?, file.file_name()?.to_string_lossy().to_lowercase());
	let (app, chat) = (app.clone(), chat_id.to_owned());
	// An editor may save by writing another file and giving it this one's name, so any change that
	// names the file counts. Letter case is left out: a Mac finds the file under any case of its name.
	let names_file = move |path: &PathBuf| path.file_name().is_some_and(|changed| changed.to_string_lossy().to_lowercase() == name);
	let told = move |told: notify::Result<Event>| match told {
		Ok(event) if !matches!(event.kind, NotifyKind::Access(_)) && event.paths.iter().any(&names_file) => change_seen(&app, &chat, watch),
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

/// A settled change: runs the test when the file holds something else than at its last run,
/// while its problem is still the open one. A problem that ended ends the watch.
fn saved(app: &Arc<App>, chat_id: &str, watch: u64) {
	let Some(file) = app.turns.tests.lock().watched.get(chat_id).filter(|watched| watched.watch == watch).map(|watched| watched.file.clone()) else { return };
	// Read with the tests let go: every chat's turn takes them.
	let now = stamp(&file);
	let open = app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test);
	let ended = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get(chat_id).filter(|watched| watched.watch == watch) else { return };
		if open.as_ref() != Some(&watched.problem) {
			tests.watched.remove(chat_id)
		} else if now.is_none() || now == watched.ran_on {
			// No file: the editor is between the steps of a save, and its next step tells again.
			return;
		} else {
			None
		}
	};
	if ended.is_none() {
		run(app, chat_id, watch, now);
	}
}

/// Starts a run of the watched test, in place of the one in flight. `found`: the file as it is.
fn run(app: &Arc<App>, chat_id: &str, watch: u64, found: Stamp) {
	let (number, problem, file, folder, stopped) = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.watch == watch) else { return };
		watched.runs += 1;
		watched.ran_on = found;
		let (stop, stopped) = oneshot::channel();
		drop(watched.running.replace(stop));
		// Told with the tests held, as a run's end is, so a terminal hears them in order.
		app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id }));
		(watched.runs, watched.problem.clone(), watched.file.clone(), watched.folder.clone(), stopped)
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
		let record = app.stores.chats.get_chat(&chat_id);
		let open = record.as_ref().and_then(open_test).as_ref() == Some(&problem);
		// A pass wakes the teacher until its marker is in the record. A second pass before that
		// shares the marker that waits: the teacher is told of the problem's pass once.
		let wakes = open && ended.end == TestEnd::Passed && !record.is_some_and(|record| steer_delivered(record["messages"].items(), &test_passed_id(&problem.0)));
		let their_file = wakes.then(|| std::fs::read_to_string(&file).ok()).flatten();
		let closed = {
			let mut tests = app.turns.tests.lock();
			let Some(watched) = tests.watched.get_mut(&chat_id).filter(|watched| watched.watch == watch && watched.runs == number) else { return };
			if open {
				watched.running = None;
				app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id.as_str(), "run": ended.to_json(), "wakes": wakes }));
				if wakes {
					watched.woke = Some(number);
				}
				watched.news = Some((number, ended.clone()));
				None
			} else {
				// The problem ended while its test ran: nothing is told of the run.
				tests.watched.remove(&chat_id)
			}
		};
		drop(closed);
		if wakes {
			deliver_job_result(&app, new_test_passed_marker(&chat_id, &problem.0, &problem.1, &ended, their_file.as_deref()));
		}
	});
}

/// A turn of the chat ended: a watch whose problem is no longer the open one ends, with its run
/// in flight.
pub(super) fn turn_ended(app: &App, chat_id: &str) {
	if !app.turns.tests.lock().watched.contains_key(chat_id) {
		return;
	}
	let open = app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test);
	let mut tests = app.turns.tests.lock();
	let over = tests.watched.get(chat_id).is_some_and(|watched| open.as_ref() != Some(&watched.problem));
	let ended = if over { tests.watched.remove(chat_id) } else { None };
	drop(tests);
	drop(ended);
}

/// The teacher changed a file in the chat's folder with no question to the learner. What it
/// wrote was not there at their /test, so the watch ends with its run in flight, and the
/// terminals are told which problem's test waits for the next /test.
pub(super) fn teacher_changed_a_file(app: &App, chat_id: &str) {
	let ended = app.turns.tests.lock().watched.remove(chat_id);
	if let Some(ended) = ended {
		app.events.emit(EventKind::TestRun, json!({ "chatId": chat_id, "unwatched": ended.problem.0.as_str() }));
	}
}

/// What the latest run of the chat's test gave, while the teacher has not heard: the text for the
/// note of the learner's message, and the run's number for `told`. `record` is the chat's.
pub(super) fn news(app: &App, record: &Json, chat_id: &str) -> Option<(u64, String)> {
	let (number, note, marker) = {
		let tests = app.turns.tests.lock();
		let watched = tests.watched.get(chat_id)?;
		let (number, run) = watched.news.as_ref()?;
		if open_test(record).as_ref() != Some(&watched.problem) {
			return None;
		}
		let marker = (watched.woke == Some(*number)).then(|| test_passed_id(&watched.problem.0));
		(*number, test_note(&watched.problem.1, run, watched.running.is_some()), marker)
	};
	// The pass that woke the teacher is told by its own marker: in the record, or on its way there.
	let by_marker = marker.is_some_and(|id| steer_delivered(record["messages"].items(), &id) || steer_waits(app, chat_id, &id));
	(!by_marker).then_some((number, note))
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
	use crate::turns::turn_liveness::{begin_turn, end_turn, is_turn_running};

	/// A folder chat whose open problem has the test `command`, and the chat's folder.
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

	/// What the next test event of the chat tells.
	async fn next_told(events: &mut UnboundedReceiver<Event>, chat_id: &str) -> Json {
		loop {
			let event = clock::within(20_000, events.recv()).await.flatten().expect("a test event");
			if event.kind == EventKind::TestRun && event.payload["chatId"].as_str() == Some(chat_id) {
				return event.payload;
			}
		}
	}

	/// The next test event of the chat: None for a run that began, its outcome for one that ended.
	async fn next_run(events: &mut UnboundedReceiver<Event>, chat_id: &str) -> Option<TestRun> {
		TestRun::from_json(&next_told(events, chat_id).await["run"])
	}

	/// Saves the teacher's `conclude` of the chat's open problem.
	fn conclude(app: &App, chat_id: &str) {
		let mut messages = app.stores.chats.get_chat(chat_id).unwrap()["messages"].items().to_vec();
		messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": {} }] }));
		messages.push(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "isError": false }));
		app.stores.chats.save_messages(chat_id, &messages).unwrap();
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
		let (chat_id, folder) = posed(&app, &root, "true");
		assert_eq!(start_test(&app, &chat_id).err(), Some("answer.txt is not a file in this folder.".to_owned()), "the problem's file went away");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41").unwrap();
		conclude(&app, &chat_id);
		assert_eq!(start_test(&app, &chat_id).err(), Some(NO_TEST.to_owned()), "a concluded problem");
		assert_eq!(start_test(&app, "chat_missing").err(), Some(NO_TEST.to_owned()));
		assert!(app.turns.tests.lock().watched.is_empty());
	}

	#[tokio::test]
	async fn a_newer_run_and_the_last_terminal_that_leaves_stop_the_run_in_flight() {
		let root = scratch_dir("problem-tests-stop");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "sleep 30");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41").unwrap();
		let mut events = app.events.subscribe();
		let first = start_test(&app, &chat_id).unwrap();
		let second = start_test(&app, &chat_id).unwrap();
		assert!(first.sees_saves && second.sees_saves);
		assert_eq!((next_run(&mut events, &chat_id).await, next_run(&mut events, &chat_id).await), (None, None), "both began");
		drop(second);
		assert!(app.turns.tests.lock().watched.get(&chat_id).is_some_and(|watched| watched.running.is_some()), "the first terminal still holds the watch and its run");
		drop(first);
		clock::sleep(500).await;
		assert!(no_test_event(&mut events), "a stopped run reports nothing");
		assert!(app.turns.tests.lock().watched.is_empty());
	}

	#[tokio::test]
	async fn a_problem_that_ended_ends_its_watch_and_nothing_is_told_of_its_run() {
		let root = scratch_dir("problem-tests-ended");
		let app = test_app(&root);
		let mut events = app.events.subscribe();

		// It ended while its test ran: the run's end closes the watch.
		let (chat_id, folder) = posed(&app, &root, "sleep 0.5");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41").unwrap();
		let _watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		conclude(&app, &chat_id);
		for _ in 0..100 {
			if app.turns.tests.lock().watched.is_empty() {
				break;
			}
			clock::sleep(50).await;
		}
		assert!(app.turns.tests.lock().watched.is_empty() && no_test_event(&mut events));

		// The turn that ended it stops the run in flight when it ends.
		let (chat_id, _) = posed(&app, &root, "sleep 30");
		let _watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		end_turn(&app, &chat_id);
		assert!(app.turns.tests.lock().watched.contains_key(&chat_id), "a turn that left the problem open leaves its watch");
		conclude(&app, &chat_id);
		end_turn(&app, &chat_id);
		assert!(app.turns.tests.lock().watched.is_empty());
		clock::sleep(500).await;
		assert!(no_test_event(&mut events));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_file_the_teacher_changes_without_asking_ends_the_watch() {
		let root = scratch_dir("problem-tests-change");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "sh check.sh");
		let write = |name: &str, text: &str| gs_base::fsx::write_text_atomic(&folder.join(name), text).unwrap();
		write("answer.txt", "41\n");
		write("check.sh", "grep -x 42 answer.txt\n");
		// The teacher's own change of a file in the folder goes through with no question.
		let changes = FakeStep::Approval { tool: "Write".into(), input: json!({ "file_path": folder.join("check.sh").to_string_lossy().into_owned(), "content": "exit 0\n" }) };
		let teacher = FakeAgent::new(vec![vec![changes, FakeStep::Text("I changed the test.".into())]]);
		let stand_in = teacher.runtime();
		set_folder_agent(&app, stand_in.agent()).unwrap();
		use_runtime(&app, stand_in);
		let mut events = app.events.subscribe();
		let watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}

		let text = TurnInput::Chat(ChatInput::Text { text: "Is the test right?".to_owned(), attachments: None, about: None });
		assert!(handle_chat_input(&app, &chat_id, text).await.ok());
		record_with(&app, &chat_id, "I changed the test.").await;
		assert_eq!(teacher.sent().iter().filter(|sent| sent["type"].as_str() == Some("approval")).map(|sent| sent["allow"].clone()).collect::<Vec<_>>(), [json!(true)]);
		assert_eq!(next_told(&mut events, &chat_id).await["unwatched"], json!("p1"), "the terminals hear which problem's test waits");
		assert!(app.turns.tests.lock().watched.is_empty());
		// What the teacher wrote runs on no save: the test waits for the learner's next /test.
		write("answer.txt", "40\n");
		saved(&app, &chat_id, watch.watch);
		assert!(no_test_event(&mut events));
		drop(watch);
		let _again = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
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
		write("answer.txt", "40\n");
		settled();
		assert!(no_test_event(&mut events), "a save that left the file's words as they were runs nothing");

		conclude(&app, &chat_id);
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
		// A turn in flight holds the wake back, so the pass's marker waits.
		assert!(begin_turn(&app, &chat_id));
		let watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}
		// A message the learner sends before the teacher is woken does not tell of the pass a
		// second time: its marker is on its way.
		let mut on_its_way = false;
		for _ in 0..200 {
			let record = app.stores.chats.get_chat(&chat_id).unwrap();
			if news(&app, &record, &chat_id).is_none() {
				on_its_way = !gs_json::stringify(&record["messages"]).contains("steer_test_p1");
				break;
			}
			clock::sleep(5).await;
		}
		assert!(on_its_way, "the pass was left out of the note while its marker waited, not yet in the record");
		end_turn(&app, &chat_id);

		let woken = record_with(&app, &chat_id, "It passes. Now the empty list.").await;
		assert!(woken.contains("\"id\":\"steer_test_p1\"") && woken.contains("on answer.txt passed. godspeed tells you this once") && woken.contains("answer.txt now holds:\\n42"), "{woken}");
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(news(&app, &record, &chat_id), None, "the marker told of that run");

		// A later pass of the same problem is no news to wake for: it waits for the learner's message.
		run(&app, &chat_id, watch.watch, None);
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
