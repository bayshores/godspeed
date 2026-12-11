//! A lesson turn's agent session events as the record's messages: one assistant message per model
//! step (its text and godspeed tool calls, its stop reason and usage), each call's `toolResult`,
//! and the markers steered in. It sends the same events the turn stream always sent, so the
//! lesson page and the settled record read as before. The agent's own tools are not part of it.

use std::collections::HashSet;

use gs_base::clock;
use gs_json::{Json, json};
use gs_runtime::{End, Usage};

use gs_core::messages::lead_in::end_lead_in;
use gs_core::messages::native_messages::{HOMEWORK_PART_TOOL, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use gs_core::messages::role::Role;
use super::events::AgentEvent;
use super::messages::tool_calls;

/// Every call id and result id in a message list (the chat record, duplicates included).
pub fn collect_tool_call_ids(messages: &[Json]) -> Vec<String> {
	let mut ids = Vec::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::Assistant) => ids.extend(m["content"].items().iter().filter(|b| b["type"] == Json::from("toolCall")).filter_map(|b| b["id"].as_str()).map(str::to_owned)),
			Some(Role::ToolResult) => ids.extend(m["toolCallId"].as_str().map(str::to_owned)),
			_ => {}
		}
	}
	ids
}

/// The assistant message being written, and the results of its calls so far.
struct Step {
	message: Json,
	/// Its `message_start` went out.
	shown: bool,
	/// A result came in: the message is whole, and new words or calls start the next step.
	closed: bool,
	/// Its `turn_end` went out, once every call in it had its result.
	ended: bool,
	results: Vec<Json>,
	/// The last text block still grows with deltas; its whole, checked text comes at its end.
	open_text: bool,
	/// Calls pre-announced for this step (`SessionEvent::Calls`), keyed by the provider's raw id
	/// and holding the block with its assigned unique id until `tool_call` claims it.
	announced: Vec<(String, Json)>,
}

pub(crate) struct TranscriptBuilder {
	/// The model record whose ids the assistant messages carry.
	model: Json,
	/// Every tool-call id already used in the chat record or assigned during this turn.
	seen: HashSet<String>,
	messages: Vec<Json>,
	step: Option<Step>,
	/// Model calls' usage not yet on a message.
	usage: Option<Usage>,
	/// Markers steered in, placed at the next step's start.
	steered: Vec<Json>,
}

/// pi's usage record: fresh input, cached reads, cache writes and output; godspeed's agents bill
/// a plan, so every cost is zero.
pub fn usage_json(usage: Usage) -> Json {
	let fresh = usage.input.saturating_sub(usage.cached).saturating_sub(usage.written);
	json!({
		"input": fresh,
		"output": usage.output,
		"cacheRead": usage.cached,
		"cacheWrite": usage.written,
		"totalTokens": usage.input + usage.output,
		"cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0 },
	})
}

impl TranscriptBuilder {
	pub fn new(model: Json, used_ids: impl IntoIterator<Item = String>) -> TranscriptBuilder {
		TranscriptBuilder { model, seen: used_ids.into_iter().collect(), messages: Vec::new(), step: None, usage: None, steered: Vec::new() }
	}

	/// Keeps `orig` if never used in the chat or turn, else the first unused `<orig>~2`, `~3`, …
	fn claim(&mut self, orig: &str) -> String {
		let mut candidate = orig.to_owned();
		let mut n = 2;
		while self.seen.contains(&candidate) {
			candidate = format!("{orig}~{n}");
			n += 1;
		}
		self.seen.insert(candidate.clone());
		candidate
	}

	/// The turn's messages so far.
	pub fn messages(&self) -> &[Json] {
		&self.messages
	}

	pub fn start(&self, emit: &mut dyn FnMut(AgentEvent)) {
		emit(AgentEvent::AgentStart);
		emit(AgentEvent::TurnStart);
	}

	fn new_message(&self) -> Json {
		json!({
			"role": Role::Assistant.as_str(),
			"content": [],
			"api": self.model["api"].clone(),
			"provider": self.model["provider"].clone(),
			"model": self.model["id"].clone(),
			"stopReason": "pending",
			"timestamp": clock::now_ms(),
		})
	}

