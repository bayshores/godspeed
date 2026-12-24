//! What every server-side tool shares: the per-call timeout
//! and abort guard, the result mapping and the fixed results of the question, problem and
//! conclude tools.

use std::future::Future;

use gs_base::clock;
use gs_core::contracts::chat::{STUDY_TOPIC_END_ACK_TEXT, conclude_ack_text};
use gs_core::session::question_core::shown_options_note;
use gs_json::{Json, json, stringify};
use gs_runtime::Part;

use super::messages::text_block;
use super::tool::ToolContext;

/// The single output ceiling for every godspeed tool answer sent to the agent. Keeps every MCP
/// tool result well below Claude Code's token spill threshold while leaving room for the notice.
pub const TOOL_RESULT_MAX_CHARS: usize = 30_000;

/// The same ceiling in UTF-8 bytes. Codex measures an answer in bytes: past 40,000 it keeps the
/// head and the tail and drops the middle without a word, which Chinese or Japanese text reaches
/// well inside the character limit.
pub const TOOL_RESULT_MAX_BYTES: usize = 39_500;

/// How much of the two ceilings a text takes.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct TextSize {
	pub chars: usize,
	pub bytes: usize,
}

impl TextSize {
	/// The most one answer may take.
	pub const ANSWER: TextSize = TextSize { chars: TOOL_RESULT_MAX_CHARS, bytes: TOOL_RESULT_MAX_BYTES };

	pub fn of(text: &str) -> TextSize {
		TextSize { chars: text.chars().count(), bytes: text.len() }
	}

	pub fn fits(self, room: TextSize) -> bool {
		self.chars <= room.chars && self.bytes <= room.bytes
	}

	/// What is left of this room once `taken` is out of it.
	pub fn less(self, taken: TextSize) -> TextSize {
		TextSize { chars: self.chars.saturating_sub(taken.chars), bytes: self.bytes.saturating_sub(taken.bytes) }
	}
}

impl std::ops::Add for TextSize {
	type Output = TextSize;

	fn add(self, more: TextSize) -> TextSize {
		TextSize { chars: self.chars + more.chars, bytes: self.bytes + more.bytes }
	}
}

/// Builds the standard truncation notice for an oversized tool answer of `total` `units`.
fn truncation_notice(limit: usize, units: &str, total: usize) -> String {
	format!("\n\n[Truncated at {limit} {units} ({total} total). Narrow the call (for example with name, glob, query, path, or limit) or page with offset, page, or passage_id.]")
}

/// Slices `text` to what fits in `room`, on a valid UTF-8 boundary, preferring a nearby newline so line-based lists do not split mid-line.
fn slice_to_budget(text: &str, room: TextSize) -> &str {
	let raw_cut = text.char_indices().nth(room.chars).map_or(text.len(), |(i, _)| i).min(text.floor_char_boundary(room.bytes));
	if raw_cut == text.len() {
		return text;
	}
	let mut snap_floor = raw_cut.saturating_sub(400).max(raw_cut / 2);
	while snap_floor < raw_cut && !text.is_char_boundary(snap_floor) {
		snap_floor += 1;
	}
	let cut = text[snap_floor..raw_cut].rfind('\n').map_or(raw_cut, |offset| snap_floor + offset);
	&text[..cut]
}

/// Tracks the room left while capping a tool reply to `TOOL_RESULT_MAX_CHARS` and
/// `TOOL_RESULT_MAX_BYTES`.
struct TextBudget {
	notice: String,
	room: TextSize,
	truncated: bool,
}

