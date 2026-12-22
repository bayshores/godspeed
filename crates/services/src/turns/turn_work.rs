//! What the teacher does in a chat's running turn, for the desk (`lesson_work`): why the turn
//! runs, its steps, the space file it is reading, and the permission questions and background jobs
//! waiting for the learner. A step comes from a godspeed tool call, one of the agent's own tools,
//! or the PDF reader's progress. Made when the turn begins and dropped when it ends, so a restart
//! loses it with the turn. Every change goes out as "lesson-work". Every turn is also the teacher's
//! round of work, which Follow's slip shows (`teacher_work`): its beginning, each step and its end
//! also go out as "teacher-work".

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use gs_base::events::EventKind;
use gs_base::{clock, ids};
use gs_core::contracts::space::base_name;
use gs_core::messages::chat_record::topic_title_from_plan;
use gs_core::session::jobs::{JobKind, job_status_line};
use gs_core::session::lesson_steps::{LessonCall, lesson_call, pdf_progress};
use gs_core::session::teacher_steps::{TeacherStep, keep_step, own_tool_input_step};
use gs_core::session::turn_cause::TurnCause;
use gs_engine::turn::events::{AgentEvent, Listener};
use gs_engine::turn::session_turn::{DeskEvent, DeskListener};
use gs_json::{Json, json};

use super::desk_files::{path_reading_in_space, step_reading};
use super::step_names::AppStepNames;
use super::{active_turns, approvals};
use crate::App;

pub(super) struct TurnWork {
	cause: TurnCause,
	/// When the turn began.
	since: i64,
	/// The assistant has started streaming text after its latest step.
	writing: bool,
	/// The space file id the teacher is actively reading right now, if any.
	reading_file_id: Option<String>,
	/// Oldest first.
	steps: VecDeque<WorkStep>,
}

impl TurnWork {
	pub(super) fn new(cause: TurnCause) -> TurnWork {
		TurnWork { cause, since: clock::now_ms(), writing: false, reading_file_id: None, steps: VecDeque::new() }
	}

	pub(super) fn since(&self) -> i64 {
		self.since
	}
}

/// One step of a running turn.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkStep {
	pub id: String,
	/// When it was taken, in ms.
	pub at: i64,
	pub text: String,
	/// The file and place it reads: `{name, path, kind, from, to, page}`.
	pub reads: Option<Json>,
	/// The space's file it read, which a press on the step opens.
	pub opens: Option<StepOpens>,
}

/// A file of a space at the 1-based page a step read; page 1 for a file without pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOpens {
	pub space_id: String,
	pub file_id: String,
	pub page: usize,
}

/// The file a step's `link` names. The link can carry a passage's number in place of a page, so the
/// page comes from what the step `reads`.
fn step_opens(link: &Json, reads: Option<&Json>) -> Option<StepOpens> {
	let id = |key: &str| link[key].as_str().filter(|id| !id.is_empty()).map(str::to_owned);
	let page = reads.and_then(|r| r["page"].as_i64()).and_then(|page| usize::try_from(page).ok());
	Some(StepOpens { space_id: id("spaceId")?, file_id: id("fileId")?, page: page.unwrap_or(1) })
}

/// Tells the window the lesson's work changed, and whether it waits for the learner to allow
/// something (for its turn, a plan card, or one of its jobs), which lights the strip's "needs you" on any page.
pub(crate) fn lesson_work_changed(app: &App, chat_id: &str) {
	let asking = approvals::has_pending(app, chat_id);
	app.events.emit(EventKind::LessonWork, json!({ "chatId": chat_id, "asking": asking }));
}

/// Changes the running turn's work; the window hears when `change` says it changed anything.
fn update(app: &App, chat_id: &str, change: impl FnOnce(&mut TurnWork) -> bool) {
	let done = active_turns::with_work_mut(app, chat_id, change).unwrap_or(false);
	if done {
		lesson_work_changed(app, chat_id);
	}
}

/// Tells views a turn's desk work started or ended.
pub(super) fn notify_turn_changed(app: &App, chat_id: &str) {
	lesson_work_changed(app, chat_id);
	round_changed(app);
}

/// Tells the window the teacher's round of work changed.
fn round_changed(app: &App) {
	app.events.emit(EventKind::TeacherWork, json!({}));
}