	/// The step new words or calls go into: the open one, or a new one after a closed one.
	fn writing(&mut self, emit: &mut dyn FnMut(AgentEvent)) -> &mut Step {
		if self.step.as_ref().is_some_and(|step| step.closed) {
			self.end_step(emit);
			emit(AgentEvent::TurnStart);
		}
		let step = match self.step.take() {
			Some(step) => step,
			None => {
				self.flush_steered(emit);
				Step { message: self.new_message(), shown: false, closed: false, ended: false, results: Vec::new(), open_text: false, announced: Vec::new() }
			}
		};
		self.step.insert(step)
	}

	/// Sends the steered markers as messages of their own, in the order they came.
	fn flush_steered(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		for marker in std::mem::take(&mut self.steered) {
			emit(AgentEvent::MessageStart(marker.clone()));
			emit(AgentEvent::MessageEnd(marker.clone()));
			self.messages.push(marker);
		}
	}

	fn show(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		let Some(step) = self.step.as_mut() else { return };
		let message = step.message.clone();
		let event = if step.shown { AgentEvent::MessageUpdate(message) } else { AgentEvent::MessageStart(message) };
		step.shown = true;
		emit(event);
	}

	#[expect(clippy::expect_used, reason = "new_message makes content a list, and nothing replaces it")]
	fn blocks(step: &mut Step) -> &mut Vec<Json> {
		step.message.get_mut("content").and_then(Json::as_arr_mut).expect("content is a list")
	}

	/// A piece of the reply's words as they are written.
	pub fn delta(&mut self, text: &str, emit: &mut dyn FnMut(AgentEvent)) {
		let step = self.writing(emit);
		if !step.open_text {
			Self::blocks(step).push(json!({ "type": "text", "text": "" }));
			step.open_text = true;
		}
		if let Some(Json::Str(words)) = Self::blocks(step).last_mut().and_then(|block| block.get_mut("text")) {
			words.push_str(text);
		}
		self.show(emit);
	}

	/// One message's whole words, checked: they replace what streamed.
	pub fn text_done(&mut self, text: String, emit: &mut dyn FnMut(AgentEvent)) {
		let step = self.writing(emit);
		if step.open_text {
			if let Some(block) = Self::blocks(step).last_mut()
				&& let Some(obj) = block.as_obj_mut()
			{
				obj.insert("text", text);
			}
		} else {
			Self::blocks(step).push(json!({ "type": "text", "text": text }));
		}
		step.open_text = false;
		self.show(emit);
	}

	/// Appends one `toolCall` block with a fresh unique id to the current step. A problem or part it
	/// opens stands before the lesson text in reading order, so the step's text right before that
	/// call, past any `conclude` of the problem before it, ends in a period, not a colon (`end_lead_in`).
	fn add_tool_call(&mut self, id: &str, name: &str, args: &Json, record_announced: bool, emit: &mut dyn FnMut(AgentEvent)) -> Json {
		let unique_id = self.claim(id);
		let block = json!({ "type": "toolCall", "id": unique_id, "name": name, "arguments": args.clone() });
		let step = self.writing(emit);
		step.open_text = false;
		let blocks = Self::blocks(step);
		if [PRACTICE_PROBLEM_TOOL, HOMEWORK_PART_TOOL].contains(&name)
			&& let Some(line) = blocks.iter_mut().rev().find(|b| b["name"].as_str() != Some(PRACTICE_CONCLUDE_TOOL)).filter(|b| b["type"].as_str() == Some("text"))
			&& let Some(ended) = end_lead_in(line["text"].str_or_empty())
			&& let Some(obj) = line.as_obj_mut()
		{
			obj.insert("text", ended);
		}
		blocks.push(block.clone());
		if record_announced {
			step.announced.push((id.to_owned(), block.clone()));
		}
		self.show(emit);
		block
	}

	/// Announces one godspeed call of the step before it runs, assigning its unique id once.
	pub fn announce_call(&mut self, id: &str, name: &str, args: &Json, emit: &mut dyn FnMut(AgentEvent)) -> Json {
		self.add_tool_call(id, name, args, true, emit)
	}

