//! What the lesson's reading column shows of its record, in order: the teacher's words, the
//! learner's, answered questions, how each problem ended, thinking and figures.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::chat::{GRADE_ANSWER_TOOL, TOPIC_DONE_TOOL};
use gs_core::messages::native_messages::{PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL, user_facing_text_of};
use gs_core::messages::pending::is_question_tool;
use gs_core::messages::role::{Role, is_custom, is_ok_tool_result};
use gs_core::session::practice_outcomes::{Outcome, conclusion_of};
use gs_json::{Json, Obj};

use super::JsonExt as _;
use super::lesson::PlanStep;
use super::lesson_questions::{choice_options_descriptions_and_right, right_answer_text};
use super::lesson_sheets::{VisualFigure, extract_visual_result};
use super::plugins_runtime::{DemoArtifact, extract_demo_steer};
use crate::derive::learner_files::{LearnerFile, learner_said};
use crate::derive::lesson::{Verdict, discarded_line};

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

/// One item in the lesson's reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecordItem {
	Teacher(SharedString),
	/// The next topic's title, above its opener: the lesson goes on with no stop to press.
	UpNext(SharedString),
	/// The teacher's lead-in to a new topic's opening question: words with no step of their own.
	Lead(SharedString),
	Answered(AnsweredRecord),
	Concluded(ConcludedRecord),
	/// A quiet line of what happened to the lesson itself: "Problem 3 discarded", "Stopped".
	Aside(SharedString),
	/// The learner's words and the files sent with them.
	Learner(SharedString, Vec<LearnerFile>),
	Thinking { id: SharedString, text: SharedString },
	#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "constructed by Mac layout fixtures until PDF page pieces are projected"))]
	Figure(FigureData),
	Visual(VisualFigure),
	Demo(DemoArtifact),
}

/// The reading column's items, and whether the teacher wrote any words. `steps` names an
/// opener's topic.
pub(super) fn project_items(messages: &[Json], failed: &HashSet<String>, (openers, steps): (&Obj, &[PlanStep])) -> (Vec<RecordItem>, bool) {
	let mut calls: HashMap<&str, (&str, &Json)> = HashMap::new();
	let mut grades: HashMap<&str, Verdict> = HashMap::new();
	for msg in messages {
		if Role::Assistant.is(msg) {
			for call in msg["content"].items().iter().filter(|b| b["type"].as_str() == Some("toolCall")) {
				calls.insert(call["id"].str_or_empty(), (call["name"].str_or_empty(), &call["arguments"]));
			}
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
	let mut items = Vec::new();
	let mut wrote = false;
	for msg in messages {
		match Role::of(msg) {
			Some(Role::Assistant) => {
				for text in user_facing_text_of(&msg["content"], Some(failed)) {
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
			Some(Role::ToolResult) if is_ok_tool_result(msg) => {
				let call_id = msg["toolCallId"].str_or_empty();
				let (tool_name, args) = calls.get(call_id).copied().unwrap_or(("", &Json::Null));
				if is_question_tool(tool_name) {
					items.push(RecordItem::Answered(project_answered(call_id, tool_name, args, &msg["details"], grades.get(call_id).copied())));
				} else if tool_name == PRACTICE_CONCLUDE_TOOL {
					items.extend(project_concluded(messages, call_id, args).map(RecordItem::Concluded));
				} else if let Some(opener) = openers.get(call_id).filter(|_| tool_name == TOPIC_DONE_TOOL) {
					let node = opener["quiz"]["nodeId"].str_or_empty();
					items.extend(steps.iter().find(|step| step.id.as_ref() == node).map(|step| RecordItem::UpNext(step.title.clone())));
					items.extend(opener["lead"].trimmed_shared().map(RecordItem::Lead));
				} else if let Some(visual) = extract_visual_result(msg) {
					items.push(RecordItem::Visual(visual));
				}
			}
			Some(Role::Custom) if is_custom(msg, "problem-dismissed") => {
				let problem = calls.get(msg["details"]["problemCallId"].str_or_empty()).filter(|(name, _)| *name == PRACTICE_PROBLEM_TOOL);
				items.push(RecordItem::Aside(SharedString::from(discarded_line(problem.and_then(|(_, args)| args["number"].as_str())))));
			}
			// Only answers to a shown opener; a skip (a null answer) leaves nothing to show.
			Some(Role::Custom) if is_custom(msg, "opener-answer") => {
				let topic_done = msg["details"]["topicDoneCallId"].str_or_empty();
				if let Some(opener) = openers.get(topic_done)
					&& !msg["details"]["answer"].is_null()
				{
					items.push(RecordItem::Answered(project_answered(topic_done, "quiz", &opener["quiz"], &msg["details"]["answer"], None)));
				}
			}
			_ => {
				if is_custom(msg, "practice-thinking")
					&& let Some(text) = msg["details"]["text"].trimmed_shared().or_else(|| msg["content"].trimmed_shared())
				{
					let id = msg["id"].opt_shared().unwrap_or_else(|| SharedString::from(format!("pt-{}", items.len())));
					items.push(RecordItem::Thinking { id, text });
				} else if let Some(demo) = extract_demo_steer(msg) {
					items.push(RecordItem::Demo(demo));
				}
			}
		}
	}
	(items, wrote)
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
	let question = args["question"].shared();
	let (choices, _, right) = choice_options_descriptions_and_right(args, None);
	let is_choice = matches!(tool_name, "quiz" | "probe") || (tool_name == "ask_user_question" && !choices.is_empty());
	let options: Vec<SharedString> = choices.iter().map(|c| c.label.clone()).collect();
	if details["dismissed"].truthy() {
		return AnsweredRecord {
			tool_call_id: SharedString::from(call_id.to_owned()),
			question,
			options,
			is_choice,
			given_text: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			thinking: None,
		};
	}
	let dont_know = details["dontKnow"].truthy();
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
		details["correct"].as_bool().map(|right| if right { Verdict::Right } else { Verdict::Wrong }).or(teacher_verdict)
	};
	let right_text = if is_choice {
		right_answer_text(&choices, &right)
	} else {
		args["correctAnswer"].as_str().filter(|t| !t.trim().is_empty()).map(|t| SharedString::from(t.to_owned()))
	};
	let thinking = details["thinking"].trimmed_shared().or_else(|| details["note"].trimmed_shared());
	AnsweredRecord { tool_call_id: SharedString::from(call_id.to_owned()), question, options, is_choice, given_text, dont_know, verdict, right_text, thinking }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::lesson::project_chat;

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
		assert_eq!((answered.verdict, answered.given_text.as_deref(), answered.right_text.as_deref()), (Some(Verdict::Wrong), Some("2^n"), Some("n!")));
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
		assert!(matches!(&record.items[2], RecordItem::Thinking { id, text } if id.as_ref() == "pt_1" && text.as_ref() == "Try splitting by cases."));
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
}
