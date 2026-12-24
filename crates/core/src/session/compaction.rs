//! The context-fitting mechanic, using the cutoff selection of the Pi coding-agent 1.4.0.
//!
//! Full history stays in the record. A compaction marker carries a summary plus the cut
//! (`firstKeptMessageId`); the model-facing projection is the summary followed by every message
//! from the cut onward. The threshold measures that projection alone (`lesson_tokens`), by
//! characters / 4 as Pi estimates, never the system prompt or tool schemas: those are the same
//! after every cut, so counting them would leave a shortened lesson over the threshold.
//!
//! Two steps, so a turn never waits on a summary: past the threshold godspeed shortens the record
//! itself at once (`local_summary`), and once the lesson has been quiet the session's model writes
//! the real summary in its place.
//!
//! `active_compaction_of` and `kept_index_for` live in `messages::compaction_marks`.

use gs_base::{clock, text};
use gs_json::{Json, Obj, stringify};

use gs_json::js_text::{field_text, js_string, or_empty};
use crate::messages::role::{Role, is_custom};
use super::plan::{LessonPlanState, PlanStatuses, derived_node_status};
use super::question_core::{choice_letter, posed_statement, resolve_choices, shown_options_note};
use crate::contracts::chat::COMPACTED_HISTORY_HEADER;
use crate::messages::attachments::content_text;
use crate::messages::compaction_marks::{active_compaction_of, kept_index_for};
use crate::messages::lesson_markers::is_ui_only;
use crate::messages::message_id::new_message_id;
use crate::messages::native_messages::{active_problem_of, open_question_calls, to_llm_messages};
use crate::messages::pending::is_graded_tool;
use crate::messages::tool_calls;
use crate::records::settings::factory_settings;

/// Kept-recent tail budget: about 20k tokens of verbatim recent transcript always ride after the
/// summary, as cheap insurance against summary loss.
pub const KEEP_RECENT_TOKENS: f64 = 20_000.0;

/// Subtracted from the model's context window when the window, not the learner's threshold, is
/// the binding limit.
const COMPACTION_RESERVE_TOKENS: f64 = 16_384.0;

/// Tool results are cut to this many characters in the summarizer's input; the kept tail carries
/// them whole.
const SUMMARY_TOOL_RESULT_TRUNCATE: usize = 2_000;

/// A fixed allowance per image, not a measurement of real vision tokens.
const ESTIMATED_IMAGE_CHARS: f64 = 4_800.0;

/// The point a lesson gets summarized: min(setting, window - reserve). An unknown window means
/// the setting alone.
pub fn effective_threshold_tokens(setting_tokens: Option<f64>, context_window_tokens: Option<f64>) -> f64 {
	let setting = setting_tokens.unwrap_or_else(|| factory_settings()["compaction"]["thresholdTokens"].as_f64().unwrap_or_default());
	match context_window_tokens {
		None => setting,
		Some(window) => setting.min((window - COMPACTION_RESERVE_TOKENS).max(1.0)),
	}
}

fn len_of(v: &Json) -> f64 {
	match v {
		Json::Str(s) => text::len16(s) as f64,
		Json::Arr(items) => items.len() as f64,
		_ => 0.0,
	}
}

/// Characters of a content value: a string whole, or the text and image allowance of its blocks.
fn text_chars_of_content(content: &Json) -> f64 {
	match content {
		Json::Str(s) => text::len16(s) as f64,
		Json::Arr(blocks) => blocks
			.iter()
			.map(|block| match block {
				Json::Str(s) => text::len16(s) as f64,
				_ if block["type"].as_str() == Some("image") => ESTIMATED_IMAGE_CHARS,
				_ if block["type"].as_str() == Some("text") => len_of(&block["text"]),
				_ => 0.0,
			})
			.sum(),
		_ => 0.0,
	}
}

/// Pi's heuristic: text, thinking and tool-call name and arguments for assistants; content text
/// plus a fixed image allowance for other roles. Never the stringified whole message, whose
/// record scaffolding would inflate the count about threefold.
pub fn estimate_message_tokens(message: &Json) -> f64 {
	let mut chars = 0.0;
	if Role::Assistant.is(message) {
		for block in message["content"].items().iter() {
			match block["type"].as_str() {
				Some("text") => chars += len_of(&block["text"]),
				Some("thinking") => chars += len_of(&block["thinking"]),
				Some("toolCall") => {
					let arguments = if block["arguments"].is_null() { "{}".to_owned() } else { stringify(&block["arguments"]) };
					chars += len_of(&block["name"]) + text::len16(&arguments) as f64;
				}
				_ => {}
			}
		}
	} else {
		chars += text_chars_of_content(&message["content"]) + text_chars_of_content(&message["attachments"]);
		if Role::System.is(message) {
			for section in message["sections"].as_obj().into_iter().flat_map(|s| s.values()) {
				chars += len_of(section);
			}
			if message["toolsAdded"].truthy() {
				chars += text::len16(&stringify(&message["toolsAdded"])) as f64;
			}
		}
	}
	(chars / 4.0).ceil()
}

/// The plain heuristic over a whole message list.
pub fn estimate_tokens(messages: &[Json]) -> f64 {
	messages.iter().map(estimate_message_tokens).sum()
}

/// The lesson's size, what the threshold measures: the model-facing transcript (the summary and
/// every message from the cut onward).
pub fn lesson_tokens(messages: &[Json]) -> f64 {
	estimate_tokens(&to_llm_messages(messages))
}

/// Whether a message can be a cut candidate. Compaction markers are boundaries and UI-only markers
/// have no context.
fn has_context(message: &Json) -> bool {
	let custom_type = message["customType"].as_str();
	!(Role::Custom.is(message) && (custom_type == Some("compaction") || is_ui_only(custom_type)))
}

