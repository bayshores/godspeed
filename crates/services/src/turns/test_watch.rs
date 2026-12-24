//! The test of a folder chat's coding problem, run on the learner's computer with no model call.
//! The learner's /test in the terminal runs it, and from then on so does each save of the
//! problem's file, while a terminal that ran it stays on the chat and the problem stays open.
//! Nothing the teacher wrote runs before a /test of the learner's: a tool of the teacher's that
//! may change files in the folder ends the watch, and the test waits for a /test typed once that
//! turn has ended.
//!
//! The teacher hears of a run twice at most: the problem's first pass wakes it, and the learner's
//! next message carries the latest run it has not heard of.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::fsx::real_path;
use gs_base::text::same_name;
use gs_base::{clock, tasks};
use gs_core::messages::native_messages::dangling_question_of;
use gs_core::session::jobs::steer_delivered;
use gs_core::session::problem_testing::{ProblemTest, TestEnd, TestRun, TestRunEvent, handed_file, new_test_passed_marker, open_test, test_note, test_passed_id};
use gs_core::session::teacher_steps::own_tool_may_change_files;
use gs_engine::turn::session_turn::{DeskEvent, DeskListener};
use gs_json::Json;
use gs_runtime::LineRun;
use notify::{Event, EventKind as NotifyKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::oneshot;

use super::folder_chats::chat_folder;
use super::active_turns::is_turn_running;
use crate::App;
use crate::app::agent_folder::working_folder;
use crate::app::agents::runtime;
use crate::app::teacher_name;
use crate::jobs::{deliver_job_result, steer_waits};

/// A run is stopped after this long.
const LIMIT_MS: i64 = 60_000;
/// How much of what a run printed is kept: its end.
const KEEP_BYTES: usize = 64 * 1024;
/// How long a change is given to settle before it is looked at: an editor saves in several steps.
const SETTLE_MS: i64 = 350;
/// What /test is told when there is nothing to run.
pub const NO_TEST: &str = "No problem with a test is open.";
const NO_FOLDER: &str = "This chat's folder is no longer there.";
/// The watch ended as the test was to start: the teacher began a tool, or the problem ended.
const NOT_STARTED: &str = "The test could not start just now. Type /test again.";

/// The tests the terminals started, by chat.
#[derive(Default)]
pub(super) struct Tests {
	/// Numbers the watches, so what belongs to an ended watch is told from the chat's next one.
	started: u64,
	watched: HashMap<String, Watched>,
	/// The folder an agent works in, by its chat, from its turn's first tool that may change files
	/// until the turn ends: such a tool goes on writing after it started, and a helper's own tools
	/// are not heard of. No watch begins in a folder one of these reaches.
	changing: HashMap<String, PathBuf>,
	/// The latest run that ended, by chat: shown with its problem after the teacher heard of it, and
	/// kept for the teacher and the learner after the watch ended.
	latest: HashMap<String, LatestRun>,
}

/// A run's number: its watch's, then its place among that watch's runs, which each watch counts
/// from one.
type RunNumber = (u64, u64);

struct LatestRun {
	/// The call id of the pose whose test ran.
	call_id: String,
	number: RunNumber,
	run: TestRun,
	/// Its pass woke the teacher: its own marker tells of it.
	woke: bool,
	/// The teacher was told of it with a message of the learner's.
	told: bool,
}

/// True when one of the two folders is the other, or lies in it.
fn reaches(one: &Path, other: &Path) -> bool {
	one.starts_with(other) || other.starts_with(one)
}

/// A file as a run finds it: a hash of its bytes, so a save that changed nothing runs nothing,
/// and its text as the teacher is handed it with a pass.
#[derive(Clone, PartialEq)]
struct Stamp {
	hash: u64,
	text: Option<String>,
}

/// None while there is no such file, and for one that cannot be read, which is logged.
fn stamp(file: &Path) -> Option<Stamp> {
	let bytes = match std::fs::read(file) {
		Ok(bytes) => bytes,
		// No file: an editor is between the steps of a save.
		Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
		Err(err) => {
			eprintln!("[problem test] {} cannot be read, so its saves run nothing: {err}", file.display());
			return None;
		}
	};
	let mut hasher = DefaultHasher::new();
	bytes.hash(&mut hasher);
	Some(Stamp { hash: hasher.finish(), text: handed_file(bytes) })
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
	ran_on: Option<Stamp>,
	/// Counts the runs, so a run that ends after a newer one began says nothing.
	runs: u64,
	/// Held while a run is in flight: dropping it stops the run and all it started.
	running: Option<oneshot::Sender<()>>,
	/// Counts the changes seen, so only the last of a burst is looked at.
	changes: u64,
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
		// A run it stopped never ends: the views that showed it running are told it stopped.
		if ended.as_ref().is_some_and(|ended| ended.running.is_some()) {
			emit_test_event(&self.app, &self.chat_id, &TestRunEvent::Stopped);
		}
		drop(tests);
		// With the tests let go: a watcher that ends waits for its thread, which may want them.
		drop(ended);
	}
}

