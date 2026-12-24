//! Folds that read the record for what is open right now: the question waiting for an answer,
//! the problem on screen, a dismissal waiting for its conclude, and where a turn can retry from.

use std::collections::HashSet;

use gs_json::Json;

use crate::contracts::chat::ChatKind;
use crate::messages::role::{Role, is_custom, is_ok_tool_result};
use super::{IDEA, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL, is_learner_input};
use crate::messages::lesson_markers::{PLAN_ENDED, PLAN_RESUMED, is_ui_only};
use crate::messages::tool_calls;
use crate::messages::pending::is_question_tool;
use crate::messages::phases::refused_probe;
use crate::session::plan::LessonPlanState;
use crate::session::problem_testing::TEST_PASSED;

/// The question the learner is being asked: the call's id, tool and arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct DanglingQuestion {
	pub tool_call_id: String,
	pub tool: String,
	pub input: Json,
}

/// The problem on screen: the pose call's id and arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveProblem {
	pub tool_call_id: String,
	pub input: Json,
}

/// A user message, or a pick from Ideas, asked while a question or problem waits.
pub(super) fn is_side_question(m: &Json) -> bool {
	(Role::User.is(m) || is_custom(m, IDEA)) && m["side"] == Json::Bool(true)
}

/// A pick from Ideas the teacher never carried out: the learner's next input (a message, another
/// pick, an answer) came first, with no reply that went through between them. Its "do it now" is
/// not sent along with that input; Try again sends it again until then.
pub(super) fn is_passed_over_pick(messages: &[Json], at: usize) -> bool {
	is_custom(&messages[at], IDEA) && messages[at + 1..].iter().take_while(|m| !Role::Assistant.is(m) || is_cut_reply(m)).any(is_learner_input)
}

fn is_plain_learner_message(m: &Json) -> bool {
	Role::User.is(m) && m["side"] != Json::Bool(true)
}

/// A compaction marker, a plan-ended/plan-resumed marker, or a UI-only marker (a plan block, a
/// problem dismissal, Keep going): bookkeeping that lands between a question and the next learner
/// message without being part of either.
pub(crate) fn is_bookkeeping(m: &Json) -> bool {
	let custom_type = m["customType"].as_str();
	Role::Custom.is(m) && (matches!(custom_type, Some("compaction" | PLAN_ENDED | PLAN_RESUMED)) || is_ui_only(custom_type))
}

/// The chat's newest reply, while nothing saved after it answers or closes it: a line or a job's
/// result that came during the reply is saved after it and answers nothing, and a compaction or a
/// marker of the app's is no reply. Closing the problem lets the reply go.
pub fn newest_reply(messages: &[Json]) -> Option<&Json> {
	let stands_aside = |m: &Json| {
		let kind = m["customType"].as_str();
		Role::User.is(m) || (is_ui_only(kind) && kind != Some("problem-dismissed")) || matches!(kind, Some("compaction" | "subagent-steer" | "subagent-abort"))
	};
	messages.iter().rev().find(|m| !stands_aside(m)).filter(|m| Role::Assistant.is(m))
}

/// A hidden note for the agent that rides right ahead of the learner's message it came with: the
/// [Today] note or an app note.
pub(super) fn rides_ahead(m: &Json) -> bool {
	Role::Custom.is(m) && matches!(m["customType"].as_str(), Some("today-context" | "app-note"))
}

/// The ids of every tool result in `messages`.
fn result_ids_from(messages: &[Json]) -> HashSet<&str> {
	messages.iter().filter(|m| Role::ToolResult.is(m)).filter_map(|m| m["toolCallId"].as_str()).collect()
}

/// The ids of tool calls whose results are clean: the only calls that ever happened. A pose or a
/// conclude counts through its result, so errored and unanswered calls are skipped.
fn clean_tool_call_ids(messages: &[Json]) -> HashSet<&str> {
	messages.iter().filter(|m| is_ok_tool_result(m)).filter_map(|m| m["toolCallId"].as_str()).collect()
}

fn is_clean(clean: &HashSet<&str>, call: &Json) -> bool {
	call["id"].as_str().is_some_and(|id| clean.contains(id))
}

