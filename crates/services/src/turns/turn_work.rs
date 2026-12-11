//! What the teacher does in a chat's running turn, for the desk (`lesson_work`): why the turn
//! runs, whether the agent took it, its plan, its steps and the permission questions waiting for
//! the learner. A step comes from a godspeed tool call, one of the agent's own tools, or the PDF
//! reader's progress. Made when the turn begins and dropped when it ends, so a restart loses it
//! with the turn. Every change goes out as "lesson-work". Every turn is also the teacher's round
//! of work, which Follow's slip shows (`teacher_work`): its beginning, each step and its end also
//! go out as "teacher-work".

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Weak};

use gs_base::events::EventKind;
use gs_base::{clock, ids, time};
use gs_core::contracts::space::base_name;
use gs_core::session::approval_card::approval_card;
use gs_core::session::jobs::{JobKind, job_status_line};
use gs_core::session::lesson_steps::{LessonCall, lesson_call, pdf_progress};
use gs_core::session::teacher_steps::{TeacherStep, keep_step, own_tool_input_step, step_head};
use gs_core::session::turn_cause::TurnCause;
use gs_engine::turn::events::{AgentEvent, Listener};
use gs_engine::turn::session_turn::{DeskEvent, DeskListener};
use gs_json::{Json, Obj, json};
use tokio::sync::oneshot;

use super::desk_files::{desk_files, path_reading_in_space, step_reading};
use super::step_names::AppStepNames;
use crate::App;
use crate::app::settings_record::teacher_name;
use crate::jobs::asks::{AskedOn, asks_on};

/// The learner's answer to an interactive Plan Card proposed by `propose_plan`.
#[derive(Debug, PartialEq)]
pub(crate) enum PlanAnswer {
	Approved { selected_ids: Option<Vec<String>> },
	Alternative { message: String },
	Cancelled,
}

struct WaitingPlan {
	id: String,
	card: Json,
	reply: oneshot::Sender<PlanAnswer>,
}

pub(super) struct TurnWork {
	cause: TurnCause,
	/// When the turn began.
	since: i64,
	/// The assistant has started streaming text after its latest step.
	writing: bool,
	/// The space file id the teacher is actively reading right now, if any.
	reading_file_id: Option<String>,
	plan: Option<Json>,
	/// Oldest first.
	steps: VecDeque<Step>,
	/// `{id, kind, text, subject}`, oldest first.
	approvals: Vec<Json>,
	/// Interactive Plan Cards waiting for the learner's response, oldest first.
	plan_approvals: Vec<WaitingPlan>,
}

struct Step {
	/// `{id, at, text, call, reads}`, as the desk reads it.
	desk: Json,
	/// A file read's place, which only Follow's slip links.
	link: Option<Json>,
}

/// Tells the window the lesson's work changed, and whether it waits for the learner to allow
/// something (for its turn, a plan card, or one of its jobs), which lights the strip's "needs you" on any page.
pub(crate) fn lesson_work_changed(app: &App, chat_id: &str) {
	let turn_asks = app
		.turns
		.work
		.lock()
		.get(chat_id)
		.is_some_and(|work| !work.approvals.is_empty() || !work.plan_approvals.is_empty());
	let asking = turn_asks || !asks_on(app, &AskedOn::Lesson(chat_id.to_owned())).is_empty();
	app.events.emit(EventKind::LessonWork, json!({ "chatId": chat_id, "asking": asking }));
}

/// Changes the running turn's work; the window hears when `change` says it changed anything.
fn update(app: &App, chat_id: &str, change: impl FnOnce(&mut TurnWork) -> bool) {
	let done = app.turns.work.lock().get_mut(chat_id).is_some_and(change);
	if done {
		lesson_work_changed(app, chat_id);
	}
}