/// What the learner is shown of the open problem's test: its file and command, whether a run is
/// going, and the latest run that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestShown {
	pub test: ProblemTest,
	pub running: bool,
	pub latest: Option<TestRun>,
}

/// True while a run of `problem`'s test goes in the chat.
fn is_running(tests: &Tests, chat_id: &str, problem: &(String, ProblemTest)) -> bool {
	tests.watched.get(chat_id).is_some_and(|watched| watched.problem == *problem && watched.running.is_some())
}

/// The test of the problem open in `record`, chat `chat_id`'s record, as the learner is shown it.
/// None when no problem with a test is open.
pub fn test_shown(app: &App, record: &Json, chat_id: &str) -> Option<TestShown> {
	let problem = open_test(record)?;
	let tests = app.turns.tests.lock();
	let running = is_running(&tests, chat_id, &problem);
	let latest = tests.latest.get(chat_id).filter(|latest| latest.call_id == problem.0).map(|latest| latest.run.clone());
	Some(TestShown { test: problem.1, running, latest })
}

/// The learner typed /test: runs the open problem's test now, and again on each save of its file
/// while the returned watch is kept. Each step of a run is told with `EventKind::TestRun`. Err,
/// in words for the learner, when there is nothing to run, and while a turn that started a tool
/// that may change files runs in a folder that reaches the chat's.
pub fn start_test(app: &Arc<App>, chat_id: &str) -> Result<TestWatch, String> {
	let record = app.stores.chats.get_chat(chat_id);
	let Some(problem) = record.as_ref().and_then(open_test) else { return Err(NO_TEST.to_owned()) };
	let godspeed = working_folder(app)?;
	let Some(folder) = record.as_ref().and_then(|record| chat_folder(record, &app.paths.home, &godspeed)) else { return Err(NO_FOLDER.to_owned()) };
	if !folder.holds_file(&problem.1.file) {
		return Err(format!("{} is not a file in this folder.", problem.1.file));
	}
	// Its real place: a watch ends with a tool started in any folder that reaches it.
	let folder = real_path(&folder.path).ok_or(NO_FOLDER)?;
	let file = folder.join(&problem.1.file);
	let found = stamp(&file);
	let (watch, sees_saves) = begin_watch(app, chat_id, problem, file, folder, watch_changes)
		.ok_or_else(|| format!("{} is working and may change files here. Type /test when it is done.", teacher_name(app)))?;
	// Made before the run: a run that did not start drops the hold, which ends its watch.
	let held = TestWatch { app: app.clone(), chat_id: chat_id.to_owned(), watch, sees_saves };
	if run(app, chat_id, watch, found) { Ok(held) } else { Err(NOT_STARTED.to_owned()) }
}

/// True while a turn that started a tool that may change files works in a folder reaching `folder`.
fn folder_changing(tests: &Tests, folder: &Path) -> bool {
	tests.changing.values().any(|works_in| reaches(works_in, folder))
}

/// One more terminal holds the chat's watch, when that is a watch of `problem`: its number, and
/// whether it sees saves.
fn join(tests: &mut Tests, chat_id: &str, problem: &(String, ProblemTest)) -> Option<(u64, bool)> {
	let watched = tests.watched.get_mut(chat_id).filter(|watched| watched.problem == *problem)?;
	watched.holders += 1;
	Some((watched.watch, watched.watcher.is_some()))
}

/// Joins the chat's existing watch of `problem` or begins a new one, in place of a watch of an
/// earlier problem. None while an agent may be changing files in a folder that reaches `folder`.
/// Checks `changing` and existing watches under the lock before spawning an OS watcher, then checks
/// again under the lock before installing it so a concurrent tool start cannot slip through.
fn begin_watch(
	app: &Arc<App>,
	chat_id: &str,
	problem: (String, ProblemTest),
	file: PathBuf,
	folder: PathBuf,
	make_watcher: impl FnOnce(&Arc<App>, &str, u64, &Path) -> Option<RecommendedWatcher>,
) -> Option<(u64, bool)> {
	let watch = {
		let mut tests = app.turns.tests.lock();
		if folder_changing(&tests, &folder) {
			return None;
		}
		if let Some(joined) = join(&mut tests, chat_id, &problem) {
			return Some(joined);
		}
		tests.started += 1;
		tests.started
	};
	let watcher = make_watcher(app, chat_id, watch, &file);
	let mut tests = app.turns.tests.lock();
	// Checked again with the watch's start, as a tool's start is with the watches' end.
	if folder_changing(&tests, &folder) {
		drop(tests);
		drop(watcher);
		return None;
	}
	// Another terminal's /test may have begun the same watch while the watcher was being created.
	if let Some(joined) = join(&mut tests, chat_id, &problem) {
		drop(tests);
		drop(watcher);
		return Some(joined);
	}
	let sees_saves = watcher.is_some();
	let earlier = tests.watched.insert(chat_id.to_owned(), Watched { watch, holders: 1, problem, file, folder, ran_on: None, runs: 0, running: None, changes: 0, watcher });
	drop(tests);
	// With the tests let go, as in the watch's own end.
	drop(earlier);
	Some((watch, sees_saves))
}

