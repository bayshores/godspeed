//! The parts a Study topic opens with, read from the record (the cases of
//! tests/golden/topic_parts.json). A reply is one assistant message; its topic is the
//! nodeId its calls name (refused calls aside), else the latest earlier reply's or shown opener's,
//! else the plan's first topic, where the lesson starts. A topic opens at its first reply that is
//! not reads alone. Its page is the first quoted source mark in the shown opener's lead, else in
//! the reply that opens it; later replies never give one. `visits` (Rust only) is what the spacing
//! between a topic's kept sentences reads.

use std::collections::HashSet;

use gs_json::{Json, json};

use crate::messages::citations::{CiteMark, replace_cite_marks};
use crate::messages::lesson_markers::KEEP_CHECK;
use crate::messages::pending::is_question_tool;
use crate::messages::role::{Role, is_custom};
use crate::messages::tool_calls;

use super::progress::answer_outcome;
use super::topic_end::shown_openers;

/// Every topic the lesson reached, in the order it reached them: `{ nodeId, page }`, where `page`
/// is null or `{ messageId, leadOf, fileId, range, name, quote }` (the reply's message id, or the
/// call id of the topic_done whose opener lead holds the mark). `first_topic` is the plan's first
/// topic; with none, a reply has no topic until a call names one.
pub fn topic_parts(messages: &[Json], first_topic: Option<&str>) -> Vec<Json> {
	walk(messages, first_topic, None).0
}

/// The plan's first topic, where a Study lesson starts.
pub fn first_topic(tree: Option<&Json>) -> Option<&str> {
	tree?["nodes"].as_arr()?.first()?["id"].as_str()
}

/// One reply the learner sees (or a shown opener's lead), in record order: where it sits in the
/// record, its topic and whether it carries a kept sentence he saw. Replies of reads alone are not
/// seen.
pub(crate) struct Visit {
	pub(crate) at: usize,
	pub(crate) node_id: String,
	pub(crate) keep: bool,
}

/// The topic a reply not yet stored is on, when it is seen: the topic its calls name, else the
/// record's.
pub fn reply_topic(messages: &[Json], first_topic: Option<&str>, reply: &Json) -> Option<String> {
	walk(messages, first_topic, Some(reply)).1.pop().filter(|v| v.at == messages.len()).map(|v| v.node_id)
}

/// The visits of a lesson, in record order.
pub(crate) fn visits(messages: &[Json], first_topic: Option<&str>) -> Vec<Visit> {
	walk(messages, first_topic, None).1
}

/// The quiz calls whose kept sentence he saw: its keep-check stored it and he answered it right.
pub(crate) fn kept_calls(messages: &[Json]) -> HashSet<&str> {
	let shown: HashSet<&str> = messages
		.iter()
		.filter(|m| is_custom(m, KEEP_CHECK) && m["details"]["keep"].as_str() == Some("shown"))
		.filter_map(|m| m["details"]["quizCallId"].as_str())
		.collect();
	messages
		.iter()
		.filter(|m| Role::ToolResult.is(m) && answer_outcome(&m["details"]) == Some("right"))
		.filter_map(|m| m["toolCallId"].as_str())
		.filter(|id| shown.contains(id))
		.collect()
}

/// The record, then `reply` when given (a reply not yet stored, which holds no opener or result).
fn walk(messages: &[Json], first_topic: Option<&str>, reply: Option<&Json>) -> (Vec<Json>, Vec<Visit>) {
	let openers = shown_openers(messages);
	let kept = kept_calls(messages);
	let refused: HashSet<&str> = messages.iter().filter(|m| Role::ToolResult.is(m) && m["isError"] == Json::Bool(true)).filter_map(|m| m["toolCallId"].as_str()).collect();
	let mut out: Vec<Json> = Vec::new();
	let mut visits = Vec::new();
	let reached = |out: &[Json], node_id: &str| out.iter().position(|t| t["nodeId"].as_str() == Some(node_id));
	let mut opened: HashSet<String> = HashSet::new();
	let mut current: Option<String> = first_topic.map(str::to_owned);
	for (index, m) in messages.iter().chain(reply).enumerate() {
		let opener = (Role::ToolResult.is(m)).then(|| m["toolCallId"].as_str().and_then(|id| openers.get(id))).flatten();
		if let Some(opener) = opener
			&& let Some(node_id) = opener["quiz"]["nodeId"].as_str()
			&& reached(&out, node_id).is_none()
		{
			let lead_of = opener["topicDoneCallId"].clone();
			let page = first_quoted(opener["lead"].str_or_empty(), Json::Null, lead_of);
			visits.push(Visit { at: index, node_id: node_id.to_owned(), keep: false });
			out.push(json!({ "nodeId": node_id, "page": page }));
			current = Some(node_id.to_owned());
			continue;
		}
		if !Role::Assistant.is(m) {
			continue;
		}
		let named = call_topic(m, &refused);
		let seen = is_seen(m, &refused);
		current = named.clone().or(current);
		// A reply of reads alone opens no topic, so the reply after it still gives the page.
		let Some(node_id) = current.clone().filter(|_| seen || named.is_some()) else { continue };
		let at = reached(&out, &node_id).unwrap_or_else(|| {
			out.push(json!({ "nodeId": node_id, "page": null }));
			out.len() - 1
		});
		if opened.insert(node_id.clone()) {
			let page = m["content"].items()
				.iter()
				.filter(|b| b["type"].as_str() == Some("text"))
				.map(|b| first_quoted(b["text"].str_or_empty(), m["id"].clone(), Json::Null))
				.find(|page| !page.is_null());
			if let Some(page) = page.filter(|_| out[at]["page"].is_null())
				&& let Some(parts) = out[at].as_obj_mut()
			{
				parts.insert("page", page);
			}
		}
		if seen {
			let keep = tool_calls(m).any(|c| c["id"].as_str().is_some_and(|id| kept.contains(id)));
			visits.push(Visit { at: index, node_id, keep });
		}
	}
	(out, visits)
}

