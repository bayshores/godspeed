//! Typed views of a lesson's persisted record, live work and pending question.
//! Reads from `gs_services` and derives plan position, stops and pending questions through
//! `gs_core`, so the window never duplicates server rules.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::{ChatKind, GRADE_ANSWER_TOOL};
use gs_core::contracts::ideas::IdeaPick;
use gs_core::messages::lesson_markers::is_ui_only;
use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, failed_output_call_ids, is_learner_pick, must_answer_first_with};
use gs_core::messages::pending::is_open_graded_tool;
use gs_core::messages::role::{Role, is_custom, is_ok_tool_result};
use gs_core::session::plan::{LessonPlanState, finished_step};
use gs_core::session::plan_tree::ordered_plan_ids;
use gs_core::session::practice_outcomes::waits_after_give_up;
#[cfg(unix)]
use gs_core::session::problem_testing::open_test;
use gs_core::session::question_core::is_prediction;
use gs_core::session::teacher_steps::StepNames;
#[cfg(test)]
use gs_core::session::tool_activity::NoStepNames;
use gs_core::session::turn_cause::TurnCause;
use gs_core::study::kept::kept_sentences;
use gs_json::{Json, Obj};
use gs_services::turns::ideas_picks;
use gs_services::turns::step_names::AppStepNames;
#[cfg(unix)]
use gs_services::turns::active_turns::SettledTurn;
#[cfg(unix)]
use gs_services::turns::test_watch::TestShown;
use gs_services::turns::{is_turn_running, turn_failure};
use gs_services::turns::turn_work::{LessonWorkSnapshot, lesson_work};
use gs_services::workspace::{chat_effort_view, chat_model_view};

use super::JsonExt;
pub(crate) use super::lesson_approvals::ApprovalItem;
use super::lesson_approvals::parse_approval;
use super::lesson_items::{RecordItem, project_items};
use super::lesson_panels::{LessonStatsData, read_stats_from};
use super::lesson_questions::{ChoiceSpec, CodeSpec, WrittenSpec, build_pending_question};
#[cfg(unix)]
use super::lesson_sheets::extract_open_problem;
use super::lesson_sheets::{LessonExtras, derive_sheet_labels, read_lesson_extras_from, step_labels};
use crate::derive::lesson_layout::SheetLabel;

/// One step of the lesson's plan, in learning order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	/// Where the step goes back to once done.
	pub(crate) jump: Option<StepJump>,
	/// Done: the teacher asked about it before the current step, or its topic is finished.
	pub(crate) visited: bool,
}

/// A step's first answered question, and how its graded answers went as `(right, graded)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepJump {
	pub(crate) to: SharedString,
	pub(crate) right: Option<(usize, usize)>,
}

/// The lesson's plan and where the learner stands in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LessonPlan {
	pub(crate) steps: Vec<PlanStep>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	/// The plan's links as places in `steps`, from the step that comes first, for its map.
	pub(crate) links: Vec<(usize, usize)>,
}

/// One option of a multiple-choice question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChoiceOption {
	pub(crate) label: SharedString,
	pub(crate) value: SharedString,
}

/// The form a question takes in Your turn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum QuestionKind {
	MultiChoice(Box<ChoiceSpec>),
	Written(Box<WrittenSpec>),
	Code(Box<CodeSpec>),
}

/// A question waiting for the learner's answer in Your turn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingQuestion {
	pub(crate) tool_call_id: SharedString,
	/// Set when this question is a stored next-topic opener rather than a pending tool call.
	pub(crate) opener_call_id: Option<SharedString>,
	pub(crate) question: SharedString,
	pub(crate) kind: QuestionKind,
}

/// One kept takeaway sentence earned from a right Study quiz answer in this lesson.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptItem {
	pub(crate) tool_call_id: SharedString,
	pub(crate) node_id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) phrase: Option<SharedString>,
	/// What its analogy fits and where that stops.
	pub(crate) analogy: Option<(SharedString, SharedString)>,
	/// The stored mark of the passage it comes from.
	pub(crate) source: Option<SharedString>,
}

/// The persisted lesson as the page draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LessonRecord {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) kind: ChatKind,
	/// True while a study plan is actively running in this session.
	pub(crate) plan_running: bool,
	/// A question waits that the learner must answer first (core's `must_answer_first`).
	pub(crate) must_answer_first: bool,
	pub(crate) plan: LessonPlan,
	pub(crate) items: Vec<RecordItem>,
	pub(crate) kept: Vec<KeptItem>,
	pub(crate) pending: Option<PendingQuestion>,
	/// The lesson rests at its last topic's stop: nothing is planned after it.
	pub(crate) at_end: bool,
	/// True when no user or assistant message has landed yet (only hidden context markers, if any).
	pub(crate) unstarted: bool,
	/// The teacher wrote to the learner, or has a problem open for them.
	pub(crate) teacher_spoke: bool,
	/// The newest problem was given up or discarded, so the lesson waits for the learner's go-ahead.
	pub(crate) after_give_up: bool,
	pub(crate) open_problem: bool,
	/// Hanging step or problem labels keyed by teacher-passage index (empty when <=1 sheet).
	pub(crate) sheet_labels: HashMap<usize, SheetLabel>,
}

/// One step the teacher is doing or did in the running turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkStep {
	pub(crate) id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) reads: bool,
}

/// One running background helper job for this lesson, from `lesson_work`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackgroundJob {
	pub(crate) id: SharedString,
	pub(crate) kind: SharedString,
	pub(crate) line: SharedString,
}

/// Live turn work read from `gs_services::turns::turn_work::lesson_work`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveWork {
	pub(crate) live: bool,
	pub(crate) cause: Option<TurnCause>,
	pub(crate) steps: Vec<WorkStep>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) jobs: Vec<BackgroundJob>,
	pub(crate) reading_file_id: Option<SharedString>,
}