impl TextBudget {
	/// Starts a budget only when the combined texts exceed a ceiling. Checks byte length first so
	/// replies already within the ASCII ceiling skip UTF-8 character counting.
	fn for_texts<'a>(texts: impl Iterator<Item = &'a str> + Clone) -> Option<TextBudget> {
		let total_bytes: usize = texts.clone().map(str::len).sum();
		if total_bytes <= TOOL_RESULT_MAX_CHARS {
			return None;
		}
		let total_chars: usize = texts.map(|text| text.chars().count()).sum();
		let notice = if total_chars > TOOL_RESULT_MAX_CHARS {
			truncation_notice(TOOL_RESULT_MAX_CHARS, "characters", total_chars)
		} else if total_bytes > TOOL_RESULT_MAX_BYTES {
			truncation_notice(TOOL_RESULT_MAX_BYTES, "bytes", total_bytes)
		} else {
			return None;
		};
		let room = TextSize::ANSWER.less(TextSize::of(&notice));
		Some(TextBudget { notice, room, truncated: false })
	}

	/// Keeps `text` if it fits inside the remaining budget, slices and appends the notice once the
	/// ceiling is reached, and drops trailing pieces after truncation.
	fn take(&mut self, text: &str) -> Option<String> {
		if self.truncated {
			return None;
		}
		let size = TextSize::of(text);
		if size.fits(self.room) {
			self.room = self.room.less(size);
			Some(text.to_owned())
		} else {
			self.truncated = true;
			Some(format!("{}{}", slice_to_budget(text, self.room), self.notice))
		}
	}
}

/// Keeps a tool answer within the two ceilings, slicing on a UTF-8 character boundary (preferring a
/// nearby newline) and ending with a clear line saying how to narrow or page the call.
pub fn cap_tool_text(text: &str) -> String {
	let Some(mut budget) = TextBudget::for_texts(std::iter::once(text)) else { return text.to_owned() };
	budget.take(text).unwrap_or_default()
}

/// Applies the two ceilings across all text parts of one MCP tool reply while preserving
/// any image attachments.
pub(crate) fn cap_tool_parts(parts: Vec<Part>) -> Vec<Part> {
	let Some(mut budget) = TextBudget::for_texts(parts.iter().filter_map(|part| match part {
		Part::Text(text) => Some(text.as_str()),
		Part::Image { .. } => None,
	})) else {
		return parts;
	};
	parts
		.into_iter()
		.filter_map(|part| match part {
			Part::Image { .. } => Some(part),
			Part::Text(text) => budget.take(&text).map(Part::Text),
		})
		.collect()
}

/// Applies the two ceilings across all text blocks in a JSON MCP `content` array while
/// preserving any non-text blocks.
pub fn cap_content_blocks(blocks: Vec<Json>) -> Vec<Json> {
	let Some(mut budget) = TextBudget::for_texts(blocks.iter().filter(|block| block["type"].as_str() == Some("text")).map(|block| block["text"].str_or_empty())) else {
		return blocks;
	};
	blocks
		.into_iter()
		.filter_map(|block| if block["type"].as_str() != Some("text") { Some(block) } else { budget.take(block["text"].str_or_empty()).map(|text| text_block(&text)) })
		.collect()
}

/// A call that runs longer is aborted: the run's abort only lands between steps, so a stuck
/// local tool would otherwise hold the turn.
const TOOL_TIMEOUT_MS: i64 = 30_000;

/// How long an aborted or timed-out call may take to return its partial result (the fs tools
/// check the abort per file) before it is dropped.
const TOOL_ABORT_GRACE_MS: i64 = 250;

/// pi's tool execute for a tool body: runs `run` under the guard (the run's abort plus the
/// timeout, as `ctx.abort` of the context it gets) and maps its value with `to_tool_result`.
/// The body's `Err` and the guard's own failures reach the model as error results.
pub async fn server_execute<F, Fut>(tool_name: &str, ctx: ToolContext, run: F) -> Result<Json, String>
where
	F: FnOnce(ToolContext) -> Fut,
	Fut: Future<Output = Result<Json, String>>,
{
	let guard = ctx.abort.child();
	let body = run(ToolContext { tool_call_id: ctx.tool_call_id.clone(), abort: guard.clone() });
	tokio::pin!(body);
	let stopped = async {
		tokio::select! {
			() = guard.aborted() => {}
			() = clock::sleep(TOOL_TIMEOUT_MS) => guard.abort(),
		}
	};
	let value = tokio::select! {
		biased;
		value = &mut body => value,
		() = stopped => tokio::select! {
			biased;
			value = &mut body => value,
			() = clock::sleep(TOOL_ABORT_GRACE_MS) => Err(if ctx.abort.is_aborted() {
				"Operation aborted".to_owned()
			} else {
				format!("Tool \"{tool_name}\" timed out after {}s — the result was discarded", TOOL_TIMEOUT_MS / 1000)
			}),
		},
	}?;
	Ok(to_tool_result(&value))
}

