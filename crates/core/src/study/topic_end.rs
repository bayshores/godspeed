//! Places to stop: the end of a Study topic and the end of a long problem (topic-end.ts). A stop
//! rides the result details of the call that made it (a conclude or topic_done); Keep going is a
//! UI-only marker naming that call; the next topic's opener rides topic_done. Everything here is
//! derived from the record. `lesson_stop` and `shown_openers` have twins in the window; both
//! copies replay tests/golden/topic_end.json.

use std::collections::{HashMap, HashSet};

use gs_base::time;
use gs_json::js_text::js_string;
use gs_json::{Json, Obj, json};

use crate::messages::pending::is_open_graded_tool;
use crate::messages::role::{Role, is_custom, is_ok_tool_result};
use super::progress::answer_outcome;
use crate::contracts::chat::{GRADE_ANSWER_TOOL, TOPIC_DONE_TOOL};
use crate::messages::native_messages::{ActiveProblem, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use crate::messages::tool_calls;
use crate::session::plan::{TAGGING_TOOLS, active_plan_start, derive_plan_statuses_in_plan};
use crate::session::plan_step_bar::ordered_plan_ids;
use crate::session::question_core::{QUIZ_TOOL, normalize_quiz_type};

const MINUTE_MS: f64 = time::MINUTE_MS as f64;
/// A longer gap between lesson events counts as this long.
const GAP_CAP_MS: f64 = 5.0 * MINUTE_MS;
/// A gap this long or longer starts a new sitting.
pub const SITTING_GAP_MS: f64 = 30.0 * MINUTE_MS;

/// A problem that took this many active minutes ends on a stop.
const LONG_PROBLEM_MINUTES: i64 = 25;

/// Active minutes over lesson event times (ms) up to `now_ms`: each gap counts at most 5 minutes,
/// and a gap of 30 minutes or more starts a new sitting, which counts from zero. The caller passes
/// the times since the last stop (its `at` first), so the count runs from the sitting start or the
/// last stop, whichever is later. Whole minutes, rounded down.
fn active_minutes(timestamps: &[f64], now_ms: f64) -> i64 {
	let mut points: Vec<f64> = timestamps.iter().copied().filter(|t| *t <= now_ms).collect();
	points.sort_by(f64::total_cmp);
	points.push(now_ms);
	let mut ms = 0.0;
	for pair in points.windows(2) {
		let gap = pair[1] - pair[0];
		ms = if gap >= SITTING_GAP_MS { 0.0 } else { ms + gap.min(GAP_CAP_MS) };
	}
	(ms / MINUTE_MS).floor() as i64
}

/// When the sitting `now_ms` is in began (ms): the oldest of the newest lesson event times with no
/// gap of 30 minutes or more between them and up to now, or now when none is that recent.
pub fn sitting_start(timestamps: &[f64], now_ms: f64) -> f64 {
	let mut points: Vec<f64> = timestamps.iter().copied().filter(|t| *t <= now_ms).collect();
	points.sort_by(f64::total_cmp);
	let mut start = now_ms;
	for t in points.into_iter().rev() {
		if start - t >= SITTING_GAP_MS {
			break;
		}
		start = t;
	}
	start
}

/// Whether Keep going came in a later sitting than its stop: a gap of 30 minutes or more somewhere
/// between the two (all times in ms).
fn resumed_after_stop(stop_at: f64, keep_going_at: f64, timestamps: &[f64]) -> bool {
	let mut between: Vec<f64> = timestamps.iter().copied().filter(|t| *t > stop_at && *t < keep_going_at).collect();
	between.sort_by(f64::total_cmp);
	let points: Vec<f64> = std::iter::once(stop_at).chain(between).chain(std::iter::once(keep_going_at)).collect();
	points.windows(2).any(|pair| pair[1] - pair[0] >= SITTING_GAP_MS)
}

/// The stop a finished topic makes at `now_ms`: `{kind: "topic", nodeId, activeMinutes, at}`.
pub fn topic_stop(messages: &[Json], node_id: &str, now_ms: i64) -> Json {
	json!({ "kind": "topic", "nodeId": node_id, "activeMinutes": minutes_since_stop(messages, now_ms), "at": time::iso(now_ms) })
}

/// The stop a concluded problem makes when it ended no topic: `{kind: "problem", activeMinutes,
/// at}` once it took LONG_PROBLEM_MINUTES or more, else none.
pub fn long_problem_stop(messages: &[Json], now_ms: i64) -> Option<Json> {
	let minutes = minutes_since_stop(messages, now_ms);
	(minutes >= LONG_PROBLEM_MINUTES).then(|| json!({ "kind": "problem", "activeMinutes": minutes, "at": time::iso(now_ms) }))
}

/// Active minutes up to `now_ms` over the lesson's times since its newest stop.
fn minutes_since_stop(messages: &[Json], now_ms: i64) -> i64 {
	let since = record_stops(messages).last().map(|s| time::date_ms(&s.stop["at"]));
	let mut times: Vec<f64> = since.into_iter().collect();
	times.extend(messages.iter().filter_map(|m| m["timestamp"].as_f64()).filter(|t| since.is_none_or(|s| *t > s)));
	active_minutes(&times, now_ms as f64)
}

/// The topic a study conclude finishes, or none: outcome solved, or solvedWithHints at rung R0, R1
/// or R2, on a problem that names its topic. `open_problem` is the problem it concludes.
pub fn ends_topic(conclude_args: &Json, open_problem: Option<&ActiveProblem>) -> Option<String> {
	let node_id = open_problem?.input["nodeId"].as_str().filter(|id| !id.is_empty())?;
	let ends = match conclude_args["outcome"].as_str() {
		Some("solved") => true,
		Some("solvedWithHints") => matches!(conclude_args["rung"].as_str(), Some("R0" | "R1" | "R2")),
		_ => false,
	};
	ends.then(|| node_id.to_owned())
}

/// The lesson's stop, or none when it never stopped (every lesson from before stops existed):
/// `{kind, at, nodeId, stopOf, next, activeMinutes, keptGoing}`. `kind` "end" is a topic stop with
/// no topic left: each one ended or is ticked on the step bar (a shown opener's question counts,
/// as there). `next` is the next topic's title (Study topic stop), the current plan step's
/// title (Study problem stop), "problem {n}" (homework) or null (practice). `tree` is a Study
/// lesson's plan; `homework` is a homework lesson's problems (`{number, done}`), and with none
/// left undone there is no stop (the done bar shows instead).
pub fn lesson_stop(messages: &[Json], tree: Option<&Json>, homework: Option<&[Json]>) -> Option<Json> {
	let messages = if homework.is_none() { &messages[active_plan_start(messages, tree)..] } else { messages };
	lesson_stop_in_plan(messages, tree, homework)
}

/// Stop derivation over an already-sliced active plan transcript (used by `plan_state_at` so plan
/// boundary detection never recurses into `active_plan_start`).
pub(crate) fn lesson_stop_in_plan(messages: &[Json], tree: Option<&Json>, homework: Option<&[Json]>) -> Option<Json> {
	let stops = record_stops(messages);
	let last = stops.last()?;
	let mut kind = last.stop["kind"].str_or_empty();
	let mut next = Json::Null;
	if let Some(homework) = homework {
		let open = homework.iter().find(|p| !p["done"].truthy())?;
		next = Json::from(format!("problem {}", js_string(open.get("number"))));
	} else if let Some(tree) = tree.filter(|t| !t["nodes"].items().is_empty()) {
		let statuses = derive_plan_statuses_in_plan(tree, messages, &opener_nodes(messages));
		let current = statuses.current.as_deref();
		let node_id = last.stop["nodeId"].as_str();
		if let (Some(node_id), "topic") = (node_id, kind) {
			// Behind him: a topic that ended, and a step the step bar ticks (visited, not current).
			let mut ended: HashSet<&str> = stops.iter().filter(|s| s.stop["kind"].as_str() == Some("topic")).filter_map(|s| s.stop["nodeId"].as_str()).collect();
			ended.extend(statuses.visited.iter().map(String::as_str).filter(|id| Some(*id) != current));
			match next_topic(tree, node_id, &ended) {
				Some(title) => next = title,
				None => kind = "end",
			}
		} else {
			next = tree["nodes"].items().iter().find(|n| n["id"].as_str().is_some_and(|id| current == Some(id))).map_or(Json::Null, |n| n["title"].clone());
		}
	}
	let kept_going = keep_going_markers(messages).any(|(_, k)| k["stopOf"].as_str() == Some(last.stop_of)) || moved_past(messages, last);
	Some(json!({
		"kind": kind,
		"at": last.stop["at"].clone(),
		"nodeId": last.node_id.clone(),
		"stopOf": last.stop_of,
		"next": next,
		"activeMinutes": last.stop["activeMinutes"].clone(),
		"keptGoing": kept_going,
	}))
}

/// Whether the teacher went on past a stop with no Keep going (he typed instead): a later tagging
/// call, not refused, names another topic. A stop with no topic (practice, homework) is passed
/// only by Keep going.
fn moved_past(messages: &[Json], stop: &RecordStop) -> bool {
	let Some(node_id) = stop.node_id.as_deref() else { return false };
	let after = &messages[stop.index + 1..];
	let refused: HashSet<&str> = after.iter().filter(|m| Role::ToolResult.is(m) && m["isError"].truthy()).filter_map(|m| m["toolCallId"].as_str()).collect();
	after.iter().filter(|m| Role::Assistant.is(m)).flat_map(tool_calls).any(|b| {
		b["name"].as_str().is_some_and(|name| TAGGING_TOOLS.contains(&name))
			&& !b["id"].as_str().is_some_and(|id| refused.contains(id))
			&& b["arguments"]["nodeId"].as_str().is_some_and(|n| n != node_id)
	})
}

/// The first topic after `node_id` in learning order that has not ended, then the first one before
/// it (a topic left for later comes back before the session ends): its title, or none when every
/// topic has ended.
fn next_topic(tree: &Json, node_id: &str, ended: &HashSet<&str>) -> Option<Json> {
	let order = ordered_plan_ids(tree);
	let open = |id: &&str| *id != node_id && !ended.contains(id);
	let id = match order.iter().position(|id| *id == node_id) {
		Some(at) => order[at + 1..].iter().copied().find(open).or_else(|| order[..at].iter().copied().find(open)),
		None => order.iter().copied().find(open),
	}?;
	// A duplicated id resolves to its last node, as the learning order does.
	let title = &tree["nodes"].items().iter().rev().find(|n| n["id"].as_str() == Some(id))?["title"];
	(!title.is_null()).then(|| title.clone())
}

/// The topics the record finished, the newest last, each with whether a quiz finished it. A topic
/// is finished while its own newest graded event finished it: a clean conclude carrying its topic
/// stop, or a right answer to a quiz tagged with it (a prediction never counts). A newer problem
/// on it, or a newer quiz answer on it that is not right, means it is not finished.
pub fn finished_topics(messages: &[Json]) -> Vec<(String, bool)> {
	let messages = &messages[active_plan_start(messages, None)..];
	let calls = call_args(messages);
	let mut finished: Vec<(String, bool)> = Vec::new();
	let mut set = |node: Option<&str>, by_quiz: Option<bool>| {
		let Some(node) = node else { return };
		finished.retain(|(n, _)| n != node);
		if let Some(by_quiz) = by_quiz {
			finished.push((node.to_owned(), by_quiz));
		}
	};
	for m in messages.iter().filter(|m| is_ok_tool_result(m)) {
		let args = calls.get(m["toolCallId"].str_or_empty()).copied().unwrap_or(&Json::Null);
		match m["toolName"].as_str() {
			Some(PRACTICE_PROBLEM_TOOL) => set(args["nodeId"].as_str(), None),
			Some(PRACTICE_CONCLUDE_TOOL) => {
				if let Some(stop) = stop_in(m).filter(|s| s["kind"].as_str() == Some("topic")) {
					set(stop["nodeId"].as_str(), Some(false));
				}
			}
			Some(QUIZ_TOOL) => {
				let predict = normalize_quiz_type(if m["details"]["questionType"].is_null() { &args["type"] } else { &m["details"]["questionType"] }) == Some("predict");
				match answer_outcome(&m["details"]) {
					Some(_) if predict => {}
					Some(outcome) => set(args["nodeId"].as_str(), (outcome == "right").then_some(true)),
					None => {}
				}
			}
			Some(name) if is_open_graded_tool(name) && m["details"]["dontKnow"].truthy() => {
				let predict = normalize_quiz_type(&args["type"]) == Some("predict");
				if !predict {
					set(args["nodeId"].as_str(), None);
				}
			}
			Some(GRADE_ANSWER_TOOL) => {
				let target = m["details"]["targetCallId"].as_str().and_then(|id| calls.get(id).copied()).unwrap_or(&Json::Null);
				let predict = normalize_quiz_type(&target["type"]) == Some("predict");
				if !predict {
					let node = m["details"]["nodeId"].as_str().or_else(|| target["nodeId"].as_str());
					let outcome = m["details"]["outcome"].as_str();
					set(node, (outcome == Some("right")).then_some(true));
				}
			}
			_ => {}
		}
	}
	finished
}

/// Whether a clean topic_done for `node_id` is in the record.
pub fn topic_done_stored(messages: &[Json], node_id: &str) -> bool {
	let messages = &messages[active_plan_start(messages, None)..];
	let calls = call_args(messages);
	messages.iter().any(|m| {
		is_ok_tool_result(m) && m["toolName"].as_str() == Some(TOPIC_DONE_TOOL) && calls.get(m["toolCallId"].str_or_empty()).is_some_and(|args| args["nodeId"].as_str() == Some(node_id))
	})
}

/// Whether the agent should get the [Resumed] line with the learner's next input: the newest stop
/// was kept going in a later sitting, and no input of his has reached the agent since that Keep
/// going.
pub(crate) fn resume_due(messages: &[Json]) -> bool {
	let Some(last) = record_stops(messages).pop() else { return false };
	let Some((index, keep)) = keep_going_markers(messages).find(|(_, k)| k["stopOf"].as_str() == Some(last.stop_of)) else { return false };
	let times: Vec<f64> = messages.iter().filter_map(|m| m["timestamp"].as_f64()).collect();
	if !resumed_after_stop(time::date_ms(&last.stop["at"]), time::date_ms(&keep["at"]), &times) {
		return false;
	}
	!messages[index + 1..].iter().any(is_learner_input)
}

/// A message that carries the learner's input to the agent.
fn is_learner_input(m: &Json) -> bool {
	match Role::of(m) {
		Some(Role::User) => true,
		Some(Role::Custom) => matches!(m["customType"].as_str(), Some("practice-next" | "teach-me" | "opener-answer" | "app-note")),
		_ => false,
	}
}

/// Every shown opener, by its topic_done call id: `{topicDoneCallId, lead?, quiz, answer?}`. An
/// opener shows once its topic_done is stored and its stop was kept going; `lead` is the lead as
/// topic_done's result stored it (marks checked), `quiz` the opener question's arguments, and
/// `answer` (`{answer, timestamp}`, a null answer is a skip) the first opener-answer for it.
pub fn shown_openers(messages: &[Json]) -> Obj {
	let mut out = Obj::new();
	let kept: HashSet<&str> = keep_going_markers(messages).filter_map(|(_, k)| k["stopOf"].as_str()).collect();
	for stored in stored_openers(messages).into_iter().filter(|o| o.stop_of.is_some_and(|s| kept.contains(s))) {
		let mut opener = Obj::new();
		opener.insert("topicDoneCallId", stored.id);
		if let Some(lead) = stored.details["lead"].as_str() {
			opener.insert("lead", lead);
		}
		opener.insert("quiz", stored.quiz.clone());
		out.insert(stored.id, opener);
	}
	for m in messages.iter().filter(|m| is_custom(m, "opener-answer")) {
		let details = &m["details"];
		let Some(opener) = details["topicDoneCallId"].as_str().and_then(|id| out.get_mut(id)).and_then(Json::as_obj_mut) else { continue };
		if !opener.contains_key("answer") {
			opener.insert("answer", json!({ "answer": details["answer"].clone(), "timestamp": m["timestamp"].clone() }));
		}
	}
	out
}

/// A stored topic_done with an opener, and the stop that opener waits on.
struct StoredOpener<'a> {
	id: &'a str,
	details: &'a Json,
	quiz: &'a Json,
	stop_of: Option<&'a str>,
}