/// The cut rule of Pi's findCutPoint: walk backwards to the budget, then take the nearest valid cut at or
/// after that message. Returns the first kept record index; a zero-progress cut drops nothing.
pub fn compaction_cut_index(messages: &[Json], keep_recent_tokens: f64) -> usize {
	let start = active_compaction_of(messages).and_then(|previous| kept_index_for(messages, previous)).unwrap_or(0);
	let points: Vec<usize> = (start..messages.len())
		.filter(|&i| has_context(&messages[i]) && matches!(Role::of(&messages[i]), Some(Role::User | Role::Assistant | Role::Custom)))
		.collect();
	let Some(&first) = points.first() else { return start };
	let mut cut = first;
	let mut accumulated = 0.0;
	for i in (start..messages.len()).rev() {
		let tokens = if has_context(&messages[i]) { estimate_message_tokens(&messages[i]) } else { 0.0 };
		if tokens == 0.0 {
			continue;
		}
		accumulated += tokens;
		if accumulated >= keep_recent_tokens {
			cut = points.iter().copied().find(|&p| p >= i).unwrap_or_else(|| points[points.len() - 1]);
			break;
		}
	}
	// Metadata next to the cut stays with it, but the walk never crosses a previous compaction.
	while cut > start {
		let before = &messages[cut - 1];
		let is_compaction = is_custom(before, "compaction");
		if is_compaction || has_context(before) {
			break;
		}
		cut -= 1;
	}
	cut
}

/// The compaction marker: content is the full model-facing text (header, then the summary). It
/// rides the record at the compaction moment, while the cut it names sits deep in history.
/// `details` is `{firstKeptMessageId, tokensBefore, model?, at, local?}`; `local` marks godspeed's
/// own shortening, waiting for the model's summary to replace it.
pub fn new_compaction_marker(summary: &str, details: &Json) -> Json {
	let mut out = Obj::new();
	out.insert("id", new_message_id());
	out.insert("role", Role::Custom.as_str());
	out.insert("customType", "compaction");
	out.insert("content", format!("{COMPACTED_HISTORY_HEADER}\n\n{}", text::trim(summary)));
	out.insert("display", true);
	out.insert("details", details.clone());
	out.insert("timestamp", clock::now_ms() as f64);
	Json::Obj(out)
}

/// A message span as labeled text for the summarizer.
pub fn serialize_for_summary(messages: &[Json]) -> String {
	summary_lines(messages).join("\n\n")
}

/// serialize_for_summary's entries, one per message.
fn summary_lines(messages: &[Json]) -> Vec<String> {
	let mut lines: Vec<String> = Vec::new();
	for m in messages {
		match Role::of(m) {
			Some(Role::User) => lines.push(format!("[LEARNER] {}", content_text(&m["content"]))),
			Some(Role::Assistant) => {
				let mut blocks: Vec<String> = Vec::new();
				for b in m["content"].items().iter() {
					match b["type"].as_str() {
						Some("text") => blocks.push(or_empty(b.get("text"))),
						// Thinking blocks are the model's scratch; its conclusions land in text.
						Some("toolCall") => {
							let arguments = b.get("arguments").map_or_else(|| "undefined".to_owned(), stringify);
							blocks.push(format!("(tool call {}: {arguments})", field_text(b, "name")));
						}
						_ => {}
					}
				}
				if !blocks.is_empty() {
					lines.push(format!("[TUTOR] {}", blocks.join("\n")));
				}
			}
			Some(Role::ToolResult) => {
				let result = content_text(&m["content"]);
				let shown = if text::len16(&result) > SUMMARY_TOOL_RESULT_TRUNCATE {
					format!("{}\u{2026}[truncated]", prefix_utf16(&result, SUMMARY_TOOL_RESULT_TRUNCATE))
				} else {
					result
				};
				let failed = if m["isError"].truthy() { " (error)" } else { "" };
				lines.push(format!("[RESULT for {}{failed}] {shown}", field_text(m, "toolName")));
			}
			Some(Role::Custom) => {
				// An earlier summary is not a message of the span because the prior summary rides beside it.
				if !has_context(m) {
					continue;
				}
				let mut parts = vec![or_empty(m.get("content"))];
				if m["attachments"].truthy() {
					parts.push(content_text(&m["attachments"]));
				}
				lines.push(format!("[SYSTEM NOTE] {}", parts.join("\n")));
			}
			_ => {}
		}
	}
	lines
}

/// A message in godspeed's own shortening is cut to this many characters.
const LOCAL_LINE_CHARS: usize = 600;
/// godspeed's own shortening stays under this (about 6k tokens).
const LOCAL_SUMMARY_CHARS: usize = 24_000;
/// Opening sentence of godspeed's own shortening, used to recognize a prior local summary.
const LOCAL_SUMMARY_INTRO: &str = "godspeed shortened the earlier part of this session itself; a written summary comes later. Long messages are cut short.";

/// The words of the open problem and its solution are each cut in the middle past this many
/// characters, and so are the words of the open questions and their answers.
const OPEN_PART_CHARS: usize = 4_000;
/// The first and the last line of the open problem's section, by which a later cut finds it.
const OPEN_PROBLEM_HEADING: &str = "## The open problem";
const OPEN_PROBLEM_END: &str = "(End of the open problem.)";
/// The same two lines of the open question's section.
const OPEN_QUESTION_HEADING: &str = "## The open question";
const OPEN_QUESTION_END: &str = "(End of the open question.)";

/// What still waits for the learner, for a summary that stands for the messages before
/// `first_kept_id`: the open problem and the open question, unless they are among the kept messages.
pub fn open_sections(messages: &[Json], first_kept_id: &Json) -> Option<String> {
	let sections: Vec<String> = [open_problem_section(messages, first_kept_id), open_question_section(messages, first_kept_id)].into_iter().flatten().collect();
	(!sections.is_empty()).then(|| sections.join("\n\n"))
}

/// The problem still on the learner's screen, for a summary that stands for the messages before
/// `first_kept_id`: its words and the solution the teacher committed, which nothing gives back
/// before `conclude`. None when no problem is open, or when its pose is among the kept messages.
fn open_problem_section(messages: &[Json], first_kept_id: &Json) -> Option<String> {
	let problem = active_problem_of(messages)?;
	let kept = messages.iter().position(|m| m["id"] == *first_kept_id)?;
	let id = Some(problem.tool_call_id.as_str());
	if !messages[..kept].iter().any(|m| tool_calls(m).any(|call| call["id"].as_str() == id)) {
		return None;
	}
	let args = &problem.input;
	let details = messages.iter().find(|m| Role::ToolResult.is(m) && m["toolCallId"].as_str() == id).map_or(&Json::Null, |m| &m["details"]);
	let mut words: Vec<String> = Vec::new();
	if let Some(number) = args["number"].as_str() {
		words.push(format!("Number: {number}"));
	}
	if !args["source"].is_null() {
		words.push(format!("Source: {}", stringify(&args["source"])));
	}
	words.push(posed_statement(args, details).to_owned());
	words.extend(shown_options_note(args, None));
	let part = |text: &str| cut_middle(text, OPEN_PART_CHARS);
	Some(format!(
		"{OPEN_PROBLEM_HEADING}\nThe learner still has this problem on screen.\n\n{}\n\nYour solution, which the learner has not seen and conclude will show:\n{}\n{OPEN_PROBLEM_END}",
		part(&words.join("\n\n")),
		part(args["modelSolution"].str_or_empty()),
	))
}

