//! The graded answers of a lesson and the facts each one counts for (progress.ts: answers,
//! tallies). An answer is `{ chatId, messageId, contextMessageIds, toolCallId, tool, ... }`.

use std::collections::HashMap;

use gs_json::{Json, Obj};

use crate::contracts::chat::GRADE_ANSWER_TOOL;
use crate::messages::native_messages::is_learner_pick;
use crate::messages::role::{Role, is_custom};
use super::progress::{answer_outcome, is_answer_data};
use crate::messages::pending::{is_graded_tool, is_open_graded_tool, is_question_tool};
use crate::session::practice_outcomes::{Outcome, practice_outcomes};
use crate::session::question_core::{confidence_level, is_prediction};

/// How much a problem solved with hints counts toward a rate: one alone reads shaky, not strong.
pub(crate) const HINTED_WEIGHT: f64 = 0.6;

/// What a graded tool call asked, kept until its result arrives.
struct Call<'a> {
	message_id: &'a Json,
	context: Vec<&'a str>,
	tool: &'a str,
	args: &'a Json,
}

/// `a ?? b` over JSON values.
fn or_json(a: &Json, b: impl Into<Json>) -> Json {
	if a.is_null() { b.into() } else { a.clone() }
}

/// An answered free-recall (`explain`/`recall`) or `write_code` question waiting for `grade_answer`.
struct OpenAnswered<'a> {
	call: Call<'a>,
	details: &'a Json,
}

/// Every graded quiz/probe/explain/code answer and question from earlier in one lesson (predictions
/// aside), in transcript order, then its practice problems' outcomes. With them, each answer that
/// still waits for its grade, as its call id and the time it was given, sorted.
pub fn collect_answers(chat_id: &str, messages: &[Json]) -> (Vec<Json>, Vec<(String, String)>) {
	let mut calls: HashMap<&str, Call> = HashMap::new();
	let mut open_calls: HashMap<&str, Call> = HashMap::new();
	let mut open_answered: HashMap<&str, OpenAnswered> = HashMap::new();
	let mut out = Vec::new();
	// Assistant messages of the current turn, newest last (reset at a user message, the learner's
	// own move such as a pick from Ideas, or a question's answer, where a new turn starts).
	let mut turn: Vec<&str> = Vec::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::User) => turn.clear(),
			Some(Role::Assistant) => {
				for block in m["content"].items().iter() {
					let (Some(id), Some(name)) = (block["id"].as_str().filter(|s| !s.is_empty()), block["name"].as_str().filter(|s| !s.is_empty())) else { continue };
					if block["type"].as_str() != Some("toolCall") {
						continue;
					}
					if is_graded_tool(name) {
						calls.insert(id, Call { message_id: &m["id"], context: turn.iter().rev().copied().collect(), tool: name, args: &block["arguments"] });
					} else if is_open_graded_tool(name) {
						open_calls.insert(id, Call { message_id: &m["id"], context: turn.iter().rev().copied().collect(), tool: name, args: &block["arguments"] });
					}
				}
				turn.push(m["id"].str_or_empty());
			}
			Some(Role::Custom) if is_custom(m, "review") => out.extend(review_answer(&m["details"])),
			Some(Role::Custom) if is_learner_pick(m) => turn.clear(),
			Some(Role::ToolResult) => {
				// Any question's answer is the learner speaking: a new turn starts.
				if is_question_tool(m["toolName"].str_or_empty()) {
					turn.clear();
				}
				if m["toolName"].as_str() == Some(GRADE_ANSWER_TOOL) && !m["isError"].truthy() {
					if let Some(target_id) = m["details"]["targetCallId"].as_str()
						&& let Some(answered) = open_answered.remove(target_id)
						&& let Some(grade) = open_graded_answer(chat_id, target_id, &answered, &m["details"])
					{
						out.push(grade);
					}
					continue;
				}
				let Some(call_id) = m["toolCallId"].as_str().filter(|s| !s.is_empty()) else { continue };
				if let Some(call) = calls.get(call_id) {
					turn.clear();
					if is_answer_data(&m["details"])
						&& let Some(answer) = graded_answer(chat_id, call_id, call, &m["details"])
					{
						out.push(answer);
					}
				} else if let Some(call) = open_calls.remove(call_id) {
					turn.clear();
					let ad = &m["details"];
					if ad["dismissed"].truthy() || is_prediction(call.args, ad) {
						continue;
					}
					if ad["dontKnow"].truthy() {
						out.push(Json::Obj(build_open_answer(chat_id, call_id, &call, ad, "dontKnow")));
					} else if is_answer_data(ad) {
						open_answered.insert(call_id, OpenAnswered { call, details: ad });
					}
				}
			}
			_ => {}
		}
	}
	for p in practice_outcomes(messages) {
		let Some(outcome) = p["outcome"].as_str().and_then(Outcome::parse).and_then(Outcome::as_answer_outcome) else { continue };
		let mut a = Obj::new();
		a.insert("chatId", chat_id);
		a.insert("messageId", p["messageId"].clone());
		a.insert("contextMessageIds", Json::Arr(vec![]));
		a.insert("toolCallId", p["problemCallId"].clone());
		a.insert("tool", "problem");
		if p["targets"].as_arr().is_some_and(|t| !t.is_empty()) {
			a.insert("factIds", p["targets"].clone());
		}
		a.insert_present("nodeId", p.get("nodeId"));
		a.insert("question", p["statement"].clone());
		a.insert("outcome", outcome);
		a.insert("answeredAt", p["at"].clone());
		out.push(Json::Obj(a));
	}
	let mut waiting: Vec<(String, String)> = open_answered.into_iter().map(|(id, open)| (id.to_owned(), open.details["answeredAt"].str_or_empty().to_owned())).collect();
	waiting.sort();
	(out, waiting)
}