	/// A godspeed call in the reply being written, as a `toolCall` block with its unique id. A call
	/// already announced for this step is reused (even if a sibling's result closed the step) so it
	/// is not added twice and keeps the same unique id.
	pub fn tool_call(&mut self, id: &str, name: &str, args: &Json, emit: &mut dyn FnMut(AgentEvent)) -> Json {
		// The step may be closed already by an earlier call's result; its calls are still its own.
		if let Some(step) = self.step.as_mut() {
			let at = step
				.announced
				.iter()
				.position(|(raw, block)| raw == id && block["name"].as_str() == Some(name) && &block["arguments"] == args)
				.or_else(|| step.announced.iter().position(|(raw, block)| raw == id && block["name"].as_str() == Some(name)));
			if let Some(at) = at {
				return step.announced.remove(at).1;
			}
		}
		self.add_tool_call(id, name, args, false, emit)
	}

	pub fn usage(&mut self, usage: Usage) {
		let held = self.usage.get_or_insert_default();
		held.input += usage.input;
		held.cached += usage.cached;
		held.written += usage.written;
		held.output += usage.output;
	}

	/// Ends the open step's message with `stop` and its usage, and says so.
	fn close(&mut self, stop: &str, error: Option<&str>, emit: &mut dyn FnMut(AgentEvent)) {
		let usage = self.usage.take();
		let Some(step) = self.step.as_mut().filter(|step| !step.closed) else { return };
		if let Some(o) = step.message.as_obj_mut() {
			if let Some(usage) = usage {
				o.insert("usage", usage_json(usage));
			}
			o.insert("stopReason", stop);
			if let Some(error) = error {
				o.insert("errorMessage", error);
			}
		}
		step.closed = true;
		step.open_text = false;
		let message = step.message.clone();
		if !step.shown {
			emit(AgentEvent::MessageStart(message.clone()));
		}
		emit(AgentEvent::MessageEnd(message));
		self.messages.push(step.message.clone());
	}

	/// A call's result message: the message with the call is whole now.
	pub fn tool_result(&mut self, result: Json, emit: &mut dyn FnMut(AgentEvent)) {
		self.close("toolUse", None, emit);
		emit(AgentEvent::MessageStart(result.clone()));
		emit(AgentEvent::MessageEnd(result.clone()));
		if let Some(step) = self.step.as_mut() {
			step.results.push(result.clone());
		}
		self.messages.push(result);
		self.end_when_whole(emit);
	}

	/// The step's `turn_end` goes out as soon as every call in it has its result, not when the
	/// agent next writes: the window takes the results from it, and the agent may think a while.
	fn end_when_whole(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		let Some(step) = self.step.as_mut().filter(|step| step.closed && !step.ended) else { return };
		if tool_calls(&step.message).iter().all(|call| step.results.iter().any(|r| r["toolCallId"] == call["id"])) {
			step.ended = true;
			emit(AgentEvent::TurnEnd { message: step.message.clone(), tool_results: step.results.clone() });
		}
	}

	/// One of the agent's own turns ended and another follows (a steer sent after it): the reply
	/// being written ends here, so the next one starts a new message after the steered markers.
	pub fn end_reply(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		if let Some(step) = self.step.as_mut() {
			step.announced.clear();
		}
		self.close("stop", None, emit);
	}

	/// A marker steered into the turn: it goes in where the next step starts.
	pub fn steer(&mut self, marker: Json) {
		self.steered.push(marker);
	}

	fn end_step(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		if let Some(step) = self.step.take()
			&& !step.ended
		{
			emit(AgentEvent::TurnEnd { message: step.message, tool_results: step.results });
		}
	}

	/// The turn ended: the reply being written ends as `end` says (a stopped one keeps what was
	/// written), markers steered in go last, and every message of the turn goes out once more.
	pub fn finish(&mut self, end: &End, emit: &mut dyn FnMut(AgentEvent)) {
		let open = self.step.as_ref().is_some_and(|step| !step.closed);
		let (stop, error) = match end {
			End::Completed => ("stop", None),
			End::Interrupted => ("aborted", Some("Request was aborted")),
			End::Failed(why) => ("error", Some(why.as_str())),
		};
		// A stop or a failure always leaves its message, empty as it may be; a reply that ended
		// at its last result has none left to write.
		if open || !matches!(end, End::Completed) || (self.step.is_none() && !self.messages.iter().any(|m| Role::Assistant.is(m))) {
			self.writing(emit);
			self.close(stop, error, emit);
		}
		self.end_step(emit);
		self.flush_steered(emit);
		emit(AgentEvent::AgentEnd { messages: self.messages.clone() });
	}
}

