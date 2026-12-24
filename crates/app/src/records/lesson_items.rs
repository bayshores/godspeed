//! What the lesson's reading column shows of its record, in order: the teacher's words, the
//! learner's, answered questions, each closed problem and how it ended, thinking and figures.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::{GRADE_ANSWER_TOOL, TOPIC_DONE_TOOL};
use gs_core::messages::lesson_markers::{OWN_TOOL_MARKER, PLAN_ENDED, PLAN_RESUMED, QUICK_CHECK};
use gs_core::messages::native_messages::{PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL, active_problem_of, shown_text_of};
use gs_core::messages::pending::is_question_tool;
use gs_core::messages::role::{Role, is_custom, is_ok_tool_result};
use gs_core::session::plan::LessonPlanState;
use gs_core::session::practice_outcomes::{Outcome, conclusion_of};
use gs_core::session::question_core::{confidence_level, is_prediction};
use gs_core::session::teacher_steps::StepNames;
use gs_core::session::tool_activity::{ToolCategory, ToolRowEnd, failed_label, format_tool_call, show_tool_inline, tool_row_end};
use gs_json::Json;

use super::JsonExt as _;
use super::lesson_questions::{choice_options_descriptions_and_right, question_tag, right_answer_text};
use super::lesson_sheets::{PosedProblem, VisualFigure, extract_visual_result, extract_visual_steer, posed_problem, step_key};
use super::plugins_runtime::{DemoArtifact, extract_demo_steer};
use crate::derive::learner_files::{LearnerFile, learner_said};
use crate::derive::lesson::{Verdict, discarded_line};
use crate::derive::lesson_layout::SheetLabel;

/// An answered question kept in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredRecord {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	/// The code, data or limits the question came with.
	pub(crate) details: Option<SharedString>,
	pub(crate) options: Vec<SharedString>,
	pub(crate) is_choice: bool,
	/// The learner answered in the code box.
	pub(crate) is_code: bool,
	/// The options picked, or what was typed to a question without options.
	pub(crate) given_text: Option<SharedString>,
	/// The learner's own words to a question with options, beside a pick or in place of one.
	pub(crate) own_words: Option<SharedString>,
	pub(crate) dont_know: bool,
	/// None while the answer is not graded, and on a prediction, which is never marked.
	pub(crate) verdict: Option<Verdict>,
	/// None until the answer is graded. With no verdict it is the right answer to a missed prediction.
	pub(crate) right_text: Option<SharedString>,
	pub(crate) thinking: Option<SharedString>,
	/// Files sent with the answer, which lessons made by earlier versions hold.
	pub(crate) files: Vec<LearnerFile>,
	pub(crate) more: Option<AnsweredMore>,
}

/// What the opened card of a graded answer adds. A skipped question, an answer the teacher has not
/// graded yet and a prediction have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredMore {
	/// What was asked and how sure the learner was: "Quiz, sure 4 of 5".
	pub(crate) kind: SharedString,
	/// The options that were neither picked nor right.
	pub(crate) others: Vec<SharedString>,
	pub(crate) explanation: Option<SharedString>,
}

/// How the teacher closed a problem: its outcome, verdict and the model solution committed when it
/// was posed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConcludedRecord {
	pub(crate) tool_call_id: SharedString,
	pub(crate) outcome: Option<Outcome>,
	pub(crate) verdict: Option<SharedString>,
	pub(crate) solution: Option<SharedString>,
}

/// A printed page figure shown in the reading column or beside a wait step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FigureData {
	pub(crate) bytes: Arc<[u8]>,
	pub(crate) file: SharedString,
	pub(crate) page_label: SharedString,
	pub(crate) caption: SharedString,
}

/// One pre-formatted inline tool call inside a collapsible `ToolGroupRecord`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolCallItem {
	pub(crate) call_id: SharedString,
	pub(crate) tool_name: SharedString,
	pub(crate) category: ToolCategory,
	pub(crate) running_label: SharedString,
	pub(crate) settled_label: SharedString,
	pub(crate) running: bool,
	pub(crate) is_error: bool,
	pub(crate) input_preview: Option<SharedString>,
	pub(crate) input_is_code: bool,
	pub(crate) copy_text: Option<SharedString>,
	pub(crate) output_preview: Option<SharedString>,
	pub(crate) output_trimmed: bool,
}

/// One or more consecutive inline tool calls grouped into a single collapsible glass row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolGroupRecord {
	pub(crate) first_call_id: SharedString,
	pub(crate) items: Vec<ToolCallItem>,
}

/// One item in the lesson's reading column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RecordItem {
	Teacher(SharedString),
	/// The next topic's title, above its opener: the lesson goes on with no stop to press.
	UpNext(SharedString),
	/// The teacher's lead-in to a new topic's opening question: words with no step of their own.
	Lead(SharedString),
	Answered(AnsweredRecord),
	/// An answered question from earlier, where it was answered, with its marker's `id` and saved `details`.
	FromEarlier { id: SharedString, details: Json },
	/// A posed problem, there from the start so that no later item moves when it closes.
	Problem(Box<PosedProblem>),
	Concluded(ConcludedRecord),
	/// A quiet line of what happened to the lesson itself: "Problem 3 discarded", "Stopped".
	Aside(SharedString),
	/// The learner's words and the files sent with them.
	Learner(SharedString, Vec<LearnerFile>),
	/// The learner's thinking on a problem and the files kept with it; either may be empty.
	Thinking { id: SharedString, text: SharedString, files: Vec<LearnerFile> },
	#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "constructed by Mac layout fixtures until PDF page pieces are projected"))]
	Figure(FigureData),
	Visual(VisualFigure),
	Demo(DemoArtifact),
	/// One or more consecutive inline tool calls rendered in place between paragraphs.
	ToolGroup(ToolGroupRecord),
	/// Visible marker where the learner ended a study plan; only the latest resumable one offers
	/// a `Resume plan` button.
	PlanEnded { id: SharedString, can_resume: bool },
}