/// Clears `reading_file_id` when set, notifying the lesson view so the file-read pulse stops.
fn clear_reading(app: &App, chat_id: &str) {
	update(app, chat_id, |work| work.reading_file_id.take().is_some());
}

/// One step: its words and the file and place it reads.
fn note_step(app: &App, chat_id: &str, step: TeacherStep, reads: Option<Json>) {
	let reading_file_id = reads
		.as_ref()
		.and_then(|r| r["fileId"].as_str())
		.or_else(|| step.link.as_ref().and_then(|l| l["fileId"].as_str()))
		.filter(|id| !id.is_empty())
		.map(str::to_owned);
	let opens = step.link.as_ref().and_then(|link| step_opens(link, reads.as_ref()));
	let taken = WorkStep { id: ids::uuid_hex("step", 12), at: clock::now_ms(), text: step.text, reads, opens };
	let mut noted = false;
	update(app, chat_id, |work| {
		work.writing = false;
		work.reading_file_id = reading_file_id;
		keep_step(&mut work.steps, taken);
		noted = true;
		true
	});
	if noted {
		round_changed(app);
	}
}

/// True when the assistant's latest content block is visible reply text (not a tool call).
fn writing_reply_text(msg: &Json) -> Option<bool> {
	if msg["role"].as_str() != Some("assistant") {
		return None;
	}
	let last = msg["content"].items().last()?;
	Some(last["type"].as_str() == Some("text") && !last["text"].str_or_empty().trim().is_empty())
}

/// Switches `writing` for a running turn and tells the window only when it changes.
/// When text streaming starts (`writing == true`), clears `reading_file_id` immediately.
fn set_writing(app: &App, chat_id: &str, writing: bool) {
	let (writing_changed, reading_changed) = active_turns::with_work_mut(app, chat_id, |work| {
		let reading_changed = writing && work.reading_file_id.take().is_some();
		let writing_changed = work.writing != writing;
		work.writing = writing;
		(writing_changed, reading_changed)
	})
	.unwrap_or((false, false));
	if reading_changed {
		lesson_work_changed(app, chat_id);
	}
	if writing_changed {
		round_changed(app);
	}
}

/// Replaces a chat's blank, generic, or space-duplicate title with the first distinct topic in its
/// study plan. Returns `true` when the chat was renamed.
pub(crate) fn sync_chat_title_from_plan(app: &App, chat_id: &str) -> bool {
	let Some(chat) = app.stores.chats.get_chat(chat_id) else { return false };
	let Some(tree) = chat.get("tree").filter(|t| !t.is_null()) else { return false };
	let space_name = chat["spaceId"]
		.as_str()
		.and_then(|id| app.stores.spaces.get_space(id))
		.and_then(|space| space["name"].as_str().map(str::to_owned));
	let Some(topic) = topic_title_from_plan(chat["title"].str_or_empty(), space_name.as_deref(), tree) else {
		return false;
	};
	match app.stores.chats.rename_chat(chat_id, &topic) {
		Ok(_) => true,
		Err(err) => {
			eprintln!("[chat {chat_id}] could not update title from plan: {err}");
			false
		}
	}
}

/// Hears the turn run godspeed's tools: a step per tool call, or a plan update.
pub(super) fn listener(app: &Arc<App>, chat_id: &str, space_id: Option<&str>) -> Listener {
	let (app, chat_id, space_id) = (Arc::downgrade(app), chat_id.to_owned(), space_id.map(str::to_owned));
	Arc::new(move |event: &AgentEvent| {
		let Some(app) = app.upgrade() else { return };
		match event {
			AgentEvent::MessageStart(msg) | AgentEvent::MessageUpdate(msg) => {
				if let Some(writing) = writing_reply_text(msg) {
					set_writing(&app, &chat_id, writing);
				}
			}
			AgentEvent::ToolExecutionStart { tool_name, args, .. } => match lesson_call(tool_name, args, space_id.as_deref(), &AppStepNames(&app)) {
				Some(LessonCall::Plan(_)) => {
					set_writing(&app, &chat_id, false);
					update(&app, &chat_id, |work| {
						work.reading_file_id = None;
						true
					});
				}
				Some(LessonCall::Step(step)) => {
					let reads = step_reading(&app, tool_name, args, space_id.as_deref());
					note_step(&app, &chat_id, step, reads);
				}
				Some(LessonCall::Quiet) | None => {
					set_writing(&app, &chat_id, false);
					clear_reading(&app, &chat_id);
				}
			},
			AgentEvent::ToolExecutionEnd { tool_name, is_error, .. } => {
				clear_reading(&app, &chat_id);
				if !*is_error && tool_name == "plan_init" {
					sync_chat_title_from_plan(&app, &chat_id);
				}
				if !*is_error && matches!(tool_name.as_str(), "plan_init" | "plan_update" | "post_problems" | "topic_done") {
					app.events.emit(EventKind::RecordChanged, json!({ "chatId": &chat_id }));
				}
			}
			AgentEvent::TurnEnd | AgentEvent::AgentEnd { .. } => {
				clear_reading(&app, &chat_id);
			}
			_ => {}
		}
	})
}