/// A question from earlier as an answer: it names the quiz it was copied from (`of`), so it counts
/// for the facts made at that quiz's message, and the quiz's topic.
fn review_answer(details: &Json) -> Option<Json> {
	let answer = &details["answer"];
	let outcome = answer_outcome(answer)?;
	let of = &details["of"];
	let mut a = Obj::new();
	a.insert("chatId", or_json(&of["chatId"], ""));
	a.insert("messageId", of["messageId"].clone());
	a.insert("contextMessageIds", Json::Arr(vec![]));
	a.insert("toolCallId", or_json(&of["toolCallId"], ""));
	a.insert("tool", "review");
	if let Some(node_id) = details["nodeId"].as_str().filter(|s| !s.is_empty()) {
		a.insert("nodeId", node_id);
	}
	a.insert("question", details["quiz"]["question"].str_or_empty());
	a.insert("outcome", outcome);
	if let Some(c) = answer["confidence"].as_f64().filter(|_| outcome != "dontKnow") {
		a.insert("confidence", c);
		a.insert("level", u32::from(confidence_level(c)));
	}
	a.insert("answeredAt", or_json(&answer["answeredAt"], ""));
	Some(Json::Obj(a))
}

/// Builds the recorded answer entry for a teacher-graded `explain`/`recall`/`write_code` item.
/// One graded partly right weighs as much as a problem solved with hints, and `partial` tells
/// them apart.
fn open_graded_answer(chat_id: &str, call_id: &str, answered: &OpenAnswered, grade: &Json) -> Option<Json> {
	let outcome = match grade["outcome"].as_str()? {
		"right" => "right",
		"partial" => "hinted",
		"wrong" => "wrong",
		_ => return None,
	};
	let mut answer = build_open_answer(chat_id, call_id, &answered.call, answered.details, outcome);
	if outcome == "hinted" {
		answer.insert("partial", true);
	}
	Some(Json::Obj(answer))
}