/// What the agent filled into the problem call before the conclude call `conclude_call_id`: the
/// arguments of the newest pose that went through (a refused pose revealed nothing).
pub fn problem_input_for_conclude(messages: &[Json], conclude_call_id: &str) -> Option<Json> {
	let owner = messages.iter().position(|m| Role::Assistant.is(m) && tool_calls(m).any(|b| b["id"].as_str() == Some(conclude_call_id)))?;
	let clean = clean_tool_call_ids(messages);
	let pose = messages[..=owner].iter().rev().filter(|m| Role::Assistant.is(m)).find_map(|m| tool_calls(m).rev().find(|b| b["name"].as_str() == Some(PRACTICE_PROBLEM_TOOL) && is_clean(&clean, b)))?;
	Some(pose["arguments"].clone()).filter(|a| !a.is_null())
}

fn active_problem_inner(messages: &[Json], strict: bool) -> Result<Option<ActiveProblem>, ()> {
	let clean = clean_tool_call_ids(messages);
	for m in messages.iter().rev() {
		match Role::of(m) {
			Some(Role::Custom) if is_custom(m, "problem-dismissed") => return Ok(None),
			Some(Role::Assistant) => match &m["content"] {
				Json::Null if strict => return Err(()),
				Json::Arr(blocks) => {
					for call in blocks.iter().rev() {
						if strict && call.is_null() {
							return Err(());
						}
						if call["type"].as_str() != Some("toolCall") {
							continue;
						}
						match call["name"].as_str() {
							Some(PRACTICE_CONCLUDE_TOOL) if is_clean(&clean, call) => return Ok(None),
							Some(PRACTICE_PROBLEM_TOOL) if is_clean(&clean, call) => {
								return Ok(Some(ActiveProblem { tool_call_id: call["id"].str_or_empty().to_owned(), input: call["arguments"].clone() }));
							}
							_ => {}
						}
					}
				}
				_ => {}
			},
			_ => {}
		}
	}
	Ok(None)
}

/// The newest problem call with nothing concluding after it. A clean conclude call or a
/// dismissal marker frees the slot; the pose's own ack does not.
pub fn active_problem_of(messages: &[Json]) -> Option<ActiveProblem> {
	active_problem_inner(messages, false).ok().flatten()
}

/// Same fold as `active_problem_of`, failing on a visited assistant reply whose content or block
/// is null (for the lesson-list summary guard).
pub(crate) fn active_problem_checked(messages: &[Json]) -> Result<Option<ActiveProblem>, ()> {
	active_problem_inner(messages, true)
}

/// The problem call id of a dismissal marker still waiting for its conclude; the next learner
/// input carries the synthesized pair. The newest dismissal marker, clean conclude or clean pose
/// from the end decides.
pub fn pending_problem_dismissal_of(messages: &[Json]) -> Option<String> {
	let clean = clean_tool_call_ids(messages);
	for m in messages.iter().rev() {
		match Role::of(m) {
			Some(Role::Custom) if is_custom(m, "problem-dismissed") => return m["details"]["problemCallId"].as_str().map(str::to_owned),
			Some(Role::Assistant) => {
				for call in tool_calls(m).rev() {
					if matches!(call["name"].as_str(), Some(PRACTICE_CONCLUDE_TOOL | PRACTICE_PROBLEM_TOOL)) && is_clean(&clean, call) {
						return None;
					}
				}
			}
			_ => {}
		}
	}
	None
}

/// Is the assistant message at `i` part of a reply to a side question (only reply steps,
/// sub-agent result/abort steers, a passed test's marker and bookkeeping lie between it and that
/// question)?
fn replies_to_side_question(messages: &[Json], i: usize) -> bool {
	messages[..i]
		.iter()
		.rev()
		.find(|m| !matches!(Role::of(m), Some(Role::Assistant | Role::ToolResult)) && !is_bookkeeping(m) && !["subagent-steer", "subagent-abort", TEST_PASSED].iter().any(|marker| is_custom(m, marker)))
		.is_some_and(is_side_question)
}

/// Whether `call` asks the learner a question and has no result among `answered`.
fn is_open_question(call: &Json, answered: &HashSet<&str>) -> bool {
	call["name"].as_str().is_some_and(is_question_tool) && !call["id"].as_str().is_some_and(|id| answered.contains(id))
}

fn dangling_question_at_inner(messages: &[Json], strict: bool) -> Result<Option<(usize, DanglingQuestion)>, ()> {
	for mi in (0..messages.len()).rev() {
		let m = &messages[mi];
		if is_plain_learner_message(m) {
			return Ok(None);
		}
		if !Role::Assistant.is(m) {
			continue;
		}
		match &m["content"] {
			Json::Arr(blocks) => {
				let answered = result_ids_from(&messages[mi + 1..]);
				for call in blocks {
					if strict && call.is_null() {
						return Err(());
					}
					if call["type"].as_str() == Some("toolCall") && is_open_question(call, &answered) {
						return Ok(Some((mi, DanglingQuestion { tool_call_id: call["id"].str_or_empty().to_owned(), tool: call["name"].str_or_empty().to_owned(), input: call["arguments"].clone() })));
					}
				}
			}
			Json::Str(_) => {}
			_ if strict => return Err(()),
			_ => {}
		}
		if !replies_to_side_question(messages, mi) {
			return Ok(None);
		}
	}
	Ok(None)
}