/// Everything the lesson page loads for one chat.
#[derive(Clone, Debug)]
pub(crate) struct LessonLoad {
	pub(crate) record: Option<LessonRecord>,
	pub(crate) model: Option<SharedString>,
	pub(crate) effort: Option<SharedString>,
	pub(crate) extras: LessonExtras,
	pub(crate) work: LiveWork,
	pub(crate) failure: Option<SharedString>,
	pub(crate) running: bool,
}

/// Everything the lesson page loads from one chat read on a background thread.
pub(crate) struct LessonPageLoad {
	pub(crate) load: LessonLoad,
	pub(crate) ideas: Vec<IdeaPick>,
	pub(crate) stats: Option<LessonStatsData>,
	pub(crate) raw: Option<Arc<Json>>,
}
/// Reads the persisted record, live work, running flag and any turn failure for `chat_id`. Only the
/// terminal server, which Windows does not build, reads a chat without its Ideas picks.
#[cfg(any(unix, test))]
pub(crate) fn read_lesson(app: &Arc<gs_services::App>, chat_id: &str) -> LessonLoad {
	let raw = app.stores.chats.get_chat(chat_id);
	lesson_load(app, chat_id, raw.as_ref())
}

/// `read_lesson` for the lesson page: reads the chat record once and derives record, extras, Ideas
/// picks, and stats from it, returning the shared `Arc<Json>` for async document lookup.
pub(crate) fn read_lesson_page(app: &Arc<gs_services::App>, chat_id: &str) -> LessonPageLoad {
	let raw = app.stores.chats.get_chat(chat_id).map(Arc::new);
	let ideas = raw.as_deref().map_or_else(Vec::new, |chat| idea_picks_of(app, chat, chat_id));
	let stats = raw.as_deref().map(|chat| read_stats_from(app, chat_id, chat));
	let load = lesson_load(app, chat_id, raw.as_deref());
	LessonPageLoad { load, ideas, stats, raw }
}

/// What `chat_id` held when turn `settled` ended, built only from that turn's own snapshot
/// (no live work, test state, plan, or messages from later turns mixed in).
#[cfg(unix)]
pub(crate) fn read_settled_lesson(app: &Arc<gs_services::App>, chat_id: &str, settled: &SettledTurn) -> LessonLoad {
	let raw = settled.record(app, chat_id).or_else(|| {
		let mut raw = app.stores.chats.get_chat(chat_id)?;
		if let (Some(count), Some(messages)) = (settled.messages, raw.get_mut("messages").and_then(Json::as_arr_mut)) {
			messages.truncate(count);
		}
		Some(Arc::new(raw))
	});
	let record = raw.as_deref().map(|chat| project_chat_with(chat, &AppStepNames(app)));
	let open_problem = raw.as_deref().and_then(|chat| {
		let test = open_test(chat).map(|(_, test)| TestShown { test, running: false, latest: None });
		extract_open_problem(chat, test)
	});
	let failure = settled.failure.clone().map(SharedString::from).or_else(|| persisted_failure(raw.as_deref()));
	LessonLoad {
		record,
		model: None,
		effort: None,
		extras: LessonExtras { open_problem, ..LessonExtras::default() },
		work: LiveWork::default(),
		failure,
		running: false,
	}
}

/// Whether a message saved after a failed reply leaves that failure standing: a line or a job's
/// result that came during the reply is saved after it and answers nothing, and a compaction or a
/// marker of the app's is no reply. Closing the problem lets the failure go.
fn leaves_failure(message: &Json) -> bool {
	let kind = message["customType"].as_str();
	Role::User.is(message) || (is_ui_only(kind) && kind != Some("problem-dismissed")) || matches!(kind, Some("compaction" | "subagent-steer" | "subagent-abort"))
}

/// The failure the chat's newest reply ended with.
fn persisted_failure(raw: Option<&Json>) -> Option<SharedString> {
	raw.and_then(|chat| chat["messages"].items().iter().rev().find(|message| !leaves_failure(message)))
		.filter(|message| Role::Assistant.is(message) && message["stopReason"].as_str() == Some("error"))
		.map(|message| SharedString::from(message["errorMessage"].as_str().unwrap_or("An error occurred.").to_owned()))
}

fn lesson_load(app: &Arc<gs_services::App>, chat_id: &str, raw: Option<&Json>) -> LessonLoad {
	let running = is_turn_running(app, chat_id);
	let record = raw.map(|chat| project_chat_with(chat, &AppStepNames(app)));
	let model = raw.and_then(|chat| chat_model_view(app, chat)).map(SharedString::from);
	let effort = raw.and_then(|chat| chat_effort_view(app, chat)).map(SharedString::from);
	let work = read_work(app, chat_id);
	let failure = turn_failure(app, chat_id).map(SharedString::from).or_else(|| (!running).then(|| persisted_failure(raw)).flatten());
	let extras = raw.map_or_else(LessonExtras::default, |chat| read_lesson_extras_from(app, chat_id, chat));
	LessonLoad { record, model, effort, extras, work, failure, running }
}

/// The picks from Ideas the teacher of `chat` can carry out.
pub(crate) fn idea_picks_of(app: &Arc<gs_services::App>, chat: &Json, chat_id: &str) -> Vec<IdeaPick> {
	ideas_picks(app, chat).unwrap_or_else(|err| {
		// The turn could not read them either; the picks that need no tool still work.
		eprintln!("[lesson] cannot read the Ideas picks of {chat_id}: {err}");
		IdeaPick::needing_no_tool()
	})
}

/// Reads the live turn work for `chat_id`.
pub(crate) fn read_work(app: &Arc<gs_services::App>, chat_id: &str) -> LiveWork {
	lesson_work(app, chat_id).map(live_work).unwrap_or_default()
}