/// Whether the turn wrote anything: words or a call.
pub(crate) fn wrote_anything(messages: &[Json]) -> bool {
	messages.iter().filter(|m| Role::Assistant.is(m)).any(|m| !tool_calls(m).is_empty() || m["content"].items().iter().any(|b| !b["text"].str_or_empty().is_empty()))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn event_kind(event: &AgentEvent) -> &'static str {
		match event {
			AgentEvent::AgentStart => "agent_start",
			AgentEvent::TurnStart => "turn_start",
			AgentEvent::MessageStart(_) => "message_start",
			AgentEvent::MessageUpdate(_) => "message_update",
			AgentEvent::MessageEnd(_) => "message_end",
			AgentEvent::ToolExecutionStart { .. } => "tool_execution_start",
			AgentEvent::ToolExecutionEnd { .. } => "tool_execution_end",
			AgentEvent::TurnEnd { .. } => "turn_end",
			AgentEvent::AgentEnd { .. } => "agent_end",
		}
	}

	fn played(play: impl FnOnce(&mut TranscriptBuilder, &mut dyn FnMut(AgentEvent))) -> (Vec<&'static str>, Vec<Json>) {
		let mut builder = TranscriptBuilder::new(json!({ "api": "godspeed-agent", "provider": "agent", "id": "outside-agent" }), []);
		let mut events = Vec::new();
		play(&mut builder, &mut |event: AgentEvent| events.push(event_kind(&event)));
		(events, builder.messages().to_vec())
	}

	#[test]
	fn words_a_call_its_result_and_more_words_make_two_steps() {
		let (events, messages) = played(|b, emit| {
			b.start(emit);
			b.delta("Two ", emit);
			b.delta("plus two", emit);
			b.text_done("Two plus two.".to_owned(), emit);
			b.usage(Usage { input: 100, cached: 60, written: 0, output: 10 });
			b.tool_call("c1", "quiz", &json!({ "question": "?" }), emit);
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "quiz", "content": [], "isError": false }), emit);
			b.delta("More.", emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(
			events,
			["agent_start", "turn_start", "message_start", "message_update", "message_update", "message_update", "message_end", "message_start", "message_end", "turn_end", "turn_start", "message_start", "message_end", "turn_end", "agent_end"]
		);
		assert_eq!(messages.len(), 3);
		assert_eq!(messages[0]["content"], json!([{ "type": "text", "text": "Two plus two." }, { "type": "toolCall", "id": "c1", "name": "quiz", "arguments": { "question": "?" } }]));
		assert_eq!((messages[0]["stopReason"].as_str(), messages[0]["usage"]["input"].as_f64(), messages[0]["usage"]["cacheRead"].as_f64()), (Some("toolUse"), Some(40.0), Some(60.0)));
		assert_eq!((messages[2]["stopReason"].as_str(), messages[2]["content"][0]["text"].as_str()), (Some("stop"), Some("More.")));
		assert!(messages[2].get("usage").is_none(), "missing usage stays missing");
	}

	/// The line of each assistant message as the page is sent it, then the saved line.
	fn lines_shown(calls: &[(&str, &str)]) -> (Vec<String>, String) {
		let mut builder = TranscriptBuilder::new(json!({}), []);
		let mut shown = Vec::new();
		let mut emit = |event: AgentEvent| {
			if let AgentEvent::MessageStart(m) | AgentEvent::MessageUpdate(m) = event
				&& Role::Assistant.is(&m)
				&& m["content"].items().len() > 1
			{
				shown.push(m["content"][0]["text"].str_or_empty().to_owned());
			}
		};
		builder.start(&mut emit);
		builder.text_done("Now the same format, run in the other direction:".to_owned(), &mut emit);
		for (id, name) in calls {
			builder.tool_call(id, name, &json!({}), &mut emit);
		}
		builder.finish(&End::Completed, &mut emit);
		let saved = builder.messages()[0]["content"][0]["text"].str_or_empty().to_owned();
		(shown, saved)
	}

	#[test]
	fn the_line_before_what_opens_in_the_problem_pane_ends_in_a_period_as_it_opens() {
		let period = "Now the same format, run in the other direction.";
		for calls in [&[("p1", PRACTICE_PROBLEM_TOOL)][..], &[("c1", PRACTICE_CONCLUDE_TOOL), ("p1", PRACTICE_PROBLEM_TOOL)], &[("t1", HOMEWORK_PART_TOOL)]] {
			let (shown, saved) = lines_shown(calls);
			assert_eq!(saved, period, "{calls:?}");
			assert_eq!(shown.last().map(String::as_str), Some(period), "the page gets it with the call: {calls:?}");
		}
		// A quiz comes after the line in reading order, so its colon points at it.
		let (_, saved) = lines_shown(&[("q1", "quiz")]);
		assert_eq!(saved, "Now the same format, run in the other direction:");
	}

	#[test]
	fn a_step_ends_once_its_calls_all_have_results_not_when_the_agent_writes_on() {
		// The window reads a step's results from its turn_end: a conclusion that waited there for
		// the agent's next words left the problem open beside its own conclusion.
		let events = std::cell::RefCell::new(Vec::<AgentEvent>::new());
		let mut emit = |event: AgentEvent| events.borrow_mut().push(event);
		let turn_ends = || {
			events
				.borrow()
				.iter()
				.filter_map(|e| match e {
					AgentEvent::TurnEnd { tool_results, .. } => Some(tool_results.clone()),
					_ => None,
				})
				.collect::<Vec<_>>()
		};
		let mut b = TranscriptBuilder::new(json!({}), []);
		b.start(&mut emit);
		b.tool_call("c1", "conclude", &json!({}), &mut emit);
		b.tool_call("c2", "set_space_note", &json!({}), &mut emit);
		b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), &mut emit);
		assert!(turn_ends().is_empty(), "c2 still runs");
		b.tool_result(json!({ "role": "toolResult", "toolCallId": "c2" }), &mut emit);
		let ended = turn_ends();
		assert_eq!(ended.len(), 1, "both results are in");
		assert_eq!(ended[0].iter().map(|r| r["toolCallId"].str_or_empty()).collect::<Vec<_>>(), ["c1", "c2"]);
		b.text_done("Done.".to_owned(), &mut emit);
		b.finish(&End::Completed, &mut emit);
		assert_eq!(turn_ends().len(), 2, "one per step");
	}

	#[test]
	fn a_turn_ended_by_its_question_leaves_no_empty_reply_and_a_stopped_one_does() {
		let (_, asked) = played(|b, emit| {
			b.start(emit);
			b.tool_call("q1", "quiz", &json!({}), emit);
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "q1" }), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(asked.len(), 2);
		let (_, stopped) = played(|b, emit| {
			b.start(emit);
			b.delta("Half a", emit);
			b.finish(&End::Interrupted, emit)
		});
		assert_eq!((stopped[0]["stopReason"].as_str(), stopped[0]["content"][0]["text"].as_str()), (Some("aborted"), Some("Half a")));
		let (_, failed) = played(|b, emit| {
			b.start(emit);
			b.finish(&End::Failed("overloaded".to_owned()), emit)
		});
		assert_eq!((failed[0]["stopReason"].as_str(), failed[0]["errorMessage"].as_str(), failed[0]["content"].clone()), (Some("error"), Some("overloaded"), json!([])));
		assert!(!wrote_anything(&failed));
	}

	#[test]
	fn a_marker_steered_in_goes_where_the_next_step_starts() {
		let (_, messages) = played(|b, emit| {
			b.start(emit);
			b.tool_call("c1", "read_space", &json!({}), emit);
			b.steer(json!({ "id": "steer_1", "role": "user", "content": "also this" }));
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), emit);
			b.text_done("Done.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		});
		let roles: Vec<&str> = messages.iter().map(|m| m["role"].str_or_empty()).collect();
		assert_eq!(roles, ["assistant", "toolResult", "user", "assistant"]);
	}

	#[test]
	fn the_later_calls_of_a_step_stay_in_its_message() {
		let (_, messages) = played(|b, emit| {
			b.start(emit);
			b.text_done("Two looks.".to_owned(), emit);
			b.announce_call("c1", "read_space", &json!({}), emit);
			b.announce_call("c2", "read_space", &json!({}), emit);
			let first = b.tool_call("c1", "read_space", &json!({}), emit);
			assert_eq!(first["id"].as_str(), Some("c1"));
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), emit);
			let second = b.tool_call("c2", "read_space", &json!({}), emit);
			assert_eq!(second["id"].as_str(), Some("c2"));
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c2" }), emit);
			b.finish(&End::Completed, emit)
		});
		let roles: Vec<&str> = messages.iter().map(|m| m["role"].str_or_empty()).collect();
		assert_eq!(roles, ["assistant", "toolResult", "toolResult"]);
		assert_eq!(messages[0]["content"].items().len(), 3);
	}

	#[test]
	fn reused_tool_call_ids_are_uniquified_once_across_history_and_steps() {
		let history = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "call_0" }] }),
			json!({ "role": "toolResult", "toolCallId": "call_0~2" }),
		];
		let mut b = TranscriptBuilder::new(json!({}), collect_tool_call_ids(&history));
		let mut emit = |_: AgentEvent| {};
		b.start(&mut emit);
		let announced = b.announce_call("call_0", "echo", &json!({ "n": 1 }), &mut emit);
		assert_eq!(announced["id"].as_str(), Some("call_0~3"));
		let started = b.tool_call("call_0", "echo", &json!({ "n": 1 }), &mut emit);
		assert_eq!(started["id"].as_str(), Some("call_0~3"), "starting an announced call reuses its unique id");
		b.tool_result(json!({ "role": "toolResult", "toolCallId": "call_0~3" }), &mut emit);
		let next_step = b.tool_call("call_0", "echo", &json!({ "n": 2 }), &mut emit);
		assert_eq!(next_step["id"].as_str(), Some("call_0~4"), "reusing the same raw id in the next step gets the next suffix");
	}

	#[test]
	fn announced_calls_match_by_tool_name_and_clear_across_end_reply() {
		let mut b = TranscriptBuilder::new(json!({}), []);
		let mut emit = |_: AgentEvent| {};
		b.start(&mut emit);

		// Two calls with the same raw id but different tool names must never cross-match.
		let announced_echo = b.announce_call("dup", "echo", &json!({ "a": 1 }), &mut emit);
		assert_eq!(announced_echo["id"].as_str(), Some("dup"));
		let direct_look = b.tool_call("dup", "look", &json!({ "a": 1 }), &mut emit);
		assert_eq!((direct_look["name"].as_str(), direct_look["id"].as_str()), (Some("look"), Some("dup~2")));

		// Ending the reply drops unclaimed announcements so a later native turn starts fresh.
		b.end_reply(&mut emit);
		let next_echo = b.tool_call("dup", "echo", &json!({ "a": 1 }), &mut emit);
		assert_eq!((next_echo["name"].as_str(), next_echo["id"].as_str()), (Some("echo"), Some("dup~3")));
	}

	#[test]
	fn usage_json_records_cache_writes_separate_from_fresh_input_and_builder_sums_them() {
		let recorded = usage_json(Usage { input: 23_678, cached: 23_614, written: 62, output: 169 });
		assert_eq!(
			(recorded["input"].as_f64(), recorded["cacheRead"].as_f64(), recorded["cacheWrite"].as_f64(), recorded["output"].as_f64(), recorded["totalTokens"].as_f64()),
			(Some(2.0), Some(23_614.0), Some(62.0), Some(169.0), Some(23_847.0))
		);
		let (_, messages) = played(|b, emit| {
			b.start(emit);
			b.usage(Usage { input: 1_000, cached: 500, written: 400, output: 20 });
			b.usage(Usage { input: 1_200, cached: 900, written: 250, output: 30 });
			b.text_done("Ready.".to_owned(), emit);
			b.finish(&End::Completed, emit);
		});
		let u = &messages[0]["usage"];
		assert_eq!((u["input"].as_f64(), u["cacheRead"].as_f64(), u["cacheWrite"].as_f64(), u["output"].as_f64()), (Some(150.0), Some(1_400.0), Some(650.0), Some(50.0)));
	}
}