/// The turn began, for `cause`.
pub(super) fn begin(app: &App, chat_id: &str, cause: TurnCause) {
	app.turns.work.lock().insert(
		chat_id.to_owned(),
		TurnWork { cause, since: clock::now_ms(), writing: false, reading_file_id: None, plan: None, steps: VecDeque::new(), approvals: Vec::new(), plan_approvals: Vec::new() },
	);
	lesson_work_changed(app, chat_id);
	round_changed(app);
}

/// The turn ended, however it ended.
pub(super) fn end(app: &App, chat_id: &str) {
	if app.turns.work.lock().remove(chat_id).is_none() {
		return;
	}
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

/// One step: its words, the reply's tool call it stands for, the file and place it reads.
fn note_step(app: &App, chat_id: &str, step: TeacherStep, call: Option<&str>, reads: Option<Json>) {
	let reading_file_id = reads
		.as_ref()
		.and_then(|r| r["fileId"].as_str())
		.or_else(|| step.link.as_ref().and_then(|l| l["fileId"].as_str()))
		.filter(|id| !id.is_empty())
		.map(str::to_owned);
	let mut desk = step_head(step.text, clock::now_ms());
	desk.insert("call", call);
	desk.insert("reads", reads);
	let mut noted = false;
	update(app, chat_id, |work| {
		work.writing = false;
		work.reading_file_id = reading_file_id;
		keep_step(&mut work.steps, Step { desk: Json::Obj(desk), link: step.link });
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
	let (writing_changed, reading_changed) = app.turns.work.lock().get_mut(chat_id).map_or((false, false), |work| {
		let reading_changed = writing && work.reading_file_id.take().is_some();
		let writing_changed = work.writing != writing;
		work.writing = writing;
		(writing_changed, reading_changed)
	});
	if reading_changed {
		lesson_work_changed(app, chat_id);
	}
	if writing_changed {
		round_changed(app);
	}
}

/// Hears the turn run godspeed's tools: a step per tool call (its call id with it, so the lesson
/// text leaves out that call's card), or the plan.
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
			AgentEvent::ToolExecutionStart { tool_call_id, tool_name, args } => match lesson_call(tool_name, args, space_id.as_deref(), &AppStepNames(&app)) {
				Some(LessonCall::Plan(plan)) => {
					set_writing(&app, &chat_id, false);
					update(&app, &chat_id, |work| {
						work.plan = Some(plan);
						work.reading_file_id = None;
						true
					});
				}
				Some(LessonCall::Step(step)) => {
					let reads = step_reading(&app, tool_name, args, space_id.as_deref());
					note_step(&app, &chat_id, step, Some(tool_call_id), reads);
				}
				Some(LessonCall::Quiet) | None => {
					set_writing(&app, &chat_id, false);
					clear_reading(&app, &chat_id);
				}
			},
			AgentEvent::ToolExecutionEnd { tool_name, is_error, .. } => {
				clear_reading(&app, &chat_id);
				if !*is_error && matches!(tool_name.as_str(), "plan_init" | "plan_update" | "post_problems" | "topic_done") {
					app.events.emit(EventKind::RecordChanged, json!({ "chatId": &chat_id }));
				}
			}
			AgentEvent::TurnEnd { .. } | AgentEvent::AgentEnd { .. } => {
				clear_reading(&app, &chat_id);
			}
			_ => {}
		}
	})
}

/// A permission question or plan card as the desk shows it: its id plus every field from `approval_card`.
pub(crate) fn approval_view(app: &App, id: &str, ask: &Json) -> Json {
	let card = approval_card(ask, &teacher_name(app));
	let mut out = card.as_obj().cloned().unwrap_or_default();
	out.insert("id", id);
	Json::Obj(out)
}