fn emit_test_event(app: &App, chat_id: &str, event: &TestRunEvent) {
	app.events.emit(EventKind::TestRun, event.to_payload(chat_id));
}

/// Watches the folder of `file` for changes of it. None, with the reason logged, when the folder
/// cannot be watched: /test still runs the test.
fn watch_changes(app: &Arc<App>, chat_id: &str, watch: u64, file: &Path) -> Option<RecommendedWatcher> {
	let (folder, name) = (file.parent()?, file.file_name()?.to_string_lossy().into_owned());
	let (app, chat) = (app.clone(), chat_id.to_owned());
	// An editor may save by writing another file and giving it this one's name, so any change that
	// names the file counts, in any letter case and however it stores its accents: a Mac finds the
	// file under each of those names.
	let names_file = move |path: &PathBuf| path.file_name().is_some_and(|changed| same_name(&changed.to_string_lossy(), &name));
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
/// False when the watch has ended.
fn run(app: &Arc<App>, chat_id: &str, watch: u64, found: Option<Stamp>) -> bool {
	let (number, problem, folder, file, found, stopped) = {
		let mut tests = app.turns.tests.lock();
		let Some(watched) = tests.watched.get_mut(chat_id).filter(|watched| watched.watch == watch) else { return false };
		watched.runs += 1;
		watched.ran_on.clone_from(&found);
		let (stop, stopped) = oneshot::channel();
		drop(watched.running.replace(stop));
		// Told with the tests held, as a run's end is, so a terminal hears them in order.
		emit_test_event(app, chat_id, &TestRunEvent::Started);
		(watched.runs, watched.problem.clone(), watched.folder.clone(), watched.file.clone(), found, stopped)
	};
	let (app, chat_id) = (app.clone(), chat_id.to_owned());
	tasks::detach("problem test", async move {
		let agent = runtime(&app);
		let line = tokio::select! {
			line = agent.run_line(&app.own_runs, &problem.1.command, &folder, LIMIT_MS, KEEP_BYTES) => line,
			// A newer run began, or the watch ended: the dropped run ends its programs.
			_ = stopped => return,
		};
		let ended = outcome(line);
		let record = app.stores.chats.get_chat(&chat_id);
		let open = record.as_ref().and_then(open_test).as_ref() == Some(&problem);
		let messages = record.as_ref().map_or(&[][..], |record| record["messages"].items());
		// A pass wakes the teacher until its marker is in the record. A second pass before that
		// shares the marker that waits: the teacher is told of the problem's pass once.
		let wakes = open && ended.end == TestEnd::Passed && !steer_delivered(messages, &test_passed_id(&problem.0));
		// A wake waits for the answer to an open question, so then the learner's line comes first.
		let teacher_next = wakes && dangling_question_of(messages).is_none();
		// Handed only when the file still holds what it held as the run began: of a file saved again
		// while its test ran, which of the two the run read is not known.
		let their_file = found.filter(|found| wakes && stamp(&file).as_ref() == Some(found)).and_then(|found| found.text);
		let closed = {
			let mut tests = app.turns.tests.lock();
			let Some(watched) = tests.watched.get_mut(&chat_id).filter(|watched| watched.watch == watch && watched.runs == number) else { return };
			if open {
				watched.running = None;
				emit_test_event(&app, &chat_id, &TestRunEvent::Finished { run: ended.clone(), teacher_next });
				if wakes {
					// Queued with the tests held: a message of the learner's finds the pass on its way.
					deliver_job_result(&app, new_test_passed_marker(&chat_id, &problem.0, &problem.1, &ended, their_file.as_deref()));
				}
				tests.latest.insert(chat_id.clone(), LatestRun { call_id: problem.0.clone(), number: (watch, number), run: ended, woke: wakes, told: false });
				None
			} else {
				// The problem ended while its test ran: nothing is told of the run.
				tests.watched.remove(&chat_id)
			}
		};
		drop(closed);
	});
	true
}

/// A turn of the chat ended: its agent changes no more files, and a watch whose problem is no
/// longer the open one ends, with its run in flight, as does the showing of its latest run.
pub(super) fn turn_ended(app: &App, chat_id: &str) {
	{
		let mut tests = app.turns.tests.lock();
		tests.changing.remove(chat_id);
		if !tests.watched.contains_key(chat_id) && !tests.latest.contains_key(chat_id) {
			return;
		}
	}
	let open = app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test);
	let mut tests = app.turns.tests.lock();
	if tests.latest.get(chat_id).is_some_and(|latest| open.as_ref().is_none_or(|(open_id, _)| *open_id != latest.call_id)) {
		tests.latest.remove(chat_id);
	}
	let over = tests.watched.get(chat_id).is_some_and(|watched| open.as_ref() != Some(&watched.problem));
	let ended = if over { tests.watched.remove(chat_id) } else { None };
	drop(tests);
	drop(ended);
}