/// Every clean topic_done result whose call holds an opener question, in record order.
fn stored_openers(messages: &[Json]) -> Vec<StoredOpener<'_>> {
	let stops = record_stops(messages);
	let calls = call_args(messages);
	let mut out = Vec::new();
	for (index, m) in messages.iter().enumerate() {
		let details = &m["details"];
		if !Role::ToolResult.is(m) || m["toolName"].as_str() != Some(TOPIC_DONE_TOOL) || m["isError"].truthy() || details["part"].as_str() != Some("topic_done") || details.as_obj().is_none() {
			continue;
		}
		let id = m["toolCallId"].str_or_empty();
		let args = calls.get(id).copied().unwrap_or(&Json::Null);
		let quiz = &args["opener"]["quiz"];
		if quiz.as_obj().is_none() {
			continue;
		}
		// Its stop: its own (a quiz ended the topic) or the conclude that ended it.
		let stop_of = if details["stop"].truthy() {
			Some(id)
		} else {
			stops.iter().rev().find(|s| s.index < index && s.stop["kind"].as_str() == Some("topic") && args["nodeId"].as_str().is_some_and(|n| s.stop["nodeId"].as_str() == Some(n))).map(|s| s.stop_of)
		};
		out.push(StoredOpener { id, details, quiz, stop_of });
	}
	out
}