/// Shows an interactive Plan Card on `chat_id`'s desk and waits until the learner approves,
/// suggests an alternative, cancels, or stops the turn.
pub(crate) async fn await_plan_approval(app: &Arc<App>, chat_id: &str, args: &Json) -> PlanAnswer {
	let mut ask = args.as_obj().cloned().unwrap_or_default();
	ask.insert("kind", "plan");
	let id = ids::uuid_hex("plan", 12);
	let card = approval_view(app, &id, &Json::Obj(ask));
	let (reply, answer) = oneshot::channel();
	let pushed = {
		let mut work_map = app.turns.work.lock();
		if let Some(work) = work_map.get_mut(chat_id) {
			work.plan_approvals.push(WaitingPlan { id: id.clone(), card, reply });
			true
		} else {
			false
		}
	};
	if !pushed {
		return PlanAnswer::Cancelled;
	}
	lesson_work_changed(app, chat_id);
	let _cleanup = PlanCleanup { app: Arc::downgrade(app), chat_id: chat_id.to_owned(), id };
	answer.await.unwrap_or(PlanAnswer::Cancelled)
}

struct PlanCleanup {
	app: Weak<App>,
	chat_id: String,
	id: String,
}

impl Drop for PlanCleanup {
	fn drop(&mut self) {
		let Some(app) = self.app.upgrade() else { return };
		let removed = {
			let mut map = app.turns.work.lock();
			map.get_mut(&self.chat_id).is_some_and(|work| {
				let before = work.plan_approvals.len();
				work.plan_approvals.retain(|p| p.id != self.id);
				work.plan_approvals.len() != before
			})
		};
		if removed {
			lesson_work_changed(&app, &self.chat_id);
		}
	}
}

/// Cancels every waiting Plan Card on `chat_id`'s desk when the turn is stopped.
pub(super) fn cancel_plan_approvals(app: &App, chat_id: &str) {
	let waiting: Vec<WaitingPlan> = {
		let mut map = app.turns.work.lock();
		map.get_mut(chat_id).map(|work| std::mem::take(&mut work.plan_approvals)).unwrap_or_default()
	};
	if waiting.is_empty() {
		return;
	}
	for item in waiting {
		let _ = item.reply.send(PlanAnswer::Cancelled);
	}
	lesson_work_changed(app, chat_id);
}

/// Resolves a waiting Plan Card on `chat_id`'s desk; false if none waits by `id`.
pub(crate) fn answer_plan_approval(app: &App, chat_id: &str, id: &str, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>) -> bool {
	let waiting = {
		let mut map = app.turns.work.lock();
		let Some(work) = map.get_mut(chat_id) else { return false };
		let Some(at) = work.plan_approvals.iter().position(|p| p.id == id) else { return false };
		work.plan_approvals.remove(at)
	};
	let answer = if allow {
		PlanAnswer::Approved { selected_ids }
	} else if let Some(msg) = message.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()) {
		PlanAnswer::Alternative { message: msg }
	} else {
		PlanAnswer::Cancelled
	};
	let _ = waiting.reply.send(answer);
	lesson_work_changed(app, chat_id);
	true
}

/// Hears what the turn's agent does besides godspeed's tools: it runs one of its own tools (a
/// step; a file it reads shows on the desk), a permission question waits or was answered.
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
				note_step(&app, &chat_id, step, None, reads);
			}
			DeskEvent::Approval { id, ask } => {
				let card = approval_view(&app, id, ask);
				update(&app, &chat_id, |work| {
					work.approvals.push(card);
					true
				});
			}
			DeskEvent::ApprovalDone { id } => update(&app, &chat_id, |work| {
				let before = work.approvals.len();
				work.approvals.retain(|a| a["id"].as_str() != Some(id.as_str()));
				work.approvals.len() != before
			}),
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
		&& app.turns.work.lock().contains_key(chat_id)
	{
		let space_id = app.stores.chats.chat_summary(chat_id).and_then(|chat| chat["spaceId"].as_str().map(str::to_owned));
		note_step(app, chat_id, step, None, path_reading_in_space(app, space_id.as_deref(), path, None, None, page));
		return;
	}
	lesson_work_changed(app, chat_id);
}