/// Hears what the turn's agent does besides godspeed's tools: it runs one of its own tools (a
/// step; a file it reads shows on the desk).
pub(super) fn desk_listener(app: &Arc<App>, chat_id: &str) -> DeskListener {
	let (app, chat_id) = (Arc::downgrade(app), chat_id.to_owned());
	Arc::new(move |event: &DeskEvent| {
		let Some(app) = app.upgrade() else { return };
		match event {
			DeskEvent::OwnTool { name, input } => {
				let Some(step) = own_tool_input_step(name, input) else { return };
				let read = input["file_path"].as_str().filter(|_| name == "Read");
				// Only a file that is there lays its page on the desk: a read that fails leaves the page it had.
				let reads = read
					.and_then(|path| {
						let space_id = app.stores.chats.chat_summary(&chat_id).and_then(|chat| chat["spaceId"].as_str().map(str::to_owned));
						path_reading_in_space(&app, space_id.as_deref(), path, None, None, None)
					})
					.filter(|reads| Path::new(reads["path"].str_or_empty()).is_file());
				note_step(&app, &chat_id, step, reads);
			}
		}
	})
}

/// A job's new activity line: the PDF reader's progress is a step on its lesson's desk while a
/// turn runs, and notifies the lesson window when idle so its background job status updates live.
pub(super) fn job_activity(app: &App, job_id: &str, line: &str) {
	let Some(job) = app.stores.jobs.get_job(job_id) else { return };
	let chat_id = job["chatId"].str_or_empty();
	if chat_id.is_empty() {
		return;
	}
	if job["kind"].as_str() == Some(JobKind::Pdf.name())
		&& let Some(path) = job["input"]["path"].as_str().map(gs_base::text::trim).filter(|p| !p.is_empty())
		&& let Some((step, page)) = pdf_progress(line, base_name(path))
		&& active_turns::is_turn_running(app, chat_id)
	{
		let space_id = app.stores.chats.chat_summary(chat_id).and_then(|chat| chat["spaceId"].as_str().map(str::to_owned));
		note_step(app, chat_id, step, path_reading_in_space(app, space_id.as_deref(), path, None, None, page));
		return;
	}
	lesson_work_changed(app, chat_id);
}

/// A running background job of a lesson, for its live status row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningJob {
	pub id: String,
	pub kind: String,
	pub line: String,
}

/// Running background jobs for `chat_id`, oldest first.
fn running_jobs(app: &App, chat_id: &str) -> Vec<RunningJob> {
	let mut jobs: Vec<Arc<Json>> = app.stores.jobs.list_jobs(chat_id).into_iter().filter(|j| j["status"].as_str() == Some("running")).collect();
	jobs.sort_by(|a, b| gs_base::locale::compare(a["createdAt"].str_or_empty(), b["createdAt"].str_or_empty()));
	jobs.into_iter().map(|job| RunningJob { id: job["id"].str_or_empty().to_owned(), kind: job["kind"].str_or_empty().to_owned(), line: job_status_line(&job) }).collect()
}

/// The running turn's steps and waiting approval cards for one chat, read purely from memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveTurnWork {
	/// `(id, text)` of each non-empty step in the running turn, oldest first.
	pub steps: Vec<(String, String)>,
	/// Waiting permission and plan cards from the running turn and any background jobs, oldest first.
	pub approvals: Vec<Json>,
}