/// The question still on the learner's screen, for the same summary: the learner's answer comes
/// back without the question's words. None when no question is open, or when its message is kept.
fn open_question_section(messages: &[Json], first_kept_id: &Json) -> Option<String> {
	let (asked, calls) = open_question_calls(messages)?;
	let kept = messages.iter().position(|m| m["id"] == *first_kept_id)?;
	if asked >= kept {
		return None;
	}
	let room = OPEN_PART_CHARS / calls.len();
	let questions: Vec<String> = calls.into_iter().map(|call| open_question_words(call, room)).collect();
	Some(format!("{OPEN_QUESTION_HEADING}\nThe learner still has this on screen, so don't ask it again.\n\n{}\n{OPEN_QUESTION_END}", questions.join("\n\n")))
}

/// One open question's words and its right answer, each cut in the middle past `chars`.
fn open_question_words(call: &Json, chars: usize) -> String {
	let args = &call["arguments"];
	// Only a question that godspeed grades has its options shuffled, by its call id.
	let shuffled_by = call["id"].as_str().filter(|_| call["name"].as_str().is_some_and(is_graded_tool));
	let mut words: Vec<String> = ["question", "details", "starter"].iter().map(|field| args[*field].str_or_empty().to_owned()).filter(|part| !part.is_empty()).collect();
	words.extend(shown_options_note(args, shuffled_by));
	let letters: Vec<String> = resolve_choices(args, shuffled_by).right.into_iter().map(|at| choice_letter(at).to_string()).collect();
	let answer = if letters.is_empty() { args["correctAnswer"].str_or_empty().to_owned() } else { letters.join(", ") };
	let words = cut_middle(&words.join("\n\n"), chars);
	if answer.is_empty() { words } else { format!("{words}\n\nIts right answer, which the learner has not seen:\n{}", cut_middle(&answer, chars)) }
}

/// A summary without its open problem and question: each cut writes those sections again from the
/// record, so an old copy never shows a concluded problem or an answered question as open.
fn without_open_sections(summary: &str) -> String {
	let mut left = summary.to_owned();
	for (heading, last_line) in [(OPEN_PROBLEM_HEADING, OPEN_PROBLEM_END), (OPEN_QUESTION_HEADING, OPEN_QUESTION_END)] {
		if let Some(at) = left.find(&format!("\n\n{heading}\n"))
			&& let Some(end) = left[at..].find(last_line)
		{
			left.replace_range(at..at + end + last_line.len(), "");
		}
	}
	left
}

/// godspeed's own shortening of a span, written at once and without a model: the plan, what is
/// open (`open_sections`), the summary before it, then each message cut short, the oldest dropped
/// first when they don't all fit.
pub fn local_summary(span: &[Json], prior_summary: Option<&str>, plan_tree_text: Option<&str>, open: Option<&str>) -> String {
	let mut head = vec![LOCAL_SUMMARY_INTRO.to_owned()];
	if let Some(plan) = plan_tree_text.filter(|t| !t.is_empty()) {
		head.push(format!("## The plan dependency tree\n{plan}"));
	}
	head.extend(open.map(str::to_owned));
	if let Some(prior) = prior_summary.filter(|t| !t.is_empty()) {
		let carried = compact_prior(prior, LOCAL_SUMMARY_CHARS / 3);
		if !carried.is_empty() {
			head.push(format!("## Before that\n{carried}"));
		}
	}
	let lines: Vec<String> = summary_lines(span).iter().map(|line| cut(line, LOCAL_LINE_CHARS)).collect();
	let mut room = LOCAL_SUMMARY_CHARS as i64 - text::len16(&head.join("\n\n")) as i64;
	let mut first_kept = lines.len();
	while first_kept > 0 && room - text::len16(&lines[first_kept - 1]) as i64 > 0 {
		first_kept -= 1;
		room -= text::len16(&lines[first_kept]) as i64 + 2;
	}
	let mut out = head;
	out.push("## Earlier messages".to_owned());
	if first_kept > 0 {
		out.push(format!("({first_kept} older messages left out)"));
	}
	out.extend(lines.into_iter().skip(first_kept));
	out.join("\n\n")
}

fn cut(line: &str, chars: usize) -> String {
	if text::len16(line) > chars { format!("{}\u{2026}", prefix_utf16(line, chars)) } else { line.to_owned() }
}

/// UTF-16 units of one character, matching `text::len16` so lone stand-ins count as one unit.
fn utf16_units(ch: char) -> usize {
	if gs_json::lone::unit_of(ch).is_some() { 1 } else { ch.len_utf16() }
}

/// Longest valid-character prefix of `s` within `max_units` UTF-16 units, never splitting a
/// surrogate pair.
fn prefix_utf16(s: &str, max_units: usize) -> &str {
	let mut units = 0;
	let mut end = 0;
	for (i, ch) in s.char_indices() {
		let w = utf16_units(ch);
		if units + w > max_units {
			break;
		}
		units += w;
		end = i + ch.len_utf8();
	}
	&s[..end]
}

/// Longest valid-character suffix of `s` within `max_units` UTF-16 units, never splitting a
/// surrogate pair.
fn suffix_utf16(s: &str, max_units: usize) -> &str {
	let mut units = 0;
	let mut start = s.len();
	for (i, ch) in s.char_indices().rev() {
		let w = utf16_units(ch);
		if units + w > max_units {
			break;
		}
		units += w;
		start = i;
	}
	&s[start..]
}

