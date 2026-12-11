//! Typed views of a lesson's persisted record, live work, pending question and turn stream.
//! Reads from `gs_services` and derives plan position, stops and pending questions through
//! `gs_core`, so the window never duplicates server rules.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::{ChatKind, GRADE_ANSWER_TOOL};
use gs_core::contracts::ideas::IdeaPick;
use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, failed_output_call_ids, is_learner_pick, must_answer_first, user_facing_text_of};
use gs_core::messages::pending::is_open_graded_tool;
use gs_core::messages::role::{Role, is_custom, is_ok_tool_result};
use gs_core::session::plan::{derive_plan_statuses_lh, plan_running_now};
use gs_core::session::plan_step_bar::{ordered_plan_ids, step_bar};
use gs_core::session::turn_cause::TurnCause;
use gs_core::study::kept::kept_sentences;
use gs_core::study::topic_end::{lesson_stop, shown_openers};
use gs_json::{Json, parse};
use gs_services::turns::ideas_picks;
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::turn_failure;
use gs_services::turns::turn_work::lesson_work;
use gs_services::workspace::{chat_effort_view, chat_model_view};

use super::JsonExt;
pub(crate) use super::lesson_approvals::ApprovalItem;
use super::lesson_approvals::parse_approval;
use super::lesson_items::{RecordItem, project_items};
use super::lesson_questions::{ChoiceSpec, CodeSpec, WrittenSpec, build_pending_question};
use super::lesson_sheets::{LessonExtras, derive_sheet_labels, read_lesson_extras};

/// One step of the lesson's plan, in learning order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	/// Where the step goes back to once done.
	pub(crate) jump: Option<StepJump>,
	/// The teacher asked about it before the current step.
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

/// The kind of stop the lesson reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopKind {
	Topic,
	Problem,
	End,
}

/// A stop the lesson is resting at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LessonStop {
	pub(crate) kind: StopKind,
	pub(crate) stop_of: SharedString,
	pub(crate) next_title: Option<SharedString>,
	pub(crate) kept_going: bool,
}

/// One kept takeaway sentence earned from a right Study quiz answer in this lesson.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptItem {
	pub(crate) tool_call_id: SharedString,
	pub(crate) node_id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) phrase: Option<SharedString>,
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
	pub(crate) stop: Option<LessonStop>,
	/// True when no user or assistant message has landed yet (only hidden context markers, if any).
	pub(crate) unstarted: bool,
	/// The teacher wrote to the learner, or has a problem open for them.
	pub(crate) teacher_spoke: bool,
	/// The teacher has posed a problem in this lesson.
	pub(crate) posed_problem: bool,
	pub(crate) open_problem: bool,
	/// Hanging step or problem labels keyed by teacher-passage index (empty when <=1 sheet).
	pub(crate) sheet_labels: HashMap<usize, SharedString>,
}

/// One step the teacher is doing or did in the running turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkStep {
	pub(crate) id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) reads: bool,
}

/// One running background helper job for this lesson, read from `lesson_work["jobs"]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackgroundJob {
	pub(crate) id: SharedString,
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
	/// Persisted `customType: "review"` marker details so answered From earlier cards hydrate with
	/// the server-computed `kept` sentence after `RecordChanged`.
	pub(crate) reviews: Vec<Json>,
}

/// One parsed frame from `TurnHandle::subscribe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StreamEvent {
	/// Full accumulated text of the current streaming assistant message so far.
	MessageUpdate(String),
	/// Assistant message completed; carries its final text when non-empty.
	MessageEnd(String),
	/// Turn reported an error line.
	Error(String),
	/// Stream closed (`data: [DONE]`).
	Done,
}

/// Reads the persisted record, live work, running flag and any turn failure for `chat_id`. Only the
/// terminal server, which Windows does not build, reads a chat without its Ideas picks.
#[cfg(any(unix, test))]
pub(crate) fn read_lesson(app: &Arc<gs_services::App>, chat_id: &str) -> LessonLoad {
	lesson_load(app, chat_id, app.stores.chats.get_chat(chat_id))
}

