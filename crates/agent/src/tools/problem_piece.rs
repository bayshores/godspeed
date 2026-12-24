//! What the tools that pose a problem share when it is shown as a piece of a page: the `source`
//! the teacher writes, and the result that carries the piece.

use gs_base::text;
use gs_core::session::schema::{integer, object, string, string_min};
use gs_engine::turn::messages::text_block;
use gs_json::Json;

/// Why a call with neither is refused.
pub(super) const NO_STATEMENT: &str = "give the statement, or a source to show the page itself";

/// The most of a piece's words the teacher reads back, in UTF-16 units.
const TEXT_MAX: i64 = 8000;

/// The `source` field: where a problem is printed. In homework the file may be left out.
/// The `source` schema; `default_file` says which file a source without `fileId` is in, and
/// without one `fileId` is required.
pub(super) fn source_field(default_file: Option<&str>) -> Json {
	let file_id = format!("The space file the problem is printed in (a PDF).{}", default_file.map(|d| format!(" Left out: {d}")).unwrap_or_default());
	let required: &[&str] = if default_file.is_some() { &["page", "starts"] } else { &["fileId", "page", "starts"] };
	object(
		required,
		vec![
			("fileId", string(&file_id)),
			("page", integer(1, "The page the problem starts on.")),
			("starts", string_min(1, "The problem's first words exactly as the page prints them: plain words before any math, one line's worth.")),
			("ends", string_min(1, "The first words of what is printed right after the problem. Nothing printed after it: leave ends out and give endPage.")),
			("endPage", integer(1, "The page the problem ends on, for one with nothing to name in ends, also when that is the page it starts on. Words are not looked for on a scan, so a problem that goes on over its next page always needs endPage.")),
		],
	)
}

/// The words the teacher typed for a problem, when there are any.
pub(super) fn typed(value: &Json) -> Option<&str> {
	value.as_str().filter(|words| !words.trim().is_empty())
}

/// `result` shown as the page's own piece: `shown` (`{ piece, text }`) rides as its details, and the
/// teacher reads the piece's words after the usual line.
pub(super) fn with_piece(mut result: Json, shown: &Json) -> Json {
	let words = shown["text"].str_or_empty();
	if !words.is_empty() {
		let first = result["content"][0]["text"].str_or_empty();
		let mut said = format!("{first}\nThe problem as the file prints it:\n{}", text::slice16(words, 0, Some(TEXT_MAX)));
		if gs_pdf::may_hold_broken_formulas(words) {
			said.push_str("\nFormulas in this text may read broken. The learner sees the page itself.");
		}
		if let Some(obj) = result.as_obj_mut() {
			obj.insert("content", vec![text_block(&said)]);
		}
	}
	// A scan has no words to find a problem by, so the learner gets its pages whole.
	let parts = shown["piece"]["parts"].items();
	let whole = parts.first().is_some_and(|part| part["crop"].items().iter().map(|side| side.as_f64()).eq([Some(0.0), Some(0.0), Some(1.0), Some(1.0)]));
	if whole && shown["piece"]["mark"].is_null() {
		let first = result["content"][0]["text"].str_or_empty().to_owned();
		let seen = if parts.len() == 1 { "The page is a scan, so the learner sees all of it. Say which problem on it is theirs." } else { "The pages are a scan, so the learner sees all of them. Say which problem on them is theirs." };
		if let Some(obj) = result.as_obj_mut() {
			obj.insert("content", vec![text_block(&format!("{first}\n{seen}"))]);
		}
	}
	if let Some(obj) = result.as_obj_mut() {
		obj.insert("details", shown.clone());
	}
	result
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn the_piece_rides_the_result_and_its_words_follow_the_first_line() {
		let result = json!({ "content": [text_block("Problem posed.")], "details": null, "terminate": true });
		let shown = json!({ "piece": { "fileId": "f" }, "text": "1. First problem" });
		let out = with_piece(result.clone(), &shown);
		assert_eq!(out["content"][0]["text"].str_or_empty(), "Problem posed.\nThe problem as the file prints it:\n1. First problem");
		assert_eq!(out["details"], shown);
		assert_eq!(out["terminate"], Json::Bool(true));
		let broken = with_piece(result.clone(), &json!({ "piece": {}, "text": "w = \u{25a0} L" }));
		assert!(broken["content"][0]["text"].str_or_empty().ends_with("The learner sees the page itself."));
		let long = with_piece(result.clone(), &json!({ "piece": {}, "text": "x".repeat(9000) }));
		assert_eq!(text::len16(long["content"][0]["text"].str_or_empty()), "Problem posed.\nThe problem as the file prints it:\n".len() + 8000);
		let scan = with_piece(result, &json!({ "piece": { "parts": [{ "page": 3, "crop": [0, 0, 1, 1], "aspect": 0.77 }] }, "text": "" }));
		assert_eq!(scan["content"][0]["text"].str_or_empty(), "Problem posed.\nThe page is a scan, so the learner sees all of it. Say which problem on it is theirs.");
	}

	#[test]
	fn a_scan_over_two_pages_is_said_to_show_both() {
		let page = |page: u32| json!({ "page": page, "crop": [0, 0, 1, 1], "aspect": 0.77 });
		let out = with_piece(json!({ "content": [text_block("Problem posed.")] }), &json!({ "piece": { "parts": [page(3), page(4)] }, "text": "" }));
		assert_eq!(out["content"][0]["text"].str_or_empty(), "Problem posed.\nThe pages are a scan, so the learner sees all of them. Say which problem on them is theirs.");
	}
}