/// The question the learner is being asked, paired with the index of the assistant message that
/// posed it: the newest assistant message's first question call with no result after it. A reply
/// to a side question looks past that question, so the one it was asked around stays open. A plain
/// learner message closes it.
fn dangling_question_at(messages: &[Json]) -> Option<(usize, DanglingQuestion)> {
	dangling_question_at_inner(messages, false).ok().flatten()
}

/// The question the learner is being asked: the newest assistant message's first question call
/// with no result after it. A reply to a side question looks past that question, so the one it
/// was asked around stays open. A plain learner message closes it.
pub fn dangling_question_of(messages: &[Json]) -> Option<DanglingQuestion> {
	dangling_question_at(messages).map(|(_, q)| q)
}

/// The index of the message that asked the open question, and all of its question calls with no
/// result yet: one message can ask several.
pub(crate) fn open_question_calls(messages: &[Json]) -> Option<(usize, Vec<&Json>)> {
	let (at, _) = dangling_question_at(messages)?;
	let answered = result_ids_from(&messages[at + 1..]);
	Some((at, tool_calls(&messages[at]).filter(|call| is_open_question(call, &answered)).collect()))
}

fn question_ignorable_at(record: &Json, mi: usize, q: &DanglingQuestion, plan: &LessonPlanState) -> bool {
	ChatKind::of(record) == ChatKind::Chat
		&& matches!(q.tool.as_str(), "quiz" | "ask_user_question")
		&& (!plan.running_at(mi) || !plan.running)
}

/// Whether the waiting question may be skipped automatically when the learner types past it: a
/// `quiz` or `ask_user_question` posed in a chat while no plan is running, or left open after the
/// learner ended the plan.
fn is_ignorable_question(record: &Json, mi: usize, q: &DanglingQuestion) -> bool {
	if ChatKind::of(record) != ChatKind::Chat || !matches!(q.tool.as_str(), "quiz" | "ask_user_question") {
		return false;
	}
	question_ignorable_at(record, mi, q, &LessonPlanState::derive(record))
}

/// Whether a question waits that the learner must answer first, using an already-derived plan
/// state so callers that already folded the record never walk it twice.
pub fn must_answer_first_with(record: &Json, plan: &LessonPlanState) -> bool {
	dangling_question_at(record["messages"].items()).is_some_and(|(mi, q)| !question_ignorable_at(record, mi, &q, plan))
}

/// Whether a question waits that the learner must answer first, so a typed line, or a pick that
/// asks nothing, sent now goes as a side question.
pub(crate) fn must_answer_first(record: &Json) -> bool {
	dangling_question_at(record["messages"].items()).is_some_and(|(mi, q)| !is_ignorable_question(record, mi, &q))
}

/// Same check as `must_answer_first`, failing if a visited assistant reply has broken content or a
/// null block (for the lesson-list summary guard).
pub(crate) fn must_answer_first_checked(record: &Json) -> Result<bool, ()> {
	Ok(dangling_question_at_inner(record["messages"].items(), true)?.is_some_and(|(mi, q)| !is_ignorable_question(record, mi, &q)))
}

#[cfg(test)]
fn question_ignorable(record: &Json) -> bool {
	dangling_question_at(record["messages"].items()).is_some_and(|(mi, q)| is_ignorable_question(record, mi, &q))
}

/// The probe-to-teach seam: a probe_done result that is neither an error nor a refusal means the
/// probe is over.
pub fn has_probe_done(messages: &[Json]) -> bool {
	messages.iter().any(|m| is_ok_tool_result(m) && m["toolName"].as_str() == Some("probe_done") && !refused_probe(&m["details"]))
}

/// The record a continue runs from: everything before a trailing failed or stopped reply.
pub fn retry_context(messages: &[Json]) -> &[Json] {
	let end = messages.iter().rposition(|m| !is_cut_reply(m)).map_or(0, |i| i + 1);
	&messages[..end]
}