/// `read_lesson` for the lesson page, which shows Ideas: also the picks its teacher can carry out.
pub(crate) fn read_lesson_page(app: &Arc<gs_services::App>, chat_id: &str) -> (LessonLoad, Vec<IdeaPick>) {
	let raw = app.stores.chats.get_chat(chat_id);
	let picks = raw.as_ref().map_or_else(Vec::new, |chat| idea_picks_of(app, chat, chat_id));
	(lesson_load(app, chat_id, raw), picks)
}

fn lesson_load(app: &Arc<gs_services::App>, chat_id: &str, raw: Option<Json>) -> LessonLoad {
	let record = raw.as_ref().map(project_chat);
	let model = raw.as_ref().and_then(|chat| chat_model_view(app, chat)).map(SharedString::from);
	let effort = raw.as_ref().and_then(|chat| chat_effort_view(app, chat)).map(SharedString::from);
	let work = read_work(app, chat_id);
	let running = is_turn_running(app, chat_id);
	let persisted_failure = if running {
		None
	} else {
		raw.as_ref()
			.and_then(|chat| chat["messages"].items().last())
			.filter(|message| Role::Assistant.is(message) && message["stopReason"].as_str() == Some("error"))
			.map(|message| SharedString::from(message["errorMessage"].as_str().unwrap_or("An error occurred.").to_owned()))
	};
	let failure = turn_failure(app, chat_id).map(SharedString::from).or(persisted_failure);
	let reviews = raw
		.as_ref()
		.map(|chat| chat["messages"].items().iter().filter(|m| is_custom(m, "review")).map(|m| m["details"].clone()).collect())
		.unwrap_or_default();
	let extras = read_lesson_extras(app, chat_id);
	LessonLoad { record, model, effort, extras, work, failure, running, reviews }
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
	lesson_work(app, chat_id).map(|raw| parse_work(&raw)).unwrap_or_default()
}

/// Parses `lesson_work["jobs"]` into typed running background helper rows (shared by Lesson and Study).
pub(crate) fn parse_background_jobs(raw: &Json) -> Vec<BackgroundJob> {
	raw.items()
		.iter()
		.filter_map(|job| {
			let id = job["id"].as_str().filter(|s| !s.is_empty())?;
			let line = job["line"].as_str().filter(|s| !s.is_empty())?;
			Some(BackgroundJob { id: id.to_owned().into(), line: line.to_owned().into() })
		})
		.collect()
}

/// Parses `lesson_work`'s JSON payload into typed live work.
pub(crate) fn parse_work(raw: &Json) -> LiveWork {
	let live = raw["live"].truthy();
	let cause = raw["cause"].as_str().and_then(TurnCause::parse);
	let steps = raw["steps"]
		.items()
		.iter()
		.map(|step| WorkStep { id: step["id"].shared(), text: step["text"].shared(), reads: step["reads"].truthy() })
		.filter(|step| !step.text.is_empty())
		.collect();
	let approvals = raw["approvals"].items().iter().filter_map(parse_approval).collect();
	let jobs = parse_background_jobs(&raw["jobs"]);
	let reading_file_id = raw["readingFileId"].opt_shared();
	LiveWork { live, cause, steps, approvals, jobs, reading_file_id }
}

/// The lesson's saved title, when it has one that is not blank.
pub(crate) fn saved_title(raw: &Json) -> Option<&str> {
	raw["title"].as_str().filter(|title| !title.trim().is_empty())
}