fn build_open_answer(chat_id: &str, call_id: &str, call: &Call, ad: &Json, outcome: &'static str) -> Obj {
	let node_id = call.args["nodeId"].as_str().filter(|s| !s.is_empty());
	let confidence = ad["confidence"].as_f64().filter(|_| outcome != "dontKnow");
	let mut a = Obj::new();
	a.insert("chatId", chat_id);
	a.insert("messageId", call.message_id.clone());
	a.insert("contextMessageIds", call.context.iter().copied().collect::<Json>());
	a.insert("toolCallId", call_id);
	a.insert("tool", or_json(&ad["tool"], call.tool));
	if let Some(node_id) = node_id {
		a.insert("nodeId", node_id);
	}
	a.insert("question", or_json(&ad["questionText"], call.args["question"].str_or_empty()));
	a.insert("outcome", outcome);
	if let Some(c) = confidence {
		a.insert("confidence", c);
		a.insert("level", u32::from(confidence_level(c)));
	}
	a.insert("answeredAt", or_json(&ad["answeredAt"], ""));
	a
}

/// The answer a result `details` makes for its call, or None when it is not graded.
fn graded_answer(chat_id: &str, call_id: &str, call: &Call, ad: &Json) -> Option<Json> {
	let outcome = answer_outcome(ad)?;
	// A prediction is a guess at what hasn't been taught yet: no evidence either way.
	if is_prediction(call.args, ad) {
		return None;
	}
	let node_id = call.args["nodeId"].as_str().filter(|s| !s.is_empty());
	let confidence = ad["confidence"].as_f64().filter(|_| outcome != "dontKnow");
	let mut a = Obj::new();
	a.insert("chatId", chat_id);
	a.insert("messageId", call.message_id.clone());
	a.insert("contextMessageIds", call.context.iter().copied().collect::<Json>());
	a.insert("toolCallId", call_id);
	a.insert("tool", or_json(&ad["tool"], call.tool));
	if let Some(node_id) = node_id {
		a.insert("nodeId", node_id);
	}
	a.insert("question", or_json(&ad["questionText"], call.args["question"].str_or_empty()));
	a.insert("outcome", outcome);
	if let Some(c) = confidence {
		a.insert("confidence", c);
		a.insert("level", u32::from(confidence_level(c)));
	}
	a.insert("answeredAt", or_json(&ad["answeredAt"], ""));
	Some(Json::Obj(a))
}

fn point_key(chat_id: &str, message_id: &str) -> String {
	format!("{chat_id}\u{0}{message_id}")
}

/// (chatId, messageId) to the facts with a provenance point there.
pub fn facts_by_message(facts: &[Json]) -> HashMap<String, Vec<String>> {
	let mut index: HashMap<String, Vec<String>> = HashMap::new();
	for fact in facts {
		let Some(id) = fact["id"].as_str() else { continue };
		for p in fact["provenance"].items() {
			let Some(message_id) = p["messageId"].as_str().filter(|s| !s.is_empty()) else { continue };
			let list = index.entry(point_key(p["chatId"].str_or_empty(), message_id)).or_default();
			if !list.iter().any(|f| f == id) {
				list.push(id.to_owned());
			}
		}
	}
	index
}

/// The facts an answer counts for: the ones it names itself; else those made from (or tested at)
/// the message that asked it; when that message has none, the nearest earlier teacher message
/// of the same turn that does.
pub fn facts_for_answer(answer: &Json, index: &HashMap<String, Vec<String>>) -> Vec<String> {
	let named = answer["factIds"].items();
	if !named.is_empty() {
		return named.iter().filter_map(|f| f.as_str().map(str::to_owned)).collect();
	}
	let chat_id = answer["chatId"].str_or_empty();
	let asked = answer["messageId"].as_str().into_iter();
	let context = answer["contextMessageIds"].items().iter().filter_map(Json::as_str);
	for message_id in asked.chain(context) {
		if let Some(hit) = index.get(&point_key(chat_id, message_id)).filter(|h| !h.is_empty()) {
			return hit.clone();
		}
	}
	vec![]
}