/// Keeps both ends of a long summary within `chars` UTF-16 units without splitting a surrogate pair.
fn cut_middle(summary: &str, chars: usize) -> String {
	if text::len16(summary) <= chars {
		return summary.to_owned();
	}
	let half = chars / 2;
	format!("{}\u{2026}{}", prefix_utf16(summary, half), suffix_utf16(summary, chars.saturating_sub(half)))
}

/// Fits a prior summary into `## Before that`: strips an outer marker header so saved markers
/// match the local-summary intro and never nest duplicate headers, drops its open sections and
/// nested `## Before that` bloat so the newest `## Earlier messages` span survives, and for a
/// written summary or plain text keeps both its opening and its ending.
fn compact_prior(prior: &str, chars: usize) -> String {
	let trimmed = prior.trim_start();
	let prior = without_open_sections(trimmed.strip_prefix(COMPACTED_HISTORY_HEADER).map_or(trimmed, str::trim_start));
	if text::len16(&prior) <= chars {
		return prior;
	}
	if prior.starts_with(LOCAL_SUMMARY_INTRO)
		&& let Some(earlier_at) = prior.rfind("\n\n## Earlier messages")
	{
		if let Some(before_at) = prior.find("\n\n## Before that\n")
			&& before_at < earlier_at
		{
			let flattened = format!("{}{}", &prior[..before_at], &prior[earlier_at..]);
			if text::len16(&flattened) <= chars {
				return flattened;
			}
		}
		let newest = &prior[earlier_at + 2..];
		if text::len16(newest) <= chars {
			return newest.to_owned();
		}
		let heading = "## Earlier messages\n\n\u{2026}";
		let body = newest.strip_prefix("## Earlier messages").unwrap_or(newest);
		let room = chars.saturating_sub(text::len16(heading));
		return format!("{heading}{}", suffix_utf16(body, room));
	}
	cut_middle(&prior, chars)
}

/// The messages a compaction marker stands for, and the previous marker's text without its open
/// sections.
pub struct CompactionSpan<'a> {
	pub span: &'a [Json],
	pub prior_summary: Option<String>,
}

/// From the previous marker's kept boundary (or the start) to this marker's own. None when the
/// marker or its boundary is not in `messages`.
pub fn compaction_span<'a>(messages: &'a [Json], marker: &Json) -> Option<CompactionSpan<'a>> {
	let at = messages.iter().position(|m| m["id"] == marker["id"])?;
	let kept = messages.iter().position(|m| m["id"] == marker["details"]["firstKeptMessageId"])?;
	let previous = active_compaction_of(&messages[..at]);
	let start = previous.map_or(0, |p| messages.iter().position(|m| m["id"] == p["details"]["firstKeptMessageId"]).unwrap_or(0));
	// A boundary before the previous one leaves an empty span, as `slice` does.
	let span = if start <= kept { &messages[start..kept] } else { &[] };
	Some(CompactionSpan { span, prior_summary: previous.map(|p| without_open_sections(&js_string(p.get("content")))) })
}

/// The plan dependency tree as text, verbatim through compaction: structure from the tree,
/// statuses derived from the transcript. An empty tree has no section.
pub fn plan_tree_to_text(tree: Option<&Json>, messages: &[Json]) -> Option<String> {
	let tree = tree?;
	let nodes: &[Json] = tree["nodes"].items();
	if nodes.is_empty() {
		return None;
	}
	let statuses: PlanStatuses = LessonPlanState::derive_parts(messages, Some(tree)).statuses;
	let mut lines: Vec<String> = Vec::new();
	for node in nodes {
		let id = node["id"].str_or_empty();
		let summary = if node["summary"].truthy() { format!(" \u{2014} {}", js_string(Some(&node["summary"]))) } else { String::new() };
		lines.push(format!("- [{}] {} ({}){summary}", derived_node_status(&statuses, id), field_text(node, "title"), field_text(node, "id")));
	}
	// Two nodes sharing an id resolve to the later one, as a Map built from the list does.
	let by_id = |id: &Json| id.as_str().and_then(|id| nodes.iter().rfind(|n| n["id"].as_str() == Some(id)));
	for edge in tree["edges"].items().iter() {
		if let (Some(from), Some(to)) = (by_id(&edge["from"]), by_id(&edge["to"])) {
			lines.push(format!("- {} \u{2192} {} ({} \u{2192} {})", field_text(from, "title"), field_text(to, "title"), field_text(from, "id"), field_text(to, "id")));
		}
	}
	Some(lines.join("\n"))
}