/// Appends one inline tool item to the trailing `RecordItem::ToolGroup` when consecutive, or starts
/// a new group keyed by `item.call_id`.
fn push_tool_item(items: &mut Vec<RecordItem>, item: ToolCallItem) {
	if let Some(RecordItem::ToolGroup(group)) = items.last_mut() {
		group.items.push(item);
	} else {
		items.push(RecordItem::ToolGroup(ToolGroupRecord { first_call_id: item.call_id.clone(), items: vec![item] }));
	}
}

struct ToolCallSpec<'a> {
	call_id: &'a str,
	tool_name: &'a str,
	args: &'a Json,
	output: &'a Json,
	is_own: bool,
	is_error: bool,
	/// The message that ended the background job this call started.
	job_end: Option<&'a Json>,
}

/// Pre-formats one persisted tool call into a `ToolCallItem` on the background read thread.
fn build_tool_item(spec: ToolCallSpec<'_>, space_id: Option<&str>, names: &dyn StepNames) -> ToolCallItem {
	let copy = format_tool_call(spec.tool_name, spec.args, spec.is_own, space_id, names);
	let ToolRowEnd { output_preview, output_trimmed, is_error } = tool_row_end(spec.tool_name, spec.is_own, spec.output, spec.is_error, spec.job_end);
	let settled = if is_error { failed_label(&copy.running, copy.category, output_preview.as_deref()) } else { copy.settled };
	ToolCallItem {
		call_id: SharedString::from(spec.call_id.to_owned()),
		tool_name: SharedString::from(spec.tool_name.to_owned()),
		category: copy.category,
		running_label: SharedString::from(copy.running),
		settled_label: SharedString::from(settled),
		running: false,
		is_error,
		input_preview: copy.input_preview.map(SharedString::from),
		input_is_code: copy.input_is_code,
		copy_text: copy.copy_text.map(SharedString::from),
		output_preview: output_preview.map(SharedString::from),
		output_trimmed,
	}
}

struct MessageIndex<'a> {
	calls: HashMap<&'a str, (&'a str, &'a Json)>,
	grades: HashMap<&'a str, Verdict>,
	/// The message that ended a background job, by the call that started the job.
	job_ends: HashMap<&'a str, &'a Json>,
}

fn index_messages(messages: &[Json]) -> MessageIndex<'_> {
	let mut calls: HashMap<&str, (&str, &Json)> = HashMap::new();
	let mut grades: HashMap<&str, Verdict> = HashMap::new();
	let mut job_ends: HashMap<&str, &Json> = HashMap::new();
	for msg in messages {
		if Role::Assistant.is(msg) {
			for call in msg["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
				calls.insert(call["id"].str_or_empty(), (call["name"].str_or_empty(), &call["arguments"]));
			}
		} else if is_custom(msg, "subagent-steer") || is_custom(msg, "subagent-abort") {
			job_ends.insert(msg["details"]["toolCallId"].str_or_empty(), msg);
		} else if Role::ToolResult.is(msg)
			&& is_ok_tool_result(msg)
			&& msg["toolName"].as_str() == Some(GRADE_ANSWER_TOOL)
			&& let Some(target_id) = msg["details"]["targetCallId"].as_str()
		{
			let v = match msg["details"]["outcome"].as_str() {
				Some("right") => Some(Verdict::Right),
				Some("partial") => Some(Verdict::Partial),
				Some("wrong") => Some(Verdict::Wrong),
				_ => None,
			};
			if let Some(v) = v {
				grades.insert(target_id, v);
			}
		}
	}
	MessageIndex { calls, grades, job_ends }
}