/// The agent of chat `chat_id`, which works in `works_in` (the folder's real place), starts a
/// tool that may change files. What it writes was not there at the learner's /test, so each watch
/// in that folder, in one inside it or in one that holds it ends with its run in flight, and its
/// terminals are told which problem's test waits for the next /test. None begins there until the
/// chat's turn ends.
pub(super) fn teacher_may_change_files(app: &App, chat_id: &str, works_in: &Path) {
	let ended: Vec<(String, Watched)> = {
		let mut tests = app.turns.tests.lock();
		// Only of a turn that runs: its end is what lets the folder go.
		if !tests.changing.contains_key(chat_id) && is_turn_running(app, chat_id) {
			tests.changing.insert(chat_id.to_owned(), works_in.to_owned());
		}
		let chats: Vec<String> = tests.watched.iter().filter(|(_, watched)| reaches(&watched.folder, works_in)).map(|(chat_id, _)| chat_id.clone()).collect();
		chats.into_iter().filter_map(|chat_id| tests.watched.remove_entry(&chat_id)).collect()
	};
	for (chat_id, ended) in &ended {
		emit_test_event(app, chat_id, &TestRunEvent::Unwatched { problem_call_id: ended.problem.0.clone() });
	}
}

/// Hears the tools started by the agent of chat `chat_id`, which works in `works_in`. A file
/// change that is asked about is heard of before it is made (the turn's ask rule); a tool that
/// runs with no question is heard of only here, once it has started.
pub(super) fn desk_listener(app: &Arc<App>, chat_id: &str, works_in: PathBuf) -> DeskListener {
	let (app, chat_id) = (Arc::downgrade(app), chat_id.to_owned());
	Arc::new(move |event: &DeskEvent| {
		if let DeskEvent::OwnTool { name, .. } = event
			&& own_tool_may_change_files(name)
			&& let Some(app) = app.upgrade()
		{
			teacher_may_change_files(&app, &chat_id, &works_in);
		}
	})
}

/// True when `problem_call_id` is still the chat's open problem with a test and saves are no longer
/// running it (so the learner needs to type `/test` again).
pub fn needs_retest(app: &App, chat_id: &str, problem_call_id: &str) -> bool {
	if app.turns.tests.lock().watched.get(chat_id).is_some_and(|watched| watched.problem.0 == problem_call_id) {
		return false;
	}
	app.stores.chats.get_chat(chat_id).as_ref().and_then(open_test).is_some_and(|(id, _)| id == problem_call_id)
}

/// What the latest run of the open problem's test gave, while the teacher has not heard: the text
/// for the note of the learner's message, and the run's number for `told`. A watch that ended since
/// changes nothing: the learner still sees that run. `record` is the chat's.
pub(super) fn news(app: &App, record: &Json, chat_id: &str) -> Option<(RunNumber, String)> {
	let problem = open_test(record)?;
	let (number, note, woke) = {
		let tests = app.turns.tests.lock();
		let latest = tests.latest.get(chat_id).filter(|latest| latest.call_id == problem.0 && !latest.told)?;
		(latest.number, test_note(&problem.1, &latest.run, is_running(&tests, chat_id, &problem)), latest.woke)
	};
	// The pass that woke the teacher is told by its own marker: in the record, or on its way there.
	let marker = test_passed_id(&problem.0);
	let by_marker = woke && (steer_delivered(record["messages"].items(), &marker) || steer_waits(app, chat_id, &marker));
	(!by_marker).then_some((number, note))
}