/// Running background jobs for `chat_id`, oldest first, shaped for the lesson's live status row.
fn running_jobs(app: &App, chat_id: &str) -> Vec<Json> {
	let mut jobs: Vec<Arc<Json>> = app.stores.jobs.list_jobs(chat_id).into_iter().filter(|j| j["status"].as_str() == Some("running")).collect();
	jobs.sort_by(|a, b| gs_base::locale::compare(a["createdAt"].str_or_empty(), b["createdAt"].str_or_empty()));
	jobs.into_iter().map(|job| json!({ "id": job["id"].clone(), "line": job_status_line(&job) })).collect()
}

/// The running turn's steps and waiting approval cards for one chat, read purely from memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveTurnWork {
	/// `(id, text)` of each non-empty step in the running turn, oldest first.
	pub steps: Vec<(String, String)>,
	/// Waiting permission and plan cards from the running turn and any background jobs, oldest first.
	pub approvals: Vec<Json>,
}

/// Combines the running turn's permission and plan cards with any waiting background-job asks.
fn pending_approvals(work: Option<&TurnWork>, job_asks: Vec<Json>) -> Vec<Json> {
	match work {
		Some(work) => {
			let plan_cards: Vec<Json> = work.plan_approvals.iter().map(|p| p.card.clone()).collect();
			[work.approvals.clone(), plan_cards, job_asks].concat()
		}
		None => job_asks,
	}
}

/// Reads the chat's live turn steps and waiting approval cards from memory, without touching disk.
pub fn live_turn_work(app: &App, chat_id: &str) -> LiveTurnWork {
	let job_asks = asks_on(app, &AskedOn::Lesson(chat_id.to_owned()));
	let turns = app.turns.work.lock();
	let work = turns.get(chat_id);
	let steps = work
		.map(|work| {
			work.steps
				.iter()
				.filter_map(|step| {
					let text = step.desk["text"].as_str().filter(|text| !text.is_empty())?;
					Some((step.desk["id"].str_or_empty().to_owned(), text.to_owned()))
				})
				.collect()
		})
		.unwrap_or_default();
	LiveTurnWork { steps, approvals: pending_approvals(work, job_asks) }
}

/// The work of a chat's running turn: `{live, cause, plan, steps, approvals, files, jobs, readingFileId}`;
/// the files, running background jobs and their permission questions go out with no turn too. None for
/// an unknown lesson.
pub fn lesson_work(app: &App, chat_id: &str) -> Option<Json> {
	let lesson = app.stores.chats.chat_summary(chat_id)?;
	let files = desk_files(app, &lesson);
	let job_asks = asks_on(app, &AskedOn::Lesson(chat_id.to_owned()));
	let jobs = running_jobs(app, chat_id);
	let turns = app.turns.work.lock();
	Some(match turns.get(chat_id) {
		Some(work) => {
			let approvals = pending_approvals(Some(work), job_asks);
			json!({ "live": true, "cause": work.cause.name(), "plan": work.plan.clone(), "steps": work.steps.iter().map(|step| step.desk.clone()).collect::<Vec<_>>(), "approvals": approvals, "files": files, "jobs": jobs, "readingFileId": work.reading_file_id.clone() })
		}
		None => json!({ "live": false, "cause": null, "plan": null, "steps": [], "approvals": job_asks, "files": files, "jobs": jobs, "readingFileId": null }),
	})
}

/// A step as Follow's slip reads it: `{id, at, text, link?}`.
fn round_step(step: &Step) -> Json {
	let mut out: Obj = ["id", "at", "text"].into_iter().map(|key| (key, step.desk[key].clone())).collect();
	if let Some(link) = &step.link {
		out.insert("link", link.clone());
	}
	Json::Obj(out)
}

/// The teacher's round of work: `{live, since, chatId, writing, steps: [{id, at,
/// text, link?}]}`, the newest running turn across all active turns.
pub fn teacher_work(app: &App) -> Json {
	let turns = app.turns.work.lock();
	match turns.iter().max_by_key(|(chat_id, work)| (work.since, chat_id.as_str())) {
		Some((chat_id, work)) => json!({ "live": true, "since": time::iso(work.since), "chatId": chat_id.as_str(), "writing": work.writing, "steps": work.steps.iter().map(round_step).collect::<Vec<_>>() }),
		None => json!({ "live": false, "since": null, "writing": false, "steps": [] }),
	}
}