/// The topics the lesson finished: the nodes of its topic stops.
pub(crate) fn ended_topics(messages: &[Json]) -> HashSet<String> {
	record_stops(messages).into_iter().filter(|s| s.stop["kind"].as_str() == Some("topic")).filter_map(|s| s.node_id).collect()
}

/// Each topic stop's node and time (`at`), in order.
pub fn topic_stop_times(messages: &[Json]) -> Vec<(String, String)> {
	record_stops(messages)
		.into_iter()
		.filter(|s| s.stop["kind"].as_str() == Some("topic"))
		.filter_map(|s| Some((s.node_id?, s.stop["at"].as_str()?.to_owned())))
		.collect()
}

/// Whether the record holds a stop carried by the call `call_id`.
pub fn has_stop(messages: &[Json], call_id: &str) -> bool {
	record_stops(messages).iter().any(|s| s.stop_of == call_id)
}

/// Whether a stored opener waits on the stop carried by `stop_of`, so Keep going there shows it.
pub fn has_opener(messages: &[Json], stop_of: &str) -> bool {
	stored_openers(messages).iter().any(|o| o.stop_of == Some(stop_of))
}

/// The node ids of shown openers' questions, by topic_done call id (the native plan position reads
/// them).
pub(crate) fn opener_nodes(messages: &[Json]) -> HashMap<String, String> {
	shown_openers(messages).iter().filter_map(|(id, opener)| opener["quiz"]["nodeId"].as_str().map(|node| (id.clone(), node.to_owned()))).collect()
}