/// The lesson page's view of the services' work snapshot.
fn live_work(work: LessonWorkSnapshot) -> LiveWork {
	let shared = |text: String| Some(SharedString::from(text)).filter(|text| !text.is_empty());
	LiveWork {
		live: work.cause.is_some(),
		cause: work.cause,
		steps: work.steps.into_iter().filter(|step| !step.text.is_empty()).map(|step| WorkStep { id: step.id.into(), text: step.text.into(), reads: step.reads.is_some() }).collect(),
		approvals: work.approvals.iter().filter_map(parse_approval).collect(),
		jobs: work.jobs.into_iter().filter_map(|job| Some(BackgroundJob { id: shared(job.id)?, kind: SharedString::from(job.kind), line: shared(job.line)? })).collect(),
		reading_file_id: work.reading_file_id.and_then(shared),
	}
}

/// The lesson's saved title, when it has one that is not blank.
pub(crate) fn saved_title(raw: &Json) -> Option<&str> {
	raw["title"].as_str().filter(|title| !title.trim().is_empty())
}

/// Projects a raw chat record JSON from `gs_store` into the lesson page's typed view using
/// `NoStepNames` (for fixtures and offline tests).
#[cfg(test)]
pub(crate) fn project_chat(raw: &Json) -> LessonRecord {
	project_chat_with(raw, &NoStepNames)
}

/// Projects a raw chat record JSON using `names` so inline tool rows resolve space, file, and
/// lesson names identically to live streaming rows.
pub(crate) fn project_chat_with(raw: &Json, names: &dyn StepNames) -> LessonRecord {
	let id = raw["id"].shared();
	let title_str = saved_title(raw).unwrap_or("Lesson");
	let title = SharedString::from(title_str.to_owned());
	let space_id = raw["spaceId"].opt_shared();
	let deadline_id = raw["deadlineId"].opt_shared();
	let kind = ChatKind::of(raw);
	let plan_state = LessonPlanState::derive(raw);
	let plan_running = plan_state.running;
	let messages = raw["messages"].items();
	let tree = raw.get("tree").filter(|t| !t.is_null());
	let plan = project_plan(tree, messages, &plan_state);
	let at_end = plan_state.stop.as_ref().is_some_and(|stop| stop["kind"].as_str() == Some("end") && !stop["keptGoing"].truthy());
	let failed = failed_output_call_ids(messages);
	// A lesson a key opened on a pick has started as surely as one opened on words.
	let unstarted = !messages.iter().any(|m| Role::User.is(m) || Role::Assistant.is(m) || is_learner_pick(m));
	let labels = step_labels(messages, &plan, &plan_state);
	let (items, wrote) = project_items(messages, &failed, &plan_state, &labels, space_id.as_deref(), names);
	let kept = kept_sentences(&id, messages)
		.into_iter()
		.map(|entry| KeptItem {
			tool_call_id: entry.sentence["of"]["toolCallId"].shared(),
			node_id: SharedString::from(entry.node_id),
			text: entry.sentence["text"].shared(),
			phrase: entry.sentence["phrase"].opt_shared(),
			analogy: entry.analogy.map(|(fits, stops)| (fits.into(), stops.into())),
			source: entry.sentence["source"].opt_shared(),
		})
		.collect();
	let pending = project_pending(messages, &plan_state.shown_openers);
	let open_problem = active_problem_of(messages).is_some();
	// A turn that only poses a problem has spoken: the problem is on the page.
	let teacher_spoke = wrote || open_problem;
	let after_give_up = waits_after_give_up(messages);
	let sheet_labels = derive_sheet_labels(messages, &labels, &plan_state, &failed);
	LessonRecord {
		id,
		title,
		space_id,
		deadline_id,
		kind,
		plan_running,
		must_answer_first: must_answer_first_with(raw, &plan_state),
		plan,
		items,
		kept,
		pending,
		at_end,
		unstarted,
		teacher_spoke,
		after_give_up,
		open_problem,
		sheet_labels,
	}
}

fn project_plan(tree: Option<&Json>, messages: &[Json], plan_state: &LessonPlanState) -> LessonPlan {
	let Some(tree) = tree.filter(|t| !t["nodes"].items().is_empty()) else {
		return LessonPlan::default();
	};
	let done = plan_state.step_bar.as_ref().map_or(0, |bar| bar.done);
	let statuses = &plan_state.statuses;
	let stands_at = statuses.current.as_deref();
	// A step whose topic is finished is done, as the step bar counts it, and no step is current
	// until the next one is asked about.
	let finished = finished_step(plan_state.stop.as_ref()).filter(|id| stands_at == Some(*id));
	// An earlier plan can hold a step of the same id, whose answers are not this one's.
	let answers = step_answers(plan_state.active_messages(messages), &plan_state.shown_openers);
	let steps: Vec<PlanStep> = tree_steps(tree)
		.into_iter()
		.map(|(id, title)| {
			let (jump, visited) = (answers.get(id).and_then(|list| step_jump(list)), statuses.visited.contains(id) || finished == Some(id));
			PlanStep { id: SharedString::from(id.to_owned()), title: SharedString::from(title.to_owned()), jump, visited }
		})
		.collect();
	let current = stands_at.filter(|_| finished.is_none()).and_then(|curr| steps.iter().position(|step| step.id.as_ref() == curr));
	let place = |id: Option<&str>| steps.iter().position(|step| Some(step.id.as_ref()) == id);
	let links = tree["edges"].items().iter().filter_map(|e| Some((place(e["from"].as_str())?, place(e["to"].as_str())?))).collect();
	LessonPlan { steps, done, current, links }
}