/// A tool body's value as pi's result: a string goes to the model as it is, anything else as
/// JSON with the value as `details`; an object with a string `text` is an image result (see
/// `ImageFileResult`).
pub fn to_tool_result(value: &Json) -> Json {
	if let Some(text) = value["text"].as_str().filter(|_| value.as_obj().is_some()) {
		let mut content = vec![text_block(&cap_tool_text(text))];
		content.extend(value["images"].items().iter().map(|img| json!({ "type": "image", "data": img["data"].clone(), "mimeType": img["mimeType"].clone() })));
		return json!({ "content": content, "details": value["details"].clone() });
	}
	let text = cap_tool_text(&value.as_str().map_or_else(|| stringify(value), str::to_owned));
	json!({ "content": [text_block(&text)], "details": value.clone() })
}

/// One image a tool shows the model.
pub struct Image {
	pub data: String,
	pub mime_type: String,
}

/// A tool result with images (the read tool reading a picture): `to_tool_result` turns it into
/// a text part plus image parts, and `details` goes to the record untouched.
pub struct ImageFileResult {
	pub text: String,
	pub images: Vec<Image>,
	pub details: Option<Json>,
}

impl From<ImageFileResult> for Json {
	fn from(r: ImageFileResult) -> Json {
		let images: Vec<Json> = r.images.into_iter().map(|i| json!({ "data": i.data, "mimeType": i.mime_type })).collect();
		let mut v = json!({ "text": r.text, "images": images });
		if let Some(details) = r.details
			&& let Some(obj) = v.as_obj_mut()
		{
			obj.insert("details", details);
		}
		v
	}
}

/// The authoring-failure result: an error the model retries, with the problems kept as
/// `details` for the record and the window.
pub fn invalid_input_result(tool_name: &str, problems: &[String]) -> Json {
	let listed: Vec<String> = problems.iter().map(|p| format!("- {p}")).collect();
	json!({
		"content": [text_block(&format!("Invalid tool input for tool \"{tool_name}\":\n{}", listed.join("\n")))],
		"isError": true,
		"details": { "tool": tool_name, "problems": problems },
	})
}

/// The question tools' placeholder (quiz, ask_user_question): never saved; the learner's
/// answer arrives as this call's result. It ends a batch of questions.
pub fn question_result() -> Json {
	json!({
		"content": [text_block("Question posed — the turn ends here; the learner's graded answer arrives as this call's result.")],
		"details": null,
		"terminate": true,
	})
}

/// The practice pose's result: saved, since the learner's work arrives as messages (`arrives`
/// says how). A choice problem's names the letter each of its options has on the learner's screen.
pub fn problem_result(arrives: &str, input: &Json) -> Json {
	let letters = shown_options_note(input, None).map(|options| format!("\n{options}")).unwrap_or_default();
	json!({
		"content": [text_block(&format!("Problem posed — the turn ends here; {arrives}{letters}"))],
		"details": null,
		"terminate": true,
	})
}

/// The conclude ack for the call's `outcome`: not terminating, so the agent can add closing words
/// and go on, unless the learner gave the problem up.
pub fn conclude_result(outcome: &Json) -> Json {
	json!({ "content": [text_block(conclude_ack_text(outcome, false))], "details": null })
}