/// Projects a raw chat record JSON from `gs_store` into the lesson page's typed view.
pub(crate) fn project_chat(raw: &Json) -> LessonRecord {
	let id = raw["id"].shared();
	let title_str = saved_title(raw).unwrap_or("Lesson");
	let title = SharedString::from(title_str.to_owned());
	let space_id = raw["spaceId"].opt_shared();
	let deadline_id = raw["deadlineId"].opt_shared();
	let kind = ChatKind::of(raw);
	let plan_running = plan_running_now(raw);
	let messages = raw["messages"].items();
	let tree = raw.get("tree").filter(|t| !t.is_null());
	let stop_json = lesson_stop(messages, tree, None);
	let finished_node = stop_json.as_ref().and_then(|s| s["nodeId"].as_str());
	let plan = project_plan(tree, messages, finished_node);
	let stop = stop_json.as_ref().and_then(parse_stop);
	let failed = failed_output_call_ids(messages);
	// A lesson a key opened on a pick has started as surely as one opened on words.
	let unstarted = !messages.iter().any(|m| Role::User.is(m) || Role::Assistant.is(m) || is_learner_pick(m));
	let (items, wrote) = project_items(messages, &failed);
	let kept = kept_sentences(&id, messages)
		.into_iter()
		.map(|entry| KeptItem {
			tool_call_id: entry.sentence["of"]["toolCallId"].shared(),
			node_id: SharedString::from(entry.node_id),
			text: entry.sentence["text"].shared(),
			phrase: entry.sentence["phrase"].opt_shared(),
			source: entry.sentence["source"].opt_shared(),
		})
		.collect();
	let pending = project_pending(messages);
	let open_problem = active_problem_of(messages).is_some();
	// A turn that only poses a problem has spoken: the problem is on the page.
	let teacher_spoke = wrote || open_problem;
	let posed_problem = messages.iter().filter(|m| Role::Assistant.is(m)).any(|m| m["content"].items().iter().any(|b| b["type"].as_str() == Some("toolCall") && b["name"].as_str() == Some("problem")));
	let sheet_labels = derive_sheet_labels(messages, &plan, &failed);
	LessonRecord { id, title, space_id, deadline_id, kind, plan_running, must_answer_first: must_answer_first(raw), plan, items, kept, pending, stop, unstarted, teacher_spoke, posed_problem, open_problem, sheet_labels }
}

