//! A lesson turn's agent session events as the record's messages: one assistant message per model
//! step (its text and godspeed tool calls, its stop reason and usage), each call's `toolResult`,
//! UI-only `own-tool` markers for the agent's own tools (whose ids join `collect_tool_call_ids`),
//! and the markers steered in. It sends the same events the turn stream always sent, so the
//! lesson page and the settled record read as before.

use std::collections::HashSet;

use gs_base::clock;
use gs_json::{Json, json};
use gs_runtime::{End, OWN_TOOL_OUTPUT_MAX, SessionEvent, Usage, cap_utf8};

use gs_core::messages::lead_in::end_lead_in;
use gs_core::messages::lesson_markers::{OWN_TOOL_MARKER, new_own_tool_marker};
use gs_core::messages::native_messages::{HOMEWORK_PART_TOOL, PRACTICE_CONCLUDE_TOOL, PRACTICE_PROBLEM_TOOL};
use gs_core::messages::role::{Role, is_custom};
use gs_core::session::tool_activity::TOOL_STOPPED;
use super::events::AgentEvent;
use super::messages::tool_calls;

const OWN_INPUT_MAX: usize = 8 * 1024;

/// Every call id and result id in a message list (the chat record, duplicates included).
pub fn collect_tool_call_ids(messages: &[Json]) -> Vec<String> {
	let mut ids = Vec::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::Assistant) => ids.extend(m["content"].items().iter().filter(|b| b["type"] == Json::from("toolCall")).filter_map(|b| b["id"].as_str()).map(str::to_owned)),
			Some(Role::ToolResult) => ids.extend(m["toolCallId"].as_str().map(str::to_owned)),
			Some(Role::Custom) if is_custom(m, OWN_TOOL_MARKER) => ids.extend(m["details"]["callId"].as_str().map(str::to_owned)),
			_ => {}
		}
	}
	ids
}

/// Bounds a JSON payload to roughly `max_bytes` while keeping small string fields (such as file paths
/// or commands) intact when an object contains one giant value.
fn cap_json_fields(value: &Json, max_bytes: usize) -> Json {
	let flat = gs_json::stringify(value);
	if flat.len() <= max_bytes {
		return value.clone();
	}
	match value {
		Json::Str(s) => Json::Str(cap_utf8(s, max_bytes)),
		Json::Obj(map) => {
			let mut out = gs_json::Obj::new();
			let mut budget = max_bytes;
			for (key, val) in map {
				if budget == 0 {
					break;
				}
				let piece = match val {
					Json::Str(s) => Json::Str(cap_utf8(s, (max_bytes / 2).min(budget))),
					other => {
						let s = gs_json::stringify(other);
						if s.len() <= budget { other.clone() } else { Json::Str(cap_utf8(&s, budget)) }
					}
				};
				let used = key.len() + gs_json::stringify(&piece).len() + 4;
				budget = budget.saturating_sub(used);
				out.insert(key.clone(), piece);
			}
			Json::Obj(out)
		}
		_ => Json::Str(cap_utf8(&flat, max_bytes)),
	}
}

/// An in-flight agent-owned tool call recorded in `messages` as a UI-only marker.
struct PendingOwnTool {
	raw_id: String,
	call_id: String,
	name: String,
	started_ms: i64,
	msg_idx: usize,
}

/// The assistant message being written, and the results of its calls so far.
struct Step {
	message: Json,
	/// Where its message goes among the turn's messages: before the own-tool markers that start
	/// while it is open.
	start: usize,
	/// Its `message_start` went out.
	shown: bool,
	/// A result came in: the message is whole, and new words or calls start the next step.
	closed: bool,
	/// Its `TurnEnd` went out, once every call in it had its result.
	ended: bool,
	result_ids: Vec<String>,
	/// The words of the last text block as the agent sent them, while it still grows with deltas:
	/// the block itself holds them checked. None once its whole, checked text came.
	open_text: Option<String>,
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
	/// In-flight agent-owned tool calls awaiting completion, in start order.
	pending_own: Vec<PendingOwnTool>,
	/// Results that came while a paragraph was still being written. `close` files them: when the next
	/// paragraph begins, or before.
	waiting_results: Vec<Json>,
}

