//! Typed views of a lesson's persisted record, live work, pending question and turn stream.
//! Reads from `gs_services` and derives plan position, stops and pending questions through
//! `gs_core`, so the window never duplicates server rules.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, failed_output_call_ids, user_facing_text_of};
use gs_core::messages::pending::is_question_tool;
use gs_core::messages::role::{Role, is_custom, is_ok_tool_result};
use gs_core::session::plan::derive_plan_statuses_lh;
use gs_core::session::plan_step_bar::{ordered_plan_ids, step_bar};
use gs_core::session::turn_cause::TurnCause;
use gs_core::study::topic_end::{lesson_stop, shown_openers};
use gs_json::{Json, parse};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::turn_failure;
use gs_services::turns::turn_work::lesson_work;

pub(crate) use super::lesson_approvals::ApprovalItem;
use super::lesson_approvals::parse_approval;
use super::lesson_questions::{ChoiceSpec, CodeSpec, WrittenSpec, build_pending_question, choice_options_descriptions_and_right};
use super::lesson_sheets::{LessonExtras, VisualFigure, derive_sheet_labels, extract_visual_result, read_lesson_extras};
use super::plugins_runtime::{DemoArtifact, extract_demo_steer};
use crate::derive::learner_files::{LearnerFile, learner_said};
use crate::derive::lesson::Verdict;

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

/// An answered question kept in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredRecord {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	pub(crate) options: Vec<SharedString>,
	pub(crate) is_choice: bool,
	pub(crate) given_text: Option<SharedString>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
	pub(crate) thinking: Option<SharedString>,
}

/// A printed page figure shown in the reading column or beside a wait step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FigureData {
	pub(crate) bytes: Arc<[u8]>,
	pub(crate) file: SharedString,
	pub(crate) page_label: SharedString,
	pub(crate) caption: SharedString,
}

/// One item in the lesson's reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecordItem {
	Teacher(SharedString),
	/// The learner's words and the files sent with them.
	Learner(SharedString, Vec<LearnerFile>),
	Answered(AnsweredRecord),
	Thinking { id: SharedString, text: SharedString },
	#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "constructed by Mac layout fixtures until PDF page pieces are projected"))]
	Figure(FigureData),
	Visual(VisualFigure),
	Demo(DemoArtifact),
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

/// The persisted lesson as the page draws it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LessonRecord {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) deadline_id: Option<SharedString>,
	pub(crate) kind: ChatKind,
	pub(crate) plan: LessonPlan,
	pub(crate) items: Vec<RecordItem>,
	pub(crate) pending: Option<PendingQuestion>,
	pub(crate) stop: Option<LessonStop>,
	/// True when no user or assistant message has landed yet (only hidden context markers, if any).
	pub(crate) unstarted: bool,
	pub(crate) has_teacher_words: bool,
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

/// Live turn work read from `gs_services::turns::turn_work::lesson_work`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LiveWork {
	pub(crate) live: bool,
	pub(crate) cause: Option<TurnCause>,
	pub(crate) steps: Vec<WorkStep>,
	pub(crate) approvals: Vec<ApprovalItem>,
}

