//! Typed views of a lesson's persisted record, live work, pending question and turn stream.
//! Reads from `gs_services` and derives plan position, stops and pending questions through
//! `gs_core`, so the window never duplicates server rules.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::native_messages::{active_problem_of, dangling_question_of, failed_output_call_ids, user_facing_text_of};
use gs_core::messages::pending::is_question_tool;
use gs_core::messages::role::{Role, is_ok_tool_result};
use gs_core::session::plan::derive_plan_statuses_lh;
use gs_core::session::plan_step_bar::step_bar;
use gs_core::session::question_core::{coerce_correct_answer, level_percent, parse_options_if_string};
use gs_core::session::turn_cause::TurnCause;
use gs_core::study::topic_end::{lesson_stop, shown_openers};
use gs_json::{Json, json, parse};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::turn_failure;
use gs_services::turns::turn_work::lesson_work;

use super::lesson_sheets::{LessonExtras, VisualFigure, derive_sheet_labels, extract_visual_result, read_lesson_extras};
use crate::derive::lesson::Verdict;

/// One step of the lesson's plan, in learning order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlanStep {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
}

/// The lesson's plan and where the learner stands in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LessonPlan {
	pub(crate) steps: Vec<PlanStep>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
}

/// One option of a multiple-choice question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChoiceOption {
	pub(crate) label: SharedString,
	pub(crate) value: SharedString,
}

/// The form a question takes in Your turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum QuestionKind {
	Choice { choices: Vec<ChoiceOption>, right: Vec<usize> },
	Typed { correct_answer: Option<SharedString>, kind_name: &'static str },
}

/// A question waiting for the learner's answer in Your turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingQuestion {
	pub(crate) tool_call_id: SharedString,
	/// Set when this question is a stored next-topic opener rather than a pending tool call.
	pub(crate) opener_call_id: Option<SharedString>,
	pub(crate) question: SharedString,
	pub(crate) kind: QuestionKind,
}

impl PendingQuestion {
	pub(crate) fn is_choice(&self) -> bool {
		matches!(self.kind, QuestionKind::Choice { .. })
	}

	pub(crate) fn choices(&self) -> &[ChoiceOption] {
		match &self.kind {
			QuestionKind::Choice { choices, .. } => choices,
			QuestionKind::Typed { .. } => &[],
		}
	}

	pub(crate) fn right_indices(&self) -> &[usize] {
		match &self.kind {
			QuestionKind::Choice { right, .. } => right,
			QuestionKind::Typed { .. } => &[],
		}
	}

	pub(crate) fn typed_right(&self) -> Option<&SharedString> {
		match &self.kind {
			QuestionKind::Typed { correct_answer, .. } => correct_answer.as_ref(),
			QuestionKind::Choice { .. } => None,
		}
	}
}

/// An answered question kept in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredRecord {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	pub(crate) is_choice: bool,
	pub(crate) given_text: Option<SharedString>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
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
	Learner(SharedString),
	Answered(AnsweredRecord),
	#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "constructed by Mac layout fixtures until PDF page pieces are projected"))]
	Figure(FigureData),
	Visual(VisualFigure),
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LessonRecord {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) kind: ChatKind,
	pub(crate) plan: LessonPlan,
	pub(crate) items: Vec<RecordItem>,
	pub(crate) pending: Option<PendingQuestion>,
	pub(crate) stop: Option<LessonStop>,
	pub(crate) has_teacher_words: bool,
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

/// A tool approval waiting for the learner's Allow or Deny press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ApprovalItem {
	pub(crate) id: SharedString,
	pub(crate) text: SharedString,
	pub(crate) subject: SharedString,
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
	let extras = read_lesson_extras(app, chat_id);
	LessonLoad { record, extras, work, failure, running }
}

/// Reads the live turn work for `chat_id`.
pub(crate) fn read_work(app: &Arc<gs_services::App>, chat_id: &str) -> LiveWork {
	lesson_work(app, chat_id).map(|raw| parse_work(&raw)).unwrap_or_default()
}