/// Reads the chat's live turn steps and waiting approval cards from memory, without touching disk.
pub fn live_turn_work(app: &App, chat_id: &str) -> LiveTurnWork {
	let approvals = approvals::cards_for(app, chat_id);
	let steps = active_turns::with_work(app, chat_id, |work| work.steps.iter().filter(|step| !step.text.is_empty()).map(|step| (step.id.clone(), step.text.clone())).collect())
	.unwrap_or_default();
	LiveTurnWork { steps, approvals }
}

/// The work of a lesson for its desk. The running turn's part is empty with no turn; running
/// background jobs and their permission questions are there with no turn too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LessonWorkSnapshot {
	/// Why the running turn runs; None with no turn.
	pub cause: Option<TurnCause>,
	pub steps: Vec<WorkStep>,
	/// Waiting permission and plan cards, oldest first.
	pub approvals: Vec<Json>,
	pub jobs: Vec<RunningJob>,
	/// The space file the teacher reads right now.
	pub reading_file_id: Option<String>,
}

/// The work of a lesson; None for an unknown lesson.
pub fn lesson_work(app: &App, chat_id: &str) -> Option<LessonWorkSnapshot> {
	app.stores.chats.chat_summary(chat_id)?;
	let approvals = approvals::cards_for(app, chat_id);
	let jobs = running_jobs(app, chat_id);
	let (cause, steps, reading_file_id) = active_turns::with_work(app, chat_id, |work| (Some(work.cause), work.steps.iter().cloned().collect(), work.reading_file_id.clone())).unwrap_or_default();
	Some(LessonWorkSnapshot { cause, steps, approvals, jobs, reading_file_id })
}

/// The teacher's round of work, which Follow's slip shows: the newest running turn.
#[derive(Clone, Debug, PartialEq)]
pub struct TeacherWorkSnapshot {
	pub chat_id: String,
	/// When the turn began, in ms.
	pub since: i64,
	/// The reply's words stream after its latest step.
	pub writing: bool,
	pub steps: Vec<WorkStep>,
}

/// The teacher's round of work across all running turns; None while no turn runs.
pub fn teacher_work(app: &App) -> Option<TeacherWorkSnapshot> {
	active_turns::with_newest_work(app, |chat_id, work| TeacherWorkSnapshot { chat_id: chat_id.to_owned(), since: work.since, writing: work.writing, steps: work.steps.iter().cloned().collect() })
}

#[cfg(test)]
mod tests {
	use gs_base::events::Event;
	use gs_core::session::teacher_steps::STEPS_MAX;
	use gs_runtime::Ask;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::active_turns::begin_turn;
	use crate::turns::approvals::{answer_approval, approve_turn};