/// A compact reference to one answer (what the UI's answer blocks need).
pub(crate) fn answer_ref(a: &Json) -> Json {
	let mut r = Obj::new();
	r.insert("chatId", a["chatId"].clone());
	r.insert("toolCallId", a["toolCallId"].clone());
	r.insert("outcome", a["outcome"].clone());
	r.insert_present("partial", a.get("partial"));
	if a["level"].truthy() {
		r.insert("level", a["level"].clone());
	}
	r.insert("answeredAt", a["answeredAt"].clone());
	Json::Obj(r)
}

/// The counts over graded answers and their right rate ("I don't know" counts as not right, a
/// problem solved with hints or an answer graded partly right as HINTED_WEIGHT of a right one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tally {
	pub answered: usize,
	pub right: usize,
	pub hinted: usize,
	/// Those of `hinted` that are answers graded partly right.
	pub partial: usize,
	pub wrong: usize,
	pub dont_know: usize,
	pub rate: Option<f64>,
}

impl Tally {
	pub fn of<'a>(answers: impl IntoIterator<Item = &'a Json>) -> Tally {
		let (mut right, mut hinted, mut partial, mut wrong, mut dont_know) = (0, 0, 0, 0, 0);
		for a in answers {
			match a["outcome"].as_str() {
				Some("right") => right += 1,
				Some("hinted") => {
					hinted += 1;
					partial += usize::from(a["partial"].truthy());
				}
				Some("wrong") => wrong += 1,
				_ => dont_know += 1,
			}
		}
		let answered = right + hinted + wrong + dont_know;
		let rate = (answered > 0).then(|| (right as f64 + HINTED_WEIGHT * hinted as f64) / answered as f64);
		Tally { answered, right, hinted, partial, wrong, dont_know, rate }
	}

	/// The tally keys, in the order the payload shows them; `hinted` and `partial` only when there
	/// are some.
	pub fn insert_into(&self, o: &mut Obj) {
		o.insert("answered", self.answered);
		o.insert("right", self.right);
		if self.hinted > 0 {
			o.insert("hinted", self.hinted);
		}
		if self.partial > 0 {
			o.insert("partial", self.partial);
		}
		o.insert("wrong", self.wrong);
		o.insert("dontKnow", self.dont_know);
		o.insert("rate", self.rate);
	}

	pub fn to_json(&self) -> Json {
		let mut o = Obj::new();
		self.insert_into(&mut o);
		Json::Obj(o)
	}
}

/// Overconfident: at least 2 answers given at level 4-5, right less often than those answers
/// claimed (each answer claims level x 20 %).
pub(crate) fn is_overconfident(answers: &[&Json]) -> bool {
	let sure: Vec<(&Json, i64)> = answers.iter().filter(|a| a["outcome"].as_str() != Some("dontKnow")).filter_map(|a| a["level"].as_i64().filter(|&l| l >= 4).map(|l| (*a, l))).collect();
	if sure.len() < 2 {
		return false;
	}
	let right = sure.iter().filter(|(a, _)| a["outcome"].as_str() == Some("right")).count();
	let claimed = sure.iter().map(|(_, l)| (l * 20) as f64).sum::<f64>() / sure.len() as f64 / 100.0;
	(right as f64 / sure.len() as f64) < claimed
}

#[cfg(test)]
mod tests {
	use gs_json::{json, stringify};

	use super::*;

	#[test]
	fn overconfident_needs_two_sure_answers_below_their_claim() {
		let a = |o: &str, l: i64| json!({ "outcome": o, "level": l });
		let (r5, w5, w4, r2, dk) = (a("right", 5), a("wrong", 5), a("wrong", 4), a("right", 2), a("dontKnow", 5));
		assert!(is_overconfident(&[&r5, &w5]));
		assert!(!is_overconfident(&[&r5, &r5]));
		assert!(!is_overconfident(&[&w5, &r2]));
		assert!(!is_overconfident(&[&w5, &dk]));
		assert!(is_overconfident(&[&w4, &w5, &r2]));
	}