/// A reply the learner sees: words, or a question that was not refused.
fn is_seen(m: &Json, refused: &HashSet<&str>) -> bool {
	m["content"].items().iter().any(|b| b["type"].as_str() == Some("text") && b["text"].as_str().is_some_and(|t| !t.trim().is_empty()))
		|| tool_calls(m).any(|c| c["name"].as_str().is_some_and(is_question_tool) && !c["id"].as_str().is_some_and(|id| refused.contains(id)))
}

/// The topic a reply's calls name: the first call with a nodeId that was not refused.
fn call_topic(m: &Json, refused: &HashSet<&str>) -> Option<String> {
	tool_calls(m).filter(|b| !b["id"].as_str().is_some_and(|id| refused.contains(id))).find_map(|b| b["arguments"]["nodeId"].as_str().map(str::to_owned))
}

fn first_quoted(text: &str, message_id: Json, lead_of: Json) -> Json {
	let mut page = Json::Null;
	replace_cite_marks(text, |mark| {
		if let (true, CiteMark::File { file_id, range, name, quote: Some(quote) }) = (page.is_null(), mark) {
			page = json!({ "messageId": message_id.clone(), "leadOf": lead_of.clone(), "fileId": file_id, "range": range, "name": name, "quote": quote });
		}
		String::new()
	});
	page
}

#[cfg(test)]
mod tests {
	use super::*;

	const MARK: &str = "[[f_1a2b3c4d5e6f/p. 14/Lecture 6.pdf|degree 12]]";
	/// The plan's first topic.
	const PLAN: Option<&str> = Some("reg");

	fn call(id: &str, name: &str, args: Json) -> Json {
		json!({ "type": "toolCall", "id": id, "name": name, "arguments": args })
	}

	fn reply(id: &str, text: &str, calls: Vec<Json>) -> Json {
		let mut content = if text.is_empty() { Vec::new() } else { vec![json!({ "type": "text", "text": text })] };
		content.extend(calls);
		json!({ "id": id, "role": "assistant", "content": content })
	}

	fn result(id: &str, name: &str, is_error: bool) -> Json {
		json!({ "role": "toolResult", "toolCallId": id, "toolName": name, "isError": is_error, "details": null })
	}

	fn quiz(right: &str) -> Json {
		let options = json!([{ "label": "At 2.", "value": "A" }, { "label": "At 4.", "value": "B" }]);
		json!({ "type": "predict", "nodeId": "reg", "question": "Where does the penalty put it?", "options": options, "explanation": "a/(1+lambda) at a = 8.", "correctAnswer": right })
	}

	/// Reply 1 opens the topic on its page, reply 2 is plain.
	fn lesson() -> Vec<Json> {
		vec![
			reply("r1", &format!("Here the curve misses.{MARK}"), vec![call("q1", "quiz", quiz("A"))]),
			json!({ "role": "toolResult", "toolCallId": "q1", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true } }),
			reply("r2", "So the curve calms.", vec![call("q2", "quiz", quiz("B"))]),
			json!({ "role": "toolResult", "toolCallId": "q2", "toolName": "quiz", "isError": false, "details": { "kind": "quiz", "correct": true } }),
		]
	}

	#[test]
	fn a_reply_is_on_the_topic_its_calls_name_else_the_records() {
		assert_eq!(reply_topic(&lesson(), PLAN, &reply("r3", "So.", Vec::new())).as_deref(), Some("reg"));
		let next = reply("r3", "Next.", vec![call("q3", "quiz", json!({ "nodeId": "cv" }))]);
		assert_eq!(reply_topic(&lesson(), PLAN, &next).as_deref(), Some("cv"));
		assert_eq!(reply_topic(&[], None, &reply("r1", "Hi.", Vec::new())), None, "no plan, no call");
	}

	/// The lesson starts on its plan's first topic, so a page quoted in a words-only opening reply is
	/// that topic's page at once, after a reply of reads alone.
	#[test]
	fn a_page_quoted_before_any_call_names_a_topic_is_the_plans_first_topics() {
		let reads = reply("r0", "", vec![call("s0", "search_space_files", json!({ "query": "curve" }))]);
		let opening = vec![reads, result("s0", "search_space_files", false), reply("r1", &format!("Here the curve misses.{MARK}"), Vec::new())];
		assert_eq!(topic_parts(&opening, PLAN)[0]["page"]["messageId"], json!("r1"));
		assert_eq!(topic_parts(&opening, None), Vec::<Json>::new(), "with no plan, no topic until a call names one");
	}
}