/// Whether an announced call is the one with the provider's id `id` of the tool `name`.
fn is_call((raw, block): &(String, Json), id: &str, name: &str) -> bool {
	raw == id && block["name"].as_str() == Some(name)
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
		TranscriptBuilder { model, seen: used_ids.into_iter().collect(), messages: Vec::new(), step: None, usage: None, steered: Vec::new(), pending_own: Vec::new(), waiting_results: Vec::new() }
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

	/// Whether the turn wrote or ran anything so far: words or a call, also in the message still
	/// being written, or one of the agent's own tools.
	pub fn wrote_anything(&self) -> bool {
		let open = self.step.as_ref().map(|step| &step.message);
		self.messages.iter().chain(open).any(|m| {
			is_custom(m, OWN_TOOL_MARKER) || (Role::Assistant.is(m) && (!tool_calls(m).is_empty() || m["content"].items().iter().any(|b| !b["text"].str_or_empty().is_empty())))
		})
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
		}
		let step = match self.step.take() {
			Some(step) => step,
			None => {
				self.flush_steered(emit);
				Step { message: self.new_message(), start: self.messages.len(), shown: false, closed: false, ended: false, result_ids: Vec::new(), open_text: None, announced: Vec::new() }
			}
		};
		self.step.insert(step)
	}

	/// Sends the steered markers as messages of their own, in the order they came.
	fn flush_steered(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		for marker in self.take_steered() {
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

	/// Whether `text` has a message to go into. A new paragraph comes after the results that waited
	/// for the one before it. Without words it opens no message: the steered markers would be filed
	/// above a reply that is not there.
	fn has_place(&mut self, text: &str, emit: &mut dyn FnMut(AgentEvent)) -> bool {
		if !self.waiting_results.is_empty() && self.open_words().is_none() {
			self.close("toolUse", None, emit);
			self.end_when_whole(emit);
		}
		!text.is_empty() || self.step.as_ref().is_some_and(|step| !step.closed)
	}

	/// The words of the text block still being written, as the agent sent them.
	pub fn open_words(&self) -> Option<&str> {
		self.step.as_ref()?.open_text.as_deref()
	}

	/// A piece of the reply's words as they are written. `checked`: the block's words with it, when
	/// they were checked anew.
	pub fn delta(&mut self, text: &str, checked: Option<String>, emit: &mut dyn FnMut(AgentEvent)) {
		if !self.has_place(text, emit) {
			return;
		}
		let step = self.writing(emit);
		if step.open_text.is_none() {
			Self::blocks(step).push(json!({ "type": "text", "text": "" }));
		}
		step.open_text.get_or_insert_default().push_str(text);
		if let Some(Json::Str(words)) = Self::blocks(step).last_mut().and_then(|block| block.get_mut("text")) {
			match checked {
				Some(checked) => *words = checked,
				None => words.push_str(text),
			}
		}
		self.show(emit);
	}

	/// Ends the open message when one of the agent's own tools started while its words were being
	/// written, so that later words begin below that tool's row. A message with a godspeed call
	/// ends at that call's result.
	fn close_above_own_tool(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		if self.step.as_ref().is_some_and(|step| !step.closed && tool_calls(&step.message).is_empty() && self.messages.len() > step.start) {
			self.close("stop", None, emit);
			self.end_step(emit);
		}
	}

	/// The message being written comes again from its start: its words so far are void, except those
	/// above the row of a tool that started after them. Nothing is shown until the new words come,
	/// so a view goes from the old ones straight to them.
	pub fn restart_text(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		self.close_above_own_tool(emit);
		let Some(step) = self.step.as_mut().filter(|step| step.open_text.is_some()) else { return };
		step.open_text = None;
		Self::blocks(step).pop();
		emit(AgentEvent::TextRestart(step.message.clone()));
	}

	/// The agent dropped finished `texts` and `calls` and writes again, perhaps already: they leave
	/// the message being written, except a call that ran. What stands above a result or a tool's row
	/// stays, since what follows was written after it.
	pub fn take_back(&mut self, texts: &[String], calls: &[String], emit: &mut dyn FnMut(AgentEvent)) {
		let Some(step) = self.step.as_mut().filter(|step| !step.closed) else { return };
		let dropped: Vec<Json> = step.announced.extract_if(.., |(raw, _)| calls.contains(raw)).map(|(_, block)| block["id"].clone()).collect();
		let growing = usize::from(step.open_text.is_some());
		let blocks = Self::blocks(step);
		let before = blocks.len();
		blocks.retain(|block| block["type"].as_str() != Some("toolCall") || !dropped.contains(&block["id"]));
		for text in texts {
			let finished = blocks.len() - growing;
			if let Some(at) = blocks.iter().take(finished).rposition(|block| block["text"].as_str() == Some(text)) {
				blocks.remove(at);
			}
		}
		if blocks.len() < before {
			emit(AgentEvent::TextRestart(step.message.clone()));
		}
		self.drop_empty_step();
	}

	/// Lets go of a message with nothing left in it, so that what comes next stands below all that
	/// is there, not where the void words began.
	fn drop_empty_step(&mut self) {
		if self.step.as_mut().is_some_and(|step| !step.closed && Self::blocks(step).is_empty()) {
			self.step = None;
			self.messages.append(&mut self.waiting_results);
		}
	}

	/// One message's whole words, checked: they replace what streamed.
	pub fn text_done(&mut self, text: String, emit: &mut dyn FnMut(AgentEvent)) {
		if !self.has_place(&text, emit) {
			return;
		}
		let step = self.writing(emit);
		if step.open_text.is_some() {
			if let Some(block) = Self::blocks(step).last_mut()
				&& let Some(obj) = block.as_obj_mut()
			{
				obj.insert("text", text);
			}
		} else {
			Self::blocks(step).push(json!({ "type": "text", "text": text }));
		}
		step.open_text = None;
		self.show(emit);
		self.close_above_own_tool(emit);
	}

	/// Appends one `toolCall` block with a fresh unique id to the current step. A call can come once
	/// the words after it have begun, so a paragraph still being written comes after it. A problem or
	/// part it opens stands before the lesson text in reading order, so the step's text right before
	/// that call, past any `conclude` of the problem before it, ends in a period, not a colon
	/// (`end_lead_in`).
	fn add_tool_call(&mut self, id: &str, name: &str, args: &Json, record_announced: bool, emit: &mut dyn FnMut(AgentEvent)) -> Json {
		let unique_id = self.claim(id);
		let block = json!({ "type": "toolCall", "id": unique_id, "name": name, "arguments": args.clone() });
		let step = self.writing(emit);
		let growing = usize::from(step.open_text.is_some());
		let blocks = Self::blocks(step);
		let at = blocks.len() - growing;
		if [PRACTICE_PROBLEM_TOOL, HOMEWORK_PART_TOOL].contains(&name)
			&& let Some(line) = blocks.iter_mut().take(at).rev().find(|b| b["name"].as_str() != Some(PRACTICE_CONCLUDE_TOOL)).filter(|b| b["type"].as_str() == Some("text"))
			&& let Some(ended) = end_lead_in(line["text"].str_or_empty())
			&& let Some(obj) = line.as_obj_mut()
		{
			obj.insert("text", ended);
		}
		blocks.insert(at, block.clone());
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

	/// Whether `event` begins words or a call the record does not know. A paragraph being written is
	/// written to its end, and an announced call still comes.
	pub fn is_new(&self, event: &SessionEvent) -> bool {
		match event {
			SessionEvent::TextDelta(_) | SessionEvent::TextRestart | SessionEvent::TextDone(_) => self.open_words().is_none(),
			SessionEvent::Calls(_) => true,
			SessionEvent::ToolCall { call, .. } => !self.step.as_ref().is_some_and(|step| step.announced.iter().any(|known| is_call(known, &call.id, &call.name))),
			_ => false,
		}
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
				.position(|call| is_call(call, id, name) && &call.1["arguments"] == args)
				.or_else(|| step.announced.iter().position(|call| is_call(call, id, name)));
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
		step.open_text = None;
		let message = step.message.clone();
		if !step.shown {
			emit(AgentEvent::MessageStart(message.clone()));
		}
		emit(AgentEvent::MessageEnd(message));
		let start = step.start;
		self.messages.insert(start, step.message.clone());
		for pending in self.pending_own.iter_mut().filter(|pending| pending.msg_idx >= start) {
			pending.msg_idx += 1;
		}
		self.messages.append(&mut self.waiting_results);
	}

	/// A call's result message: the message with the call is whole now, unless a paragraph is
	/// still being written in it. Closed there, the record would keep that paragraph cut off, and
	/// then whole in the next message.
	pub fn tool_result(&mut self, result: Json, emit: &mut dyn FnMut(AgentEvent)) {
		let growing = self.open_words().is_some_and(|words| !words.is_empty());
		if !growing {
			self.close("toolUse", None, emit);
		}
		emit(AgentEvent::MessageStart(result.clone()));
		emit(AgentEvent::MessageEnd(result.clone()));
		if let Some(step) = self.step.as_mut() {
			step.result_ids.push(result["toolCallId"].str_or_empty().to_owned());
		}
		if growing {
			self.waiting_results.push(result);
		} else {
			self.messages.push(result);
		}
		self.end_when_whole(emit);
	}

	/// The step's `TurnEnd` goes out as soon as every call in it has its result, not when the
	/// agent next writes, so live reading state clears and pending text flushes right away.
	fn end_when_whole(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		let Some(step) = self.step.as_mut().filter(|step| step.closed && !step.ended) else { return };
		if tool_calls(&step.message).iter().all(|call| step.result_ids.iter().any(|id| id == call["id"].str_or_empty())) {
			step.ended = true;
			emit(AgentEvent::TurnEnd);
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

	/// Takes back the markers that no step took, in the order they came.
	pub fn take_steered(&mut self) -> Vec<Json> {
		std::mem::take(&mut self.steered)
	}

	/// Leaves out the markers that no step took. A question ended the turn, and a line after it
	/// would close it: the chat saves the line beside the question, and the next turn carries it.
	pub fn drop_steered(&mut self) {
		self.steered.clear();
	}

	fn end_step(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
		if let Some(step) = self.step.take()
			&& !step.ended
		{
			emit(AgentEvent::TurnEnd);
		}
	}

	/// Records an agent-owned tool call starting as a UI-only marker in chronological order.
	/// If the active step holds text with no open godspeed calls, closes it first so the preceding
	/// paragraph settles above the tool row and later text begins below it. A step with open calls
	/// or a paragraph still being written stays open, and `close` puts its message before the
	/// marker: closed there, the record would keep that paragraph cut off and then whole.
	pub fn own_tool_start(&mut self, raw_id: &str, name: &str, input: &Json, emit: &mut dyn FnMut(AgentEvent)) {
		self.drop_empty_step();
		let call_id = self.claim(raw_id);
		let should_close_text = self.step.as_ref().is_some_and(|step| {
			!step.closed
				&& step.open_text.as_ref().is_none_or(String::is_empty)
				&& tool_calls(&step.message).is_empty()
				&& step.message["content"].items().iter().any(|b| !b["text"].str_or_empty().is_empty())
		});
		if should_close_text {
			self.close("stop", None, emit);
			self.end_step(emit);
		}
		let marker = new_own_tool_marker(json!({
			"callId": call_id,
			"tool": name,
			"input": cap_json_fields(input, OWN_INPUT_MAX),
			"output": null,
			"isError": false,
			"durationMs": 0,
		}));
		let msg_idx = self.messages.len();
		self.messages.push(marker);
		self.pending_own.push(PendingOwnTool {
			raw_id: raw_id.to_owned(),
			call_id: call_id.clone(),
			name: name.to_owned(),
			started_ms: clock::now_ms(),
			msg_idx,
		});
		emit(AgentEvent::OwnToolStart { call_id, name: name.to_owned(), input: input.clone() });
	}

	/// Completes a previously started agent-owned tool call, updating its persisted marker in place.
	pub fn own_tool_end(&mut self, raw_id: &str, output: Option<Json>, is_error: bool, emit: &mut dyn FnMut(AgentEvent)) {
		let Some(at) = self.pending_own.iter().position(|p| p.raw_id == raw_id) else { return };
		let pending = self.pending_own.remove(at);
		let duration_ms = (clock::now_ms() - pending.started_ms).max(0) as u64;
		let capped = output.as_ref().map(|v| cap_json_fields(v, OWN_TOOL_OUTPUT_MAX));
		if let Some(details) = self.messages.get_mut(pending.msg_idx).and_then(|m| m.get_mut("details")).and_then(Json::as_obj_mut) {
			details.insert("output", capped.clone().unwrap_or(Json::Null));
			details.insert("isError", is_error);
			details.insert("durationMs", duration_ms);
		}
		emit(AgentEvent::OwnToolEnd { call_id: pending.call_id, name: pending.name, output: capped, is_error });
	}

	/// Ends the agent's own tools that still run as the turn ended: a stop or a failure is their error.
	pub fn end_own_tools(&mut self, end: &End, emit: &mut dyn FnMut(AgentEvent)) {
		let interrupted = !matches!(end, End::Completed);
		let fallback_output = match end {
			End::Completed => None,
			End::Interrupted => Some(Json::Str(TOOL_STOPPED.to_owned())),
			End::Failed(why) => Some(Json::Str(why.clone())),
		};
		for pending in std::mem::take(&mut self.pending_own) {
			let duration_ms = (clock::now_ms() - pending.started_ms).max(0) as u64;
			if let Some(details) = self.messages.get_mut(pending.msg_idx).and_then(|m| m.get_mut("details")).and_then(Json::as_obj_mut) {
				details.insert("output", fallback_output.clone().unwrap_or(Json::Null));
				details.insert("isError", interrupted);
				details.insert("durationMs", duration_ms);
			}
			emit(AgentEvent::OwnToolEnd {
				call_id: pending.call_id,
				name: pending.name,
				output: fallback_output.clone(),
				is_error: interrupted,
			});
		}
	}

	/// The turn ended: the reply being written ends as `end` says (a stopped one keeps what was
	/// written), markers no step took go last, and every message of the turn goes out once more.
	pub fn finish(&mut self, end: &End, emit: &mut dyn FnMut(AgentEvent)) {
		self.end_own_tools(end, emit);
		let interrupted = !matches!(end, End::Completed);
		if interrupted {
			// The message that tells of the stop or failure goes last, below every result and row:
			// Try again and the failure line look for it there.
			if !self.waiting_results.is_empty() {
				self.close("toolUse", None, emit);
			}
			self.close_above_own_tool(emit);
		}
		let open = self.step.as_ref().is_some_and(|step| !step.closed);
		let (stop, error) = match end {
			End::Completed => ("stop", None),
			End::Interrupted => ("aborted", Some("Request was aborted")),
			End::Failed(why) => ("error", Some(why.as_str())),
		};
		// A stop or a failure always leaves its message, empty as it may be; a reply that ended
		// at its last result has none left to write.
		if open || interrupted || (self.step.is_none() && !self.messages.iter().any(|m| Role::Assistant.is(m))) {
			self.writing(emit);
			self.close(stop, error, emit);
		}
		// Preserve usage that arrived after an own-tool closed the preceding assistant step (e.g. Codex).
		if let Some(usage) = self.usage.take()
			&& let Some(last_assistant) = self.messages.iter_mut().rev().find(|m| Role::Assistant.is(m))
			&& let Some(obj) = last_assistant.as_obj_mut()
		{
			let merged = match obj.get("usage") {
				Some(existing) if existing.as_obj().is_some() => {
					let prev_cached = existing["cacheRead"].as_f64().unwrap_or(0.0) as u64;
					let prev_written = existing["cacheWrite"].as_f64().unwrap_or(0.0) as u64;
					let prev_fresh = existing["input"].as_f64().unwrap_or(0.0) as u64;
					let prev_out = existing["output"].as_f64().unwrap_or(0.0) as u64;
					usage_json(Usage {
						input: prev_fresh + prev_cached + prev_written + usage.input,
						cached: prev_cached + usage.cached,
						written: prev_written + usage.written,
						output: prev_out + usage.output,
					})
				}
				_ => usage_json(usage),
			};
			obj.insert("usage", merged);
		}
		self.end_step(emit);
		self.flush_steered(emit);
		emit(AgentEvent::AgentEnd { messages: self.messages.clone() });
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn event_kind(event: &AgentEvent) -> &'static str {
		match event {
			AgentEvent::MessageStart(_) => "message_start",
			AgentEvent::MessageUpdate(_) => "message_update",
			AgentEvent::TextEnd => "text_end",
			AgentEvent::TextRestart(_) => "text_restart",
			AgentEvent::MessageEnd(_) => "message_end",
			AgentEvent::ToolExecutionStart { .. } => "tool_execution_start",
			AgentEvent::ToolExecutionEnd { .. } => "tool_execution_end",
			AgentEvent::OwnToolStart { .. } => "own_tool_start",
			AgentEvent::OwnToolEnd { .. } => "own_tool_end",
			AgentEvent::TurnEnd => "turn_end",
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
			b.delta("Two ", None, emit);
			b.delta("plus two", None, emit);
			b.text_done("Two plus two.".to_owned(), emit);
			b.usage(Usage { input: 100, cached: 60, written: 0, output: 10 });
			b.tool_call("c1", "quiz", &json!({ "question": "?" }), emit);
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1", "toolName": "quiz", "content": [], "isError": false }), emit);
			b.delta("More.", None, emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(
			events,
			["message_start", "message_update", "message_update", "message_update", "message_end", "message_start", "message_end", "turn_end", "message_start", "message_end", "turn_end", "agent_end"]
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
		// TurnEnd clears live reading state and flushes pending text once every call in the step
		// has its result, without waiting for the agent's next words.
		let events = std::cell::RefCell::new(Vec::<AgentEvent>::new());
		let mut emit = |event: AgentEvent| events.borrow_mut().push(event);
		let turn_ends = || events.borrow().iter().filter(|e| matches!(e, AgentEvent::TurnEnd)).count();
		let mut b = TranscriptBuilder::new(json!({}), []);
		b.tool_call("c1", "conclude", &json!({}), &mut emit);
		b.tool_call("c2", "set_space_note", &json!({}), &mut emit);
		b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), &mut emit);
		assert_eq!(turn_ends(), 0, "c2 still runs");
		b.tool_result(json!({ "role": "toolResult", "toolCallId": "c2" }), &mut emit);
		assert_eq!(turn_ends(), 1, "both results are in");
		b.text_done("Done.".to_owned(), &mut emit);
		b.finish(&End::Completed, &mut emit);
		assert_eq!(turn_ends(), 2, "one per step");
	}

	#[test]
	fn a_turn_ended_by_its_question_leaves_no_empty_reply_and_a_stopped_one_does() {
		let (_, asked) = played(|b, emit| {
			b.tool_call("q1", "quiz", &json!({}), emit);
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "q1" }), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(asked.len(), 2);
		let (_, stopped) = played(|b, emit| {
			b.delta("Half a", None, emit);
			b.finish(&End::Interrupted, emit)
		});
		assert_eq!((stopped[0]["stopReason"].as_str(), stopped[0]["content"][0]["text"].as_str()), (Some("aborted"), Some("Half a")));
		let (_, failed) = played(|b, emit| {
			b.finish(&End::Failed("overloaded".to_owned()), emit)
		});
		assert_eq!((failed[0]["stopReason"].as_str(), failed[0]["errorMessage"].as_str(), failed[0]["content"].clone()), (Some("error"), Some("overloaded"), json!([])));
	}

	#[test]
	fn words_still_being_written_a_call_and_an_own_tool_count_as_written() {
		let wrote = |play: fn(&mut TranscriptBuilder, &mut dyn FnMut(AgentEvent))| {
			let mut builder = TranscriptBuilder::new(json!({}), []);
			play(&mut builder, &mut |_| {});
			builder.wrote_anything()
		};
		assert!(wrote(|b, emit| b.delta("Half a", None, emit)), "words in the open message");
		assert!(wrote(|b, emit| drop(b.announce_call("c1", "quiz", &json!({}), emit))), "a call in the open message");
		assert!(wrote(|b, emit| b.own_tool_start("r1", "Bash", &json!({ "command": "ls" }), emit)), "the agent's own tool");
		assert!(!wrote(|b, emit| b.delta("", None, emit)), "a piece with no words in it");
		assert!(!wrote(|b, _| b.steer(json!({ "id": "steer_1", "role": "user", "content": "also this" }))), "only the learner's line");
		assert!(!wrote(|b, emit| b.finish(&End::Failed("overloaded".to_owned()), emit)), "a failure that wrote nothing");
	}

	#[test]
	fn a_marker_steered_in_goes_where_the_next_step_starts() {
		let (_, messages) = played(|b, emit| {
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

	/// Each message in one line: its texts and call ids, or the id its result answers.
	fn shape(messages: &[Json]) -> Vec<String> {
		let line = |m: &Json| match m["toolCallId"].as_str() {
			Some(id) => format!("result {id}"),
			None => m["content"].items().iter().map(|b| b["text"].as_str().unwrap_or_else(|| b["id"].str_or_empty())).collect::<Vec<_>>().join(" | "),
		};
		messages.iter().map(line).collect()
	}

	fn result(id: &str) -> Json {
		json!({ "role": "toolResult", "toolCallId": id })
	}

	#[test]
	fn a_result_that_comes_in_the_middle_of_a_paragraph_waits_for_its_end_in_the_record() {
		let (events, messages) = played(|b, emit| {
			b.text_done("Let me look.".to_owned(), emit);
			b.announce_call("c1", "read_space", &json!({}), emit);
			b.announce_call("c2", "read_space", &json!({}), emit);
			b.tool_call("c1", "read_space", &json!({}), emit);
			b.tool_call("c2", "read_space", &json!({}), emit);
			b.delta("Sets are", None, emit);
			b.tool_result(result("c1"), emit);
			b.delta(" group", None, emit);
			b.text_done("Sets are groups.".to_owned(), emit);
			b.delta("They hold", None, emit);
			// The step's last result lands in the paragraph of the next step.
			b.tool_result(result("c2"), emit);
			b.text_done("They hold no order.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["Let me look. | c1 | c2 | Sets are groups.", "result c1", "They hold no order.", "result c2"]);
		assert_eq!(events.iter().filter(|kind| **kind == "turn_end").count(), 2, "one per step: {events:?}");
	}

	#[test]
	fn a_turn_that_ends_in_the_middle_of_a_paragraph_keeps_the_result_that_waited() {
		for (end, last) in [(End::Completed, None), (End::Interrupted, Some("aborted")), (End::Failed("overloaded".to_owned()), Some("error"))] {
			let (_, messages) = played(|b, emit| {
				b.tool_call("c1", "read_space", &json!({}), emit);
				b.delta("Sets are", None, emit);
				b.tool_result(result("c1"), emit);
				b.finish(&end, emit)
			});
			assert_eq!(shape(&messages)[..2], ["c1 | Sets are", "result c1"], "{end:?}");
			// A stop or a failure is told by the last message of the turn.
			assert_eq!(messages.get(2).and_then(|m| m["stopReason"].as_str()), last, "{end:?}");
		}
	}

	#[test]
	fn a_paragraph_that_an_own_tool_starts_in_is_saved_once_and_whole_above_its_row() {
		let begun = |b: &mut TranscriptBuilder, emit: &mut dyn FnMut(AgentEvent)| {
			b.delta("Two beg", None, emit);
			b.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), emit);
			b.delta("an.", None, emit);
		};
		let (_, whole) = played(|b, emit| {
			begun(b, emit);
			b.text_done("Two began.".to_owned(), emit);
			b.own_tool_end("r1", Some(Json::Str("fn main() {}".into())), false, emit);
			b.text_done("Three.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&whole), ["Two began.", "", "Three."]);
		assert_eq!((whole[1]["customType"].as_str(), whole[1]["details"]["output"].as_str()), (Some(OWN_TOOL_MARKER), Some("fn main() {}")));
		let (_, stopped) = played(|b, emit| {
			begun(b, emit);
			b.finish(&End::Interrupted, emit)
		});
		assert_eq!(shape(&stopped), ["Two began.", "", ""]);
		assert_eq!((stopped[1]["customType"].as_str(), stopped[2]["stopReason"].as_str()), (Some(OWN_TOOL_MARKER), Some("aborted")));
	}

	#[test]
	fn a_line_that_ends_after_a_result_still_leads_into_the_problem_with_a_period() {
		let (_, messages) = played(|b, emit| {
			b.tool_call("c1", "read_space", &json!({}), emit);
			b.delta("Now try", None, emit);
			b.tool_result(result("c1"), emit);
			b.text_done("Now try one:".to_owned(), emit);
			b.announce_call("p1", PRACTICE_PROBLEM_TOOL, &json!({}), emit);
			b.tool_call("p1", PRACTICE_PROBLEM_TOOL, &json!({}), emit);
			b.tool_result(result("p1"), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["c1 | Now try one. | p1", "result c1", "result p1"]);
	}

	#[test]
	fn a_call_that_comes_in_the_middle_of_a_paragraph_goes_in_before_it() {
		let (_, messages) = played(|b, emit| {
			b.text_done("Now try one:".to_owned(), emit);
			b.delta("Take it", None, emit);
			b.tool_call("p1", PRACTICE_PROBLEM_TOOL, &json!({}), emit);
			b.delta(" slow", None, emit);
			b.text_done("Take it slowly:".to_owned(), emit);
			b.tool_result(result("p1"), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["Now try one. | p1 | Take it slowly:", "result p1"]);
	}

	#[test]
	fn a_call_the_agent_drops_leaves_with_its_words_and_one_that_ran_stays() {
		let (dropped, call) = (["Lists.".to_owned()], ["c1".to_owned()]);
		let (_, messages) = played(|b, emit| {
			b.text_done("Lists.".to_owned(), emit);
			b.announce_call("c1", "quiz", &json!({}), emit);
			b.take_back(&dropped, &call, emit);
			b.text_done("Groups.".to_owned(), emit);
			b.tool_call("c2", "quiz", &json!({}), emit);
			b.tool_result(result("c2"), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["Groups. | c2", "result c2"]);
		let (_, messages) = played(|b, emit| {
			b.text_done("Lists.".to_owned(), emit);
			b.announce_call("c1", "quiz", &json!({}), emit);
			b.tool_call("c1", "quiz", &json!({}), emit);
			b.take_back(&dropped, &call, emit);
			b.tool_result(result("c1"), emit);
			b.text_done("Groups.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["c1", "result c1", "Groups."]);
	}

	#[test]
	fn words_after_a_row_stand_below_it_once_all_the_words_above_it_are_void() {
		let written_on = |b: &mut TranscriptBuilder, emit: &mut dyn FnMut(AgentEvent)| {
			b.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), emit);
			b.text_done("Groups.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		};
		let (_, messages) = played(|b, emit| {
			b.text_done("Lists.".to_owned(), emit);
			b.take_back(&["Lists.".to_owned()], &[], emit);
			written_on(b, emit)
		});
		assert_eq!(shape(&messages), ["", "Groups."]);
		assert_eq!(messages[0]["customType"].as_str(), Some(OWN_TOOL_MARKER));
		let (_, messages) = played(|b, emit| {
			b.delta("Lis", None, emit);
			b.restart_text(emit);
			written_on(b, emit)
		});
		assert_eq!(shape(&messages), ["", "Groups."]);
		// The new reply has read the line the learner sent meanwhile.
		let (_, messages) = played(|b, emit| {
			b.text_done("Lists.".to_owned(), emit);
			b.steer(json!({ "role": "user", "content": [{ "type": "text", "text": "Why?" }] }));
			b.take_back(&["Lists.".to_owned()], &[], emit);
			b.text_done("Groups.".to_owned(), emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(shape(&messages), ["Why?", "Groups."]);
	}

	#[test]
	fn reused_tool_call_ids_are_uniquified_once_across_history_and_steps() {
		let history = vec![
			json!({ "role": "assistant", "content": [{ "type": "toolCall", "id": "call_0" }] }),
			json!({ "role": "toolResult", "toolCallId": "call_0~2" }),
		];
		let mut b = TranscriptBuilder::new(json!({}), collect_tool_call_ids(&history));
		let mut emit = |_: AgentEvent| {};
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
			b.usage(Usage { input: 1_000, cached: 500, written: 400, output: 20 });
			b.usage(Usage { input: 1_200, cached: 900, written: 250, output: 30 });
			b.text_done("Ready.".to_owned(), emit);
			b.finish(&End::Completed, emit);
		});
		let u = &messages[0]["usage"];
		assert_eq!((u["input"].as_f64(), u["cacheRead"].as_f64(), u["cacheWrite"].as_f64(), u["output"].as_f64()), (Some(150.0), Some(1_400.0), Some(650.0), Some(50.0)));
	}

	#[test]
	fn an_own_tool_started_beside_an_open_godspeed_call_stays_below_the_steps_words() {
		let (_, messages) = played(|b, emit| {
			b.text_done("Let me look at both.".to_owned(), emit);
			b.announce_call("c1", "read_space", &json!({}), emit);
			b.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), emit);
			b.own_tool_start("w1", "WebSearch", &json!({ "query": "limits" }), emit);
			// One ends while the step is open, the other after the step's message went in.
			b.own_tool_end("r1", Some(Json::Str("fn main() {}".into())), false, emit);
			b.tool_call("c1", "read_space", &json!({}), emit);
			b.tool_result(json!({ "role": "toolResult", "toolCallId": "c1" }), emit);
			b.own_tool_end("w1", Some(Json::Str("A page about limits".into())), false, emit);
			b.finish(&End::Completed, emit)
		});
		assert_eq!(messages.len(), 4, "{messages:?}");
		assert_eq!(messages[0]["content"][0]["text"], json!("Let me look at both."));
		assert_eq!((&messages[1]["details"]["callId"], &messages[1]["details"]["output"]), (&json!("r1"), &json!("fn main() {}")));
		assert_eq!((&messages[2]["details"]["callId"], &messages[2]["details"]["output"]), (&json!("w1"), &json!("A page about limits")));
		assert_eq!(messages[3]["toolCallId"], json!("c1"));
	}

	#[test]
	fn own_tools_split_paragraphs_uniquify_ids_handle_parallel_out_of_order_and_abort() {
		let history = vec![json!({ "role": "custom", "customType": "own-tool", "details": { "callId": "b1" } })];
		let mut b = TranscriptBuilder::new(json!({}), collect_tool_call_ids(&history));
		let mut events = Vec::new();
		let mut emit = |e: AgentEvent| events.push(e);

		b.text_done("Paragraph 1.".to_owned(), &mut emit);
		b.own_tool_start("b1", "Bash", &json!({ "command": "ls" }), &mut emit);
		b.own_tool_start("r1", "Read", &json!({ "file_path": "a.rs" }), &mut emit);
		// Out-of-order completion: r1 finishes before b1.
		b.own_tool_end("r1", Some(Json::Str("fn main() {}".into())), false, &mut emit);
		b.own_tool_end("b1", Some(Json::Str("Cargo.toml".into())), false, &mut emit);
		b.delta("Paragraph 2.", None, &mut emit);
		b.usage(Usage { input: 200, cached: 100, written: 0, output: 20 });
		b.finish(&End::Completed, &mut emit);

		let msgs = b.messages();
		assert_eq!(msgs.len(), 4, "P1, own-tool(b1), own-tool(r1), P2: {msgs:?}");
		assert_eq!(msgs[0]["content"][0]["text"], json!("Paragraph 1."));
		assert_eq!(msgs[1]["customType"], json!(OWN_TOOL_MARKER));
		assert_eq!(msgs[1]["details"]["callId"], json!("b1~2"));
		assert_eq!(msgs[1]["details"]["output"], json!("Cargo.toml"));
		assert_eq!(msgs[2]["details"]["callId"], json!("r1"));
		assert_eq!(msgs[2]["details"]["output"], json!("fn main() {}"));
		assert_eq!(msgs[3]["content"][0]["text"], json!("Paragraph 2."));

		// Aborted turn finalizes pending own tools as errored and preserves Codex usage after OwnTool.
		let (_, aborted) = played(|b, emit| {
			b.delta("Before command.", None, emit);
			b.own_tool_start("c1", "Bash", &json!({ "command": "sleep 60" }), emit);
			b.usage(Usage { input: 500, cached: 400, written: 0, output: 10 });
			b.finish(&End::Interrupted, emit);
		});
		assert_eq!(aborted[1]["customType"], json!(OWN_TOOL_MARKER));
		assert_eq!(aborted[1]["details"]["isError"], json!(true));
		assert_eq!(aborted[1]["details"]["output"], json!("Stopped"));
		assert!(aborted.iter().any(|m| Role::Assistant.is(m) && m["usage"]["output"].as_f64() == Some(10.0)));
	}
}