/// Parses `lesson_work`'s JSON payload into typed live work.
pub(crate) fn parse_work(raw: &Json) -> LiveWork {
	let live = raw["live"].truthy();
	let cause = raw["cause"].as_str().and_then(parse_cause);
	let steps = raw["steps"]
		.items()
		.iter()
		.map(|step| WorkStep { id: SharedString::from(step["id"].str_or_empty().to_owned()), text: SharedString::from(step["text"].str_or_empty().to_owned()), reads: step["reads"].truthy() })
		.filter(|step| !step.text.is_empty())
		.collect();
	let approvals = raw["approvals"]
		.items()
		.iter()
		.filter_map(|item| {
			let id = item["id"].as_str().filter(|id| !id.is_empty())?;
			let subject = item["subject"]["text"].as_str().or_else(|| item["subject"].as_str()).unwrap_or("");
			Some(ApprovalItem { id: SharedString::from(id.to_owned()), text: SharedString::from(item["text"].str_or_empty().to_owned()), subject: SharedString::from(subject.to_owned()) })
		})
		.collect();
	LiveWork { live, cause, steps, approvals }
}

fn parse_cause(raw: &str) -> Option<TurnCause> {
	match raw {
		"first" => Some(TurnCause::First),
		"answer" => Some(TurnCause::Answer),
		"message" => Some(TurnCause::Message),
		"hint" => Some(TurnCause::Hint),
		"simpler" => Some(TurnCause::Simpler),
		"next" => Some(TurnCause::Next),
		"open-problem" => Some(TurnCause::OpenProblem),
		"retry" => Some(TurnCause::Retry),
		"job" => Some(TurnCause::Job),
		"talk" => Some(TurnCause::Talk),
		_ => None,
	}
}

/// Projects a raw chat record JSON from `gs_store` into the lesson page's typed view.
pub(crate) fn project_chat(raw: &Json) -> LessonRecord {
	let id = SharedString::from(raw["id"].str_or_empty().to_owned());
	let title_str = raw["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or("Lesson");
	let title = SharedString::from(title_str.to_owned());
	let space_id = raw["spaceId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
	let kind = ChatKind::of(raw);
	let messages = raw["messages"].items();
	let tree = raw.get("tree").filter(|t| !t.is_null());
	let stop_json = lesson_stop(messages, tree, None);
	let finished_node = stop_json.as_ref().and_then(|s| s["nodeId"].as_str());
	let plan = project_plan(tree, messages, finished_node);
	let stop = stop_json.as_ref().and_then(parse_stop);
	let failed = failed_output_call_ids(messages);
	let (items, has_teacher_words) = project_items(messages, &failed);
	let pending = project_pending(messages);
	let open_problem = active_problem_of(messages).is_some();
	let sheet_labels = derive_sheet_labels(messages, &plan, &failed);
	LessonRecord { id, title, space_id, kind, plan, items, pending, stop, has_teacher_words, open_problem, sheet_labels }
}

fn project_plan(tree: Option<&Json>, messages: &[Json], finished_node: Option<&str>) -> LessonPlan {
	let Some(tree) = tree.filter(|t| !t["nodes"].items().is_empty()) else {
		return LessonPlan::default();
	};
	let bar = step_bar(tree, messages, finished_node);
	let openers = shown_openers(messages);
	let opener_nodes: HashMap<String, String> = openers.iter().filter_map(|(id, o)| o["quiz"]["nodeId"].as_str().map(|n| (id.clone(), n.to_owned()))).collect();
	let statuses = derive_plan_statuses_lh(tree, messages, &opener_nodes);
	let steps = ordered_nodes(tree);
	let current = statuses.current.as_deref().and_then(|curr| steps.iter().position(|step| step.id.as_ref() == curr));
	LessonPlan { steps, done: bar.done, current }
}

/// Plan nodes in prerequisite order matching `plan_step_bar`, using each node's title or id.
fn ordered_nodes(tree: &Json) -> Vec<PlanStep> {
	let nodes = tree["nodes"].items();
	let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n["id"].str_or_empty(), i)).collect();
	let mut indegree: HashMap<&str, usize> = nodes.iter().map(|n| (n["id"].str_or_empty(), 0)).collect();
	let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
	for edge in tree["edges"].items() {
		let (Some(from), Some(to)) = (edge["from"].as_str(), edge["to"].as_str()) else { continue };
		if index.contains_key(from) && index.contains_key(to) {
			*indegree.entry(to).or_insert(0) += 1;
			next.entry(from).or_default().push(to);
		}
	}
	let mut ready: Vec<&str> = nodes.iter().map(|n| n["id"].str_or_empty()).filter(|id| indegree[id] == 0).collect();
	let mut order: Vec<&str> = Vec::new();
	while !ready.is_empty() {
		ready.sort_by_key(|id| index[id]);
		let id = ready.remove(0);
		order.push(id);
		for &to in next.get(id).into_iter().flatten() {
			let deg = indegree.entry(to).or_insert(0);
			*deg = deg.wrapping_sub(1);
			if *deg == 0 {
				ready.push(to);
			}
		}
	}
	for node in nodes {
		let id = node["id"].str_or_empty();
		if !order.contains(&id) {
			order.push(id);
		}
	}
	order
		.into_iter()
		.filter_map(|id| {
			let node = nodes.iter().rev().find(|n| n["id"].str_or_empty() == id)?;
			let title = node["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(id);
			Some(PlanStep { id: SharedString::from(id.to_owned()), title: SharedString::from(title.to_owned()) })
		})
		.collect()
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
				for text in user_facing_text_of(&msg["content"], None) {
					items.push(RecordItem::Learner(SharedString::from(text)));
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
			_ => {}
		}
	}
	(items, has_teacher_words)
}