/// A stop in the record and the call carrying it.
struct RecordStop<'a> {
	stop_of: &'a str,
	stop: &'a Json,
	node_id: Option<String>,
	/// The index of the result that carries it.
	index: usize,
}

/// Every stop in the record, in order: clean conclude and topic_done results whose details carry
/// one. A problem stop's topic is its problem's, when that names one.
fn record_stops(messages: &[Json]) -> Vec<RecordStop<'_>> {
	let calls = call_args(messages);
	let mut out = Vec::new();
	let mut problem_node: Option<String> = None;
	for (index, m) in messages.iter().enumerate() {
		if !is_ok_tool_result(m) {
			continue;
		}
		let id = m["toolCallId"].str_or_empty();
		match m["toolName"].as_str() {
			Some(PRACTICE_PROBLEM_TOOL) => {
				problem_node = calls.get(id).and_then(|args| args["nodeId"].as_str()).map(str::to_owned);
				continue;
			}
			Some(PRACTICE_CONCLUDE_TOOL | TOPIC_DONE_TOOL) => {}
			_ => continue,
		}
		if let Some(stop) = stop_in(m) {
			let node_id = if stop["kind"].as_str() == Some("topic") { stop["nodeId"].as_str().map(str::to_owned) } else { problem_node.clone() };
			out.push(RecordStop { stop_of: id, stop, node_id, index });
		}
		if m["toolName"].as_str() == Some(PRACTICE_CONCLUDE_TOOL) {
			problem_node = None;
		}
	}
	out
}