	#[test]
	fn tally_counts_unknown_outcomes_as_dont_know() {
		let answers = [json!({ "outcome": "right" }), json!({ "outcome": "wrong" }), json!({ "outcome": "dontKnow" }), json!({ "outcome": "right" })];
		assert_eq!(stringify(&Tally::of(&answers).to_json()), r#"{"answered":4,"right":2,"wrong":1,"dontKnow":1,"rate":0.5}"#);
		assert_eq!(stringify(&Tally::of(&Vec::new()).to_json()), r#"{"answered":0,"right":0,"wrong":0,"dontKnow":0,"rate":null}"#);
	}

	#[test]
	fn a_problem_solved_with_hints_counts_as_part_of_a_right_one() {
		use super::super::progress::topic_status;
		let a = |o: &str| json!({ "outcome": o });
		let status = |answers: &[Json]| topic_status(Tally::of(answers).rate).as_str();
		assert_eq!(stringify(&Tally::of(&[a("hinted")]).to_json()), r#"{"answered":1,"right":0,"hinted":1,"wrong":0,"dontKnow":0,"rate":0.6}"#);
		assert_eq!(status(&[a("hinted")]), "shaky", "alone");
		assert_eq!(status(&[a("hinted"), a("hinted")]), "shaky");
		assert_eq!(status(&[a("hinted"), a("right")]), "shaky", "with a clean right one: not worse than shaky");
		assert_eq!(status(&[a("hinted"), a("right"), a("right")]), "strong");
		assert_eq!(status(&[a("hinted"), a("wrong")]), "weak");
	}

	#[test]
	fn a_pick_from_ideas_starts_the_next_questions_context_fresh() {
		let reply = json!({ "role": "assistant", "id": "m_before", "content": [{ "type": "text", "text": "Bayes' rule says..." }] });
		let pick = json!({ "role": "custom", "customType": "idea", "id": "m_pick", "content": "[IDEA] ...", "display": true });
		let [asked, answered] = quiz_turn("q1", json!({ "question": "P(D|+)?", "options": [{ "label": "9%" }], "correctAnswer": "9%" }), json!({ "kind": "quiz", "correct": true, "answeredAt": "t" }));
		let (answers, _) = collect_answers("c1", &[reply, pick, asked, answered]);
		assert_eq!(answers[0]["contextMessageIds"], json!([]), "the reply before the pick is not the quiz's context");
	}

	fn quiz_turn(id: &str, args: Json, details: Json) -> [Json; 2] {
		[
			json!({ "role": "assistant", "id": format!("m_{id}"), "content": [{ "type": "toolCall", "id": id, "name": "quiz", "arguments": args }] }),
			json!({ "role": "toolResult", "toolCallId": id, "toolName": "quiz", "details": details }),
		]
	}

	#[test]
	fn predictions_are_not_answers_and_types_are_not_kept() {
		let graded = |extra: Json| {
			let mut d = json!({ "kind": "quiz", "correct": false, "answeredAt": "t" });
			for (k, v) in extra.as_obj().unwrap().iter() {
				d.as_obj_mut().unwrap().insert(k.clone(), v.clone());
			}
			d
		};
		let messages: Vec<Json> = [
			quiz_turn("q1", json!({ "type": "predict", "nodeId": "n1" }), graded(json!({}))),
			quiz_turn("q2", json!({ "type": "check" }), graded(json!({ "questionType": "\"predict\"" }))),
			quiz_turn("q3", json!({ "type": "predict" }), graded(json!({ "questionType": "check" }))),
			quiz_turn("q4", json!({ "type": "check", "nodeId": "n4" }), graded(json!({}))),
		]
		.concat();
		let (got, _) = collect_answers("c", &messages);
		let ids: Vec<&str> = got.iter().map(|a| a["toolCallId"].as_str().unwrap()).collect();
		assert_eq!(ids, ["q3", "q4"]);
		assert_eq!(stringify(&got[1]), r#"{"chatId":"c","messageId":"m_q4","contextMessageIds":[],"toolCallId":"q4","tool":"quiz","nodeId":"n4","question":"","outcome":"wrong","answeredAt":"t"}"#);
	}

	#[test]
	fn a_question_from_earlier_counts_for_the_quiz_it_came_from() {
		let review = |answer: Json| {
			let of = json!({ "chatId": "src", "messageId": "m_src", "toolCallId": "t1" });
			json!({ "role": "custom", "customType": "review", "content": "", "details": { "of": of, "nodeId": "bayes", "topic": "Bayes' rule", "quiz": { "question": "How likely?" }, "answer": answer } })
		};
		let messages = [
			review(json!({ "kind": "quiz", "correct": false, "confidence": 60, "answers": [{ "index": 1, "label": "About 60%" }], "answeredAt": "2026-11-11T21:01:00.000Z" })),
			review(json!({ "kind": "quiz", "dontKnow": true, "confidence": 20, "answers": [], "answeredAt": "2026-11-11T21:02:00.000Z" })),
			review(json!({ "kind": "quiz", "dismissed": true })),
		];
		let (got, _) = collect_answers("here", &messages);
		assert_eq!(got.len(), 2, "a dismissal is no answer");
		assert_eq!(stringify(&got[0]), r#"{"chatId":"src","messageId":"m_src","contextMessageIds":[],"toolCallId":"t1","tool":"review","nodeId":"bayes","question":"How likely?","outcome":"wrong","confidence":60,"level":3,"answeredAt":"2026-11-11T21:01:00.000Z"}"#);
		assert_eq!((got[1]["outcome"].as_str(), got[1].get("level")), (Some("dontKnow"), None));
		let facts = [json!({ "id": "f1", "provenance": [{ "chatId": "src", "messageId": "m_src" }] })];
		assert_eq!(facts_for_answer(&got[0], &facts_by_message(&facts)), ["f1"], "its facts resolve at the source quiz");
	}

	#[test]
	fn a_study_problem_answer_carries_its_plan_node() {
		let messages = [
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": { "statement": "S", "nodeId": "tpc_1", "target": ["f1"] } }, { "type": "toolCall", "id": "c1", "name": "conclude", "arguments": { "outcome": "solved" } }] }),
			json!({ "role": "toolResult", "toolCallId": "p1", "timestamp": 0 }),
			json!({ "role": "toolResult", "toolCallId": "c1", "timestamp": 0 }),
		];
		let (got, _) = collect_answers("c", &messages);
		assert_eq!(stringify(&got[0]), r#"{"chatId":"c","messageId":"m1","contextMessageIds":[],"toolCallId":"p1","tool":"problem","factIds":["f1"],"nodeId":"tpc_1","question":"S","outcome":"right","answeredAt":"1970-01-01T00:00:00.000Z"}"#);
		let hinted = [messages[0].clone(), messages[1].clone(), json!({ "role": "assistant", "id": "m2", "content": [{ "type": "toolCall", "id": "c2", "name": "conclude", "arguments": { "outcome": "solvedWithHints" } }] }), json!({ "role": "toolResult", "toolCallId": "c2", "timestamp": 0 })];
		assert_eq!(collect_answers("c", &hinted).0[0]["outcome"], json!("hinted"));
	}

	#[test]
	fn answers_find_their_facts_by_message() {
		let facts = [json!({ "id": "f1", "provenance": [{ "chatId": "c", "messageId": "m2" }, { "chatId": "c", "messageId": "m2" }] }), json!({ "id": "f2", "provenance": [{ "chatId": "c", "messageId": "m2" }, { "chatId": "c" }] })];
		let index = facts_by_message(&facts);
		assert_eq!(index["c\u{0}m2"], ["f1", "f2"]);
		let answer = json!({ "chatId": "c", "messageId": "m3", "contextMessageIds": ["m1", "m2"] });
		assert_eq!(facts_for_answer(&answer, &index), ["f1", "f2"]);
		assert_eq!(facts_for_answer(&json!({ "chatId": "c", "messageId": "m3", "contextMessageIds": [], "factIds": ["x"] }), &index), ["x"]);
		assert!(facts_for_answer(&json!({ "chatId": "other", "messageId": "m2", "contextMessageIds": [] }), &index).is_empty());
	}

	#[test]
	fn graded_explain_and_write_code_answers_count_with_confidence_and_partial_weight() {
		let messages = [
			json!({ "role": "assistant", "id": "m1", "content": [{ "type": "toolCall", "id": "e1", "name": "explain", "arguments": { "question": "Why does hash lookup stay O(1)?", "nodeId": "tpc_hash" } }] }),
			json!({ "role": "toolResult", "toolCallId": "e1", "toolName": "explain", "details": { "kind": "explain", "answer": "Buckets are indexed directly", "confidence": 80, "answeredAt": "2026-11-10T10:00:00.000Z" } }),
			json!({ "role": "assistant", "id": "m2", "content": [{ "type": "toolCall", "id": "g1", "name": "grade_answer", "arguments": { "toolCallId": "e1", "outcome": "partial", "note": "Missed load factor." } }] }),
			json!({ "role": "toolResult", "toolCallId": "g1", "toolName": "grade_answer", "details": { "part": "grade_answer", "targetCallId": "e1", "outcome": "partial", "note": "Missed load factor." } }),
			json!({ "role": "assistant", "id": "m3", "content": [{ "type": "toolCall", "id": "w1", "name": "write_code", "arguments": { "question": "Write binary search", "nodeId": "tpc_bin" } }] }),
			json!({ "role": "toolResult", "toolCallId": "w1", "toolName": "write_code", "details": { "kind": "code", "answer": "def bs...", "confidence": 100, "answeredAt": "2026-11-10T10:05:00.000Z" } }),
			json!({ "role": "assistant", "id": "m4", "content": [{ "type": "toolCall", "id": "g2", "name": "grade_answer", "arguments": { "toolCallId": "w1", "outcome": "wrong", "note": "Off-by-one." } }] }),
			json!({ "role": "toolResult", "toolCallId": "g2", "toolName": "grade_answer", "details": { "part": "grade_answer", "targetCallId": "w1", "outcome": "wrong", "note": "Off-by-one." } }),
			json!({ "role": "assistant", "id": "m5", "content": [{ "type": "toolCall", "id": "e2", "name": "explain", "arguments": { "question": "Define amortized cost", "nodeId": "tpc_hash" } }] }),
			json!({ "role": "toolResult", "toolCallId": "e2", "toolName": "explain", "details": { "kind": "explain", "dontKnow": true, "confidence": 20, "answeredAt": "2026-11-10T10:10:00.000Z" } }),
		];
		let (_, waiting) = collect_answers("c1", &messages[..6]);
		assert_eq!(waiting, [("w1".to_owned(), "2026-11-10T10:05:00.000Z".to_owned())], "the code was answered and has no grade yet");
		let (got, waiting) = collect_answers("c1", &messages);
		assert!(waiting.is_empty(), "every answer is graded, and one not known needs no grade");
		assert_eq!(got.len(), 3);
		assert_eq!((got[0]["toolCallId"].as_str(), got[0]["outcome"].as_str(), got[0]["level"].as_i64()), (Some("e1"), Some("hinted"), Some(4)));
		assert_eq!((got[1]["toolCallId"].as_str(), got[1]["outcome"].as_str(), got[1]["level"].as_i64()), (Some("w1"), Some("wrong"), Some(5)));
		assert_eq!((got[2]["toolCallId"].as_str(), got[2]["outcome"].as_str(), got[2].get("level")), (Some("e2"), Some("dontKnow"), None));
		assert_eq!((answer_ref(&got[0]).get("partial"), answer_ref(&got[1]).get("partial")), (Some(&json!(true)), None));
		assert_eq!(stringify(&Tally::of(&got[..1]).to_json()), r#"{"answered":1,"right":0,"hinted":1,"partial":1,"wrong":0,"dontKnow":0,"rate":0.6}"#);
	}
}