#[cfg(test)]
mod tests {
	use gs_base::events::Event;

	use gs_core::session::teacher_steps::STEPS_MAX;

	use super::*;
	use crate::app::test_support::{scratch_dir, test_app};
	use crate::turns::turn_liveness::{begin_turn, end_turn};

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

	#[test]
	fn a_turn_s_work_lasts_as_long_as_the_turn_and_two_lessons_stay_apart() {
		let root = scratch_dir("turn-work");
		let app = test_app(&root);
		let lesson = |title: &str| app.stores.chats.create_chat(title, Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let (a, b) = (lesson("Pointers"), lesson("Sets"));
		let mut events = app.events.subscribe();
		assert_eq!(lesson_work(&app, &a), Some(json!({ "live": false, "cause": null, "plan": null, "steps": [], "approvals": [], "files": [], "jobs": [], "readingFileId": null })));
		assert_eq!(lesson_work(&app, "chat_gone"), None);

		for chat in [&a, &b] {
			assert!(begin_turn(&app, chat));
			begin(&app, chat, TurnCause::First);
		}
		note_step(&app, &a, step("Looking at CSE 29"), Some("agent_1"), None);
		let not_asking = |chat: &str| json!({ "chatId": chat, "asking": false });
		assert_eq!(told(&mut events), [not_asking(&a), not_asking(&b), not_asking(&a)], "begun twice, one step");
		let work = lesson_work(&app, &a).unwrap();
		assert_eq!((work["live"].as_bool(), work["cause"].as_str()), (Some(true), Some("first")));
		assert_eq!(work["steps"][0]["text"], json!("Looking at CSE 29"));
		assert_eq!((work["steps"][0]["call"].as_str(), &work["steps"][0]["reads"]), (Some("agent_1"), &Json::Null));
		let other = lesson_work(&app, &b).unwrap();
		assert_eq!(other["steps"].items().len(), 0, "the other lesson's turn is its own");

		end_turn(&app, &a);
		assert_eq!(lesson_work(&app, &a).unwrap()["live"], json!(false));
		assert!(told(&mut events).contains(&not_asking(&a)), "its end is told");
		note_step(&app, &a, step("Late"), None, None);
		assert_eq!(lesson_work(&app, &a).unwrap()["steps"], json!([]), "a step after the turn is dropped");
		end_turn(&app, &b);
	}

	#[test]
	fn a_turn_is_the_teacher_s_round_with_the_desk_s_steps_until_it_ends() {
		let root = scratch_dir("turn-work-round");
		let app = test_app(&root);
		let mut events = app.events.subscribe();
		let none = json!({ "live": false, "since": null, "writing": false, "steps": [] });
		assert_eq!(teacher_work(&app), none);

		let began = clock::now_ms();
		begin(&app, "chat_talk", TurnCause::First);
		let link = json!({ "spaceId": "spc_1", "fileId": "f_1", "name": "HW7.pdf", "range": "p. 1" });
		note_step(&app, "chat_talk", TeacherStep { text: "Reading HW7.pdf, page 1".to_owned(), link: Some(link.clone()) }, Some("agent_1"), None);
		let round = teacher_work(&app);
		assert_eq!((&round["live"], &round["chatId"], &round["writing"]), (&json!(true), &json!("chat_talk"), &json!(false)));
		assert!(round["since"].as_str().is_some_and(|since| since >= time::iso(began).as_str()), "{round:?}");
		let on_desk = app.turns.work.lock()["chat_talk"].steps[0].desk.clone();
		assert_eq!(round["steps"], json!([{ "id": on_desk["id"].clone(), "at": on_desk["at"].clone(), "text": "Reading HW7.pdf, page 1", "link": link }]), "the desk's step, with its link");
		assert!(on_desk.get("link").is_none(), "the desk's step carries no link");

		for n in 0..STEPS_MAX + 4 {
			note_step(&app, "chat_talk", step(&format!("Step {n}")), None, None);
		}
		let kept = teacher_work(&app)["steps"].clone();
		assert_eq!((kept.items().len(), kept[0]["text"].as_str(), kept[0].get("link")), (STEPS_MAX, Some("Step 4"), None), "the last forty");

		let listen = listener(&app, "chat_talk", None);
		listen(&AgentEvent::MessageStart(json!({ "role": "assistant", "content": [{ "type": "text", "text": "   " }] })));
		assert_eq!(teacher_work(&app)["writing"], json!(false), "blank text does not mark writing");
		listen(&AgentEvent::MessageStart(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Here is what changed." }] })));
		assert_eq!(teacher_work(&app)["writing"], json!(true), "one-chunk assistant MessageStart marks writing");
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Here is what changed." }, { "type": "toolCall", "id": "c_next" }] })));
		assert_eq!(teacher_work(&app)["writing"], json!(false), "a trailing tool call clears writing even when earlier text stays in content");
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Done!" }] })));
		assert_eq!(teacher_work(&app)["writing"], json!(true));
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_next".to_owned(), tool_name: "list_spaces".to_owned(), args: json!({}) });
		assert_eq!(teacher_work(&app)["writing"], json!(false), "a new tool call clears writing");

		end(&app, "chat_talk");
		assert_eq!(teacher_work(&app), none);
		assert_eq!(round_told(&mut events), STEPS_MAX + 4 + 3 + 4, "began, each step, writing on, trailing toolCall off, writing on, next step (clears writing), ended");
	}

	#[test]
	fn the_round_is_the_newest_turn_that_still_runs() {
		let root = scratch_dir("turn-work-rounds");
		let app = test_app(&root);
		begin(&app, "chat_a", TurnCause::First);
		note_step(&app, "chat_a", step("Looking at your spaces"), None, None);
		clock::advance(5);
		begin(&app, "chat_b", TurnCause::Message);
		let round = teacher_work(&app);
		assert_eq!((&round["chatId"], &round["steps"]), (&json!("chat_b"), &json!([])), "a new turn begins a new round");
		end(&app, "chat_b");
		let round = teacher_work(&app);
		assert_eq!((round["chatId"].as_str(), round["steps"][0]["text"].as_str()), (Some("chat_a"), Some("Looking at your spaces")), "the turn that still runs is the round again");
		end(&app, "chat_a");
		assert_eq!(teacher_work(&app)["live"], json!(false));
	}

	#[test]
	fn a_permission_question_is_a_card_in_the_teacher_s_name_until_it_is_answered() {
		let root = scratch_dir("turn-work-approval");
		let app = test_app(&root);
		app.stores.settings.write_settings(&json!({ "version": 2, "general": { "teacherName": "Zed" } })).unwrap();
		let chat = app.stores.chats.create_chat("Files", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		assert!(begin_turn(&app, &chat));
		begin(&app, &chat, TurnCause::Message);
		let mut events = app.events.subscribe();
		let desk = desk_listener(&app, &chat);
		desk(&DeskEvent::Approval { id: "ap_1".to_owned(), ask: json!({ "kind": "tool", "name": "Read", "input": { "file_path": "/h/notes/week 3.md" } }) });
		assert_eq!(lesson_work(&app, &chat).unwrap()["approvals"], json!([{ "id": "ap_1", "kind": "permission", "text": "Zed wants to read this file.", "subject": { "kind": "file", "text": "week 3.md" } }]));
		desk(&DeskEvent::ApprovalDone { id: "ap_1".to_owned() });
		assert_eq!(lesson_work(&app, &chat).unwrap()["approvals"], json!([]));
		assert_eq!(told(&mut events), [json!({ "chatId": chat, "asking": true }), json!({ "chatId": chat, "asking": false })], "the strip hears it wait and go");
		end_turn(&app, &chat);
	}

	#[test]
	fn the_agent_s_own_read_lays_the_page_only_of_a_file_that_is_there() {
		let root = scratch_dir("turn-work-own-read");
		let app = test_app(&root);
		let notes = root.join("notes.md");
		gs_base::fsx::write_text_atomic(&notes, "# Notes").unwrap();
		let chat = app.stores.chats.create_chat("Files", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		assert!(begin_turn(&app, &chat));
		begin(&app, &chat, TurnCause::Message);
		let desk = desk_listener(&app, &chat);
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": notes.to_string_lossy() }) });
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": root.join("gone.md").to_string_lossy() }) });
		let steps = lesson_work(&app, &chat).unwrap()["steps"].clone();
		assert_eq!((steps[0]["text"].as_str(), steps[0]["reads"]["kind"].as_str()), (Some("Reading notes.md"), Some("text")));
		assert_eq!((steps[1]["text"].as_str(), &steps[1]["reads"]), (Some("Reading gone.md"), &Json::Null), "a file that is not there lays no page");
		end_turn(&app, &chat);
	}

	#[test]
	fn the_pdf_reader_s_progress_is_a_step_at_its_page() {
		let root = scratch_dir("turn-work-pdf");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("HW7", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		let init = gs_store::jobs::CreateJobInit { kind: "pdf", chat_id: &chat, tool_call_id: "c1", activity: None, input: Some(json!({ "path": "/a/HW7.pdf", "question": "q" })) };
		let job = app.stores.jobs.create_job(&init).unwrap()["id"].str_or_empty().to_owned();
		assert!(begin_turn(&app, &chat));
		begin(&app, &chat, TurnCause::Message);
		job_activity(&app, &job, "reading pdf");
		job_activity(&app, &job, "pdf_render: 4 @150dpi");
		let steps = lesson_work(&app, &chat).unwrap()["steps"].clone();
		assert_eq!(steps.items().len(), 1);
		assert_eq!(steps[0]["text"], json!("Looking closely at page 4 of HW7.pdf"));
		assert_eq!(steps[0]["reads"], json!({ "name": "HW7.pdf", "path": "/a/HW7.pdf", "kind": "pdf", "from": null, "to": null, "page": 4 }));
		end_turn(&app, &chat);

		// Once the main turn ends, the running PDF job still reports through lesson_work["jobs"] and notifies the window.
		let mut events = app.events.subscribe();
		app.stores.jobs.update_job(&job, &json!({ "activity": "pdf_render: 29 @150dpi" })).unwrap();
		job_activity(&app, &job, "pdf_render: 29 @150dpi");
		let idle = lesson_work(&app, &chat).unwrap();
		assert_eq!(idle["live"], json!(false));
		assert_eq!(idle["jobs"].items().len(), 1);
		assert_eq!(idle["jobs"][0]["id"], json!(job));
		assert_eq!(idle["jobs"][0]["line"], json!("Looking closely at page 29 of HW7.pdf"));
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
		assert!(begin_turn(&app, &chat));
		begin(&app, &chat, TurnCause::Message);
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], Json::Null);

		// 1. Space file read via godspeed `read` sets readingFileId; ToolExecutionEnd clears it.
		let listen = listener(&app, &chat, Some(&space_id));
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_read".to_owned(), tool_name: "read".to_owned(), args: json!({ "path": md_path }) });
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], json!(md_id));
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c_read".to_owned(), tool_name: "read".to_owned(), result: json!({}), is_error: false, duration_ms: Some(12.0) });
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], Json::Null);

		// 2. Space file read via `read_passage` sets readingFileId; first text delta clears it.
		listen(&AgentEvent::ToolExecutionStart { tool_call_id: "c_pass".to_owned(), tool_name: "read_passage".to_owned(), args: json!({ "file_id": pdf_id, "range": "p. 2" }) });
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], json!(pdf_id));
		listen(&AgentEvent::MessageUpdate(json!({ "role": "assistant", "content": [{ "type": "text", "text": "Look at page 2." }] })));
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], Json::Null);

		// 3. Agent's own Read on a space file sets readingFileId; set_writing(true) clears it.
		let desk = desk_listener(&app, &chat);
		desk(&DeskEvent::OwnTool { name: "Read".to_owned(), input: json!({ "file_path": md_path }) });
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], json!(md_id));
		set_writing(&app, &chat, true);
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], Json::Null);

		// 4. PDF job progress on a space PDF sets readingFileId; turn end clears it.
		let init = gs_store::jobs::CreateJobInit { kind: "pdf", chat_id: &chat, tool_call_id: "c_pdf", activity: None, input: Some(json!({ "path": pdf_path, "question": "q" })) };
		let job = app.stores.jobs.create_job(&init).unwrap()["id"].str_or_empty().to_owned();
		job_activity(&app, &job, "pdf_render: 2 @150dpi");
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], json!(pdf_id));
		end_turn(&app, &chat);
		assert_eq!(lesson_work(&app, &chat).unwrap()["readingFileId"], Json::Null);
	}

	#[test]
	fn plan_tools_emit_record_changed_mid_turn_on_success_only() {
		let root = scratch_dir("turn-work-plan-record-changed");
		let app = test_app(&root);
		let chat = app.stores.chats.create_chat("Bayes", Some("study"), None, None, &[]).unwrap()["id"].str_or_empty().to_owned();
		assert!(begin_turn(&app, &chat));
		begin(&app, &chat, TurnCause::First);
		let mut events = app.events.subscribe();
		let listen = listener(&app, &chat, None);

		for tool in ["plan_init", "plan_update", "post_problems", "topic_done"] {
			listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c1".to_owned(), tool_name: tool.to_owned(), result: json!({}), is_error: false, duration_ms: Some(4.0) });
		}
		// Failed plan calls and unrelated tools emit no RecordChanged.
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c2".to_owned(), tool_name: "plan_init".to_owned(), result: json!({}), is_error: true, duration_ms: Some(2.0) });
		listen(&AgentEvent::ToolExecutionEnd { tool_call_id: "c3".to_owned(), tool_name: "read".to_owned(), result: json!({}), is_error: false, duration_ms: Some(2.0) });

		let record_events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| e.kind == EventKind::RecordChanged).collect();
		assert_eq!(record_events.len(), 4);
		assert!(record_events.iter().all(|e| e.payload["chatId"] == json!(chat)));
		end_turn(&app, &chat);
	}

	#[test]
	fn live_turn_work_reads_steps_and_approvals_purely_from_memory() {
		let root = scratch_dir("turn-work-live-memory");
		let app = test_app(&root);
		let chat = "chat_not_on_disk";
		assert_eq!(lesson_work(&app, chat), None, "disk-backed lesson_work returns None when the chat file is absent");
		assert_eq!(live_turn_work(&app, chat), LiveTurnWork::default());

		assert!(begin_turn(&app, chat));
		begin(&app, chat, TurnCause::Message);
		note_step(&app, chat, step("Reading notes.md"), None, None);
		let desk = desk_listener(&app, chat);
		desk(&DeskEvent::Approval { id: "ap_1".to_owned(), ask: json!({ "kind": "tool", "name": "Bash", "input": { "command": "ls" } }) });

		let live = live_turn_work(&app, chat);
		assert_eq!(live.steps.len(), 1);
		assert_eq!(live.steps[0].1, "Reading notes.md");
		assert_eq!(live.approvals.len(), 1);
		assert_eq!(live.approvals[0]["id"], json!("ap_1"));
		assert_eq!(lesson_work(&app, chat), None, "still absent on disk");
		end_turn(&app, chat);
		assert_eq!(live_turn_work(&app, chat), LiveTurnWork::default());
	}
}