/// The study conclude's ack: a topic end (`topic_stop`, which rides `details`) gets its own
/// text, so the agent never reads "END YOUR TURN" and "call topic_done" in one result. A folder
/// chat's (`in_folder`) says where its terminal shows the solution.
pub fn study_conclude_result(topic_stop: Option<Json>, outcome: &Json, in_folder: bool) -> Json {
	match topic_stop {
		Some(stop) => json!({ "content": [text_block(STUDY_TOPIC_END_ACK_TEXT)], "details": { "stop": stop } }),
		None => json!({ "content": [text_block(conclude_ack_text(outcome, in_folder))], "details": null }),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn cap_tool_text_passes_short_text_through_and_cuts_long_multibyte_text_cleanly() {
		let exact = "a".repeat(TOOL_RESULT_MAX_CHARS);
		assert_eq!(cap_tool_text(&exact), exact);

		// Multi-byte UTF-8 (accented characters and 4-byte emoji) must never panic or split a char,
		// including when a 4-byte emoji lands directly across byte 29,999..30,002 or char 29,999..30,002.
		let multibyte = "é🎉".repeat(TOOL_RESULT_MAX_CHARS);
		let capped = cap_tool_text(&multibyte);
		assert!(capped.chars().count() <= TOOL_RESULT_MAX_CHARS, "got {} chars", capped.chars().count());
		assert!(capped.contains("[Truncated at 30000 characters"), "{capped}");
		assert!(capped.contains("Narrow the call"), "{capped}");
		assert_eq!(cap_tool_text(&capped), capped, "capping is idempotent");

		let emoji_at_byte_edge = format!("{}🎉{}", "a".repeat(29_999), "b".repeat(500));
		let capped_byte_edge = cap_tool_text(&emoji_at_byte_edge);
		assert!(capped_byte_edge.chars().count() <= TOOL_RESULT_MAX_CHARS);
		assert!(capped_byte_edge.contains("[Truncated at 30000 characters"));

		let emoji_at_char_edge = format!("{}🎉🎉🎉", "a".repeat(29_998));
		let capped_char_edge = cap_tool_text(&emoji_at_char_edge);
		assert!(capped_char_edge.chars().count() <= TOOL_RESULT_MAX_CHARS);
		assert!(capped_char_edge.contains("[Truncated at 30000 characters"));
	}

	/// 25,000 characters of Japanese are 75,000 bytes, of which Codex would drop the middle.
	#[test]
	fn a_long_answer_in_japanese_is_cut_with_a_notice_before_codex_cuts_it_without_one() {
		let answer = "行列の固有値を求める\n".repeat(25_000 / 11);
		assert!(answer.chars().count() <= TOOL_RESULT_MAX_CHARS);
		let capped = cap_tool_text(&answer);
		assert!(capped.len() <= TOOL_RESULT_MAX_BYTES, "got {} bytes", capped.len());
		let (head, notice) = capped.split_once("\n\n[Truncated at 39500 bytes (").expect("the notice names the limit");
		assert!(head.len() > 38_000 && head.ends_with("固有値を求める"), "cut far short of the limit or inside a line: {}", head.len());
		assert!(notice.contains("Narrow the call"));
		assert_eq!(cap_tool_text(&capped), capped, "capping is idempotent");
	}

	#[test]
	fn cap_content_blocks_caps_combined_json_blocks_and_preserves_images() {
		let image = json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" });
		let blocks = vec![text_block(&"x".repeat(29_950)), text_block(&"y".repeat(500)), image.clone()];
		let capped = cap_content_blocks(blocks);
		let text_chars: usize = capped.iter().filter(|b| b["type"].as_str() == Some("text")).map(|b| b["text"].str_or_empty().chars().count()).sum();
		assert!(text_chars <= TOOL_RESULT_MAX_CHARS, "{text_chars}");
		assert!(capped.iter().any(|b| b["text"].str_or_empty().contains("[Truncated at 30000 characters")));
		assert!(capped.contains(&image));
	}

	#[test]
	fn cap_tool_text_snaps_to_a_nearby_newline_when_available() {
		let line = "item ".repeat(10);
		let many_lines = vec![line; 1000].join("\n");
		let capped = cap_tool_text(&many_lines);
		let (head, notice) = capped.split_once("\n\n[Truncated at ").unwrap();
		assert!(head.ends_with("item "), "snapped cleanly at a line break: {:?}", &head[head.len().saturating_sub(20)..]);
		assert!(notice.contains("Narrow the call"));
		assert!(capped.chars().count() <= TOOL_RESULT_MAX_CHARS);
	}

	#[test]
	fn cap_tool_parts_caps_combined_text_and_keeps_images() {
		let image = Part::Image { mime: "image/png".to_owned(), base64: "AAAA".to_owned() };
		let parts = vec![Part::Text("x".repeat(29_950)), Part::Text("y".repeat(500)), image.clone()];
		let capped = cap_tool_parts(parts);
		let text_chars: usize = capped
			.iter()
			.map(|part| match part {
				Part::Text(t) => t.chars().count(),
				Part::Image { .. } => 0,
			})
			.sum();
		assert!(text_chars <= TOOL_RESULT_MAX_CHARS, "{text_chars}");
		assert!(capped.iter().any(|part| matches!(part, Part::Text(t) if t.contains("[Truncated at 30000 characters"))));
		assert!(capped.contains(&image));
	}
}