/// The summarizer prompt, written for the session's own model as its future self: the summary
/// replaces everything before the cut. Required shape, in order of stress: the learner's
/// understanding and how it evolved, the teaching arc, the plan tree verbatim, the current moment.
pub fn build_compaction_prompt(span_text: &str, plan_tree_text: Option<&str>) -> String {
	let plan_section = plan_tree_text.unwrap_or("No plan tree exists in this session (nothing was persisted).");
	format!(
		"You are compacting the earlier part of a tutoring session \u{2014} writing the summary your future self will read INSTEAD of that transcript. Everything before the cut is replaced by what you write; everything after stays verbatim. The learner's transcript below labels the learner as [LEARNER], the tutoring agent as [TUTOR], tool traffic as [RESULT \u{2026}]/[SYSTEM NOTE].

Write the summary with EXACTLY these sections, in this order:

## The learner's understanding
The most detailed picture you can give of what this learner knows and how that EVOLVED across the session: what they answered and how well (quiz outcomes, correct reasoning, mistakes), their stated or displayed confidence, misconceptions that surfaced, which were corrected and which still stand. This section carries the most weight \u{2014} future teaching decisions hang on it.

## The teaching arc
How the session progressed: what was covered and in what order, which explanations landed and which didn't, how the learner responded, where the momentum went. Include probe-phase findings if present.

## The plan dependency tree
Reproduce the session's current plan tree verbatim from the structure below \u{2014} do not drop nodes, edges, or statuses.

{plan_section}

## The current moment
What is happening RIGHT NOW at the cut: any question or problem awaiting the learner's answer, any commitment the agent has made that a later turn must honor, and the immediate next step.

Rules: no praise, no filler, no speculation beyond the transcript. Every claim about the learner must be traceable to what they actually said or answered. Keep every identifier (proposition ids, node ids, file paths) exact.

TRANSCRIPT TO SUMMARIZE:

{span_text}"
	)
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn user(text: &str) -> Json {
		json!({ "role": "user", "id": "u", "content": text })
	}

	fn assistant(text: &str, usage: u32) -> Json {
		json!({ "role": "assistant", "content": [{ "type": "text", "text": text }, { "type": "toolCall", "name": "quiz", "arguments": { "a": 1 } }], "usage": { "input": usage } })
	}

	#[test]
	fn thresholds() {
		assert_eq!(effective_threshold_tokens(None, None), 40_000.0);
		assert_eq!(effective_threshold_tokens(Some(90_000.0), Some(50_000.0)), 33_616.0);
		assert_eq!(effective_threshold_tokens(Some(5.0), Some(10.0)), 1.0);
	}

	#[test]
	fn messages_cost_a_quarter_of_their_characters() {
		assert_eq!(estimate_message_tokens(&user("abcde")), 2.0);
		assert_eq!(estimate_message_tokens(&json!({ "role": "user", "content": [{ "type": "image" }, { "type": "text", "text": "ab" }] })), 1201.0);
		// "x"(1) + "quiz"(4) + {"a":1}(7)
		assert_eq!(estimate_message_tokens(&assistant("x", 0)), 3.0);
		assert_eq!(estimate_message_tokens(&json!({ "role": "system", "content": "ab", "sections": { "a": "cd", "b": "efg" }, "toolsAdded": ["t"] })), 3.0);
	}

	#[test]
	fn the_lesson_size_counts_the_model_facing_transcript_and_no_usage() {
		assert_eq!(estimate_tokens(&[user("abcd"), user("abcd")]), 2.0);
		let messages = [user("hello"), assistant("a", 50_000)];
		assert_eq!(lesson_tokens(&messages), estimate_tokens(&to_llm_messages(&messages)), "a reported usage is not the lesson's size");
		assert!(lesson_tokens(&messages) < 100.0);
	}

	#[test]
	fn the_cut_keeps_the_recent_tail_and_its_metadata() {
		let big = "x".repeat(400);
		let note = json!({ "role": "custom", "customType": "plan-block", "content": "", "id": "pb" });
		let messages = [user(&big), assistant(&big, 0), note, user(&big), assistant(&big, 0)];
		// The metadata marker next to the cut stays with the kept tail.
		assert_eq!(compaction_cut_index(&messages, 150.0), 2);
		assert_eq!(compaction_cut_index(&messages, 250.0), 1);
		assert_eq!(compaction_cut_index(&messages, 1_000_000.0), 0);
		assert_eq!(compaction_cut_index(&[], 10.0), 0);
		let kept = json!({ "role": "custom", "customType": "compaction", "details": { "firstKeptMessageId": "u" } });
		assert_eq!(compaction_cut_index(&[user("a"), kept.clone(), user("b")], 1.0), 2);
	}

	#[test]
	fn the_local_summary_cuts_long_messages_and_drops_the_oldest() {
		let summary = local_summary(&[user(&"a".repeat(700)), user("b")], Some("prior"), Some("- [current] A (a)"), None);
		let want = format!("godspeed shortened the earlier part of this session itself; a written summary comes later. Long messages are cut short.\n\n## The plan dependency tree\n- [current] A (a)\n\n## Before that\nprior\n\n## Earlier messages\n\n[LEARNER] {}\u{2026}\n\n[LEARNER] b", "a".repeat(590));
		assert_eq!(summary, want);
		let many: Vec<Json> = (0..60).map(|_| user(&"w".repeat(600))).collect();
		assert!(local_summary(&many, None, None, None).contains("(21 older messages left out)"));
	}

	#[test]
	fn a_long_prior_keeps_newest_local_span_and_never_splits_surrogates() {
		let no_lone_surrogates = |s: &str, label: &str| {
			assert!(s.chars().all(|ch| gs_json::lone::unit_of(ch).is_none()), "broken surrogate pair in {label}");
		};

		// Written summary wrapped in a real compaction marker: strips outer header and keeps opening + ending without splitting emojis.
		let written_marker = new_compaction_marker(&format!("OPENINGa{}bNEWEST", "😀".repeat(5_000)), &json!({}));
		let summary = local_summary(&[user("b")], written_marker["content"].as_str(), None, None);
		let before = &summary[summary.find("## Before that\n").unwrap()..summary.rfind("\n\n## Earlier messages").unwrap()];
		assert!(before.contains("OPENING") && before.contains("NEWEST") && before.contains('\u{2026}'));
		assert!(!before.contains(COMPACTED_HISTORY_HEADER), "outer header is not nested inside ## Before that");
		no_lone_surrogates(before, "written prior");
		assert!(text::len16(before) <= LOCAL_SUMMARY_CHARS / 3 + 40);

		// Emoji, CJK, and LaTeX landing right across the 600-unit (`cut`) and 2,000-unit (`summary_lines`) UTF-16 boundaries.
		let emoji_600 = format!("{}😀漢字$\\sum_{{i=1}}^n x_i$tail", "a".repeat(LOCAL_LINE_CHARS - 11));
		let tool_2000 = format!("{}😀漢字$\\int_0^1 x\\,dx$end", "b".repeat(SUMMARY_TOOL_RESULT_TRUNCATE - 1));
		let tool_msg = json!({ "role": "toolResult", "toolName": "read", "isError": false, "content": tool_2000 });
		let serialized = serialize_for_summary(&[user(&emoji_600), tool_msg.clone()]);
		no_lone_surrogates(&serialized, "serialize_for_summary 2000-unit boundary");
		let local_boundary = local_summary(&[user(&emoji_600), tool_msg], None, None, None);
		no_lone_surrogates(&local_boundary, "local_summary 600-unit boundary");

		// Chained real saved compaction markers over the 8k prior budget: nested `## Before that` bloat drops and header never nests.
		let huge_nested = "n".repeat(8_000);
		let first_raw = local_summary(&[user("span-one-alpha"), user("span-one-omega")], Some(&huge_nested), Some("- [current] A (a)"), None);
		let first_marker = new_compaction_marker(&first_raw, &json!({}));
		let second_raw = local_summary(&[user("span-two-newest")], first_marker["content"].as_str(), Some("- [current] A (a)"), None);
		let second_marker = new_compaction_marker(&second_raw, &json!({}));
		let second_content = second_marker["content"].str_or_empty();
		assert!(second_content.contains("span-one-omega"), "newest span from prior saved local marker survives");
		assert!(!second_content.contains(&"n".repeat(500)), "nested ## Before that bloat is dropped on real saved markers");
		assert_eq!(second_content.matches(COMPACTED_HISTORY_HEADER).count(), 1, "marker header appears exactly once");

		// Fifteen consecutive real saved local compaction markers stay bounded, preserve the previous span, and never nest headers.
		let mut rolling: Option<String> = None;
		for step in 0..15 {
			let span: Vec<Json> = (0..12).map(|j| user(&format!("step-{step}-msg-{j} {}", "q".repeat(400)))).collect();
			let next_raw = local_summary(&span, rolling.as_deref(), Some("- [current] A (a)"), None);
			let next_marker = new_compaction_marker(&next_raw, &json!({}));
			let next_content = next_marker["content"].str_or_empty().to_owned();
			assert!(text::len16(&next_raw) <= LOCAL_SUMMARY_CHARS + 500, "step {step} stayed bounded: {}", text::len16(&next_raw));
			assert_eq!(next_content.matches(COMPACTED_HISTORY_HEADER).count(), 1, "step {step} kept single header");
			if step > 0 {
				assert!(next_content.contains(&format!("step-{}-msg-11", step - 1)), "step {step} kept prior newest span");
			}
			rolling = Some(next_content);
		}

		// An earlier compaction marker inside a span is not serialized as a system note.
		let earlier = json!({ "id": "c", "role": "custom", "customType": "compaction", "content": "an earlier summary", "details": {} });
		assert_eq!(serialize_for_summary(&[user("a"), earlier, user("b")]), "[LEARNER] a\n\n[LEARNER] b");
	}

	/// A lesson whose problem `p1` was posed with `args` and `details` before the message "kept".
	fn posed_lesson(args: &Json, details: &Json) -> Vec<Json> {
		vec![
			json!({ "id": "pose", "role": "assistant", "content": [{ "type": "toolCall", "id": "p1", "name": "problem", "arguments": args.clone() }] }),
			json!({ "id": "ack", "role": "toolResult", "toolCallId": "p1", "toolName": "problem", "details": details.clone(), "isError": false }),
			json!({ "id": "kept", "role": "user", "content": "My first try." }),
		]
	}

	#[test]
	fn the_open_problem_rides_whole_and_within_its_own_limit() {
		let kept = json!("kept");
		let args = json!({ "statement": format!("{} LASTWORDS", "s".repeat(1_500)), "options": [{ "label": "Yes" }, { "label": "No" }], "modelSolution": format!("{} LASTMOVE", "m".repeat(1_500)) });
		let messages = posed_lesson(&args, &json!({ "figure": "<svg></svg>" }));
		let section = open_problem_section(&messages, &kept).expect("a problem is open");
		for part in ["LASTWORDS", "A. Yes\nB. No", "LASTMOVE"] {
			assert!(section.contains(part), "{part} is missing: {section}");
		}
		assert!(!section.contains("<svg"), "the figure's drawing is no use to the teacher");
		assert_eq!(open_problem_section(&messages, &json!("pose")), None, "a pose among the kept messages is there in full");

		let from_page = json!({ "number": "4b", "source": { "fileId": "f_1", "page": 2 }, "modelSolution": "Count." });
		let section = open_problem_section(&posed_lesson(&from_page, &json!({ "text": "Words of the page." })), &kept).unwrap();
		assert!(section.contains("Number: 4b") && section.contains(r#""fileId":"f_1""#) && section.contains("Words of the page."), "{section}");

		let huge = json!({ "statement": format!("FIRST{}", "s".repeat(50_000)), "modelSolution": format!("{}LASTMOVE", "m".repeat(50_000)) });
		let section = open_problem_section(&posed_lesson(&huge, &Json::Null), &kept).unwrap();
		assert!(section.contains("FIRST") && section.contains("LASTMOVE") && text::len16(&section) < 2 * OPEN_PART_CHARS + 300, "{}", text::len16(&section));
	}

	#[test]
	fn every_open_question_rides_with_the_letters_on_screen_and_within_one_limit() {
		let call = |id: &str, name: &str, arguments: Json| json!({ "type": "toolCall", "id": id, "name": name, "arguments": arguments });
		let options = json!([{ "label": "One" }, { "label": "Two" }, { "label": "Three" }]);
		let quiz = json!({ "question": "Which is even?", "options": options.clone(), "correctAnswer": "Two" });
		let ask = json!({ "question": "Which topic?", "options": options });
		// A call id that would move these options, so that the letters tell whether they were shuffled.
		let moves = |name: &str, args: &Json| (0..).map(|n| format!("{name}{n}")).find(|id| shown_options_note(args, Some(id)) != shown_options_note(args, None)).unwrap();
		let (quiz_id, ask_id) = (moves("quiz", &quiz), moves("ask", &ask));
		let messages = [
			json!({ "id": "asked", "role": "assistant", "content": [
				call("e0", "explain", json!({ "question": "ANSWERED", "correctAnswer": "x" })),
				call(&quiz_id, "quiz", quiz.clone()),
				call(&ask_id, "ask_user_question", ask),
				call("e1", "explain", json!({ "question": "Why?", "details": "In one line.", "correctAnswer": "Because." })),
			] }),
			json!({ "id": "r0", "role": "toolResult", "toolCallId": "e0", "isError": false }),
			json!({ "id": "kept", "role": "user", "side": true, "content": "What is even?" }),
		];
		let section = open_question_section(&messages, &json!("kept")).expect("questions are open");
		let right = resolve_choices(&quiz, Some(&quiz_id)).right[0];
		for part in [shown_options_note(&quiz, Some(&quiz_id)).unwrap(), format!("not seen:\n{}\n", choice_letter(right)), "A. One\nB. Two\nC. Three".to_owned(), "Why?\n\nIn one line.".to_owned(), "Because.".to_owned()] {
			assert!(section.contains(&part), "{part} is missing: {section}");
		}
		assert!(!section.contains("ANSWERED"), "{section}");
		assert_eq!(open_question_section(&messages, &json!("asked")), None, "a question among the kept messages is there in full");
		let typed_past = [&messages[..2], &[json!({ "id": "kept", "role": "user", "content": "Something else." })]].concat();
		assert_eq!(open_question_section(&typed_past, &json!("kept")), None);

		let long = |id: &str| call(id, "explain", json!({ "question": "q".repeat(50_000), "correctAnswer": "c".repeat(50_000) }));
		let huge = [json!({ "id": "asked", "role": "assistant", "content": [long("e1"), long("e2")] }), messages[2].clone()];
		let size = text::len16(&open_question_section(&huge, &json!("kept")).unwrap());
		assert!(size < 2 * OPEN_PART_CHARS + 400, "{size}");
	}

	#[test]
	fn an_old_copy_of_the_open_problem_goes_at_the_next_cut() {
		let section = open_problem_section(&posed_lesson(&json!({ "statement": "Prove it.\n\n## Part one", "modelSolution": "SECRET" }), &Json::Null), &json!("kept")).unwrap();
		let local = local_summary(&[user("first span")], None, Some("- [current] A (a)"), Some(&section));
		assert_eq!(local.matches("SECRET").count(), 1);
		let written = format!("## The current moment\nHe works on it.\n\n{section}");
		for (prior, keeps) in [(local, "first span"), (written, "He works on it.")] {
			let marker = new_compaction_marker(&prior, &json!({ "firstKeptMessageId": "a" }));
			let next = local_summary(&[user("b")], marker["content"].as_str(), None, None);
			assert!(next.contains(keeps) && !next.contains("SECRET") && !next.contains(OPEN_PROBLEM_HEADING), "{next}");
			assert_eq!(local_summary(&[user("b")], marker["content"].as_str(), None, Some(&section)).matches("SECRET").count(), 1, "still open: one copy");
			let messages = [json!({ "id": "a", "role": "user", "content": "a" }), marker, json!({ "id": "b", "role": "user", "content": "b" })];
			let second = json!({ "id": "k2", "details": { "firstKeptMessageId": "b" } });
			let all = [&messages[..], std::slice::from_ref(&second)].concat();
			let told = compaction_span(&all, &second).unwrap().prior_summary.unwrap();
			assert!(told.contains(keeps) && !told.contains("SECRET"), "the summary's writer reads no old copy: {told}");
		}
	}

	#[test]
	fn the_span_runs_from_the_previous_boundary() {
		let marker = |id: &str, kept: &str| json!({ "id": id, "role": "custom", "customType": "compaction", "content": format!("s{id}"), "details": { "firstKeptMessageId": kept } });
		let m = |id: &str| json!({ "id": id, "role": "user", "content": id });
		let messages = [m("a"), m("b"), marker("k1", "b"), m("c"), marker("k2", "c")];
		let span = compaction_span(&messages, &messages[4]).unwrap();
		assert_eq!((span.span.to_vec(), span.prior_summary), (messages[1..3].to_vec(), Some("sk1".to_owned())));
		assert!(compaction_span(&messages, &marker("k9", "a")).is_none());
	}

	#[test]
	fn the_marker_carries_header_and_summary() {
		let marker = new_compaction_marker("  summary \n", &json!({ "firstKeptMessageId": "m1", "tokensBefore": 5, "at": "t" }));
		assert_eq!(marker["content"].as_str().map(|c| c.ends_with("\n\nsummary")), Some(true));
		assert_eq!(marker.as_obj().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["id", "role", "customType", "content", "display", "details", "timestamp"]);
	}

	#[test]
	fn the_summary_input_is_labeled_and_cut() {
		let long = "y".repeat(2_500);
		let messages = [
			user("hi"),
			assistant("sure", 0),
			json!({ "role": "toolResult", "toolName": "quiz", "isError": true, "content": long }),
			json!({ "role": "custom", "customType": "plan-block", "content": "p" }),
			json!({ "role": "custom", "customType": "x", "content": "note", "attachments": [{ "type": "text", "text": "att" }] }),
		];
		let text = serialize_for_summary(&messages);
		let parts: Vec<&str> = text.split("\n\n").collect();
		assert_eq!(parts[0], "[LEARNER] hi");
		assert_eq!(parts[1], "[TUTOR] sure\n(tool call quiz: {\"a\":1})");
		assert!(parts[2].starts_with("[RESULT for quiz (error)] yyy"));
		assert!(parts[2].ends_with("y\u{2026}[truncated]"));
		assert_eq!(parts[3], "[SYSTEM NOTE] note\natt");
		assert_eq!(parts.len(), 4);
	}

	#[test]
	fn ui_only_markers_never_reach_the_agent_and_app_notes_do() {
		let big = "x".repeat(400);
		let marker = |custom_type: &str, content: &str| json!({ "role": "custom", "customType": custom_type, "content": content, "id": custom_type });
		let messages = [
			user(&big),
			marker("keep-going", ""),
			marker("problem-dismissed", ""),
			marker("plan-block", ""),
			marker("app-note", "[Resumed] He came back to this session after a stop."),
			marker("opener-answer", "[Opener] Cross-validation: he skipped it."),
		];
		let text = serialize_for_summary(&messages);
		assert_eq!(text.split("\n\n").collect::<Vec<_>>()[1..], ["[SYSTEM NOTE] [Resumed] He came back to this session after a stop.", "[SYSTEM NOTE] [Opener] Cross-validation: he skipped it."]);
		// Keep going is metadata like a plan block: never a cut point, kept with the tail. A note is a cut point.
		let kept = [user(&big), assistant(&big, 0), marker("keep-going", ""), user(&big), assistant(&big, 0)];
		assert_eq!(compaction_cut_index(&kept, 150.0), 2);
		let noted = [user(&big), assistant(&big, 0), marker("app-note", &big), assistant(&big, 0)];
		assert_eq!(compaction_cut_index(&noted, 150.0), 2);
	}

	#[test]
	fn the_plan_tree_renders_with_derived_statuses() {
		let tree = json!({ "nodes": [{ "id": "a", "title": "A", "summary": "first" }, { "id": "b", "title": "B" }], "edges": [{ "from": "a", "to": "b" }, { "from": "a", "to": "zz" }] });
		let call = json!({ "role": "assistant", "content": [{ "type": "toolCall", "name": "quiz", "arguments": { "nodeId": "a" } }] });
		assert_eq!(plan_tree_to_text(Some(&tree), &[call]).unwrap(), "- [current] A (a) \u{2014} first\n- [upcoming] B (b)\n- A \u{2192} B (a \u{2192} b)");
		assert_eq!(plan_tree_to_text(Some(&json!({ "nodes": [], "edges": [] })), &[]), None);
		assert_eq!(plan_tree_to_text(None, &[]), None);
	}

	#[test]
	fn prompts_embed_the_transcript_and_plan() {
		let teach = build_compaction_prompt("SPAN", Some("- plan"));
		assert!(teach.contains("## The plan dependency tree\nReproduce the session's current plan tree verbatim from the structure below \u{2014} do not drop nodes, edges, or statuses.\n\n- plan\n\n## The current moment"));
		assert!(teach.ends_with("TRANSCRIPT TO SUMMARIZE:\n\nSPAN"));
		assert!(build_compaction_prompt("S", None).contains("No plan tree exists in this session (nothing was persisted)."));
	}

	/// Golden outputs from the published pi-coding-agent 1.4.0 findCutPoint and estimateTokens
	/// helpers, run on synthetic messages (compaction.js SHA256
	/// f51e78ef1da66b5803fc91e185f07b968f8f989ab9326b7744958416aad3f6f6). Change them only together
	/// with a deliberate re-port of that library.
	mod published_cases {
		use gs_json::{Json, json, stringify};

		use super::super::*;

		fn user_chars(chars: usize) -> Json {
			json!({ "role": "user", "content": "u".repeat(chars) })
		}

		fn assistant_chars(chars: usize) -> Json {
			json!({ "role": "assistant", "content": [{ "type": "text", "text": "a".repeat(chars) }] })
		}

		fn call_chars(chars: usize) -> Json {
			json!({ "role": "assistant", "content": [{ "type": "text", "text": "a".repeat(chars) }, { "type": "toolCall", "name": "quiz", "arguments": {}, "id": "c" }] })
		}

		fn result_chars(chars: usize) -> Json {
			json!({ "role": "toolResult", "content": [{ "type": "text", "text": "r".repeat(chars) }], "toolCallId": "c", "toolName": "quiz", "isError": false })
		}

		fn image() -> Json {
			json!({ "role": "user", "content": [{ "type": "image", "data": "fixture", "mimeType": "image/png" }] })
		}

		fn metadata() -> Json {
			json!({ "role": "custom", "customType": "plan-block", "content": "invisible".repeat(1000), "display": false, "details": {} })
		}

		#[test]
		fn the_cut_and_the_estimate_match_the_published_boundaries() {
			type Case = (&'static str, Vec<Json>, f64, usize, Vec<f64>);
			let cases: Vec<Case> = vec![
				("exact threshold", vec![user_chars(40), user_chars(40), user_chars(40)], 20.0, 1, vec![10.0, 10.0, 10.0]),
				("under budget", vec![user_chars(4), assistant_chars(4)], 20.0, 0, vec![1.0, 1.0]),
				("split turn", vec![user_chars(400), assistant_chars(40), assistant_chars(40)], 15.0, 1, vec![100.0, 10.0, 10.0]),
				("completed result boundary", vec![user_chars(400), call_chars(4), result_chars(400), user_chars(40)], 30.0, 3, vec![100.0, 3.0, 100.0, 10.0]),
				("oversized trailing result", vec![user_chars(400), user_chars(40), call_chars(4), result_chars(400)], 30.0, 2, vec![100.0, 10.0, 3.0, 100.0]),
				("multiple trailing results", vec![user_chars(400), call_chars(4), result_chars(200), result_chars(200)], 30.0, 1, vec![100.0, 3.0, 50.0, 50.0]),
				("image allowance", vec![user_chars(400), image(), user_chars(40)], 1000.0, 1, vec![100.0, 1200.0, 10.0]),
				("empty trailing text", vec![user_chars(400), assistant_chars(0), user_chars(0)], 30.0, 0, vec![100.0, 0.0, 0.0]),
				("pending call", vec![user_chars(400), user_chars(400), call_chars(4)], 10.0, 1, vec![100.0, 100.0, 3.0]),
			];
			for (name, messages, budget, cut, tokens) in cases {
				assert_eq!(compaction_cut_index(&messages, budget), cut, "{name}");
				assert_eq!(messages.iter().map(estimate_message_tokens).collect::<Vec<_>>(), tokens, "{name}");
			}
			let with_metadata = [user_chars(400), metadata(), assistant_chars(40), metadata(), user_chars(40)];
			assert_eq!(compaction_cut_index(&with_metadata, 15.0), 1, "adjacent invisible metadata stays with the cut");
			assert_eq!(KEEP_RECENT_TOKENS, 20_000.0);
		}

		#[test]
		fn a_chained_cut_ignores_the_previous_summary_and_the_discarded_prefix() {
			let kept = json!({ "id": "kept", "role": "user", "content": "u".repeat(40) });
			let marker = new_compaction_marker(&"summary".repeat(100_000), &json!({ "firstKeptMessageId": "kept", "tokensBefore": 100_000, "at": "fixture" }));
			let messages = [user_chars(400_000), kept, assistant_chars(40), marker, user_chars(40)];
			assert_eq!(compaction_cut_index(&messages, 100.0), 1, "retained tail fits; no progress");
			assert_eq!(compaction_cut_index(&messages, 15.0), 2, "old summary does not consume the kept-tail budget");
		}

		#[test]
		fn opaque_signatures_stay_unmeasured_and_the_system_and_image_allowances_match() {
			let signed = json!({ "role": "assistant", "content": [{ "type": "thinking", "thinking": "", "thinkingSignature": "opaque".repeat(100_000) }] });
			assert_eq!(estimate_message_tokens(&signed), 0.0);
			assert_eq!(signed["content"][0]["thinkingSignature"].as_str().map(str::len), Some(600_000));
			let tools_added = json!([{ "name": "fixture" }]);
			let system = json!({ "role": "system", "content": [{ "type": "image", "data": "fixture", "mimeType": "image/png" }], "sections": { "a": "abcd" }, "toolsAdded": tools_added.clone() });
			assert_eq!(estimate_message_tokens(&system), ((4800 + 4 + stringify(&tools_added).len()) as f64 / 4.0).ceil());
		}
	}
}