/// The id and title of each step of a plan's tree, in learning order. A step with no title goes by
/// its id.
pub(super) fn tree_steps(tree: &Json) -> Vec<(&str, &str)> {
	let nodes = tree["nodes"].items();
	ordered_plan_ids(tree)
		.into_iter()
		.filter_map(|id| {
			let node = nodes.iter().rev().find(|n| n["id"].str_or_empty() == id)?;
			Some((id, node["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(id)))
		})
		.collect()
}

/// Each plan step's answered questions in order, the question its topic opened with among them:
/// the call id, and whether it was right, or None for a prediction, which is never marked (an
/// opener's question is always one), and for an ungraded explain answer.
fn step_answers(messages: &[Json], openers: &Obj) -> HashMap<String, Vec<(SharedString, Option<bool>)>> {
	let mut asked: HashMap<&str, (&str, &str, &Json)> = HashMap::new();
	let mut grades: HashMap<&str, bool> = HashMap::new();
	for msg in messages.iter().filter(|m| Role::ToolResult.is(m) && is_ok_tool_result(m) && m["toolName"].as_str() == Some(GRADE_ANSWER_TOOL)) {
		if let Some(target_id) = msg["details"]["targetCallId"].as_str()
			&& let Some(outcome) = msg["details"]["outcome"].as_str()
		{
			grades.insert(target_id, outcome == "right");
		}
	}
	let mut answers: HashMap<String, Vec<(SharedString, Option<bool>)>> = HashMap::new();
	for msg in messages {
		match Role::of(msg) {
			Some(Role::Assistant) => {
				for call in msg["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
					if let (Some(tool), Some(node)) = (call["name"].as_str(), call["arguments"]["nodeId"].as_str())
						&& (tool == "quiz" || is_open_graded_tool(tool))
					{
						asked.insert(call["id"].str_or_empty(), (tool, node, &call["arguments"]));
					}
				}
			}
			Some(Role::ToolResult) if is_ok_tool_result(msg) => {
				let call_id = msg["toolCallId"].str_or_empty();
				let (Some((tool, node, args)), details) = (asked.get(call_id), &msg["details"]) else { continue };
				if details["dismissed"].truthy() {
					continue;
				}
				let outcome = match (details["dontKnow"].truthy(), is_open_graded_tool(tool)) {
					_ if is_prediction(args, details) => None,
					(true, _) => Some(false),
					(false, true) => grades.get(call_id).copied(),
					(false, false) => match details["correct"].as_bool() {
						Some(right) => Some(right),
						None => continue,
					},
				};
				answers.entry((*node).to_owned()).or_default().push((SharedString::from(call_id.to_owned()), outcome));
			}
			// A skipped opener has no row in the chat to go back to.
			Some(Role::Custom) if is_custom(msg, "opener-answer") && !msg["details"]["answer"].is_null() => {
				let topic_done = msg["details"]["topicDoneCallId"].str_or_empty();
				if let Some(node) = openers.get(topic_done).and_then(|opener| opener["quiz"]["nodeId"].as_str()) {
					answers.entry(node.to_owned()).or_default().push((SharedString::from(topic_done.to_owned()), None));
				}
			}
			_ => {}
		}
	}
	answers
}

/// A step goes back to its first answered question; its hint counts only graded answers.
fn step_jump(answers: &[(SharedString, Option<bool>)]) -> Option<StepJump> {
	let (to, _) = answers.first()?;
	let graded = answers.iter().filter(|(_, outcome)| outcome.is_some()).count();
	let right = answers.iter().filter(|(_, outcome)| *outcome == Some(true)).count();
	Some(StepJump { to: to.clone(), right: (graded > 0).then_some((right, graded)) })
}

fn project_pending(messages: &[Json], openers: &Obj) -> Option<PendingQuestion> {
	if let Some(dangling) = dangling_question_of(messages) {
		return Some(build_pending_question(&dangling.tool_call_id, None, &dangling.tool, &dangling.input));
	}
	for (id, opener) in openers.iter() {
		if opener.get("answer").is_none() {
			return Some(build_pending_question(id, Some(id), "quiz", &opener["quiz"]));
		}
	}
	None
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;
	use gs_base::ids;
	use gs_json::json;
	use gs_services::turns::clear_turn_failure;
	use gs_services::turns::learner_sent::SentFrom;

	use super::*;
	use crate::records::lesson_questions::build_choice_answer;

	#[test]
	fn a_done_step_goes_back_to_its_first_answer_and_counts_graded_ones() {
		let call = |id: &str, name: &str| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": name, "arguments": { "nodeId": "a", "question": "Q?" } }] });
		let result = |id: &str, details: Json| json!({ "role": "toolResult", "toolCallId": id, "content": [], "details": details });
		let messages = [
			call("e1", "explain"),
			result("e1", json!({ "kind": "explain", "text": "because" })),
			call("q1", "quiz"),
			result("q1", json!({ "correct": true })),
			call("q2", "quiz"),
			result("q2", json!({ "dontKnow": true })),
			call("q3", "quiz"),
			result("q3", json!({ "dismissed": true })),
		];
		let answers = step_answers(&messages, &Obj::new());
		assert_eq!(step_jump(&answers["a"]), Some(StepJump { to: "e1".into(), right: Some((1, 2)) }));
		assert_eq!(step_jump(&[(SharedString::from("e1"), None)]), Some(StepJump { to: "e1".into(), right: None }));
	}

	#[test]
	fn a_new_plan_counts_no_answer_of_an_earlier_one() {
		let call = |id: &str, name: &str, args: Json| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": name, "arguments": args }] });
		let result = |id: &str, name: &str, details: Json| json!({ "role": "toolResult", "toolCallId": id, "toolName": name, "isError": false, "content": [], "details": details });
		let tree = |ids: &[&str]| json!({ "nodes": ids.iter().map(|id| json!({ "id": *id, "title": *id })).collect::<Vec<_>>(), "edges": [] });
		let quiz = |id: &str, node: &str, right: bool| [call(id, "quiz", json!({ "nodeId": node, "type": "check", "question": "Q?" })), result(id, "quiz", json!({ "correct": right }))];
		let plan = |id: &str, tree: Json| [call(id, "plan_init", json!({})), result(id, "plan_init", json!({ "ok": true, "tree": tree }))];
		let newest = tree(&["a", "b"]);
		let mut messages = Vec::new();
		messages.extend(plan("p1", tree(&["a"])));
		messages.extend(quiz("old", "a", false));
		messages.push(json!({ "role": "custom", "customType": "plan-ended" }));
		messages.extend(plan("p2", newest.clone()));
		messages.extend(quiz("new", "a", true));
		messages.extend(quiz("next", "b", true));
		let record = project_chat(&json!({ "id": "c1", "kind": "chat", "tree": newest, "messages": messages }));
		assert!(record.plan.steps[0].visited, "the step is done, so its count shows");
		assert_eq!(record.plan.steps[0].jump, Some(StepJump { to: "new".into(), right: Some((1, 1)) }));
	}

	#[test]
	fn a_step_goes_back_to_its_prediction_and_never_counts_it() {
		let call = |id: &str, kind: &str| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "nodeId": "a", "type": kind, "question": "Q?" } }] });
		let result = |id: &str, details: Json| json!({ "role": "toolResult", "toolCallId": id, "content": [], "details": details });
		let mut messages = vec![call("p1", "predict"), result("p1", json!({ "correct": false })), call("p2", "predict"), result("p2", json!({ "dontKnow": true, "correct": false }))];
		assert_eq!(step_jump(&step_answers(&messages, &Obj::new())["a"]), Some(StepJump { to: "p1".into(), right: None }));
		messages.extend([call("c1", "check"), result("c1", json!({ "correct": true }))]);
		assert_eq!(step_jump(&step_answers(&messages, &Obj::new())["a"]), Some(StepJump { to: "p1".into(), right: Some((1, 1)) }));
	}

	#[test]
	fn a_step_goes_back_to_the_question_its_topic_opened_with() {
		let jump = |opener_answer: Json, quiz_after: bool| {
			let opener = json!({ "type": "predict", "nodeId": "b", "question": "Which grows faster?", "options": [{ "label": "2^n", "value": "a" }, { "label": "n!", "value": "b" }], "correctAnswer": "b" });
			let mut messages = vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "td1", "name": "topic_done", "arguments": { "nodeId": "a", "opener": { "lead": "Next, factorials.", "quiz": opener } } }], "timestamp": 1 }),
				json!({ "role": "toolResult", "toolCallId": "td1", "toolName": "topic_done", "isError": false, "content": [], "details": { "part": "topic_done", "v": 1, "lead": "Next, factorials.", "stop": { "kind": "topic" } }, "timestamp": 2 }),
				json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "td1" }, "timestamp": 3 }),
				json!({ "role": "custom", "customType": "opener-answer", "content": "[Opener]", "details": { "topicDoneCallId": "td1", "answer": opener_answer }, "timestamp": 4 }),
			];
			if quiz_after {
				messages.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q2", "name": "quiz", "arguments": { "type": "check", "nodeId": "b", "question": "What is 3!?" } }], "timestamp": 5 }));
				messages.push(json!({ "role": "toolResult", "toolCallId": "q2", "toolName": "quiz", "isError": false, "content": [], "details": { "correct": true }, "timestamp": 6 }));
			}
			let tree = json!({ "nodes": [{ "id": "a", "title": "Powers" }, { "id": "b", "title": "Factorials" }], "edges": [{ "from": "a", "to": "b" }] });
			project_chat(&json!({ "id": "chat_1", "kind": "study", "tree": tree, "messages": messages })).plan.steps[1].jump.clone()
		};
		let answered = json!({ "answers": [{ "label": "2^n" }], "correct": false });
		assert_eq!(jump(answered.clone(), true), Some(StepJump { to: "td1".into(), right: Some((1, 1)) }), "the step passes over its opening question, or counts it");
		assert_eq!(jump(answered, false), Some(StepJump { to: "td1".into(), right: None }), "a step with only its opening question answered goes nowhere");
		assert_eq!(jump(Json::Null, true), Some(StepJump { to: "q2".into(), right: Some((1, 1)) }), "a skipped opener has no row to go back to");
		assert_eq!(jump(Json::Null, false), None);
	}

	#[test]
	fn project_chat_extracts_plan_messages_pending_quiz_and_stop() {
		let chat = json!({
			"id": "chat_1",
			"title": "Two-step equations",
			"spaceId": "spc_alg",
			"kind": "study",
			"tree": {
				"nodes": [
					{ "id": "b", "title": "Divide" },
					{ "id": "a", "title": "Subtract" }
				],
				"edges": [{ "from": "a", "to": "b" }]
			},
			"messages": [
				{ "role": "user", "content": "Two-step equations", "timestamp": 1 },
				{ "role": "assistant", "content": [{ "type": "text", "text": "Undo adding first." }, { "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "type": "predict", "nodeId": "a", "question": "What is x?", "options": [{ "label": "4", "value": "4" }, { "label": "7", "value": "7" }], "correctAnswer": "4", "explanation": "Divide." } }], "timestamp": 2 }
			]
		});
		let record = project_chat(&chat);
		assert_eq!(record.title.as_ref(), "Two-step equations");
		assert_eq!(record.space_id.as_deref(), Some("spc_alg"));
		assert_eq!(record.plan.steps.iter().map(|s| s.title.as_ref()).collect::<Vec<_>>(), ["Subtract", "Divide"]);
		assert_eq!(record.plan.current, Some(0));
		assert!(record.teacher_spoke);
		let pending = record.pending.expect("pending quiz");
		assert_eq!(pending.tool_call_id.as_ref(), "q1");
		assert_eq!(pending.choices().len(), 2);
		let right_idx = pending.right_indices()[0];
		assert_eq!(pending.choices()[right_idx].label.as_ref(), "4");
		let (right_json, verdict) = build_choice_answer(&pending, &[right_idx], false, Some(4), "", None);
		assert_eq!(verdict, None, "a prediction is not marked");
		assert_eq!(right_json["correct"], json!(true));
		assert_eq!(right_json["confidence"], json!(80.0));
	}

	#[test]
	fn a_step_whose_topic_is_finished_is_done_and_no_longer_current() {
		let plan = |kept_going: bool| {
			let mut messages = vec![
				json!({ "role": "user", "content": "Equations", "timestamp": 1 }),
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "nodeId": "b", "question": "What is x?" } }], "timestamp": 2 }),
				json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "b", "activeMinutes": 5, "at": "2026-11-18T10:00:00.000Z" } }, "timestamp": 3 }),
			];
			if kept_going {
				messages.push(json!({ "role": "custom", "customType": "keep-going", "content": "", "display": true, "details": { "stopOf": "t1", "at": "2026-11-18T10:05:00.000Z" }, "timestamp": 4 }));
			}
			let tree = json!({
				"nodes": [{ "id": "a", "title": "Subtract" }, { "id": "b", "title": "Divide" }, { "id": "c", "title": "Check" }],
				"edges": [{ "from": "a", "to": "b" }, { "from": "b", "to": "c" }]
			});
			project_chat(&json!({ "id": "chat_1", "kind": "study", "tree": tree, "messages": messages })).plan
		};
		let visited = |plan: &LessonPlan| plan.steps.iter().map(|step| step.visited).collect::<Vec<_>>();
		let finished = plan(false);
		assert_eq!((finished.current, finished.done, visited(&finished)), (None, 1, vec![false, true, false]), "the count and the steps marked done disagree");
		let kept = plan(true);
		assert_eq!((kept.current, kept.done, visited(&kept)), (Some(1), 0, vec![false, false, false]));
	}

	#[test]
	fn a_practice_or_homework_check_must_be_answered_first_and_a_chat_s_may_be_passed() {
		let waiting = |kind: &str| {
			let quiz = json!({ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "What is x?", "options": [{ "label": "4" }, { "label": "7" }], "correctAnswer": "4" } });
			project_chat(&json!({ "id": "c1", "kind": kind, "messages": [{ "role": "user", "content": "Go", "timestamp": 1 }, { "role": "assistant", "content": [quiz], "timestamp": 2 }] }))
		};
		for kind in ["practice", "homework"] {
			let record = waiting(kind);
			assert!(!record.plan_running && record.pending.is_some(), "{kind}: a check waits and no plan runs");
			assert!(record.must_answer_first, "{kind}: the page would set aside a check the server keeps open");
		}
		assert!(!waiting("study").must_answer_first, "a chat's check is passed by a line, with no plan running");
	}

	#[test]
	fn live_work_reads_the_snapshot_and_its_approval_subject() {
		use gs_services::turns::turn_work::{RunningJob, WorkStep as Step};
		let step = |text: &str| Step { id: "s1".to_owned(), at: 0, text: text.to_owned(), reads: Some(json!({ "kind": "text" })), opens: None };
		let snapshot = LessonWorkSnapshot {
			cause: Some(TurnCause::Answer),
			steps: vec![step("Checking files"), step("")],
			approvals: vec![json!({ "id": "appr_1", "text": "Run a command?", "subject": { "kind": "command", "text": "ls notes" } })],
			jobs: vec![RunningJob { id: "job_1".to_owned(), kind: "pdf".to_owned(), line: String::new() }],
			reading_file_id: Some("f_0123456789ab".to_owned()),
		};
		let work = live_work(snapshot);
		assert!(work.live);
		assert_eq!(work.cause, Some(TurnCause::Answer));
		assert_eq!(work.steps, [WorkStep { id: "s1".into(), text: "Checking files".into(), reads: true }], "a blank step is left out");
		assert!(work.jobs.is_empty(), "a job with no line is left out");
		assert_eq!(work.reading_file_id.as_deref(), Some("f_0123456789ab"));
		assert_eq!(live_work(LessonWorkSnapshot { reading_file_id: Some(String::new()), ..LessonWorkSnapshot::default() }).reading_file_id, None);
		assert_eq!(work.approvals[0].id.as_ref(), "appr_1");
		assert_eq!(work.approvals[0].text.as_ref(), "Run a command?");
		assert_eq!(
			work.approvals[0].kind,
			crate::records::lesson_approvals::ApprovalKind::Permission {
				subject: Some(crate::records::lesson_approvals::ApprovalSubject { kind: crate::records::lesson_approvals::ApprovalSubjectKind::Command, text: SharedString::from("ls notes") }),
			}
		);
	}

	#[test]
	fn read_lesson_surfaces_and_clears_turn_failure() {
		let root = std::env::temp_dir().join(format!("gs-lesson-rec-{}", ids::uuid()));
		std::fs::create_dir_all(root.join("data")).unwrap();
		crate::records::feed::tests::RUNTIME.block_on(async {
			let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
			let agent = gs_runtime::fake::FakeAgent::new(vec![
				vec![gs_runtime::fake::FakeStep::Fail("Network cut out.".to_owned())],
				vec![gs_runtime::fake::FakeStep::Text("Recovered cleanly.".to_owned())],
			]);
			let rt = agent.runtime();
			gs_services::app::agent_folder::set_folder_agent(&app, rt.agent()).unwrap();
			gs_services::app::agents::use_runtime(&app, rt);
			let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Calculus" })).unwrap();
			let chat = app.stores.chats.create_chat("Limits", Some("study"), space["id"].as_str(), None, &[]).unwrap();
			let chat_id = chat["id"].str_or_empty().to_owned();
			let input = gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Text { text: "Check limits".to_owned(), attachments: None, about: None });
			let reply = gs_services::turns::handle_chat_input(&app, &chat_id, input, Some(SentFrom::Window)).await;
			assert_eq!(reply, gs_services::turns::TurnStartOutcome::Accepted);
			for _ in 0..200 {
				if !is_turn_running(&app, &chat_id) {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			let loaded = read_lesson(&app, &chat_id);
			assert_eq!(loaded.record.as_ref().map(|r| r.title.as_ref()), Some("Limits"));
			assert!(loaded.failure.is_some(), "failed turn should surface failure");
			clear_turn_failure(&app, &chat_id);
			let retry = gs_services::turns::handle_chat_input(&app, &chat_id, gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Continue), Some(SentFrom::Window)).await;
			assert_eq!(retry, gs_services::turns::TurnStartOutcome::Accepted);
			for _ in 0..200 {
				if !is_turn_running(&app, &chat_id) {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			let recovered = read_lesson(&app, &chat_id);
			assert_eq!(recovered.failure, None, "retry clears persisted failure");
			assert!(recovered.record.as_ref().is_some_and(|r| r.teacher_spoke));
		});
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn only_a_new_reply_or_a_closed_problem_ends_a_failed_reply_s_line() {
		use gs_core::messages::lesson_markers::new_review_marker;

		let failure_after = |later: Json| persisted_failure(Some(&json!({ "messages": [
			{ "role": "user", "content": "What is a limit?" },
			{ "role": "assistant", "content": [], "stopReason": "error", "errorMessage": "overloaded" },
			later
		] })));
		let custom = |kind: &str| json!({ "role": "custom", "customType": kind, "content": "" });
		assert_eq!(failure_after(new_review_marker(json!({}))).as_deref(), Some("overloaded"), "a From earlier answer hid the failure");
		for kind in ["compaction", "own-tool", "subagent-steer", "subagent-abort"] {
			assert_eq!(failure_after(custom(kind)).as_deref(), Some("overloaded"), "{kind} hid the failure");
		}
		for kind in ["problem-dismissed", "plan-ended", "opener-answer"] {
			assert_eq!(failure_after(custom(kind)), None, "{kind} left the failure");
		}
		assert_eq!(failure_after(json!({ "role": "assistant", "content": [], "stopReason": "stop" })), None, "a finished reply left the failure");
	}

	/// A line sent while the teacher writes is saved after the reply that failed, and hides neither
	/// the failure nor its Try again.
	#[test]
	fn a_line_left_by_a_failed_reply_does_not_hide_the_failure() {
		use gs_core::messages::input_events::{ChatInput, TurnInput};
		use gs_core::messages::native_messages::new_user_steer;
		use gs_runtime::fake::{FakeAgent, FakeStep};
		use gs_services::turns::{TurnStartOutcome, answer_approval, handle_chat_input};

		let root = std::env::temp_dir().join(format!("gs-lesson-left-{}", ids::uuid()));
		std::fs::create_dir_all(root.join("data")).unwrap();
		crate::records::feed::tests::RUNTIME.block_on(async {
			let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
			let agent = FakeAgent::new(vec![
				vec![FakeStep::Approval { tool: "Bash".to_owned(), input: json!({ "command": "ls" }) }, FakeStep::Fail("Network cut out.".to_owned())],
				vec![FakeStep::Text("Recovered cleanly.".to_owned())],
			]);
			let runtime = agent.runtime();
			gs_services::app::agent_folder::set_folder_agent(&app, runtime.agent()).unwrap();
			gs_services::app::agents::use_runtime(&app, runtime);
			let space = app.stores.spaces.create_space(&json!({ "name": "Calculus" })).unwrap();
			let chat_id = app.stores.chats.create_chat("Limits", Some("study"), space["id"].as_str(), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			let input = TurnInput::Chat(ChatInput::Text { text: "Check limits".to_owned(), attachments: None, about: None });
			assert_eq!(handle_chat_input(&app, &chat_id, input, Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
			for _ in 0..200 {
				if !read_work(&app, &chat_id).approvals.is_empty() {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			let asked = read_work(&app, &chat_id).approvals.first().map(|approval| approval.id.to_string()).expect("the reply asks for approval");
			assert!(gs_services::jobs::steer_live_chat(&app, &chat_id, new_user_steer("shorter please", "steer_1"), SentFrom::Window));
			assert!(answer_approval(&app, &chat_id, &asked, true, None, None));
			for _ in 0..200 {
				if !is_turn_running(&app, &chat_id) {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			let saved = app.stores.chats.get_chat(&chat_id).unwrap();
			assert_eq!(saved["messages"].items().last().and_then(|message| message["id"].as_str()), Some("steer_1"), "the line is saved after the failed reply");
			assert!(read_lesson(&app, &chat_id).failure.is_some(), "the line hid the failure");
			#[cfg(unix)]
			assert!(read_settled_lesson(&app, &chat_id, &SettledTurn { turn: 1, messages: None, failure: None }).failure.is_some(), "the line hid the failure from the terminal");
			assert_eq!(handle_chat_input(&app, &chat_id, TurnInput::Chat(ChatInput::Continue), Some(SentFrom::Window)).await, TurnStartOutcome::Accepted);
			for _ in 0..200 {
				if !is_turn_running(&app, &chat_id) {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			assert_eq!(read_lesson(&app, &chat_id).failure, None, "the next reply ends the failure");
		});
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn the_lesson_page_lists_only_the_picks_the_chat_s_teacher_can_carry_out_and_reading_writes_nothing() {
		let root = std::env::temp_dir().join(format!("gs-lesson-folder-{}", ids::uuid()));
		std::fs::create_dir_all(root.join("data")).unwrap();
		std::fs::create_dir_all(root.join("code")).unwrap();
		crate::records::feed::tests::RUNTIME.block_on(async {
			let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
			let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
			let plain = app.stores.chats.create_chat("Limits", Some("study"), Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			let code = root.join("code").to_string_lossy().into_owned();
			let in_folder = gs_services::turns::folder_chats::create_folder_chat(&app, "Linked lists", Some(&space), &code).unwrap().unwrap()["id"].str_or_empty().to_owned();
			let file = app.paths.chats.join(format!("{plain}.json"));
			let before = std::fs::read(&file).unwrap();
			let loaded = read_lesson_page(&app, &plain);
			assert!(loaded.ideas.contains(&IdeaPick::DrawIt));
			assert!(loaded.stats.is_some());
			let raw = loaded.raw.expect("shared raw chat record");
			assert!(!read_lesson_page(&app, &in_folder).ideas.contains(&IdeaPick::DrawIt), "a chat begun in a folder draws nothing");
			read_lesson(&app, &plain);
			assert_eq!(std::fs::read(&file).unwrap(), before, "reading the chat wrote it");
			// Async document resolution reuses the already loaded Arc<Json> without re-reading disk.
			std::fs::remove_file(&file).unwrap();
			let docs = crate::records::lesson_panels::read_documents_from(&app, raw).await;
			assert!(docs.documents.is_empty());
		});
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn read_lesson_projects_a_live_fake_agent_turn() {
		let root = std::env::temp_dir().join(format!("gs-lesson-fake-{}", ids::uuid()));
		std::fs::create_dir_all(root.join("data")).unwrap();
		crate::records::feed::tests::RUNTIME.block_on(async {
			let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
			let agent = gs_runtime::fake::FakeAgent::new(vec![vec![gs_runtime::fake::FakeStep::Text("Multiply both sides by 2.".to_owned())]]);
			let rt = agent.runtime();
			gs_services::app::agent_folder::set_folder_agent(&app, rt.agent()).unwrap();
			gs_services::app::agents::use_runtime(&app, rt);
			let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "Algebra" })).unwrap();
			let chat = app.stores.chats.create_chat("Fractions", Some("study"), space["id"].as_str(), None, &[]).unwrap();
			let chat_id = chat["id"].str_or_empty().to_owned();
			let input = gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Text { text: "Help with x/2 = 5".to_owned(), attachments: None, about: None });
			let reply = gs_services::turns::handle_chat_input(&app, &chat_id, input, Some(SentFrom::Window)).await;
			assert_eq!(reply, gs_services::turns::TurnStartOutcome::Accepted);
			for _ in 0..200 {
				if !is_turn_running(&app, &chat_id) {
					break;
				}
				gs_base::clock::sleep(15).await;
			}
			let loaded = read_lesson(&app, &chat_id);
			let record = loaded.record.expect("lesson record");
			assert!(record.teacher_spoke);
			assert!(record.items.iter().any(|item| matches!(item, RecordItem::Teacher(t) if t.contains("Multiply both sides"))));
		});
		let _ = std::fs::remove_dir_all(&root);
	}

	#[test]
	fn project_chat_populates_kept_items_and_preserves_them_after_plan_ended() {
		let source_mark = "[[f_1a2b3c4d5e6f/p. 14/Lecture 6.pdf]]";
		let keep = json!({
			"text": "Lambda prices large weights; it does not cap them.",
			"phrase": "Price, not cap",
			"fits": "The leash fits one part: for the data you have.",
			"stops": "It stops at new data.",
			"source": "[[f_1a2b3c4d5e6f:7]]"
		});
		let mut messages = vec![
			json!({
				"id": "m1",
				"role": "assistant",
				"content": [{
					"type": "toolCall",
					"id": "q1",
					"name": "quiz",
					"arguments": {
						"type": "check",
						"nodeId": "reg",
						"question": "What does lambda do?",
						"options": [{ "label": "Prices weights", "value": "a" }],
						"correctAnswer": "a",
						"keep": keep
					}
				}],
				"timestamp": 1
			}),
			json!({
				"id": "kc1",
				"role": "custom",
				"customType": "keep-check",
				"content": "",
				"display": false,
				"details": {
					"quizCallId": "q1",
					"keep": "shown",
					"fits": true,
					"phrase": true,
					"source": "ok",
					"sourceMark": source_mark
				},
				"timestamp": 2
			}),
			json!({
				"id": "r1",
				"role": "toolResult",
				"toolCallId": "q1",
				"toolName": "quiz",
				"isError": false,
				"details": { "kind": "quiz", "correct": true, "answers": [] },
				"timestamp": 3
			}),
		];
		let chat = json!({
			"id": "chat_kept",
			"title": "Regularization",
			"kind": "study",
			"tree": { "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] },
			"messages": messages.clone()
		});
		let expected = vec![KeptItem {
			tool_call_id: SharedString::from("q1"),
			node_id: SharedString::from("reg"),
			text: SharedString::from("Lambda prices large weights; it does not cap them."),
			phrase: Some(SharedString::from("Price, not cap")),
			analogy: Some(("The leash fits one part: for the data you have.".into(), "It stops at new data.".into())),
			source: Some(SharedString::from(source_mark)),
		}];
		let before = project_chat(&chat);
		assert!(before.plan_running);
		assert_eq!(before.kept, expected);

		messages.push(gs_core::messages::lesson_markers::new_plan_ended_marker());
		let after_chat = json!({
			"id": "chat_kept",
			"title": "Regularization",
			"kind": "study",
			"tree": { "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] },
			"messages": messages
		});
		let after = project_chat(&after_chat);
		assert!(!after.plan_running);
		assert_eq!(after.kept, expected, "kept takeaways survive plan-ended");
	}
}