fn project_answered(call_id: &str, tool_name: &str, args: &Json, details: &Json) -> Option<AnsweredRecord> {
	if details["dismissed"].truthy() {
		return None;
	}
	let question = SharedString::from(args["question"].str_or_empty().to_owned());
	let dont_know = details["dontKnow"].truthy();
	let is_choice = tool_name == "quiz" || (tool_name == "ask_user_question" && !parsed_options(args).is_empty());
	let given_text = if dont_know {
		None
	} else if let Some(answers) = details["answers"].as_arr().filter(|a| !a.is_empty()) {
		let joined = answers.iter().filter_map(|a| a["label"].as_str()).collect::<Vec<_>>().join(", ");
		(!joined.is_empty()).then(|| SharedString::from(joined))
	} else {
		details["text"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let verdict = if dont_know {
		Some(Verdict::DidntKnow)
	} else {
		details["correct"].as_bool().map(|right| if right { Verdict::Right } else { Verdict::Wrong })
	};
	let right_text = if is_choice {
		let (choices, right) = choice_options_and_right(args);
		let labels: Vec<&str> = right.into_iter().filter_map(|i| choices.get(i).map(|c| c.label.as_ref())).collect();
		(!labels.is_empty()).then(|| SharedString::from(labels.join(" and ")))
	} else {
		args["correctAnswer"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	Some(AnsweredRecord { tool_call_id: SharedString::from(call_id.to_owned()), question, is_choice, given_text, dont_know, verdict, right_text })
}

fn project_pending(messages: &[Json]) -> Option<PendingQuestion> {
	if let Some(dangling) = dangling_question_of(messages) {
		return Some(question_from_args(&dangling.tool_call_id, None, &dangling.tool, &dangling.input));
	}
	let openers = shown_openers(messages);
	for (id, opener) in openers.iter() {
		if opener.get("answer").is_none() {
			return Some(question_from_args(id, Some(id), "quiz", &opener["quiz"]));
		}
	}
	None
}

fn question_from_args(tool_call_id: &str, opener_call_id: Option<&str>, tool: &str, args: &Json) -> PendingQuestion {
	let question = SharedString::from(args["question"].str_or_empty().to_owned());
	let (choices, right) = choice_options_and_right(args);
	let kind = if !choices.is_empty() {
		QuestionKind::Choice { choices, right }
	} else {
		let correct_answer = args["correctAnswer"].as_str().filter(|s| !s.trim().is_empty()).map(|s| SharedString::from(s.to_owned()));
		let kind_name = if tool == "explain" { "explain" } else { "ask" };
		QuestionKind::Typed { correct_answer, kind_name }
	};
	PendingQuestion { tool_call_id: SharedString::from(tool_call_id.to_owned()), opener_call_id: opener_call_id.map(|id| SharedString::from(id.to_owned())), question, kind }
}

fn parsed_options(args: &Json) -> Vec<Json> {
	parse_options_if_string(args.get("options")).and_then(|v| v.as_arr().cloned()).unwrap_or_default()
}

fn choice_options_and_right(args: &Json) -> (Vec<ChoiceOption>, Vec<usize>) {
	let options = parsed_options(args);
	let choices: Vec<ChoiceOption> = options
		.iter()
		.filter_map(|opt| {
			let label = opt["label"].as_str()?.trim();
			if label.is_empty() {
				return None;
			}
			let value = opt["value"].as_str().map(str::trim).filter(|v| !v.is_empty()).unwrap_or(label);
			Some(ChoiceOption { label: SharedString::from(label.to_owned()), value: SharedString::from(value.to_owned()) })
		})
		.collect();
	let keys: Vec<String> = choices.iter().map(|c| c.value.to_string()).collect();
	let coerced = coerce_correct_answer(&args["correctAnswer"], &keys);
	let right = choices.iter().enumerate().filter(|(_, opt)| coerced.iter().any(|want| want == opt.value.as_ref() || want == opt.label.as_ref())).map(|(i, _)| i).collect();
	(choices, right)
}

/// Builds the graded quiz answer payload accepted by `handle_chat_input` (`ChatInput::Answer` /
/// `OpenerAnswer`) and returns the locally derived verdict.
pub(crate) fn build_quiz_answer(question: &PendingQuestion, picked: Option<usize>, dont_know: bool, sure: Option<usize>) -> (Json, Verdict) {
	let confidence = sure.and_then(|level| u8::try_from(level).ok()).map(level_percent);
	if dont_know {
		let mut out = json!({ "kind": "quiz", "dontKnow": true });
		if let Some(conf) = confidence {
			out.set("confidence", conf);
		}
		return (out, Verdict::DidntKnow);
	}
	let Some(at) = picked.filter(|at| *at < question.choices().len()) else {
		return (json!({ "kind": "quiz", "dontKnow": true }), Verdict::DidntKnow);
	};
	let choice = &question.choices()[at];
	let right = question.right_indices();
	let correct = right.len() == 1 && right[0] == at;
	let mut out = json!({
		"kind": "quiz",
		"answers": [{ "index": at, "label": choice.label.as_ref(), "value": choice.value.as_ref() }],
		"correct": correct,
	});
	if let Some(conf) = confidence {
		out.set("confidence", conf);
	}
	let verdict = if correct { Verdict::Right } else { Verdict::Wrong };
	(out, verdict)
}

/// Builds a typed (`explain` or `ask_user_question`) answer payload for `ChatInput::Answer`.
pub(crate) fn build_typed_answer(question: &PendingQuestion, text: &str, dont_know: bool) -> Json {
	let kind_name = match question.kind {
		QuestionKind::Typed { kind_name, .. } => kind_name,
		QuestionKind::Choice { .. } => "ask",
	};
	if dont_know { json!({ "kind": kind_name, "dontKnow": true }) } else { json!({ "kind": kind_name, "text": text }) }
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
	use gs_services::turns::turn_runs::clear_turn_failure;

	use super::*;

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
		assert_eq!(pending.right_indices(), &[0]);
		let (right_json, verdict) = build_quiz_answer(&pending, Some(0), false, Some(4));
		assert_eq!(verdict, Verdict::Right);
		assert_eq!(right_json["correct"], json!(true));
		assert_eq!(right_json["confidence"], json!(80.0));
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
		assert_eq!(work.approvals[0].subject.as_ref(), "ls notes");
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
		let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
		runtime.block_on(async {
			gs_base::tasks::set_runtime();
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
		let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
		runtime.block_on(async {
			gs_base::tasks::set_runtime();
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