/// The stop a result's details carry, when well formed.
fn stop_in(result: &Json) -> Option<&Json> {
	let stop = &result["details"]["stop"];
	if stop.as_obj().is_none() || stop["at"].as_str().is_none() || stop["activeMinutes"].as_f64().is_none() {
		return None;
	}
	match stop["kind"].as_str() {
		Some("problem") => Some(stop),
		Some("topic") if stop["nodeId"].as_str().is_some() => Some(stop),
		_ => None,
	}
}

/// Every call's arguments, by call id (a reused id keeps its last call).
fn call_args(messages: &[Json]) -> HashMap<&str, &Json> {
	let mut out = HashMap::new();
	for m in messages.iter().filter(|m| Role::Assistant.is(m)) {
		for block in tool_calls(m) {
			out.insert(block["id"].str_or_empty(), &block["arguments"]);
		}
	}
	out
}

/// The keep-going markers' details with their index, wherever they sit (one written during a turn
/// sits before that turn's messages).
fn keep_going_markers(messages: &[Json]) -> impl Iterator<Item = (usize, &Json)> {
	messages.iter().enumerate().filter(|(_, m)| is_custom(m, "keep-going")).map(|(i, m)| (i, &m["details"]))
}

#[cfg(test)]
mod tests {
	use super::*;

	const T0: f64 = 1_795_035_600_000.0;

	fn at(minutes: f64) -> f64 {
		T0 + minutes * MINUTE_MS
	}

	fn iso(minutes: f64) -> String {
		time::iso(at(minutes) as i64)
	}

	#[test]
	fn active_minutes_add_the_gaps_each_at_most_5_minutes() {
		assert_eq!(active_minutes(&[at(0.0), at(3.0), at(10.0)], at(12.0)), 10);
		assert_eq!(active_minutes(&[at(0.0)], at(29.0)), 5);
	}

	#[test]
	fn a_gap_of_30_minutes_starts_a_new_sitting() {
		assert_eq!(active_minutes(&[at(0.0), at(4.0), at(34.0), at(36.0)], at(38.0)), 4);
		assert_eq!(active_minutes(&[at(0.0), at(4.0), at(33.0)], at(35.0)), 11, "29 minutes is one sitting: it counts 5");
	}

	#[test]
	fn a_sitting_starts_after_the_last_gap_of_30_minutes() {
		assert_eq!(sitting_start(&[at(0.0), at(4.0), at(34.0), at(36.0)], at(38.0)), at(34.0));
		assert_eq!(sitting_start(&[at(4.0), at(0.0), at(33.0)], at(35.0)), at(0.0), "29 minutes is one sitting");
		assert_eq!(sitting_start(&[at(0.0)], at(30.0)), at(30.0), "nothing recent: it starts now");
		assert_eq!(sitting_start(&[], at(5.0)), at(5.0));
		assert_eq!(sitting_start(&[at(0.0), at(50.0)], at(10.0)), at(0.0), "a later time does not count");
	}

	#[test]
	fn active_minutes_count_from_the_first_time_and_round_down() {
		assert_eq!(active_minutes(&[at(100.0), at(104.0), at(108.0)], at(112.0)), 12);
		assert_eq!(active_minutes(&[at(0.0)], at(1.9)), 1);
		assert_eq!(active_minutes(&[at(0.0), at(50.0)], at(3.0)), 3, "times after now are ignored");
	}

	#[test]
	fn ends_topic_per_outcome_and_rung() {
		let open = ActiveProblem { tool_call_id: "p1".into(), input: json!({ "statement": "x", "nodeId": "reg" }) };
		assert_eq!(ends_topic(&json!({ "outcome": "solved", "rung": null }), Some(&open)).as_deref(), Some("reg"));
		for rung in ["R0", "R1", "R2"] {
			assert_eq!(ends_topic(&json!({ "outcome": "solvedWithHints", "rung": rung }), Some(&open)).as_deref(), Some("reg"), "{rung}");
		}
		for rung in [json!("R3"), json!("R4"), json!("R5"), Json::Null] {
			assert_eq!(ends_topic(&json!({ "outcome": "solvedWithHints", "rung": rung }), Some(&open)), None);
		}
		for outcome in ["movedOn", "surrendered", "dismissed"] {
			assert_eq!(ends_topic(&json!({ "outcome": outcome, "rung": null }), Some(&open)), None, "{outcome}");
		}
		assert_eq!(ends_topic(&json!({ "outcome": "solved" }), None), None);
		let unnamed = ActiveProblem { tool_call_id: "p1".into(), input: json!({ "statement": "x" }) };
		assert_eq!(ends_topic(&json!({ "outcome": "solved" }), Some(&unnamed)), None);
	}

	#[test]
	fn resumed_only_across_a_gap_of_30_minutes() {
		assert!(!resumed_after_stop(at(0.0), at(29.0), &[]));
		assert!(resumed_after_stop(at(0.0), at(30.0), &[]));
		assert!(!resumed_after_stop(at(0.0), at(50.0), &[at(20.0), at(40.0)]), "he kept working: one sitting");
		assert!(resumed_after_stop(at(0.0), at(90.0), &[at(20.0)]));
	}