/// True while the learner's last input (their words, a pick, or an answer) has no reply after it,
/// apart from a failed or stopped one: a reply asked for then answers that input.
pub fn awaits_reply(messages: &[Json]) -> bool {
	messages.iter().rev().take_while(|m| !Role::Assistant.is(m) || is_cut_reply(m)).any(is_learner_input)
}

/// A reply that failed or was stopped, which its message says.
pub(crate) fn is_cut_reply(message: &Json) -> bool {
	Role::Assistant.is(message) && matches!(message["stopReason"].as_str(), Some("error" | "aborted"))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn call(id: &str, name: &str, arguments: Json) -> Json {
		json!({ "type": "toolCall", "id": id, "name": name, "arguments": arguments })
	}

	fn assistant(calls: Vec<Json>) -> Json {
		json!({ "role": "assistant", "content": calls })
	}

	fn result(id: &str, is_error: bool) -> Json {
		json!({ "role": "toolResult", "toolCallId": id, "toolName": "x", "isError": is_error })
	}

	#[test]
	fn only_input_with_no_reply_after_it_awaits_one() {
		let said = json!({ "role": "assistant", "content": [{ "type": "text", "text": "Hi." }], "stopReason": "stop" });
		let asked = assistant(vec![call("q1", "ask_user_question", json!({ "question": "Which?" }))]);
		let cut = json!({ "role": "assistant", "content": [], "stopReason": "error" });
		let answer = json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "ask_user_question", "isError": false });
		let posed = [assistant(vec![call("p1", "problem", json!({}))]), result("p1", false)];
		let discarded = json!({ "role": "custom", "customType": "problem-dismissed", "content": "" });
		assert!(awaits_reply(&[said.clone(), user(false)]));
		assert!(awaits_reply(&[user(false), cut]), "a failed reply answers nothing");
		assert!(awaits_reply(&[user(false), discarded]), "a discard is no reply");
		assert!(awaits_reply(&[asked.clone(), answer]));
		assert!(!awaits_reply(&[user(false), said]));
		assert!(!awaits_reply(&[user(false), asked]), "a question is a reply");
		assert!(!awaits_reply(&[[user(false)].as_slice(), &posed].concat()), "so is a problem");
		assert!(!awaits_reply(&[]));
	}

	fn user(side: bool) -> Json {
		if side { json!({ "role": "user", "content": "q", "side": true }) } else { json!({ "role": "user", "content": "q" }) }
	}

	#[test]
	fn a_problem_is_active_from_its_clean_ack_until_a_conclude_or_dismissal() {
		let pose = assistant(vec![call("p1", "problem", json!({ "statement": "s" }))]);
		let conclude = assistant(vec![call("c1", "conclude", json!({}))]);
		assert_eq!(active_problem_of(std::slice::from_ref(&pose)), None);
		let posed = [pose.clone(), result("p1", false)];
		assert_eq!(active_problem_of(&posed), Some(ActiveProblem { tool_call_id: "p1".into(), input: json!({ "statement": "s" }) }));
		assert_eq!(active_problem_of(&[pose.clone(), result("p1", true)]), None);
		let concluded = [pose.clone(), result("p1", false), conclude.clone(), result("c1", false)];
		assert_eq!(active_problem_of(&concluded), None);
		let dangling_conclude = [pose.clone(), result("p1", false), conclude.clone()];
		assert!(active_problem_of(&dangling_conclude).is_some());
		let dismissed = [pose, result("p1", false), json!({ "role": "custom", "customType": "problem-dismissed", "details": { "problemCallId": "p1" } })];
		assert_eq!(active_problem_of(&dismissed), None);
		assert_eq!(pending_problem_dismissal_of(&dismissed).as_deref(), Some("p1"));
		assert_eq!(pending_problem_dismissal_of(&concluded), None);
		assert_eq!(pending_problem_dismissal_of(&posed), None);
	}

	#[test]
	fn the_conclude_reads_the_pose_it_closes() {
		let messages = [
			assistant(vec![call("p1", "problem", json!({ "statement": "old" }))]),
			result("p1", false),
			assistant(vec![call("p2", "problem", json!({ "statement": "refused" }))]),
			result("p2", true),
			assistant(vec![call("c1", "conclude", json!({}))]),
		];
		assert_eq!(problem_input_for_conclude(&messages, "c1"), Some(json!({ "statement": "old" })));
		assert_eq!(problem_input_for_conclude(&messages, "nope"), None);
		assert_eq!(problem_input_for_conclude(&messages[2..], "c1"), None);
	}

	#[test]
	fn the_question_stays_open_around_a_side_question() {
		let quiz = assistant(vec![call("q1", "quiz", json!({ "question": "?" }))]);
		let open = DanglingQuestion { tool_call_id: "q1".into(), tool: "quiz".into(), input: json!({ "question": "?" }) };
		assert_eq!(dangling_question_of(std::slice::from_ref(&quiz)), Some(open.clone()));
		assert_eq!(dangling_question_of(&[quiz.clone(), result("q1", false)]), None);
		assert_eq!(dangling_question_of(&[quiz.clone(), user(false)]), None);
		let reply = assistant(vec![]);
		let around = [quiz.clone(), user(true), reply.clone()];
		assert_eq!(dangling_question_of(&around), Some(open));
		assert_eq!(dangling_question_of(&[quiz, user(false), reply]), None);
	}

	#[test]
	fn probe_and_retry_folds() {
		let probe = json!({ "role": "toolResult", "toolName": "probe_done", "details": { "ok": false } });
		assert!(!has_probe_done(&[probe]));
		assert!(has_probe_done(&[json!({ "role": "toolResult", "toolName": "probe_done" })]));
		let stopped = json!({ "role": "assistant", "content": [], "stopReason": "aborted" });
		let messages = [user(false), stopped.clone(), stopped];
		assert_eq!(retry_context(&messages), &messages[..1]);
		assert!(retry_context(&messages[1..]).is_empty());
	}

	#[test]
	fn plain_chat_quiz_and_ask_are_ignorable_but_plan_and_other_kinds_are_not() {
		let quiz = assistant(vec![call("q1", "quiz", json!({ "question": "?" }))]);
		let ask = assistant(vec![call("a1", "ask_user_question", json!({ "question": "?" }))]);
		let explain = assistant(vec![call("e1", "explain", json!({ "question": "?" }))]);
		let tree = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });

		assert!(question_ignorable(&json!({ "kind": "study", "messages": [user(false), quiz.clone()] })));
		assert!(question_ignorable(&json!({ "kind": "talk", "messages": [user(false), quiz.clone()] })));
		assert!(question_ignorable(&json!({ "kind": "study", "messages": [user(false), ask] })));
		assert!(!question_ignorable(&json!({ "kind": "study", "messages": [user(false), explain.clone()] })));
		assert!(!question_ignorable(&json!({ "kind": "study", "tree": tree.clone(), "messages": [user(false), quiz.clone()] })));
		assert!(!question_ignorable(&json!({ "kind": "teach", "messages": [user(false), quiz.clone()] })));
		assert!(!question_ignorable(&json!({ "kind": "practice", "messages": [user(false), quiz.clone()] })));
		assert!(!question_ignorable(&json!({ "kind": "homework", "messages": [user(false), quiz.clone()] })));

		// Same-message plan_init + quiz is not ignorable once plan_init succeeds.
		let same_msg = json!({
			"kind": "study",
			"tree": tree.clone(),
			"messages": [
				user(false),
				assistant(vec![call("p1", "plan_init", json!({})), call("q1", "quiz", json!({ "nodeId": "a" }))]),
				json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "plan_init", "details": { "ok": true } }),
			],
		});
		assert_eq!(dangling_question_at(same_msg["messages"].items()).map(|(i, q)| (i, q.tool_call_id)), Some((1, "q1".to_owned())));
		assert!(!question_ignorable(&same_msg));

		// After plan-ended, a later quiz is ignorable again and plan-ended / plan-resumed count as bookkeeping.
		let ended = json!({ "role": "custom", "customType": PLAN_ENDED, "content": "[Plan ended]" });
		let resumed = json!({ "role": "custom", "customType": PLAN_RESUMED, "content": "[Plan resumed]" });
		assert!(is_bookkeeping(&ended));
		assert!(is_bookkeeping(&resumed));
		let after_end = json!({
			"kind": "study",
			"tree": tree.clone(),
			"messages": [user(false), ended.clone(), quiz.clone()],
		});
		assert!(question_ignorable(&after_end));

		// A plan quiz posed before plan-ended also becomes ignorable once the plan ends, while an
		// open explain prompt stays non-ignorable.
		let quiz_before_end = json!({
			"kind": "study",
			"tree": tree.clone(),
			"messages": [user(false), quiz, ended.clone()],
		});
		assert!(question_ignorable(&quiz_before_end));
		let explain_before_end = json!({
			"kind": "study",
			"tree": tree,
			"messages": [user(false), explain, ended],
		});
		assert!(!question_ignorable(&explain_before_end));
	}
}