/// The reading column's items, and whether the teacher wrote any words. `labels` names an
/// opener's topic, by the step's `step_key`.
pub(super) fn project_items(
	messages: &[Json],
	failed: &HashSet<String>,
	plan_state: &LessonPlanState,
	labels: &HashMap<String, SheetLabel>,
	space_id: Option<&str>,
	names: &dyn StepNames,
) -> (Vec<RecordItem>, bool) {
	let MessageIndex { calls, grades, job_ends } = index_messages(messages);
	let mut items = Vec::new();
	let mut wrote = false;
	for (msg_idx, msg) in messages.iter().enumerate() {
		match Role::of(msg) {
			Some(Role::Assistant) => {
				for text in shown_text_of(&msg["content"], Some(failed)) {
					wrote = true;
					items.push(RecordItem::Teacher(SharedString::from(text)));
				}
				// A reply the learner stopped ends with a line saying so, not mid-sentence.
				if msg["stopReason"].as_str() == Some("aborted") {
					items.push(RecordItem::Aside(SharedString::from("Stopped")));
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
			Some(Role::ToolResult) => {
				let ok = is_ok_tool_result(msg);
				let call_id = msg["toolCallId"].str_or_empty();
				let (tool_name, args) = calls
					.get(call_id)
					.copied()
					.unwrap_or_else(|| (msg["toolName"].str_or_empty(), &Json::Null));
				if ok && is_question_tool(tool_name) {
					let answered = project_answered(call_id, tool_name, args, &msg["details"], grades.get(call_id).copied());
					items.push(RecordItem::Answered(AnsweredRecord { files: learner_said(&msg["content"]).1, ..answered }));
				} else if ok && tool_name == PRACTICE_PROBLEM_TOOL {
					items.extend(project_posed(messages, call_id, args, &msg["details"]).map(RecordItem::Problem));
				} else if ok && tool_name == PRACTICE_CONCLUDE_TOOL {
					items.extend(project_concluded(messages, call_id, args).map(RecordItem::Concluded));
				} else if ok && let Some(opener) = plan_state.shown_openers.get(call_id).filter(|_| tool_name == TOPIC_DONE_TOOL) {
					let step = step_key(plan_state.plan_at(msg_idx), opener["quiz"]["nodeId"].str_or_empty());
					items.extend(labels.get(&step).and_then(|label| label.title.clone()).map(RecordItem::UpNext));
					items.extend(opener["lead"].trimmed_shared().map(RecordItem::Lead));
				} else if ok && let Some(visual) = extract_visual_result(msg) {
					items.push(RecordItem::Visual(visual));
				} else if !tool_name.is_empty() && show_tool_inline(tool_name, false, !ok) {
					let spec = ToolCallSpec { call_id, tool_name, args, output: msg, is_own: false, is_error: !ok, job_end: job_ends.get(call_id).copied() };
					push_tool_item(&mut items, build_tool_item(spec, space_id, names));
				}
			}
			Some(Role::Custom) if is_custom(msg, OWN_TOOL_MARKER) => {
				let details = &msg["details"];
				let call_id = details["callId"].str_or_empty();
				let tool_name = details["tool"].str_or_empty();
				let is_error = details["isError"].truthy();
				if !tool_name.is_empty() && show_tool_inline(tool_name, true, is_error) {
					let spec = ToolCallSpec { call_id, tool_name, args: &details["input"], output: &details["output"], is_own: true, is_error, job_end: None };
					push_tool_item(&mut items, build_tool_item(spec, space_id, names));
				}
			}
			Some(Role::Custom) if is_custom(msg, PLAN_ENDED) => {
				let id = msg["id"].opt_shared().unwrap_or_else(|| SharedString::from(format!("plan-ended-{msg_idx}")));
				items.push(RecordItem::PlanEnded { id, can_resume: plan_state.resumable_end_index == Some(msg_idx) });
			}
			Some(Role::Custom) if is_custom(msg, PLAN_RESUMED) => {
				items.push(RecordItem::Aside(SharedString::from("Plan resumed")));
			}
			Some(Role::Custom) if is_custom(msg, "problem-dismissed") => {
				let problem = calls.get(msg["details"]["problemCallId"].str_or_empty()).filter(|(name, _)| *name == PRACTICE_PROBLEM_TOOL);
				items.push(RecordItem::Aside(SharedString::from(discarded_line(problem.and_then(|(_, args)| args["number"].as_str())))));
			}
			// Only answers to a shown opener; a skip (a null answer) leaves nothing to show.
			Some(Role::Custom) if is_custom(msg, "opener-answer") => {
				let topic_done = msg["details"]["topicDoneCallId"].str_or_empty();
				if let Some(opener) = plan_state.shown_openers.get(topic_done)
					&& !msg["details"]["answer"].is_null()
				{
					items.push(RecordItem::Answered(project_answered(topic_done, "quiz", &opener["quiz"], &msg["details"]["answer"], None)));
				}
			}
			Some(Role::Custom) if is_custom(msg, "review") => items.extend(project_from_earlier(msg, items.len())),
			_ => {
				if let Some(thinking) = project_thinking(msg, items.len()) {
					items.push(thinking);
				} else if let Some(demo) = extract_demo_steer(msg, calls.get(msg["details"]["toolCallId"].str_or_empty()).map_or(&Json::Null, |(_, args)| *args)) {
					items.push(RecordItem::Demo(demo));
				} else if let Some(visual) = extract_visual_steer(msg) {
					items.push(RecordItem::Visual(visual));
				}
			}
		}
	}
	(items, wrote)
}

/// The marker of an answered question from earlier, `at` in the column. None for an answer given on
/// a Quick check outside the lesson, which this chat never asked.
fn project_from_earlier(msg: &Json, at: usize) -> Option<RecordItem> {
	let details = &msg["details"];
	if details[QUICK_CHECK].truthy() || details["of"].as_obj().is_none() || details["answer"].as_obj().is_none() {
		return None;
	}
	let id = msg["id"].opt_shared().unwrap_or_else(|| SharedString::from(format!("review-{at}")));
	Some(RecordItem::FromEarlier { id, details: details.clone() })
}

/// The learner's thinking on a problem, `at` in the column. None for any other message, and for a
/// marker with neither words nor files.
fn project_thinking(msg: &Json, at: usize) -> Option<RecordItem> {
	if !is_custom(msg, "practice-thinking") {
		return None;
	}
	let text = msg["details"]["text"].trimmed_shared().or_else(|| msg["content"].trimmed_shared()).unwrap_or_default();
	let files = learner_said(&msg["attachments"]).1;
	if text.is_empty() && files.is_empty() {
		return None;
	}
	let id = msg["id"].opt_shared().unwrap_or_else(|| SharedString::from(format!("pt-{at}")));
	Some(RecordItem::Thinking { id, text, files })
}

/// A posed problem, or None when its call left nothing to show.
fn project_posed(messages: &[Json], call_id: &str, args: &Json, details: &Json) -> Option<Box<PosedProblem>> {
	let open = active_problem_of(messages).is_some_and(|active| active.tool_call_id == call_id);
	let discarded = messages.iter().any(|m| is_custom(m, "problem-dismissed") && m["details"]["problemCallId"].as_str() == Some(call_id));
	let posed = posed_problem(call_id, args, details, !open && !discarded);
	let shows = !posed.statement.is_empty() || posed.piece.is_some() || posed.choices.is_some() || posed.figure.is_some();
	shows.then(|| Box::new(posed))
}

/// A problem's close, or None for a discard, whose marker already left its line.
fn project_concluded(messages: &[Json], call_id: &str, args: &Json) -> Option<ConcludedRecord> {
	let ended = conclusion_of(messages, call_id, args);
	if ended.outcome == Some(Outcome::Dismissed) {
		return None;
	}
	Some(ConcludedRecord { tool_call_id: SharedString::from(call_id.to_owned()), outcome: ended.outcome, verdict: ended.verdict.map(SharedString::from), solution: ended.solution.map(SharedString::from) })
}

fn project_answered(call_id: &str, tool_name: &str, args: &Json, details: &Json, teacher_verdict: Option<Verdict>) -> AnsweredRecord {
	let (question, asked_with) = (args["question"].shared(), args["details"].trimmed_shared());
	let (choices, _, right) = choice_options_descriptions_and_right(args, None);
	let is_choice = matches!(tool_name, "quiz" | "probe") || (tool_name == "ask_user_question" && !choices.is_empty());
	let is_code = tool_name == "write_code";
	let options: Vec<SharedString> = choices.iter().map(|c| c.label.clone()).collect();
	if details["dismissed"].truthy() {
		return AnsweredRecord {
			tool_call_id: SharedString::from(call_id.to_owned()),
			question,
			details: asked_with,
			options,
			is_choice,
			is_code,
			given_text: None,
			own_words: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		};
	}
	let dont_know = details["dontKnow"].truthy();
	let given_text = if dont_know {
		None
	} else {
		let labels = details["answers"].items().iter().filter_map(|a| a["label"].as_str());
		let chosen = labels.filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join(", ");
		[Some(chosen.as_str()), details["code"].as_str(), details["text"].as_str()].into_iter().flatten().find(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let own_words = details["other"].as_str().filter(|t| !dont_know && !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()));
	let outcome = if dont_know {
		Some(Verdict::DidntKnow)
	} else {
		details["correct"].as_bool().map(|right| if right { Verdict::Right } else { Verdict::Wrong }).or(teacher_verdict)
	};
	let predicts = is_prediction(args, details);
	let verdict = outcome.filter(|_| !predicts);
	let right_text = if outcome.is_none() || (predicts && outcome == Some(Verdict::Right)) {
		None
	} else if is_choice {
		right_answer_text(&choices, &right)
	} else {
		args["correctAnswer"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let thinking = details["thinking"].trimmed_shared().or_else(|| details["note"].trimmed_shared());
	let more = verdict.map(|_| {
		let sure = if dont_know { None } else { details["confidence"].as_f64() };
		let kind = question_tag(tool_name, None);
		let picked: Vec<&str> = details["answers"].items().iter().filter_map(|a| a["label"].as_str()).collect();
		let other = |(at, label): (usize, &SharedString)| (!right.contains(&at) && !picked.contains(&label.as_ref())).then(|| label.clone());
		AnsweredMore {
			kind: SharedString::from(sure.map_or_else(|| kind.to_owned(), |percent| format!("{kind}, sure {} of 5", confidence_level(percent)))),
			others: options.iter().enumerate().filter_map(other).collect(),
			explanation: args["explanation"].trimmed_shared(),
		}
	});
	AnsweredRecord { tool_call_id: SharedString::from(call_id.to_owned()), question, details: asked_with, options, is_choice, is_code, given_text, own_words, dont_know, verdict, right_text, thinking, files: Vec::new(), more }
}

#[cfg(test)]
mod tests {
	use gs_core::session::jobs::{build_abort_steer, build_subagent_steer};
	use gs_core::session::tool_activity::NoStepNames;
	use gs_json::json;

	use super::*;
	use crate::records::lesson::project_chat;
	use crate::records::plugins_runtime::DemoOutcome;

	#[test]
	fn a_stopped_reply_ends_with_a_line_saying_so() {
		let chat = json!({ "messages": [
			{ "role": "user", "content": "Explain limits", "timestamp": 1 },
			{ "role": "assistant", "content": [{ "type": "text", "text": "A limit is the value a function" }], "stopReason": "aborted", "timestamp": 2 },
			{ "role": "assistant", "content": [{ "type": "text", "text": "Network trouble" }], "stopReason": "error", "timestamp": 3 },
		] });
		let items = project_chat(&chat).items;
		assert!(matches!(&items[2], RecordItem::Aside(line) if line == "Stopped"), "{items:?}");
		assert_eq!(items.iter().filter(|item| matches!(item, RecordItem::Aside(_))).count(), 1, "a failed reply shows its failure line instead");
	}

	#[test]
	fn a_problem_closes_with_its_verdict_and_solution_and_a_discard_leaves_a_line() {
		let chat = json!({
			"id": "chat_close",
			"kind": "homework",
			"messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "1", "modelSolution": "Split at the middle." } }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false, "content": [], "timestamp": 2 },
				{ "role": "user", "content": "Here is my proof.", "timestamp": 3 },
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solvedWithHints", "verdict": "Correct, but two gaps." } }], "timestamp": 4 },
				{ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "isError": false, "content": [], "timestamp": 5 },
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "p2", "name": "problem", "arguments": { "number": "2", "modelSolution": "Hidden." } }], "timestamp": 6 },
				{ "role": "toolResult", "toolCallId": "p2", "toolName": "problem", "isError": false, "content": [], "timestamp": 7 },
				{ "role": "custom", "customType": "problem-dismissed", "content": "", "details": { "problemCallId": "p2" }, "timestamp": 8 },
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "c2", "name": "conclude", "arguments": { "outcome": "dismissed" } }], "timestamp": 9 },
				{ "role": "toolResult", "toolCallId": "c2", "toolName": "conclude", "isError": false, "content": [], "timestamp": 10 }
			]
		});
		let record = project_chat(&chat);
		let concluded = ConcludedRecord { tool_call_id: "c1".into(), outcome: Some(Outcome::SolvedWithHints), verdict: Some("Correct, but two gaps.".into()), solution: Some("Split at the middle.".into()) };
		assert_eq!(record.items, [RecordItem::Learner("Here is my proof.".into(), Vec::new()), RecordItem::Concluded(concluded), RecordItem::Aside("Problem 2 discarded".into())]);
	}

	#[test]
	fn a_problem_keeps_its_place_and_shows_only_once_closed_never_when_discarded() {
		let pose = |id: &str, args: Json| json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "problem", "arguments": args }] });
		let done = |id: &str, tool: &str, details: Json| json!({ "role": "toolResult", "toolCallId": id, "toolName": tool, "isError": false, "content": [], "details": details });
		let posed = |messages: &[Json]| {
			let items = project_chat(&json!({ "id": "chat_posed", "kind": "homework", "messages": messages.to_vec() })).items;
			items.into_iter().enumerate().filter_map(|(at, item)| if let RecordItem::Problem(posed) = item { Some((at, *posed)) } else { None }).collect::<Vec<_>>()
		};
		let mut messages = vec![
			pose("p1", json!({ "statement": " Which is prime? ", "options": ["9", "11"] })),
			done("p1", "problem", json!({ "figure": "<svg/>" })),
			json!({ "role": "user", "content": "I picked B." }),
		];
		let open = posed(&messages);
		let [(0, first)] = open.as_slice() else { panic!("expected the open problem first: {open:?}") };
		assert_eq!((first.tool_call_id.as_ref(), first.statement.as_ref(), first.closed), ("p1", "Which is prime?", false));
		assert_eq!(first.choices.as_ref().map(|choices| choices.labels.clone()), Some(vec!["9".into(), "11".into()]));
		assert_eq!(first.figure.as_ref().map(|figure| figure.svg.as_ref()), Some("<svg/>"));

		messages.extend([
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved", "verdict": "Right." } }] }),
			done("c1", "conclude", Json::Null),
			// The teacher gave no words, so the words of the printed page stand in.
			pose("p2", json!({ "source": {} })),
			done("p2", "problem", json!({ "text": "2. Show it halts." })),
			json!({ "role": "custom", "customType": "problem-dismissed", "content": "", "details": { "problemCallId": "p2" } }),
		]);
		let shown: Vec<_> = posed(&messages).into_iter().map(|(at, posed)| (at, posed.statement.to_string(), posed.closed)).collect();
		assert_eq!(shown, [(0, "Which is prime?".to_owned(), true), (3, "2. Show it halts.".to_owned(), false)]);
	}

	#[test]
	fn a_graded_quiz_keeps_its_kind_other_options_and_explanation_right_or_wrong() {
		let quiz = |kind: &str| json!({ "type": kind, "question": "Which is prime?", "options": [{ "label": "9", "value": "a" }, { "label": "11", "value": "b" }, { "label": "15", "value": "c" }], "correctAnswer": "b", "explanation": " Only 1 and 11 divide it. " });
		let more = |tool: &str, args: &Json, details: Json| project_answered("q1", tool, args, &details, None).more;
		let expected = |kind: &str, others: &[&str]| Some(AnsweredMore { kind: kind.to_owned().into(), others: others.iter().map(|other| SharedString::from((*other).to_owned())).collect(), explanation: Some("Only 1 and 11 divide it.".into()) });
		let check = quiz("check");
		assert_eq!(more("quiz", &check, json!({ "answers": [{ "label": "11" }], "correct": true, "confidence": 80.0 })), expected("Quiz, sure 4 of 5", &["9", "15"]));
		assert_eq!(more("quiz", &check, json!({ "answers": [{ "label": "9" }], "correct": false })), expected("Quiz", &["15"]));
		assert_eq!(more("quiz", &check, json!({ "dontKnow": true, "confidence": 20.0 })), expected("Quiz", &["9", "15"]));
		assert_eq!(more("quiz", &check, json!({ "dismissed": true })), None, "a skipped question gives nothing away");
		assert_eq!(more("quiz", &quiz("predict"), json!({ "answers": [{ "label": "9" }], "correct": false })), None, "a prediction names only the right answer");
		let written = json!({ "question": "Why?", "correctAnswer": "It halves.", "explanation": "Each step halves the list." });
		assert_eq!(more("explain", &written, json!({ "text": "Not sure" })), None, "an answer not graded yet gives nothing away");
	}

	#[test]
	fn a_prediction_has_no_verdict_and_names_the_right_answer_only_when_missed() {
		let quiz = json!({ "type": "predict", "question": "Which is prime?", "options": [{ "label": "9", "value": "a" }, { "label": "11", "value": "b" }], "correctAnswer": "b" });
		let shown = |tool: &str, args: &Json, details: Json, grade: Option<Verdict>| {
			let card = project_answered("q1", tool, args, &details, grade);
			(card.verdict, card.right_text.map(|text| text.to_string()))
		};
		assert_eq!(shown("quiz", &quiz, json!({ "answers": [{ "label": "11" }], "correct": true }), None), (None, None));
		let named = (None, Some("11".to_owned()));
		assert_eq!(shown("quiz", &quiz, json!({ "answers": [{ "label": "9" }], "correct": false }), None), named);
		assert_eq!(shown("quiz", &quiz, json!({ "dontKnow": true, "correct": false }), None), named);
		assert_eq!(shown("quiz", &quiz, json!({ "dismissed": true }), None), (Some(Verdict::Skipped), None));

		let written = |kind: &str| json!({ "type": kind, "question": "Why?", "correctAnswer": "It halves." });
		let said = json!({ "text": "Not sure" });
		assert_eq!(shown("explain", &written("check"), said.clone(), None), (None, None), "an answer not graded yet gives nothing away");
		assert_eq!(shown("explain", &written("check"), said.clone(), Some(Verdict::Wrong)), (Some(Verdict::Wrong), Some("It halves.".to_owned())));
		assert_eq!(shown("explain", &written("predict"), said, Some(Verdict::Wrong)), (None, Some("It halves.".to_owned())));
	}

	#[test]
	fn a_turn_that_only_poses_a_problem_has_spoken() {
		let chat = json!({
			"id": "chat_pose",
			"kind": "homework",
			"messages": [
				{ "role": "user", "content": "HW7", "timestamp": 1 },
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "number": "1" } }], "timestamp": 2 },
				{ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "isError": false, "content": [], "timestamp": 3 }
			]
		});
		assert!(project_chat(&chat).teacher_spoke);
	}

	#[test]
	fn an_opener_shows_up_next_and_its_lead_and_its_answer_stays_in_the_column() {
		let quiz = json!({ "type": "predict", "nodeId": "b", "question": "Which grows faster?", "options": [{ "label": "2^n", "value": "a" }, { "label": "n!", "value": "b" }], "correctAnswer": "b" });
		let chat = json!({
			"id": "chat_opener",
			"kind": "study",
			"tree": { "nodes": [{ "id": "a", "title": "Powers" }, { "id": "b", "title": "Factorials" }], "edges": [] },
			"messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "td1", "name": "topic_done", "arguments": { "nodeId": "a", "opener": { "lead": "Next, factorials.", "quiz": quiz } } }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "td1", "toolName": "topic_done", "isError": false, "content": [], "details": { "part": "topic_done", "v": 1, "lead": "Next, factorials.", "stop": { "kind": "topic" } }, "timestamp": 2 },
				{ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "td1" }, "timestamp": 3 },
				{ "role": "custom", "customType": "opener-answer", "content": "[Opener]", "details": { "topicDoneCallId": "td1", "answer": { "answers": [{ "label": "2^n" }], "correct": false } }, "timestamp": 4 }
			]
		});
		let record = project_chat(&chat);
		assert_eq!(record.items[..2], [RecordItem::UpNext("Factorials".into()), RecordItem::Lead("Next, factorials.".into())]);
		let Some(RecordItem::Answered(answered)) = record.items.get(2) else { panic!("the opener's answer is a row: {:?}", record.items) };
		assert_eq!((answered.verdict, answered.given_text.as_deref(), answered.right_text.as_deref()), (None, Some("2^n"), Some("n!")), "a missed prediction names the answer and is not marked");
		assert!(record.pending.is_none(), "an answered opener waits no more");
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
		assert!(matches!(&record.items[2], RecordItem::Thinking { id, text, .. } if id.as_ref() == "pt_1" && text.as_ref() == "Try splitting by cases."));
	}

	/// A question from earlier shows where it was answered. One answered on a Quick check outside the
	/// lesson leaves only its marker, which shows nothing.
	#[test]
	fn an_answered_question_from_earlier_shows_where_it_was_answered_and_a_quick_check_does_not() {
		let details = |quick_check: bool| {
			json!({ "of": { "chatId": "chat_a", "messageId": "m1", "toolCallId": "q1" }, "topic": "Git", "quiz": { "question": "What is a commit?" }, "answer": { "kind": "quiz", "correct": true }, "quickCheck": quick_check })
		};
		let marker = |id: &str, quick_check: bool| json!({ "id": id, "role": "custom", "customType": "review", "content": "", "details": details(quick_check) });
		let says = |words: &str| json!({ "role": "assistant", "content": [{ "type": "text", "text": words }] });
		let chat = json!({ "messages": [says("Before."), marker("r1", false), marker("r2", true), says("After.")] });
		assert_eq!(
			project_chat(&chat).items,
			[RecordItem::Teacher("Before.".into()), RecordItem::FromEarlier { id: "r1".into(), details: details(false) }, RecordItem::Teacher("After.".into())]
		);
	}

	/// Older lessons keep the learner's files with an answer and with the thinking on a problem.
	#[test]
	fn the_files_an_older_answer_and_thinking_kept_show_with_them() {
		let picture = json!({ "type": "image", "data": "aGk=", "mimeType": "image/png" });
		let chat = json!({ "messages": [
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "question": "Why?" } }] },
			{ "role": "toolResult", "toolCallId": "e1", "isError": false, "content": [{ "type": "text", "text": "See the picture." }, picture.clone()], "details": { "kind": "explain", "answer": "See the picture." } },
			{ "id": "pt_1", "role": "custom", "customType": "practice-thinking", "content": "", "attachments": [picture], "details": { "text": "" } },
			{ "id": "pt_2", "role": "custom", "customType": "practice-thinking", "content": "", "details": { "text": "" } }
		] });
		let items = project_chat(&chat).items;
		let [RecordItem::Answered(answered), RecordItem::Thinking { id, text, files }] = items.as_slice() else { panic!("expected the answer and one thinking row: {items:?}") };
		assert_eq!((answered.files.len(), id.as_ref(), text.as_ref(), files.len()), (1, "pt_1", "", 1));
	}

	/// An older lesson's figures came in messages of their own, after the `visual` call's result.
	#[test]
	fn an_older_lessons_figures_show_where_they_came() {
		let sent = |id: &str| json!({ "role": "toolResult", "toolCallId": id, "toolName": "visual", "isError": false, "content": [], "details": "Dispatched. The figure arrives as a new message when ready." });
		let came = |id: &str, result: Json| json!({ "role": "custom", "customType": "subagent-steer", "content": "", "details": { "jobId": "job_1", "kind": "visual", "toolCallId": id, "result": result } });
		let call = |id: &str| json!({ "type": "toolCall", "id": id, "name": "visual", "arguments": { "brief": "A number line" } });
		let svg = "<svg viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\"/></svg>";
		let chat = json!({ "messages": [
			{ "role": "assistant", "content": [call("v1"), call("v2"), call("v3")] },
			sent("v1"),
			sent("v2"),
			sent("v3"),
			{ "role": "custom", "customType": "subagent-abort", "content": "", "details": { "jobId": "job_1", "kind": "visual", "toolCallId": "v1", "aborted": true } },
			came("v2", json!({ "svg": svg, "notes": "The figure is correct." })),
			came("v3", json!({ "svg": "", "notes": "It took too long." })),
		] });
		let figure = |id: &'static str, svg: &'static str, failed: Option<&'static str>| RecordItem::Visual(VisualFigure { tool_call_id: id.into(), svg: svg.into(), failed: failed.map(SharedString::from) });
		assert_eq!(project_chat(&chat).items, [figure("v2", svg, None), figure("v3", "", Some("It took too long."))]);
	}

	#[test]
	fn words_typed_beside_a_pick_show_with_it() {
		let args = json!({ "question": "When do you study?", "options": [{ "label": "Mornings", "value": "am" }, { "label": "Evenings", "value": "pm" }] });
		let picked = json!([{ "index": 1, "label": "Mornings", "value": "am" }]);
		let both = json!({ "answers": picked.clone(), "other": "only on weekdays" });
		for (details, given, own) in [(both, Some("Mornings"), Some("only on weekdays")), (json!({ "answers": picked }), Some("Mornings"), None), (json!({ "answers": [], "other": "At noon" }), None, Some("At noon"))] {
			let answered = project_answered("a1", "ask_user_question", &args, &details, None);
			assert_eq!((answered.given_text.as_deref(), answered.own_words.as_deref()), (given, own));
		}
	}

	#[test]
	fn dismissed_question_projects_as_skipped_card() {
		let chat = json!({
			"id": "chat_skip",
			"kind": "study",
			"messages": [
				{ "role": "assistant", "content": [{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": { "question": "Quick check?", "options": [{ "label": "Yes", "value": "y" }, { "label": "No", "value": "n" }], "correctAnswer": "y" } }], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "q1", "isError": false, "details": { "dismissed": true }, "timestamp": 2 }
			]
		});
		let record = project_chat(&chat);
		let [RecordItem::Answered(answered)] = record.items.as_slice() else { panic!("expected one skipped answered card: {:?}", record.items) };
		assert_eq!(answered.tool_call_id.as_ref(), "q1");
		assert_eq!(answered.question.as_ref(), "Quick check?");
		assert_eq!(answered.verdict, Some(Verdict::Skipped));
		assert_eq!(answered.given_text, None);
		assert_eq!(answered.right_text, None);
		assert!(!answered.dont_know);
	}

	#[test]
	fn project_chat_with_groups_inline_tools_own_tools_and_failed_tools_between_paragraphs() {
		struct Names;
		impl StepNames for Names {
			fn space(&self, id: &str) -> Option<String> {
				(id == "spc_ml").then(|| "New space".to_owned())
			}
			fn file(&self, _: &str, _: &str) -> Option<String> {
				None
			}
			fn lesson(&self, _: &str) -> Option<String> {
				None
			}
			fn obsidian(&self) -> bool {
				false
			}
		}
		let chat = json!({
			"id": "chat_tools",
			"spaceId": "spc_ml",
			"kind": "chat",
			"messages": [
				{ "role": "assistant", "content": [
					{ "type": "text", "text": "Paragraph 1." },
					{ "type": "toolCall", "id": "t1", "name": "read_space", "arguments": {} }
				], "timestamp": 1 },
				{ "role": "toolResult", "toolCallId": "t1", "toolName": "read_space", "isError": false, "content": [{ "type": "text", "text": "ok" }], "timestamp": 2 },
				{ "role": "assistant", "content": [
					{ "type": "toolCall", "id": "t2", "name": "update_space", "arguments": { "path": { "topics": [{ "title": "Linear" }] } } }
				], "timestamp": 3 },
				{ "role": "toolResult", "toolCallId": "t2", "toolName": "update_space", "isError": false, "content": [{ "type": "text", "text": "updated" }], "timestamp": 4 },
				{ "role": "assistant", "content": [{ "type": "text", "text": "Paragraph 2[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]." }], "timestamp": 5 },
				{ "role": "custom", "customType": "own-tool", "content": "", "display": false, "details": {
					"callId": "b1", "tool": "Bash", "input": { "command": "cargo test" }, "output": "test result: ok", "isError": false, "durationMs": 50
				}, "timestamp": 6 },
				{ "role": "assistant", "content": [
					{ "type": "toolCall", "id": "p1", "name": "plan_init", "arguments": {} },
					{ "type": "toolCall", "id": "q1", "name": "quiz", "arguments": {} }
				], "timestamp": 7 },
				{ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "isError": true, "content": [{ "type": "text", "text": "bad graph" }], "timestamp": 8 },
				{ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": true, "content": [{ "type": "text", "text": "bad quiz" }], "timestamp": 9 }
			]
		});
		let record = crate::records::lesson::project_chat_with(&chat, &Names);
		assert!(matches!(&record.items[0], RecordItem::Teacher(t) if t.as_ref() == "Paragraph 1."));
		let RecordItem::ToolGroup(first) = &record.items[1] else { panic!("expected grouped read_space + update_space: {:?}", record.items) };
		assert_eq!(first.first_call_id.as_ref(), "t1");
		assert_eq!(first.items.len(), 2);
		assert_eq!(first.items[0].settled_label.as_ref(), "Checked New space");
		assert_eq!(first.items[1].settled_label.as_ref(), "Updated space map");
		assert!(matches!(&record.items[2], RecordItem::Teacher(t) if t.as_ref() == "Paragraph 2[[f_1a2b3c4d5e6f/p. 12/Week 6 slides.pdf]]."), "the source mark is not there to draw");
		let RecordItem::ToolGroup(second) = &record.items[3] else { panic!("expected own-tool + failed plan_init group: {:?}", record.items) };
		assert_eq!(second.items.len(), 2, "failed quiz stays hidden while own-tool + failed plan_init show");
		assert_eq!(second.items[0].tool_name.as_ref(), "Bash");
		assert!(second.items[0].input_is_code);
		assert_eq!(second.items[1].tool_name.as_ref(), "plan_init");
		assert!(second.items[1].is_error);
		assert_eq!(second.items[1].settled_label.as_ref(), "Couldn't make a plan");
	}

	#[test]
	fn a_failed_or_stopped_own_tool_does_not_read_as_done() {
		let settled = |tool: &str, input: Json, output: &str| {
			let output = Json::from(output);
			let spec = ToolCallSpec { call_id: "b1", tool_name: tool, args: &input, output: &output, is_own: true, is_error: true, job_end: None };
			build_tool_item(spec, None, &NoStepNames).settled_label
		};
		assert_eq!(settled("Bash", json!({ "command": "cargo test" }), "exit code 101").as_ref(), "The command failed");
		assert_eq!(settled("Edit", json!({ "file_path": "a.rs" }), "Stopped").as_ref(), "Stopped changing files");
	}

	#[test]
	fn a_background_job_row_shows_its_result_and_never_the_note_for_the_teacher() {
		let row = |kind: &str, args: Json, job_end: Option<Json>| {
			let mut messages = vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": kind, "arguments": args }], "timestamp": 1 }),
				json!({ "role": "toolResult", "toolCallId": "c1", "toolName": kind, "isError": false, "content": [{ "type": "text", "text": "Dispatched (job job_1). This call is fire-and-forget: continue your turn." }], "timestamp": 2 }),
			];
			messages.extend(job_end);
			let items = project_chat(&json!({ "messages": messages })).items;
			let [RecordItem::ToolGroup(group)] = items.as_slice() else { panic!("expected one tool row: {items:?}") };
			let item = &group.items[0];
			(item.settled_label.to_string(), item.output_preview.as_ref().map(ToString::to_string), item.is_error)
		};
		let job = |kind: &str| json!({ "id": "job_1", "kind": kind, "toolCallId": "c1" });
		let research = |job_end: Option<Json>| row("research", json!({ "question": "What is a limit?" }), job_end);
		assert_eq!(research(None), ("Checked the web".to_owned(), None, false));

		let found = json!({ "brief": "A limit is a value.", "sources": [{ "title": "a.example", "url": "https://a.example/x" }, { "title": "b.example", "url": "https://b.example/y" }] });
		let brief = "A limit is a value.\n\nSources:\nhttps://a.example/x\nhttps://b.example/y";
		assert_eq!(research(Some(build_subagent_steer(&job("research"), &found))), ("Checked the web".to_owned(), Some(brief.to_owned()), false));

		let failed = json!({ "brief": "Research failed: no network", "sources": [] });
		assert_eq!(research(Some(build_subagent_steer(&job("research"), &failed))), ("Couldn't check the web".to_owned(), Some("Research failed: no network".to_owned()), true));
		assert_eq!(research(Some(build_abort_steer(&job("research")))), ("Stopped checking the web".to_owned(), Some("Stopped".to_owned()), true));

		let read = build_subagent_steer(&job("pdf"), &json!({ "brief": "Page 2 proves it.", "pagesRead": [2] }));
		assert_eq!(row("pdf", json!({ "path": "HW7.pdf", "question": "q" }), Some(read)), ("Read HW7.pdf".to_owned(), Some("Page 2 proves it.".to_owned()), false));
	}

	#[test]
	fn a_stopped_demo_keeps_the_name_the_teacher_gave_it() {
		let messages = json!([
			{ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "demo", "arguments": { "title": "Damped oscillator", "brief": "Vary the damping." } }], "timestamp": 1 },
			build_abort_steer(&json!({ "id": "job_1", "kind": "demo", "toolCallId": "c1" })),
		]);
		let items = project_chat(&json!({ "messages": messages })).items;
		let demos: Vec<_> = items.iter().filter_map(|item| if let RecordItem::Demo(demo) = item { Some((demo.title.to_string(), demo.outcome)) } else { None }).collect();
		assert_eq!(demos, [("Damped oscillator".to_owned(), DemoOutcome::Stopped)]);
	}

	#[test]
	fn project_chat_marks_only_latest_resumable_plan_ended_and_projects_plan_resumed() {
		let tree = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }], "edges": [] });
		let chat = json!({
			"id": "chat_plan_end_proj",
			"kind": "study",
			"tree": tree,
			"messages": [
				{ "role": "user", "content": "Teach me", "timestamp": 1 },
				{ "id": "pe_1", "role": "custom", "customType": PLAN_ENDED, "content": "[Plan ended]", "display": false, "timestamp": 2 },
				{ "id": "pr_1", "role": "custom", "customType": PLAN_RESUMED, "content": "[Plan resumed]", "display": false, "timestamp": 3 },
				{ "id": "pe_2", "role": "custom", "customType": PLAN_ENDED, "content": "[Plan ended]", "display": false, "timestamp": 4 }
			]
		});
		let record = project_chat(&chat);
		assert!(!record.plan_running);
		assert_eq!(
			record.items,
			[
				RecordItem::Learner("Teach me".into(), Vec::new()),
				RecordItem::PlanEnded { id: "pe_1".into(), can_resume: false },
				RecordItem::Aside("Plan resumed".into()),
				RecordItem::PlanEnded { id: "pe_2".into(), can_resume: true },
			]
		);
	}
}