	fn regularization_ends() -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "nodeId": "reg" } }], "timestamp": at(30.0) }),
			json!({ "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": null, "isError": false, "timestamp": at(30.0) }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }], "timestamp": at(48.0) }),
			json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "conclude", "details": { "stop": { "kind": "topic", "nodeId": "reg", "activeMinutes": 48, "at": iso(48.0) } }, "isError": false, "timestamp": at(48.0) }),
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t1", "name": "topic_done", "arguments": { "nodeId": "reg", "opener": { "lead": "Now split the data.", "quiz": { "question": "?", "type": "predict", "nodeId": "cv" } } } }], "timestamp": at(49.0) }),
			json!({ "role": "toolResult", "toolCallId": "t1", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "lead": "Now split the data." }, "isError": false, "timestamp": at(49.0) }),
		]
	}

	fn keep_going(minutes: f64) -> Json {
		json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "c1", "at": iso(minutes) }, "timestamp": at(minutes) })
	}

	fn marker(custom_type: &str, minutes: f64) -> Json {
		json!({ "role": "custom", "customType": custom_type, "content": "x", "details": { "topicDoneCallId": "t1", "answer": null }, "timestamp": at(minutes) })
	}

	#[test]
	fn resume_is_due_after_a_later_sitting_until_his_next_input() {
		let next_day = 24.0 * 60.0;
		let resumed = [regularization_ends(), vec![keep_going(next_day)]].concat();
		assert!(resume_due(&resumed));
		for input in [marker("opener-answer", next_day + 1.0), marker("practice-next", next_day + 1.0), marker("app-note", next_day + 1.0), json!({ "role": "user", "content": "why?", "timestamp": at(next_day + 1.0) })] {
			assert!(!resume_due(&[resumed.clone(), vec![input.clone()]].concat()), "{input:?}");
		}
		assert!(resume_due(&[resumed.clone(), vec![marker("today-context", next_day + 1.0)]].concat()), "not his input");
		assert!(!resume_due(&[regularization_ends(), vec![keep_going(50.0)]].concat()), "same sitting");
		assert!(!resume_due(&regularization_ends()), "not kept going");
		assert!(!resume_due(&[]));
	}

	#[test]
	fn a_new_stop_counts_from_the_newest_stop() {
		let topic = topic_stop(&regularization_ends(), "cv", at(60.0) as i64);
		assert_eq!(topic, json!({ "kind": "topic", "nodeId": "cv", "activeMinutes": 6, "at": iso(60.0) }), "1 minute to 49, then 5 of the 11");
		let problem = || json!({ "role": "user", "content": "x", "timestamp": at(0.0) });
		let worked: Vec<Json> = (0..6).map(|i| json!({ "role": "user", "content": "x", "timestamp": at(f64::from(i) * 5.0) })).collect();
		assert_eq!(long_problem_stop(&worked, at(25.0) as i64), Some(json!({ "kind": "problem", "activeMinutes": 25, "at": iso(25.0) })));
		assert_eq!(long_problem_stop(&worked, at(24.0) as i64), None);
		assert_eq!(long_problem_stop(&[problem()], at(40.0) as i64), None, "a gap of 30 minutes starts a new sitting");
		assert_eq!(long_problem_stop(&regularization_ends(), at(60.0) as i64), None, "counted from the stop at 48");
	}

	fn quiz(id: &str, node: &str, kind: &str, correct: bool, minutes: f64) -> Vec<Json> {
		vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "type": kind, "nodeId": node } }], "timestamp": at(minutes) }),
			json!({ "role": "toolResult", "toolCallId": id, "toolName": "quiz", "details": { "kind": "quiz", "correct": correct }, "isError": false, "timestamp": at(minutes) }),
		]
	}

	#[test]
	fn a_topic_is_finished_while_its_own_newest_graded_event_finished_it() {
		let topics = |messages: &[Json]| finished_topics(messages);
		let owned = |list: &[(&str, bool)]| list.iter().map(|(n, q)| ((*n).to_owned(), *q)).collect::<Vec<_>>();
		assert_eq!(topics(&regularization_ends()), owned(&[("reg", false)]), "the topic-ending conclude");
		assert_eq!(topics(&quiz("q1", "cv", "check", true, 50.0)), owned(&[("cv", true)]));
		assert_eq!(topics(&[regularization_ends(), quiz("q1", "cv", "check", true, 50.0)].concat()), owned(&[("reg", false), ("cv", true)]), "an earlier topic stays finished");
		assert_eq!(topics(&[regularization_ends(), quiz("q1", "cv", "predict", true, 50.0)].concat()), owned(&[("reg", false)]), "a prediction counts for nothing");
		assert_eq!(topics(&[quiz("q1", "cv", "check", true, 50.0), quiz("q2", "cv", "check", false, 51.0)].concat()), owned(&[]), "a newer miss on it");
		assert_eq!(topics(&[quiz("q1", "cv", "check", true, 50.0), quiz("q2", "deg", "check", false, 51.0)].concat()), owned(&[("cv", true)]), "a miss on another topic");
		assert_eq!(topics(&[quiz("q1", "cv", "check", true, 50.0), quiz("q2", "deg", "check", true, 51.0), quiz("q3", "cv", "check", true, 52.0)].concat()), owned(&[("deg", true), ("cv", true)]), "newest last");
		let posed = regularization_ends()[..2].to_vec();
		assert_eq!(topics(&[quiz("q1", "reg", "check", true, 20.0), posed.clone()].concat()), owned(&[]), "a newer problem on it");
		assert_eq!(topics(&[quiz("q1", "cv", "check", true, 20.0), posed].concat()), owned(&[("cv", true)]), "a problem on another topic");
		assert_eq!(topics(&[]), owned(&[]));
	}

	#[test]
	fn a_stored_topic_done_is_found_by_its_node() {
		assert!(topic_done_stored(&regularization_ends(), "reg"));
		assert!(!topic_done_stored(&regularization_ends(), "cv"));
		let mut refused = regularization_ends();
		refused[5].as_obj_mut().unwrap().insert("isError", true);
		assert!(!topic_done_stored(&refused, "reg"));
	}

	#[test]
	fn keep_going_finds_its_stop_and_the_opener_waiting_on_it() {
		let ended = regularization_ends();
		assert!(has_stop(&ended, "c1"));
		assert!(!has_stop(&ended, "t1") && !has_stop(&ended, "p1"), "neither carries a stop");
		assert!(has_opener(&ended, "c1"), "shown or not, it waits on the conclude's stop");
		assert!(!has_opener(&ended[..4], "c1"), "no topic_done yet");
		let by_quiz = [quiz("q1", "cv", "check", true, 50.0), vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "t2", "name": "topic_done", "arguments": { "nodeId": "cv", "opener": { "lead": "Next.", "quiz": { "type": "predict", "nodeId": "ms" } } } }], "timestamp": at(51.0) }),
			json!({ "role": "toolResult", "toolCallId": "t2", "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "cv", "activeMinutes": 3, "at": iso(51.0) } }, "isError": false, "timestamp": at(51.0) }),
		]]
		.concat();
		assert!(has_stop(&by_quiz, "t2") && has_opener(&by_quiz, "t2"), "a quiz-ended topic's stop rides its topic_done");
	}

	#[test]
	fn a_shown_openers_question_tags_its_node() {
		assert!(opener_nodes(&regularization_ends()).is_empty());
		let shown = opener_nodes(&[regularization_ends(), vec![keep_going(50.0)]].concat());
		assert_eq!(shown, HashMap::from([("t1".to_owned(), "cv".to_owned())]));
	}

	#[test]
	fn grade_answer_right_finishes_its_topic_and_wrong_or_partial_reopens_it() {
		let explain_graded = |id: &str, node: &str, outcome: &str, minutes: f64| {
			vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "explain", "arguments": { "type": "check", "nodeId": node } }], "timestamp": at(minutes) }),
				json!({ "role": "toolResult", "toolCallId": id, "toolName": "explain", "details": { "kind": "explain", "answer": "a" }, "isError": false, "timestamp": at(minutes) }),
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": format!("g_{id}"), "name": "grade_answer", "arguments": { "toolCallId": id, "outcome": outcome, "note": "n" } }], "timestamp": at(minutes + 0.5) }),
				json!({ "role": "toolResult", "toolCallId": format!("g_{id}"), "toolName": "grade_answer", "details": { "part": "grade_answer", "targetCallId": id, "outcome": outcome, "note": "n" }, "isError": false, "timestamp": at(minutes + 0.5) }),
			]
		};
		let right = explain_graded("e1", "cv", "right", 10.0);
		assert_eq!(finished_topics(&right), vec![("cv".to_owned(), true)]);
		let partial = [right.clone(), explain_graded("e2", "cv", "partial", 12.0)].concat();
		assert!(finished_topics(&partial).is_empty(), "a newer partial clears finished");
	}

	#[test]
	fn plan_ended_and_new_plan_init_clear_prior_stops_except_homework() {
		use crate::messages::lesson_markers::PLAN_ENDED;

		let tree = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }], "edges": [] });
		let stopped = regularization_ends();
		assert_eq!(lesson_stop(&stopped, Some(&tree), None).as_ref().and_then(|s| s["kind"].as_str()), Some("end"));
		let mut after_end = stopped.clone();
		after_end.push(marker(PLAN_ENDED, 50.0));
		assert_eq!(lesson_stop(&after_end, Some(&tree), None), None, "plan-ended clears the prior stop");
		let hw = [json!({ "number": "1", "done": false })];
		assert!(lesson_stop(&after_end, None, Some(&hw)).is_some(), "homework stops are unaffected by plan-ended");
		after_end.push(json!({
			"role": "toolResult",
			"toolCallId": "c2",
			"toolName": "conclude",
			"details": { "stop": { "kind": "topic", "nodeId": "cv", "activeMinutes": 10, "at": iso(60.0) } },
			"isError": false,
			"timestamp": at(60.0),
		}));
		assert!(lesson_stop(&after_end, Some(&tree), None).is_some(), "a stop after plan-ended still shows");

		// A second plan_init after an end stop (even without plan-ended and reusing slug "reg") clears Plan 1's stop.
		let two_nodes = json!({ "nodes": [{ "id": "reg", "title": "Regularization" }, { "id": "cv", "title": "Cross-validation" }], "edges": [] });
		let mut second_plan = vec![json!({
			"role": "custom",
			"customType": "study-context",
			"content": crate::study::study::study_context_text(&[json!({ "id": "reg", "name": "Regularization", "status": "untested", "factIds": [] })]),
			"timestamp": at(0.0),
		})];
		second_plan.extend(stopped);
		second_plan.push(json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "p2", "name": "plan_init", "arguments": {} }], "timestamp": at(55.0) }));
		second_plan.push(json!({ "role": "toolResult", "toolCallId": "p2", "toolName": "plan_init", "details": { "ok": true, "tree": two_nodes.clone() }, "isError": false, "timestamp": at(55.0) }));
		assert_eq!(lesson_stop(&second_plan, Some(&two_nodes), None), None, "a newer succeeded plan_init clears Plan 1 stops");
		second_plan.push(json!({
			"role": "toolResult",
			"toolCallId": "t2",
			"toolName": "topic_done",
			"details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": "cv", "activeMinutes": 5, "at": iso(60.0) } },
			"isError": false,
			"timestamp": at(60.0),
		}));
		let stop = lesson_stop(&second_plan, Some(&two_nodes), None).unwrap();
		assert_eq!((stop["kind"].as_str(), stop["next"].as_str()), (Some("topic"), Some("Regularization")), "Plan 2 does not treat Plan 1's reg as ended");
	}

	#[test]
	fn finished_topics_and_topic_done_stored_isolate_plan_two_and_preserve_mid_plan_rewrite() {
		use crate::messages::lesson_markers::PLAN_ENDED;

		let one_node = json!({ "nodes": [{ "id": "a", "title": "Sets" }], "edges": [] });
		let two_nodes = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }], "edges": [] });
		let three_nodes = json!({ "nodes": [{ "id": "a", "title": "Sets" }, { "id": "b", "title": "Maps" }, { "id": "c", "title": "Groups" }], "edges": [] });
		let plan_init = |id: &str, tree: &Json, minutes: f64| {
			vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "plan_init", "arguments": {} }], "timestamp": at(minutes) }),
				json!({ "role": "toolResult", "toolCallId": id, "toolName": "plan_init", "details": { "ok": true, "tree": tree.clone() }, "isError": false, "timestamp": at(minutes) }),
			]
		};
		let right_quiz = |id: &str, node: &str, minutes: f64| {
			vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": { "type": "check", "nodeId": node } }], "timestamp": at(minutes) }),
				json!({ "role": "toolResult", "toolCallId": id, "toolName": "quiz", "details": { "kind": "quiz", "correct": true }, "isError": false, "timestamp": at(minutes) }),
			]
		};
		let store_done = |id: &str, node: &str, minutes: f64| {
			vec![
				json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": id, "name": "topic_done", "arguments": { "nodeId": node } }], "timestamp": at(minutes) }),
				json!({ "role": "toolResult", "toolCallId": id, "toolName": "topic_done", "details": { "part": "topic_done", "v": 1, "stop": { "kind": "topic", "nodeId": node, "activeMinutes": 5, "at": iso(minutes) } }, "isError": false, "timestamp": at(minutes) }),
			]
		};

		// Plan 2 after StopKind::End (without plan-ended) reusing slug "a" allows topic_done("a").
		let after_end_stop = [plan_init("p1", &one_node, 1.0), right_quiz("q1", "a", 2.0), store_done("t1", "a", 3.0), plan_init("p2", &two_nodes, 4.0), right_quiz("q2", "a", 5.0)].concat();
		assert_eq!(finished_topics(&after_end_stop), vec![("a".to_owned(), true)]);
		assert!(!topic_done_stored(&after_end_stop, "a"), "Plan 2 does not treat Plan 1's topic_done(a) as stored");

		// Plan 2 after plan-ended reusing slug "a" also allows topic_done("a").
		let after_plan_ended = [plan_init("p1", &two_nodes, 1.0), right_quiz("q1", "a", 2.0), store_done("t1", "a", 3.0), vec![marker(PLAN_ENDED, 4.0)], plan_init("p2", &two_nodes, 5.0), right_quiz("q2", "a", 6.0)].concat();
		assert_eq!(finished_topics(&after_plan_ended), vec![("a".to_owned(), true)]);
		assert!(!topic_done_stored(&after_plan_ended, "a"));

		// Mid-plan rewrite keeps Plan 1's finished and stored topic_done("a").
		let kept = json!({ "role": "custom", "customType": "keep-going", "content": "", "details": { "stopOf": "t1", "at": iso(4.0) }, "timestamp": at(4.0) });
		let mid_rewrite = [plan_init("p1", &two_nodes, 1.0), right_quiz("q1", "a", 2.0), store_done("t1", "a", 3.0), vec![kept], plan_init("p2", &three_nodes, 5.0)].concat();
		assert_eq!(finished_topics(&mid_rewrite), vec![("a".to_owned(), true)]);
		assert!(topic_done_stored(&mid_rewrite, "a"), "mid-plan rewrite preserves already-stored topic_done(a)");
	}
}