/// Everything the lesson page loads for one chat.
#[derive(Clone, Debug)]
pub(crate) struct LessonLoad {
	pub(crate) record: Option<LessonRecord>,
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

/// Reads the persisted record, live work, running flag and any turn failure for `chat_id`.
pub(crate) fn read_lesson(app: &Arc<gs_services::App>, chat_id: &str) -> LessonLoad {
	let raw = app.stores.chats.get_chat(chat_id);
	let record = raw.as_ref().map(project_chat);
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
	LessonLoad { record, extras, work, failure, running, reviews }
}

/// Reads the live turn work for `chat_id`.
pub(crate) fn read_work(app: &Arc<gs_services::App>, chat_id: &str) -> LiveWork {
	lesson_work(app, chat_id).map(|raw| parse_work(&raw)).unwrap_or_default()
}

/// Parses `lesson_work`'s JSON payload into typed live work.
pub(crate) fn parse_work(raw: &Json) -> LiveWork {
	let live = raw["live"].truthy();
	let cause = raw["cause"].as_str().and_then(TurnCause::parse);
	let steps = raw["steps"]
		.items()
		.iter()
		.map(|step| WorkStep { id: SharedString::from(step["id"].str_or_empty().to_owned()), text: SharedString::from(step["text"].str_or_empty().to_owned()), reads: step["reads"].truthy() })
		.filter(|step| !step.text.is_empty())
		.collect();
	let approvals = raw["approvals"].items().iter().filter_map(parse_approval).collect();
	LiveWork { live, cause, steps, approvals }
}

/// Projects a raw chat record JSON from `gs_store` into the lesson page's typed view.
pub(crate) fn project_chat(raw: &Json) -> LessonRecord {
	let id = SharedString::from(raw["id"].str_or_empty().to_owned());
	let title_str = raw["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or("Lesson");
	let title = SharedString::from(title_str.to_owned());
	let space_id = raw["spaceId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let deadline_id = raw["deadlineId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let kind = ChatKind::of(raw);
	let messages = raw["messages"].items();
	let tree = raw.get("tree").filter(|t| !t.is_null());
	let stop_json = lesson_stop(messages, tree, None);
	let finished_node = stop_json.as_ref().and_then(|s| s["nodeId"].as_str());
	let plan = project_plan(tree, messages, finished_node);
	let stop = stop_json.as_ref().and_then(parse_stop);
	let failed = failed_output_call_ids(messages);
	let unstarted = !messages.iter().any(|m| Role::User.is(m) || Role::Assistant.is(m));
	let (items, has_teacher_words) = project_items(messages, &failed);
	let pending = project_pending(messages);
	let open_problem = active_problem_of(messages).is_some();
	let posed_problem = messages.iter().filter(|m| Role::Assistant.is(m)).any(|m| m["content"].items().iter().any(|b| b["type"].as_str() == Some("toolCall") && b["name"].as_str() == Some("problem")));
	let sheet_labels = derive_sheet_labels(messages, &plan, &failed);
	LessonRecord { id, title, space_id, deadline_id, kind, plan, items, pending, stop, unstarted, has_teacher_words, posed_problem, open_problem, sheet_labels }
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
	let stop_of = SharedString::from(stop["stopOf"].str_or_empty().to_owned());
	let next_title = stop["next"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let kept_going = stop["keptGoing"].truthy();
	Some(LessonStop { kind, stop_of, next_title, kept_going })
}

fn project_items(messages: &[Json], failed: &HashSet<String>) -> (Vec<RecordItem>, bool) {
	let mut question_calls: HashMap<String, (&str, &Json)> = HashMap::new();
	for msg in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for call in msg["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
			let name = call["name"].str_or_empty();
			if is_question_tool(name) {
				question_calls.insert(call["id"].str_or_empty().to_owned(), (name, &call["arguments"]));
			}
		}
	}
	let mut items = Vec::new();
	let mut has_teacher_words = false;
	for msg in messages {
		match Role::of(msg) {
			Some(Role::Assistant) => {
				for text in user_facing_text_of(&msg["content"], Some(failed)) {
					has_teacher_words = true;
					items.push(RecordItem::Teacher(SharedString::from(text)));
				}
			}
			Some(Role::User) => {
				let (words, files) = learner_said(&msg["content"]);
				let last = words.len().saturating_sub(1);
				if words.is_empty() && !files.is_empty() {
					items.push(RecordItem::Learner(SharedString::default(), files));
				} else {
					// The files show under the message's last words.
					let mut files = Some(files);
					for (at, text) in words.into_iter().enumerate() {
						let with = if at == last { files.take().unwrap_or_default() } else { Vec::new() };
						items.push(RecordItem::Learner(SharedString::from(text), with));
					}
				}
			}
			Some(Role::ToolResult) if is_ok_tool_result(msg) => {
				let call_id = msg["toolCallId"].str_or_empty();
				if let Some((tool_name, args)) = question_calls.get(call_id)
					&& let Some(answered) = project_answered(call_id, tool_name, args, &msg["details"])
				{
					items.push(RecordItem::Answered(answered));
				} else if let Some(visual) = extract_visual_result(msg) {
					items.push(RecordItem::Visual(visual));
				}
			}
			_ => {
				if is_custom(msg, "practice-thinking")
					&& let Some(text) = msg["details"]["text"]
						.as_str()
						.or_else(|| msg["content"].as_str())
						.map(str::trim)
						.filter(|s| !s.is_empty())
				{
					let id = msg["id"].as_str().filter(|s| !s.is_empty()).map_or_else(|| format!("pt-{}", items.len()), str::to_owned);
					items.push(RecordItem::Thinking { id: SharedString::from(id), text: SharedString::from(text.to_owned()) });
				} else if let Some(demo) = extract_demo_steer(msg) {
					items.push(RecordItem::Demo(demo));
				}
			}
		}
	}
	(items, has_teacher_words)
}

/// Each plan step's answered questions in order, as `planStepBar` in plan-step-bar.ts finds them:
/// the call id, and whether it was right, or None for an explain answer, which is not graded.
fn step_answers(messages: &[Json]) -> HashMap<String, Vec<(SharedString, Option<bool>)>> {
	let mut asked: HashMap<&str, (&str, &str)> = HashMap::new();
	let mut answers: HashMap<String, Vec<(SharedString, Option<bool>)>> = HashMap::new();
	for msg in messages {
		match Role::of(msg) {
			Some(Role::Assistant) => {
				for call in msg["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
					if let (Some(tool @ ("quiz" | "explain")), Some(node)) = (call["name"].as_str(), call["arguments"]["nodeId"].as_str()) {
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
				let outcome = match (details["dontKnow"].truthy(), *tool) {
					(true, _) => Some(false),
					(false, "explain") => None,
					(false, _) => match details["correct"].as_bool() {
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

fn project_answered(call_id: &str, tool_name: &str, args: &Json, details: &Json) -> Option<AnsweredRecord> {
	if details["dismissed"].truthy() {
		return None;
	}
	let question = SharedString::from(args["question"].str_or_empty().to_owned());
	let dont_know = details["dontKnow"].truthy();
	let (choices, _, right) = choice_options_descriptions_and_right(args, None);
	let is_choice = matches!(tool_name, "quiz" | "probe") || (tool_name == "ask_user_question" && !choices.is_empty());
	let given_text = if dont_know {
		None
	} else if let Some(answers) = details["answers"].as_arr().filter(|a| !a.is_empty()) {
		let joined = answers.iter().filter_map(|a| a["label"].as_str()).collect::<Vec<_>>().join(", ");
		(!joined.is_empty()).then(|| SharedString::from(joined))
	} else if let Some(code) = details["code"].as_str().filter(|c| !c.trim().is_empty()) {
		Some(SharedString::from(code.to_owned()))
	} else if let Some(other) = details["other"].as_str().filter(|t| !t.trim().is_empty()) {
		Some(SharedString::from(other.to_owned()))
	} else {
		details["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let verdict = if dont_know {
		Some(Verdict::DidntKnow)
	} else {
		details["correct"].as_bool().map(|right| if right { Verdict::Right } else { Verdict::Wrong })
	};
	let options: Vec<SharedString> = choices.iter().map(|c| c.label.clone()).collect();
	let right_text = if is_choice {
		let labels: Vec<&str> = right.into_iter().filter_map(|i| choices.get(i).map(|c| c.label.as_ref())).collect();
		(!labels.is_empty()).then(|| SharedString::from(labels.join(" and ")))
	} else {
		args["correctAnswer"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let thinking = details["thinking"]
		.as_str()
		.or_else(|| details["note"].as_str())
		.map(str::trim)
		.filter(|s| !s.is_empty())
		.map(|s| SharedString::from(s.to_owned()));
	Some(AnsweredRecord { tool_call_id: SharedString::from(call_id.to_owned()), question, options, is_choice, given_text, dont_know, verdict, right_text, thinking })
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
		assert!(record.has_teacher_words);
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
	fn project_chat_extracts_earlier_turn_thinking_and_practice_thinking_markers() {
		let chat = json!({
			"id": "chat_think",
			"title": "Thinking traces",
			"kind": "study",
			"messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "Q1?", "options": [{ "label": "A", "value": "a" }], "correctAnswer": "a" } }, { "type": "toolCall", "id": "q2", "name": "quiz", "arguments": { "question": "Q2?", "options": [{ "label": "B", "value": "b" }], "correctAnswer": "b" } }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "q1", "isError": false, "details": { "answers": [{ "label": "A" }], "correct": true, "thinking": "Checked base rate." }, "timestamp": 2 },
				{ "role": "toolResult", "toolCallId": "q2", "isError": false, "details": { "answers": [{ "label": "B" }], "correct": true, "note": "Legacy note field." }, "timestamp": 3 },
				{ "id": "pt_1", "role": "custom", "customType": "practice-thinking", "details": { "text": "Try splitting by cases." }, "timestamp": 4 }
			]
		});
		let record = project_chat(&chat);
		assert_eq!(record.items.len(), 3);
		assert!(matches!(&record.items[0], RecordItem::Answered(a) if a.thinking.as_deref() == Some("Checked base rate.")));
		assert!(matches!(&record.items[1], RecordItem::Answered(a) if a.thinking.as_deref() == Some("Legacy note field.")));
		assert!(matches!(&record.items[2], RecordItem::Thinking { id, text } if id.as_ref() == "pt_1" && text.as_ref() == "Try splitting by cases."));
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
			}]
		});
		let work = parse_work(&raw);
		assert!(work.live);
		assert_eq!(work.cause, Some(TurnCause::Answer));
		assert_eq!(work.steps.len(), 1);
		assert_eq!(work.approvals.len(), 1);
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
			assert!(recovered.record.as_ref().is_some_and(|r| r.has_teacher_words));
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
			assert!(record.has_teacher_words);
			assert!(record.items.iter().any(|item| matches!(item, RecordItem::Teacher(t) if t.contains("Multiply both sides"))));
		});
		let _ = std::fs::remove_dir_all(&root);
	}
}