	fn told(events: &mut tokio::sync::mpsc::UnboundedReceiver<Event>) -> Vec<Json> {
		std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::LessonWork).map(|e| e.payload).collect()
	}

	/// How many "teacher-work" events went out since the last look.
	fn round_told(events: &mut tokio::sync::mpsc::UnboundedReceiver<Event>) -> usize {
		std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::TeacherWork).count()
	}

	fn step(text: &str) -> TeacherStep {
		TeacherStep { text: text.to_owned(), link: None }
	}

	fn lesson_work_steps(app: &App, chat_id: &str) -> Vec<WorkStep> {
		active_turns::with_work(app, chat_id, |work| work.steps.iter().cloned().collect()).unwrap_or_default()
	}

	#[test]
	fn a_turn_s_work_lasts_as_long_as_the_turn_and_two_lessons_stay_apart() {
		let root = scratch_dir("turn-work");
		let app = test_app(&root);
		let lesson = |title: &str| app.stores.chats.create_chat(title, Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let (a, b) = (lesson("Pointers"), lesson("Sets"));
		let mut events = app.events.subscribe();
		assert_eq!(lesson_work(&app, &a), Some(LessonWorkSnapshot::default()));
		assert_eq!(lesson_work(&app, "chat_gone"), None);

		let guard_a = begin_turn(&app, &a, TurnCause::First).unwrap();
		let guard_b = begin_turn(&app, &b, TurnCause::First).unwrap();
		note_step(&app, &a, step("Looking at CSE 29"), None);
		let not_asking = |chat: &str| json!({ "chatId": chat, "asking": false });
		assert_eq!(told(&mut events), [not_asking(&a), not_asking(&b), not_asking(&a)], "begun twice, one step");
		let work = lesson_work(&app, &a).unwrap();
		assert_eq!(work.cause, Some(TurnCause::First));
		assert_eq!(work.steps[0].text, "Looking at CSE 29");
		assert_eq!(work.steps[0].reads, None);
		let other = lesson_work(&app, &b).unwrap();
		assert_eq!(other.steps.len(), 0, "the other lesson's turn is its own");

		drop(guard_a);
		assert_eq!(lesson_work(&app, &a).unwrap().cause, None);
		assert!(told(&mut events).contains(&not_asking(&a)), "its end is told");
		note_step(&app, &a, step("Late"), None);
		assert!(lesson_work(&app, &a).unwrap().steps.is_empty(), "a step after the turn is dropped");
		drop(guard_b);
	}

	#[test]
	fn a_turn_is_the_teacher_s_round_with_the_desk_s_steps_until_it_ends() {
		let root = scratch_dir("turn-work-round");
		let app = test_app(&root);
		let mut events = app.events.subscribe();
		assert_eq!(teacher_work(&app), None);

		let began = clock::now_ms();
		let guard = begin_turn(&app, "chat_talk", TurnCause::First).unwrap();
		let link = json!({ "spaceId": "spc_1", "fileId": "f_1", "name": "HW7.pdf", "range": "p. 1" });
		note_step(&app, "chat_talk", TeacherStep { text: "Reading HW7.pdf, page 1".to_owned(), link: Some(link) }, None);
		let round = teacher_work(&app).unwrap();
		assert_eq!((round.chat_id.as_str(), round.writing), ("chat_talk", false));
		assert!(round.since >= began, "{round:?}");
		let on_desk = lesson_work_steps(&app, "chat_talk");
		assert_eq!(round.steps, on_desk, "the desk's steps");
		assert_eq!(round.steps[0].text, "Reading HW7.pdf, page 1");
		assert_eq!(active_turns::with_work(&app, "chat_talk", |work| work.reading_file_id.clone()).flatten().as_deref(), Some("f_1"));

		for n in 0..STEPS_MAX + 4 {
			note_step(&app, "chat_talk", step(&format!("Step {n}")), None);
		}
		let kept = teacher_work(&app).unwrap().steps;
		assert_eq!((kept.len(), kept[0].text.as_str()), (STEPS_MAX, "Step 4"), "the last forty");

		let listen = listener(&app, "chat_talk", None);
		listen(&AgentEvent::MessageStart(json!({ "role": "assistant", "content": [{ "type": "text", "text": "   " }] })));
		assert_eq!(teacher_work(&app).map(|round| round.writing), Some(false), "blank text does not mark writing");
		listen(&AgentEvent::MessageStart(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Here is what changed." }] })));
		assert_eq!(teacher_work(&app).map(|round| round.writing), Some(true), "one-chunk assistant MessageStart marks writing");
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Here is what changed." }, { "type": "toolCall", "id": "c_next" }] })));
		assert_eq!(teacher_work(&app).map(|round| round.writing), Some(false), "a trailing tool call clears writing even when earlier text stays in content");
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Done!" }] })));
		assert_eq!(teacher_work(&app).map(|round| round.writing), Some(true));
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_next".to_owned(), tool_name: "list_spaces".to_owned(), args: json!({}) });
		assert_eq!(teacher_work(&app).map(|round| round.writing), Some(false), "a new tool call clears writing");

		drop(guard);
		assert_eq!(teacher_work(&app), None);
		assert_eq!(round_told(&mut events), STEPS_MAX + 4 + 3 + 4, "began, each step, writing on, trailing toolCall off, writing on, next step (clears writing), ended");
	}

	#[test]
	fn a_file_read_step_opens_its_file_at_the_page_read() {
		let root = scratch_dir("turn-work-opens");
		let app = test_app(&root);
		let guard = begin_turn(&app, "chat_talk", TurnCause::First).unwrap();
		let read = |link: Json, reads: Option<Json>| note_step(&app, "chat_talk", TeacherStep { text: "Reading HW7.pdf".to_owned(), link: Some(link) }, reads);
		read(json!({ "spaceId": "spc_1", "fileId": "f_1", "name": "HW7.pdf", "passage": 12 }), Some(json!({ "kind": "pdf", "page": 7, "fileId": "f_1" })));
		read(json!({ "spaceId": "spc_1", "fileId": "f_2", "name": "Week 7.md", "range": "lines 3-9" }), Some(json!({ "kind": "text", "page": null, "fileId": "f_2" })));
		note_step(&app, "chat_talk", step("Looking at your spaces"), None);
		let opens: Vec<_> = teacher_work(&app).unwrap().steps.into_iter().map(|step| step.opens).collect();
		let file = |file_id: &str, page| Some(StepOpens { space_id: "spc_1".to_owned(), file_id: file_id.to_owned(), page });
		assert_eq!(opens, [file("f_1", 7), file("f_2", 1), None], "the page read, not the passage's number; a file without pages at its start; no file, nothing to open");
		drop(guard);
	}

	#[test]
	fn the_round_is_the_newest_turn_that_still_runs() {
		let root = scratch_dir("turn-work-rounds");
		let app = test_app(&root);
		let guard_a = begin_turn(&app, "chat_a", TurnCause::First).unwrap();
		note_step(&app, "chat_a", step("Looking at your spaces"), None);
		clock::advance(5);
		let guard_b = begin_turn(&app, "chat_b", TurnCause::Message).unwrap();
		let round = teacher_work(&app).unwrap();
		assert_eq!((round.chat_id.as_str(), round.steps.len()), ("chat_b", 0), "a new turn begins a new round");
		drop(guard_b);
		let round = teacher_work(&app).unwrap();
		assert_eq!((round.chat_id.as_str(), round.steps[0].text.as_str()), ("chat_a", "Looking at your spaces"), "the turn that still runs is the round again");
		drop(guard_a);
		assert_eq!(teacher_work(&app), None);
	}

	#[tokio::test]
	async fn a_permission_question_is_a_card_in_the_teacher_s_name_until_it_is_answered() {
		let root = scratch_dir("turn-work-approval");
		let app = test_app(&root);
		app.stores.settings.write_settings(&json!({ "version": 2, "general": { "teacherName": "Zed" } })).unwrap();
		let chat = app.stores.chats.create_chat("Files", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let guard = begin_turn(&app, &chat, TurnCause::Message).unwrap();
		let mut events = app.events.subscribe();
		let waiting = approve_turn(&app, chat.clone())(Ask::Tool { name: "Read".to_owned(), input: json!({ "file_path": "/h/notes/week 3.md" }) });
		let cards = lesson_work(&app, &chat).unwrap().approvals;
		let id = cards[0]["id"].str_or_empty().to_owned();
		assert_eq!(cards, [json!({ "id": id, "kind": "permission", "text": "Zed wants to read this file.", "subject": { "kind": "file", "text": "week 3.md" } })]);
		assert!(answer_approval(&app, &chat, &id, true, None, None));
		assert!(waiting.await.allow);
		assert!(lesson_work(&app, &chat).unwrap().approvals.is_empty());
		assert_eq!(told(&mut events), [json!({ "chatId": chat, "asking": true }), json!({ "chatId": chat, "asking": false })], "the strip hears it wait and go");
		drop(guard);
	}

	#[test]
	fn the_agent_s_own_read_lays_the_page_only_of_a_file_that_is_there() {
		let root = scratch_dir("turn-work-own-read");
		let app = test_app(&root);
		let notes = root.join("notes.md");
		gs_base::fsx::write_text_atomic(&notes, "# Notes").unwrap();
		let chat = app.stores.chats.create_chat("Files", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let guard = begin_turn(&app, &chat, TurnCause::Message).unwrap();
		let desk = desk_listener(&app, &chat);
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": notes.to_string_lossy() }) });
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": root.join("gone.md").to_string_lossy() }) });
		let steps = lesson_work_steps(&app, &chat);
		assert_eq!((steps[0].text.as_str(), steps[0].reads.as_ref().and_then(|reads| reads["kind"].as_str())), ("Reading notes.md", Some("text")));
		assert_eq!((steps[1].text.as_str(), &steps[1].reads), ("Reading gone.md", &None), "a file that is not there lays no page");
		drop(guard);
	}

	#[test]
	fn the_pdf_reader_s_progress_is_a_step_at_its_page() {
		let root = scratch_dir("turn-work-pdf");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("HW7", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let init = gs_store::jobs::CreateJobInit { kind: "pdf", chat_id: &chat, tool_call_id: "c1", activity: None, input: Some(json!({ "path": "/a/HW7.pdf", "question": "q" })) };
		let job = app.stores.jobs.create_job(&init).unwrap()["id"].str_or_empty().to_owned();
		let guard = begin_turn(&app, &chat, TurnCause::Message).unwrap();
		job_activity(&app, &job, "reading pdf");
		job_activity(&app, &job, "pdf_render: 4 @150dpi");
		let steps = lesson_work_steps(&app, &chat);
		assert_eq!(steps.len(), 1);
		assert_eq!(steps[0].text, "Looking closely at page 4 of HW7.pdf");
		assert_eq!(steps[0].reads, Some(json!({ "name": "HW7.pdf", "path": "/a/HW7.pdf", "kind": "pdf", "from": null, "to": null, "page": 4 })));
		drop(guard);

		// Once the main turn ends, the running PDF job still reports through the lesson's jobs and notifies the window.
		let mut events = app.events.subscribe();
		app.stores.jobs.update_job(&job, &json!({ "activity": "pdf_render: 29 @150dpi" })).unwrap();
		job_activity(&app, &job, "pdf_render: 29 @150dpi");
		let idle = lesson_work(&app, &chat).unwrap();
		assert_eq!(idle.cause, None);
		assert_eq!(idle.jobs, [RunningJob { id: job, kind: "pdf".to_owned(), line: "Looking closely at page 29 of HW7.pdf".to_owned() }]);
		assert!(!told(&mut events).is_empty(), "idle pdf job activity still notifies the lesson");
	}

	#[test]
	fn reading_file_id_tracks_space_file_reads_and_clears_on_tool_end_writing_and_turn_end() {
		let root = scratch_dir("turn-work-reading-id");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
		let added_md = crate::spaces::add_copied_file(&app, &space_id, "Week 7.md", b"# Pointers").unwrap();
		let md_id = added_md["id"].str_or_empty().to_owned();
		let added_pdf = crate::spaces::add_copied_file(&app, &space_id, "HW7.pdf", b"%PDF-1.4").unwrap();
		let pdf_id = added_pdf["id"].str_or_empty().to_owned();
		let space = app.stores.spaces.get_space(&space_id).unwrap();
		let md_path = crate::spaces::space_card::readable_path(&app, &space, &added_md).unwrap();
		let pdf_path = crate::spaces::space_card::readable_path(&app, &space, &added_pdf).unwrap();

		let chat = app.stores.chats.create_chat("Pointers", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let guard = begin_turn(&app, &chat, TurnCause::Message).unwrap();
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, None);

		// 1. Space file read via godspeed `read` sets readingFileId; ToolExecutionEnd clears it.
		let listen = listener(&app, &chat, Some(&space_id));
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_read".to_owned(), tool_name: "read".to_owned(), args: json!({ "path": md_path }) });
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, Some(md_id.clone()));
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_read".to_owned(), tool_name: "read".to_owned(), output: None, is_error: false });
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, None);

		// 2. Space file read via `read_passage` sets readingFileId; first text delta clears it.
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_pass".to_owned(), tool_name: "read_passage".to_owned(), args: json!({ "file_id": pdf_id, "range": "p. 2" }) });
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, Some(pdf_id.clone()));
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Look at page 2." }] })));
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, None);

		// 3. Agent's own Read on a space file sets readingFileId; set_writing(true) clears it.
		let desk = desk_listener(&app, &chat);
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": md_path }) });
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, Some(md_id.clone()));
		set_writing(&app, &chat, true);
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, None);

		// 4. PDF job progress on a space PDF sets readingFileId; turn end clears it.
		let init = gs_store::jobs::CreateJobInit { kind: "pdf", chat_id: &chat, tool_call_id: "c_pdf", activity: None, input: Some(json!({ "path": pdf_path, "question": "q" })) };
		let job = app.stores.jobs.create_job(&init).unwrap()["id"].str_or_empty().to_owned();
		job_activity(&app, &job, "pdf_render: 2 @150dpi");
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, Some(pdf_id.clone()));
		drop(guard);
		assert_eq!(lesson_work(&app, &chat).unwrap().reading_file_id, None);
	}

	#[test]
	fn plan_tools_emit_record_changed_mid_turn_on_success_only() {
		let root = scratch_dir("turn-work-plan-record-changed");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("Bayes", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let guard = begin_turn(&app, &chat, TurnCause::First).unwrap();
		let mut events = app.events.subscribe();
		let listen = listener(&app, &chat, None);

		for tool in ["plan_init", "plan_update", "post_problems", "topic_done"] {
			listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_plan".to_owned(), tool_name: tool.to_owned(), output: None, is_error: false });
		}
		// Failed plan calls and unrelated tools emit no RecordChanged.
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_fail".to_owned(), tool_name: "plan_init".to_owned(), output: None, is_error: true });
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_read".to_owned(), tool_name: "read".to_owned(), output: None, is_error: false });

		let record_events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::RecordChanged).collect();
		assert_eq!(record_events.len(), 4);
		assert!(record_events.iter().all(|e| e.payload["chatId"] == json!(chat)));
		drop(guard);
	}

	#[test]
	fn plan_init_renames_duplicate_chat_to_first_distinct_topic_and_preserves_custom_titles() {
		let root = scratch_dir("turn-work-plan-title");
		let app = test_app(&root);
		let space_id = app.stores.spaces.create_space(&json!({ "name": "Machine Learning" })).unwrap()["id"].str_or_empty().to_owned();
		let dup = app.stores.chats.create_chat("Machine Learning", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let custom = app.stores.chats.create_chat("My exam prep", Some("study"), Some(&space_id), None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let tree = json!({
			"nodes": [
				{ "id": "intro", "title": "Machine Learning" },
				{ "id": "vecs", "title": "Vectors and matrices" },
				{ "id": "grad", "title": "Gradient descent" },
			],
			"edges": [{ "from": "intro", "to": "vecs" }, { "from": "vecs", "to": "grad" }],
		});
		app.stores.chats.save_tree(&dup, &tree).unwrap();
		app.stores.chats.save_tree(&custom, &tree).unwrap();

		let listen_dup = listener(&app, &dup, Some(&space_id));
		listen_dup(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_plan_dup".to_owned(), tool_name: "plan_init".to_owned(), output: None, is_error: false });
		assert_eq!(app.stores.chats.get_chat(&dup).unwrap()["title"].as_str(), Some("Vectors and matrices"));

		let listen_custom = listener(&app, &custom, Some(&space_id));
		listen_custom(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_plan_custom".to_owned(), tool_name: "plan_init".to_owned(), output: None, is_error: false });
		assert_eq!(app.stores.chats.get_chat(&custom).unwrap()["title"].as_str(), Some("My exam prep"));
	}

	#[tokio::test]
	async fn live_turn_work_reads_steps_and_approvals_purely_from_memory() {
		let root = scratch_dir("turn-work-live-memory");
		let app = test_app(&root);
		let chat = "chat_not_on_disk";
		assert_eq!(lesson_work(&app, chat), None, "disk-backed lesson_work returns None when the chat file is absent");
		assert_eq!(live_turn_work(&app, chat), LiveTurnWork::default());

		let guard = begin_turn(&app, chat, TurnCause::Message).unwrap();
		note_step(&app, chat, step("Reading notes.md"), None);
		let _waiting = approve_turn(&app, chat.to_owned())(Ask::Tool { name: "Bash".to_owned(), input: json!({ "command": "ls" }) });

		let live = live_turn_work(&app, chat);
		assert_eq!(live.steps.len(), 1);
		assert_eq!(live.steps[0].1, "Reading notes.md");
		assert_eq!(live.approvals.len(), 1);
		assert!(live.approvals[0]["id"].as_str().is_some_and(|id| id.starts_with("approval_")));
		assert_eq!(lesson_work(&app, chat), None, "still absent on disk");
		drop(guard);
		assert_eq!(live_turn_work(&app, chat), LiveTurnWork::default());
	}
}