fn project_plan(tree: Option<&Json>, messages: &[Json], finished_node: Option<&str>) -> LessonPlan {
	let Some(tree) = tree.filter(|t| !t["nodes"].items().is_empty()) else {
		return LessonPlan::default();
	};
	let bar = step_bar(tree, messages, finished_node);
	let openers = shown_openers(messages);
	let opener_nodes: HashMap<String, String> = openers.iter().filter_map(|(id, o)| o["quiz"]["nodeId"].as_str().map(|n| (id.clone(), n.to_owned()))).collect();
	let statuses = derive_plan_statuses_lh(tree, messages, &opener_nodes);
	let nodes = tree["nodes"].items();
	let answers = step_answers(messages);
	let steps: Vec<PlanStep> = ordered_plan_ids(tree)
		.into_iter()
		.filter_map(|id| {
			let node = nodes.iter().rev().find(|n| n["id"].str_or_empty() == id)?;
			let title = node["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(id);
			let (jump, visited) = (answers.get(id).and_then(|list| step_jump(list)), statuses.visited.contains(id));
			Some(PlanStep { id: SharedString::from(id.to_owned()), title: SharedString::from(title.to_owned()), jump, visited })
		})
		.collect();
	let current = statuses.current.as_deref().and_then(|curr| steps.iter().position(|step| step.id.as_ref() == curr));
	let place = |id: Option<&str>| steps.iter().position(|step| Some(step.id.as_ref()) == id);
	let links = tree["edges"].items().iter().filter_map(|e| Some((place(e["from"].as_str())?, place(e["to"].as_str())?))).collect();
	LessonPlan { steps, done: bar.done, current, links }
}

fn parse_stop(stop: &Json) -> Option<LessonStop> {
	let kind = match stop["kind"].as_str()? {
		"topic" => StopKind::Topic,
		"problem" => StopKind::Problem,
		"end" => StopKind::End,
		_ => return None,
	};
	let stop_of = stop["stopOf"].shared();
	let next_title = stop["next"].opt_shared();
	let kept_going = stop["keptGoing"].truthy();
	Some(LessonStop { kind, stop_of, next_title, kept_going })
}

/// Each plan step's answered questions in order:
/// the call id, and whether it was right, or None for an ungraded explain answer.
fn step_answers(messages: &[Json]) -> HashMap<String, Vec<(SharedString, Option<bool>)>> {
	let mut asked: HashMap<&str, (&str, &str)> = HashMap::new();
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
						asked.insert(call["id"].str_or_empty(), (tool, node));
					}
				}
			}
			Some(Role::ToolResult) if is_ok_tool_result(msg) => {
				let call_id = msg["toolCallId"].str_or_empty();
				let (Some((tool, node)), details) = (asked.get(call_id), &msg["details"]) else { continue };
				if details["dismissed"].truthy() {
					continue;
				}
				let outcome = match (details["dontKnow"].truthy(), is_open_graded_tool(tool)) {
					(true, _) => Some(false),
					(false, true) => grades.get(call_id).copied(),
					(false, false) => match details["correct"].as_bool() {
						Some(right) => Some(right),
						None => continue,
					},
				};
				answers.entry((*node).to_owned()).or_default().push((SharedString::from(call_id.to_owned()), outcome));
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

fn project_pending(messages: &[Json]) -> Option<PendingQuestion> {
	if let Some(dangling) = dangling_question_of(messages) {
		return Some(build_pending_question(&dangling.tool_call_id, None, &dangling.tool, &dangling.input));
	}
	let openers = shown_openers(messages);
	for (id, opener) in openers.iter() {
		if opener.get("answer").is_none() {
			return Some(build_pending_question(id, Some(id), "quiz", &opener["quiz"]));
		}
	}
	None
}

/// Parses one SSE line from `TurnHandle::subscribe` into a `StreamEvent`.
pub(crate) fn parse_sse_line(frame: &str) -> Option<StreamEvent> {
	let payload = frame.trim().strip_prefix("data:")?.trim();
	if payload == "[DONE]" {
		return Some(StreamEvent::Done);
	}
	let parsed = parse(payload).ok()?;
	match parsed["type"].as_str()? {
		"message_update" => Some(StreamEvent::MessageUpdate(assistant_text(&parsed["message"]))),
		"message_end" => Some(StreamEvent::MessageEnd(assistant_text(&parsed["message"]))),
		"error" => {
			let text = parsed["errorText"].as_str().or_else(|| parsed["message"].as_str()).unwrap_or("The turn failed.");
			Some(StreamEvent::Error(text.to_owned()))
		}
		_ => None,
	}
}

fn assistant_text(message: &Json) -> String {
	if !Role::Assistant.is(message) {
		return String::new();
	}
	user_facing_text_of(&message["content"], None).join("\n\n")
}

#[cfg(test)]
mod tests {
	use gs_base::config::Paths;
	use gs_base::ids;
	use gs_json::json;
	use gs_services::turns::turn_runs::clear_turn_failure;

	use super::*;
	use crate::derive::lesson::Verdict;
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
		let answers = step_answers(&messages);
		assert_eq!(step_jump(&answers["a"]), Some(StepJump { to: "e1".into(), right: Some((1, 2)) }));
		assert_eq!(step_jump(&[(SharedString::from("e1"), None)]), Some(StepJump { to: "e1".into(), right: None }));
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
		assert_eq!(verdict, Some(Verdict::Right));
		assert_eq!(right_json["correct"], json!(true));
		assert_eq!(right_json["confidence"], json!(80.0));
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
	fn parse_work_reads_approval_view_subject_object() {
		let raw = json!({
			"live": true,
			"cause": "answer",
			"steps": [{ "id": "s1", "text": "Checking files", "reads": true }],
			"approvals": [{
				"id": "appr_1",
				"text": "Run a command?",
				"subject": { "kind": "command", "text": "ls notes" }
			}],
			"readingFileId": "f_0123456789ab"
		});
		let work = parse_work(&raw);
		assert!(work.live);
		assert_eq!(work.cause, Some(TurnCause::Answer));
		assert_eq!(work.steps.len(), 1);
		assert_eq!(work.approvals.len(), 1);
		assert_eq!(work.reading_file_id.as_deref(), Some("f_0123456789ab"));
		assert_eq!(parse_work(&json!({ "live": true, "readingFileId": "" })).reading_file_id, None);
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
	fn parse_sse_line_reads_updates_errors_and_done() {
		assert_eq!(parse_sse_line("data: [DONE]\n\n"), Some(StreamEvent::Done));
		let update = r#"data: {"type":"message_update","message":{"role":"assistant","content":[{"type":"text","text":"Hello"}]}}"#;
		assert_eq!(parse_sse_line(update), Some(StreamEvent::MessageUpdate("Hello".to_owned())));
		let err = r#"data: {"type":"error","errorText":"Not logged in"}"#;
		assert_eq!(parse_sse_line(err), Some(StreamEvent::Error("Not logged in".to_owned())));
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
			let chat = app.stores.chats.create_chat("Limits", Some("study"), None, None, &[]).unwrap();
			let chat_id = chat["id"].str_or_empty().to_owned();
			let input = gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Text { text: "Check limits".to_owned(), attachments: None, about: None });
			let reply = gs_services::turns::chat_handler::handle_chat_input(&app, &chat_id, input).await;
			assert!(reply.ok(), "{}", reply.text());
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
			let retry = gs_services::turns::chat_handler::handle_chat_input(&app, &chat_id, gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Continue)).await;
			assert!(retry.ok(), "{}", retry.text());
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
	fn the_lesson_page_lists_only_the_picks_the_chat_s_teacher_can_carry_out_and_reading_writes_nothing() {
		let root = std::env::temp_dir().join(format!("gs-lesson-folder-{}", ids::uuid()));
		std::fs::create_dir_all(root.join("data")).unwrap();
		std::fs::create_dir_all(root.join("code")).unwrap();
		crate::records::feed::tests::RUNTIME.block_on(async {
			let app = gs_services::App::new(Paths::new(root.join("data"), root.join("home"), root.join("tmp"), root.clone()), None);
			let space = app.stores.spaces.create_space(&gs_json::json!({ "name": "CSE 21" })).unwrap()["id"].str_or_empty().to_owned();
			let plain = app.stores.chats.create_chat("Limits", Some("study"), Some(&space), None, &[]).unwrap()["id"].str_or_empty().to_owned();
			let code = root.join("code").to_string_lossy().into_owned();
			let in_folder = gs_services::turns::folder_chats::create_folder_chat(&app, "Linked lists", None, &code).unwrap()["id"].str_or_empty().to_owned();
			let file = app.paths.chats.join(format!("{plain}.json"));
			let before = std::fs::read(&file).unwrap();
			assert!(read_lesson_page(&app, &plain).1.contains(&IdeaPick::DrawIt));
			assert!(!read_lesson_page(&app, &in_folder).1.contains(&IdeaPick::DrawIt), "a chat begun in a folder draws nothing");
			read_lesson(&app, &plain);
			assert_eq!(std::fs::read(&file).unwrap(), before, "reading the chat wrote it");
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
			let chat = app.stores.chats.create_chat("Fractions", Some("study"), None, None, &[]).unwrap();
			let chat_id = chat["id"].str_or_empty().to_owned();
			let input = gs_core::messages::input_events::TurnInput::Chat(gs_core::messages::input_events::ChatInput::Text { text: "Help with x/2 = 5".to_owned(), attachments: None, about: None });
			let reply = gs_services::turns::chat_handler::handle_chat_input(&app, &chat_id, input).await;
			assert!(reply.ok(), "{}", reply.text());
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
					"fits": false,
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