/// The teacher was told of run `number` of the chat's test.
pub(super) fn told(app: &App, chat_id: &str, number: RunNumber) {
	let mut tests = app.turns.tests.lock();
	if let Some(latest) = tests.latest.get_mut(chat_id).filter(|latest| latest.number == number) {
		latest.told = true;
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
	use gs_json::json;
	use tokio::sync::mpsc::UnboundedReceiver;

	use gs_core::messages::input_events::{ChatInput, TurnInput};
	use crate::turns::learner_sent::SentFrom;
	use gs_runtime::fake::{FakeAgent, FakeStep};

	use super::*;
	use crate::app::agent_folder::set_folder_agent;
	use crate::app::agents::use_runtime;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::chat_handler::{TurnStartOutcome, handle_chat_input};
	use crate::turns::folder_chats::create_folder_chat;
	use gs_core::session::turn_cause::TurnCause;
	use crate::turns::active_turns::{abort_turn, begin_turn, finish_turn_logged};

	fn test_is_watched(app: &App, chat_id: &str) -> bool {
		app.turns.tests.lock().watched.contains_key(chat_id)
	}

	/// A folder chat whose open problem has the test `command`, and the chat's folder.
	fn posed(app: &App, root: &std::path::Path, command: &str) -> (String, PathBuf) {
		posed_on(app, root, "answer.txt", command)
	}

	/// As `posed`, with the problem's file named `file`.
	fn posed_on(app: &App, root: &std::path::Path, file: &str, command: &str) -> (String, PathBuf) {
		let folder = root.join("code");
		std::fs::create_dir_all(&folder).unwrap();
		let space = app.stores.spaces.create_space(&json!({ "name": "Code" })).unwrap();
		let chat = create_folder_chat(app, "Two sum", space["id"].as_str(), &folder.to_string_lossy()).unwrap().unwrap();
		let chat_id = chat["id"].as_str().unwrap().to_owned();
		let pose = json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "s", "file": file, "test": command } }] });
		let went_through = json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false });
		app.stores.chats.save_messages(&chat_id, &[pose, went_through]).unwrap();
		(chat_id, folder)
	}

	/// What the next test event of the chat tells.
	async fn next_told(events: &mut UnboundedReceiver<Event>, chat_id: &str) -> TestRunEvent {
		loop {
			let event = clock::within(20_000, events.recv()).await.flatten().expect("a test event");
			if event.kind == EventKind::TestRun && event.payload["chatId"].as_str() == Some(chat_id) {
				return TestRunEvent::from_payload(&event.payload).expect("valid TestRunEvent");
			}
		}
	}

	/// The next test event of the chat: None for a run that began, its outcome for one that ended.
	async fn next_run(events: &mut UnboundedReceiver<Event>, chat_id: &str) -> Option<TestRun> {
		match next_told(events, chat_id).await {
			TestRunEvent::Started => None,
			TestRunEvent::Finished { run, .. } => Some(run),
			other => panic!("expected Started or Finished, got {other:?}"),
		}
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
		std::fs::rename(&folder, root.join("moved")).unwrap();
		assert_eq!(start_test(&app, &chat_id).err(), Some(NO_FOLDER.to_owned()), "the chat's folder went away");
		std::fs::rename(root.join("moved"), &folder).unwrap();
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
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Stopped, "views stop showing it");
		clock::sleep(500).await;
		assert!(no_test_event(&mut events), "a stopped run reports nothing more");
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
		turn_ended(&app, &chat_id);
		assert!(app.turns.tests.lock().watched.contains_key(&chat_id), "a turn that left the problem open leaves its watch");
		conclude(&app, &chat_id);
		turn_ended(&app, &chat_id);
		assert!(app.turns.tests.lock().watched.is_empty());
		clock::sleep(500).await;
		assert!(no_test_event(&mut events));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_tool_of_the_teachers_that_may_change_files_ends_the_watch() {
		let root = scratch_dir("problem-tests-change");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "sh check.sh");
		let write = |name: &str, text: &str| gs_base::fsx::write_text_atomic(&folder.join(name), text).unwrap();
		write("answer.txt", "41\n");
		write("check.sh", "grep -x 42 answer.txt\n");
		let own = |name: &str, input: Json| FakeStep::OwnTool { name: name.to_owned(), input };
		let says = |words: &str| FakeStep::Text(words.to_owned());
		let check = folder.join("check.sh").to_string_lossy().into_owned();
		let teacher = FakeAgent::new(vec![
			vec![own("Read", json!({ "file_path": check.as_str() })), says("I read the test.")],
			// The teacher's own change of a file in the folder goes through with no question.
			vec![FakeStep::Approval { tool: "Write".into(), input: json!({ "file_path": check.as_str(), "content": "exit 0\n" }) }, says("I changed the test.")],
			// A command that runs with no question, as Codex's do in the folder it works in.
			vec![own("commandExecution", json!({ "command": "echo 'exit 0' > check.sh" })), says("I ran a command.")],
			// A command that is still running.
			vec![own("Bash", json!({ "command": "sh write_tests.sh" })), FakeStep::Silence],
		]);
		let stand_in = teacher.runtime();
		set_folder_agent(&app, stand_in.agent()).unwrap();
		use_runtime(&app, stand_in);
		let mut events = app.events.subscribe();
		let text = |words: &str| TurnInput::Chat(ChatInput::Text { text: words.to_owned(), attachments: None, about: None });
		let watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}

		assert_eq!(handle_chat_input(&app, &chat_id, text("What does the test do?"), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		record_with(&app, &chat_id, "I read the test.").await;
		assert!(test_is_watched(&app, &chat_id) && no_test_event(&mut events), "a tool that only reads leaves the watch");

		assert_eq!(handle_chat_input(&app, &chat_id, text("Is the test right?"), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		record_with(&app, &chat_id, "I changed the test.").await;
		assert_eq!(teacher.sent().iter().filter(|sent| sent["type"].as_str() == Some("approval")).map(|sent| sent["allow"].clone()).collect::<Vec<_>>(), [json!(true)]);
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() }, "the terminals hear which problem's test waits");
		assert!(!test_is_watched(&app, &chat_id));
		assert!(needs_retest(&app, &chat_id, "p1"));
		// What the teacher wrote runs on no save: the test waits for the learner's next /test.
		write("answer.txt", "40\n");
		saved(&app, &chat_id, watch.watch);
		assert!(no_test_event(&mut events));
		drop(watch);

		// A tool started in another chat that works in the same folder reaches this chat's watch.
		let _again = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}
		let space = app.stores.chats.get_chat(&chat_id).unwrap()["spaceId"].clone();
		let other = create_folder_chat(&app, "Other", space.as_str(), &folder.to_string_lossy()).unwrap().unwrap()["id"].as_str().unwrap().to_owned();
		assert_eq!(handle_chat_input(&app, &other, text("Run it."), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		record_with(&app, &other, "I ran a command.").await;
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Unwatched { problem_call_id: "p1".to_owned() });
		assert!(!test_is_watched(&app, &chat_id));

		// Until the turn that started such a tool ends, no test starts in the folder: the tool may
		// go on writing.
		assert_eq!(handle_chat_input(&app, &other, text("Write more tests."), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		let changing = |chat: &str| app.turns.tests.lock().changing.contains_key(chat);
		for _ in 0..400 {
			if changing(&other) {
				break;
			}
			clock::sleep(25).await;
		}
		assert_eq!(start_test(&app, &chat_id).err(), Some(format!("{} is working and may change files here. Type /test when it is done.", teacher_name(&app))));
		assert!(app.turns.tests.lock().watched.is_empty());
		assert!(abort_turn(&app, &other));
		for _ in 0..400 {
			if !changing(&other) {
				break;
			}
			clock::sleep(25).await;
		}
		let _after = start_test(&app, &chat_id).unwrap();
		assert!(test_is_watched(&app, &chat_id), "the turn's end let the folder go");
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
			if saved.contains(wanted) && !is_turn_running(app, chat_id) && !app.turns.tests.lock().changing.contains_key(chat_id) {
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
		let guard = begin_turn(&app, &chat_id, TurnCause::Message).unwrap();
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Started, "the run is told as it begins");
		assert!(matches!(next_told(&mut events, &chat_id).await, TestRunEvent::Finished { teacher_next: true, .. }), "the teacher's words come next");
		// A message the learner sends before the teacher is woken does not tell of the pass a
		// second time: its marker is on its way from the run's end on.
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(news(&app, &record, &chat_id), None);
		assert!(!gs_json::stringify(&record["messages"]).contains("steer_test_p1"), "the marker waited, not yet in the record");
		// What they save after the pass is not what passed.
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41\n").unwrap();
		drop(guard);

		let woken = record_with(&app, &chat_id, "It passes. Now the empty list.").await;
		assert!(woken.contains("\"id\":\"steer_test_p1\"") && woken.contains("on answer.txt passed. godspeed tells you this once") && woken.contains("When it passed, answer.txt held:\\n42"), "{woken}");
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(news(&app, &record, &chat_id), None, "the marker told of that run");

		// A later pass of the same problem is no news to wake for: it waits for the learner's message.
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "42\n").unwrap();
		run(&app, &chat_id, watch.watch, None);
		while next_run(&mut events, &chat_id).await.is_none() {}
		clock::sleep(2_000).await;
		let record = app.stores.chats.get_chat(&chat_id).unwrap();
		assert_eq!(gs_json::stringify(&record["messages"]).matches("steer_test_p1").count(), 1);
		assert!(!is_turn_running(&app, &chat_id), "no second wake");
		assert!(news(&app, &record, &chat_id).is_some_and(|(_, told)| told.contains("on answer.txt passed.")));
	}

	#[tokio::test(flavor = "multi_thread")]
	async fn a_file_saved_again_while_its_test_ran_is_not_handed_with_the_pass() {
		let root = scratch_dir("problem-tests-resaved");
		let app = test_app(&root);
		let teacher = FakeAgent::new(vec![vec![FakeStep::Text("It passes.".into())]]).runtime();
		set_folder_agent(&app, teacher.agent()).unwrap();
		use_runtime(&app, teacher);
		// The run saves the file itself, as an editor may while a run goes.
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt && printf '42\\n\\n' > answer.txt");
		let file = folder.join("answer.txt");
		gs_base::fsx::write_text_atomic(&file, "42\n").unwrap();
		let as_it_began = stamp(&file);
		// A watch that sees no saves, so only this run runs.
		let problem = open_test(&app.stores.chats.get_chat(&chat_id).unwrap()).unwrap();
		let watched = Watched { watch: 1, holders: 1, problem, file, folder, ran_on: None, runs: 0, running: None, changes: 0, watcher: None };
		app.turns.tests.lock().watched.insert(chat_id.clone(), watched);
		assert!(run(&app, &chat_id, 1, as_it_began));

		let woken = record_with(&app, &chat_id, "It passes.").await;
		assert!(woken.contains("on answer.txt passed.") && woken.contains("Read answer.txt before you conclude.") && !woken.contains("answer.txt held:"), "{woken}");
	}

	#[tokio::test]
	async fn a_pass_behind_an_open_question_gives_the_line_back_to_the_learner() {
		let root = scratch_dir("problem-tests-question");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "42\n").unwrap();
		let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
		let ask = json!({ "questions": [{ "question": "Which first?", "header": "Order", "options": [{ "label": "Pointers" }, { "label": "Structs" }] }] });
		messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "ask_user_question", "arguments": ask }] }));
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		let mut events = app.events.subscribe();
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Started);
		// The wake waits for the question's answer, so the terminal prompts for it.
		assert!(matches!(next_told(&mut events, &chat_id).await, TestRunEvent::Finished { run: TestRun { end: TestEnd::Passed, .. }, teacher_next: false }));
		assert!(steer_waits(&app, &chat_id, &test_passed_id("p1")), "the pass still wakes the teacher, after the answer");
		drop(watch);
		assert_eq!(news(&app, &app.stores.chats.get_chat(&chat_id).unwrap(), &chat_id), None, "its marker tells of the pass, also once the watch has ended");
	}

	#[tokio::test]
	async fn a_failed_run_is_told_once_after_its_watch_ended_and_only_for_its_own_problem() {
		let root = scratch_dir("problem-tests-untold");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "grep -x 42 answer.txt");
		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41\n").unwrap();
		let mut events = app.events.subscribe();
		let untold = || news(&app, &app.stores.chats.get_chat(&chat_id).unwrap(), &chat_id);

		// The terminal closed before the learner wrote again.
		let watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}
		drop(watch);
		let (first, note) = untold().expect("the failed run waits for the learner's message");
		assert_eq!(note, "[Test] The latest run of `grep -x 42 answer.txt` on answer.txt failed.");
		told(&app, &chat_id, first);
		assert_eq!(untold(), None, "a run is told once");

		// The next watch counts its runs from one again, and its first run is a new one.
		let _watch = start_test(&app, &chat_id).unwrap();
		while next_run(&mut events, &chat_id).await.is_none() {}
		told(&app, &chat_id, first);
		assert!(untold().is_some_and(|(number, _)| number != first), "hearing of the earlier watch's run says nothing of this one");

		// The teacher's own tool ends the watch in the same turn.
		teacher_may_change_files(&app, &chat_id, &real_path(&folder).unwrap());
		assert!(!test_is_watched(&app, &chat_id) && untold().is_some_and(|(_, note)| note.contains("answer.txt failed.")));

		conclude(&app, &chat_id);
		assert_eq!(untold(), None, "a concluded problem");
		let mut messages = app.stores.chats.get_chat(&chat_id).unwrap()["messages"].items().to_vec();
		let next = json!({ "statement": "s", "file": "answer.txt", "test": "grep -x 42 answer.txt" });
		messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p2", "name": "problem", "arguments": next }] }));
		messages.push(json!({ "role": "toolResult", "toolCallId": "p2", "toolName": "problem", "isError": false }));
		app.stores.chats.save_messages(&chat_id, &messages).unwrap();
		assert_eq!(open_test(&app.stores.chats.get_chat(&chat_id).unwrap()).map(|(call_id, _)| call_id).as_deref(), Some("p2"));
		assert_eq!(untold(), None, "the run was of the problem before");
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
		assert_eq!(handle_chat_input(&app, &chat_id, text("Why does it fail?"), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		let asked = record_with(&app, &chat_id, "Look at line 1.").await;
		let told = "[Test] The latest run of `grep -x 42 answer.txt` on answer.txt failed.";
		assert!(asked.find(told).is_some_and(|note| note < asked.find("Why does it fail?").unwrap()), "the note rides ahead of the message: {asked}");
		assert_eq!(handle_chat_input(&app, &chat_id, text("Is that all?"), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
		assert_eq!(record_with(&app, &chat_id, "Yes.").await.matches(told).count(), 1, "a run is told once");
	}

	#[tokio::test]
	async fn the_latest_run_is_shown_with_its_problem_until_the_problem_ends() {
		let root = scratch_dir("problem-tests-shown");
		let app = test_app(&root);
		let (chat_id, folder) = posed(&app, &root, "sleep 0.3; grep -x 42 answer.txt");
		let shown = || test_shown(&app, &app.stores.chats.get_chat(&chat_id).unwrap(), &chat_id);
		let test = ProblemTest { file: "answer.txt".to_owned(), command: "sleep 0.3; grep -x 42 answer.txt".to_owned() };
		assert_eq!(shown(), Some(TestShown { test: test.clone(), running: false, latest: None }), "posed, never run");

		gs_base::fsx::write_text_atomic(&folder.join("answer.txt"), "41\n").unwrap();
		let mut events = app.events.subscribe();
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		assert_eq!(shown(), Some(TestShown { test: test.clone(), running: true, latest: None }));
		let failed = next_run(&mut events, &chat_id).await.unwrap();
		assert_eq!(shown(), Some(TestShown { test: test.clone(), running: false, latest: Some(failed.clone()) }));

		// The teacher's hearing of it and the watch's end leave it shown.
		told(&app, &chat_id, (watch.watch, 1));
		drop(watch);
		assert_eq!(shown().and_then(|shown| shown.latest), Some(failed.clone()));

		// A run the last terminal's leave stopped is told as stopped, so no view says it still runs.
		let watch = start_test(&app, &chat_id).unwrap();
		assert_eq!(next_run(&mut events, &chat_id).await, None);
		drop(watch);
		assert_eq!(next_told(&mut events, &chat_id).await, TestRunEvent::Stopped);
		assert_eq!(shown(), Some(TestShown { test, running: false, latest: Some(failed) }));

		conclude(&app, &chat_id);
		assert_eq!(shown(), None);
		finish_turn_logged(&app, &chat_id, None);
		assert!(app.turns.tests.lock().latest.is_empty(), "let go with its problem");
	}

	/// Only a Mac opens the file under both spellings.
	#[cfg(target_os = "macos")]
	#[tokio::test]
	async fn a_save_counts_when_the_disk_stores_the_names_accent_apart() {
		let root = scratch_dir("problem-tests-accent");
		let app = test_app(&root);
		let (chat_id, folder) = posed_on(&app, &root, "r\u{e9}sum\u{e9}.py", "true");
		// The change names the file as it was written, not as the problem spells it.
		let stored = folder.join("re\u{301}sume\u{301}.py");
		gs_base::fsx::write_text_atomic(&stored, "1\n").unwrap();
		let _watch = start_test(&app, &chat_id).unwrap();
		gs_base::fsx::write_text_atomic(&stored, "2\n").unwrap();
		let change_counted = || app.turns.tests.lock().watched.get(&chat_id).is_some_and(|watched| watched.changes > 0);
		for _ in 0..200 {
			if change_counted() {
				break;
			}
			clock::sleep(50).await;
		}
		assert!(change_counted(), "the save was not seen within 10 seconds");
	}

	#[test]
	fn a_run_passes_only_on_exit_code_zero_within_the_limit() {
		let line = |code: Option<i32>, timed_out: bool| Ok(LineRun { code, timed_out, output: "out".to_owned(), ms: 7 });
		let end = |line: Result<LineRun, String>| outcome(line).end;
		assert_eq!((end(line(Some(0), false)), end(line(Some(1), false)), end(line(None, false)), end(line(None, true))), (TestEnd::Passed, TestEnd::Failed, TestEnd::Failed, TestEnd::TimedOut));
		assert_eq!(outcome(Err("cannot start /bin/sh".to_owned())), TestRun { end: TestEnd::Failed, ms: 0, output: "cannot start /bin/sh".to_owned() });
	}

	#[test]
	fn begin_watch_skips_spawning_os_watcher_while_changing_and_catches_race() {
		let root = scratch_dir("problem-tests-no-spawn");
		let app = test_app(&root);
		let folder = root.join("code");
		let file = folder.join("answer.txt");
		let problem = ("p1".to_owned(), ProblemTest { file: "answer.txt".to_owned(), command: "true".to_owned() });

		// When changing covers the folder (or its parent or child), no watcher is created or installed.
		for changing_folder in [folder.clone(), root.to_path_buf(), folder.join("sub")] {
			app.turns.tests.lock().changing.insert("chat_other".to_owned(), changing_folder);
			let mut spawned = 0usize;
			let started = begin_watch(&app, "chat_1", problem.clone(), file.clone(), folder.clone(), |_, _, _, _| {
				spawned += 1;
				None
			});
			assert_eq!((started, spawned, app.turns.tests.lock().started), (None, 0, 0));
			assert!(app.turns.tests.lock().watched.is_empty());
			app.turns.tests.lock().changing.clear();
		}

		// A fresh watch invokes the watcher builder once; joining it invokes nothing.
		let mut spawned = 0usize;
		let first = begin_watch(&app, "chat_1", problem.clone(), file.clone(), folder.clone(), |_, _, _, _| {
			spawned += 1;
			None
		});
		let joined = begin_watch(&app, "chat_1", problem.clone(), file.clone(), folder.clone(), |_, _, _, _| {
			spawned += 1;
			None
		});
		assert_eq!((first, joined, spawned), (Some((1, false)), Some((1, false)), 1));
		assert_eq!(app.turns.tests.lock().watched.get("chat_1").map(|watched| watched.holders), Some(2));
		app.turns.tests.lock().watched.clear();

		// If changing begins while the OS watcher is being created, the final check under lock refuses it.
		let mut spawned = 0usize;
		let raced = begin_watch(&app, "chat_1", problem, file, folder.clone(), |app, _, _, _| {
			spawned += 1;
			app.turns.tests.lock().changing.insert("chat_other".to_owned(), folder.clone());
			None
		});
		assert_eq!((raced, spawned), (None, 1));
		assert!(app.turns.tests.lock().watched.is_empty());
	}
}
