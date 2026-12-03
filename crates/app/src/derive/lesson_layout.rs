//! Pure layout and projection models for the lesson page, matching `docs/architecture/05.2-the-lesson-page.md`:
//! - `turn_place`: where the turn stands (`Left` problem card, `Pinned` strip, `Beside`, `Under`)
//! - `problem_card_w`: the problem card's width beside the lesson sheet
//! - `problem_folded`: whether the pinned strip is folded
//! - `step_sheets`: grouping chat messages into step and problem sheets with hanging labels
//! - `problem_message`: formatting picked problem choices and optional work text for Send
//! - `themed_figure` & `figure_size`: recoloring teacher-drawn SVG figures into Quiet's palette

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_json::Json;

use crate::derive::lesson::letter;
use crate::derive::talk_floor::{TALK_MIN_H, piece_cap};

/// Room width from which the lesson lays its sheets side by side.
pub(crate) const WIDE_ROOM: f32 = 1000.0;
/// The most lines of the current part a folded strip shows.
const FOLD_LINES: usize = 4;
/// The least height the open strip's problem gets.
pub(crate) const OPEN_MIN: f32 = 96.0;
/// Gap between sheets side by side, as on the Ask page.
pub(crate) const SHEETS_GAP: f32 = 24.0;
/// The problem card's share of the sheets' width, and its narrowest and widest.
const CARD_SHARE: f32 = 0.34;
const CARD_MIN_W: f32 = 360.0;
const CARD_MAX_W: f32 = 520.0;
/// The strip, open, takes at most this share of the sheets' height.
const STRIP_SHARE: f32 = 0.6;

/// Where the turn's task stands on the lesson page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnPlace {
	/// Wide room with a question waiting: the turn's own sheet beside the reading sheet.
	Beside,
	/// Wide room with an open problem: the problem card left of the lesson sheet.
	Left,
	/// Narrow room with an open problem: the problem strip pinned over the lesson sheet.
	Pinned,
	/// One lesson sheet, with the writing row and anything asked at its foot.
	Under,
}

/// Decides where the turn's task stands from the room's width, whether a problem is open, and
/// whether a question waits. An open problem keeps its card or strip while a question waits.
pub(crate) fn turn_place(room_width: f32, problem_open: bool, asking: bool) -> TurnPlace {
	let wide = room_width >= WIDE_ROOM;
	match (problem_open, wide) {
		(true, true) => TurnPlace::Left,
		(true, false) => TurnPlace::Pinned,
		(false, true) if asking => TurnPlace::Beside,
		_ => TurnPlace::Under,
	}
}

/// The problem card's width for sheets `pair_w` wide: a third, or the widest for a printed page,
/// which reads too small in a narrower card.
pub(crate) fn problem_card_w(pair_w: f32, printed_page: bool) -> f32 {
	if printed_page { CARD_MAX_W } else { (pair_w * CARD_SHARE).round().clamp(CARD_MIN_W, CARD_MAX_W) }
}

/// How tall the open strip's problem may be: a share of the sheets' height `area_h`, and never so
/// tall that the conversation under it keeps less than `TALK_MIN_H` above its foot `foot_h` (with
/// `chrome` for the paddings and gap around them). Never below `OPEN_MIN`.
pub(crate) fn strip_open_cap(area_h: f32, foot_h: f32, chrome: f32) -> f32 {
	piece_cap(area_h, STRIP_SHARE, area_h - foot_h - chrome).max(OPEN_MIN)
}

/// How many whole lines `line_h` tall the folded strip shows: up to `FOLD_LINES`, fewer as the room
/// shrinks so the conversation keeps `TALK_MIN_H`, but never fewer than `EXCERPT_MIN`: in a short
/// window the conversation gives way before the problem leaves the page. Before the room is
/// measured (`area_h` 0) it shows them all.
pub(crate) fn excerpt_lines(area_h: f32, foot_h: f32, chrome: f32, line_h: f32) -> usize {
	if area_h <= 0. {
		return FOLD_LINES;
	}
	let room = area_h - foot_h - TALK_MIN_H - chrome;
	((room / line_h).floor().max(0.) as usize).clamp(EXCERPT_MIN, FOLD_LINES)
}

/// The fewest lines of the problem the folded strip shows.
const EXCERPT_MIN: usize = 2;

/// Whether a pinned problem is folded (`turn-fold-model.ts`): honors the learner's choice for this
/// problem, otherwise folds once the learner has sent something so the teacher's reply has room.
pub(crate) fn problem_folded(sent: bool, whole: Option<bool>) -> bool {
	match whole {
		Some(choice) => !choice,
		None => sent,
	}
}

/// Whether a sheet's hanging label counts a plan step or a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetCounts {
	Step,
	Problem,
}

/// One slice of a message belonging to a step sheet: `parts[from..to]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SheetSlice {
	pub(crate) message_index: usize,
	pub(crate) from: usize,
	pub(crate) to: usize,
}

/// One sheet of the lesson text: what one plan step or homework problem put on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepSheet {
	pub(crate) step: Option<SharedString>,
	pub(crate) label: Option<SharedString>,
	pub(crate) counts: SheetCounts,
	pub(crate) rows: Vec<SheetSlice>,
}

/// Minimal part metadata read by `step_sheets`.
#[derive(Clone, Debug)]
pub(crate) struct SheetPart {
	pub(crate) kind: SharedString,
	pub(crate) tool_call_id: Option<SharedString>,
	pub(crate) opens: Option<SharedString>,
	pub(crate) node_id: Option<SharedString>,
	pub(crate) number: Option<SharedString>,
	pub(crate) failed_or_streaming: bool,
}

impl SheetPart {
	pub(crate) fn text() -> Self {
		Self { kind: "text".into(), tool_call_id: None, opens: None, node_id: None, number: None, failed_or_streaming: false }
	}

	pub(crate) fn from_tool_call(call: &Json, failed: bool) -> Self {
		let name = call["name"].str_or_empty();
		let args = &call["arguments"];
		let node_id = args["nodeId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		let number = args["number"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		let tool_call_id = call["id"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		Self { kind: SharedString::from(format!("tool-{name}")), tool_call_id, opens: None, node_id, number, failed_or_streaming: failed }
	}
}

struct PartTag {
	step: String,
	number: Option<String>,
	problem: bool,
}

fn tag_of(part: &SheetPart) -> Option<PartTag> {
	if let Some(opens) = &part.opens {
		return Some(PartTag { step: opens.to_string(), number: None, problem: false });
	}
	let tool = part.kind.strip_prefix("tool-")?;
	if !matches!(tool, "quiz" | "explain" | "problem") || part.failed_or_streaming {
		return None;
	}
	if let Some(node_id) = &part.node_id {
		return Some(PartTag { step: node_id.to_string(), number: None, problem: false });
	}
	if part.kind.as_ref() != "tool-problem" {
		return None;
	}
	if let Some(number) = &part.number {
		return Some(PartTag { step: format!("problem {number}"), number: Some(number.to_string()), problem: true });
	}
	part.tool_call_id.as_ref().map(|id| PartTag { step: id.to_string(), number: None, problem: true })
}

/// Where a new step's sheet begins inside a message's parts: a problem pulls in the lead-in words
/// before it in the same reply, whereas a question leaves earlier words on the prior step.
fn sheet_start(parts: &[SheetPart], at: usize) -> usize {
	let mut start = at;
	if parts[at].kind.as_ref() == "tool-problem" {
		while start > 0 && parts[start - 1].kind.as_ref() != "step-start" {
			start -= 1;
		}
	}
	if start > 0 && parts[start - 1].kind.as_ref() == "step-start" { start - 1 } else { start }
}

/// Groups a lesson's messages into one `StepSheet` per plan step or problem (`step-sheets-model.ts`).
pub(crate) fn step_sheets(messages: &[Vec<SheetPart>], plan_numbers: &HashMap<String, usize>) -> Vec<StepSheet> {
	let blank = || StepSheet { step: None, label: None, counts: SheetCounts::Step, rows: Vec::new() };
	let mut sheets = vec![blank()];
	let mut problems: usize = 0;

	let mut name_sheet = |sheet: &mut StepSheet, tag: PartTag| {
		if tag.problem {
			problems += 1;
		}
		let label = tag.number.or_else(|| if tag.problem { Some(problems.to_string()) } else { plan_numbers.get(&tag.step).map(ToString::to_string) });
		sheet.step = Some(SharedString::from(tag.step));
		sheet.counts = if tag.problem { SheetCounts::Problem } else { SheetCounts::Step };
		sheet.label = label.map(SharedString::from);
	};

	for (message_index, parts) in messages.iter().enumerate() {
		let mut from = 0;
		for (at, part) in parts.iter().enumerate() {
			let Some(tag) = tag_of(part) else { continue };
			let same = sheets.last().and_then(|s| s.step.as_deref()) == Some(tag.step.as_str());
			if same {
				continue;
			}
			let has_step = sheets.last().is_some_and(|s| s.step.is_some());
			if has_step {
				let start = from.max(sheet_start(parts, at));
				if start > from
					&& let Some(current) = sheets.last_mut()
				{
					current.rows.push(SheetSlice { message_index, from, to: start });
				}
				sheets.push(blank());
				from = start;
			}
			if let Some(current) = sheets.last_mut() {
				name_sheet(current, tag);
			}
		}
		if from < parts.len()
			&& let Some(current) = sheets.last_mut()
		{
			current.rows.push(SheetSlice { message_index, from, to: parts.len() });
		}
	}
	sheets
}

/// Formats what an open homework problem's Send sends: the picked letters in order as a sentence
/// (`"I picked A."`, `"I picked A and C."`, `"I picked A, B and C."`), followed by a blank line
/// and the trimmed work text when any was typed.
pub(crate) fn problem_message(picked: &[usize], work: &str) -> String {
	let text = work.trim();
	let mut sorted: Vec<usize> = picked.to_vec();
	sorted.sort_unstable();
	sorted.dedup();
	if sorted.is_empty() {
		return text.to_owned();
	}
	let letters: Vec<String> = sorted.into_iter().map(|i| letter(i).to_string()).collect();
	let joined = match letters.as_slice() {
		[] => String::new(),
		[one] => one.clone(),
		[head @ .., last] => format!("{} and {last}", head.join(", ")),
	};
	let sentence = format!("I picked {joined}.");
	if text.is_empty() { sentence } else { format!("{sentence}\n\n{text}") }
}

/// Replaces the four figure color CSS variables (`ink`, `soft`, `accent`, `paper`) with `inks`.
/// Returns `None` when the SVG declares none of them (it brings its own colors for a white sheet).
pub(crate) fn themed_figure(svg: &str, inks: [&str; 4]) -> Option<String> {
	let pairs = [("var(--ink)", inks[0]), ("var(--soft)", inks[1]), ("var(--accent)", inks[2]), ("var(--paper)", inks[3])];
	if !pairs.iter().any(|(name, _)| svg.contains(name)) {
		return None;
	}
	let mut out = svg.to_owned();
	for (name, hex) in pairs {
		out = out.replace(name, hex);
	}
	Some(out)
}

/// Reads an SVG root's declared pixel width (and optional height), matching `figureSize`.
pub(crate) fn figure_size(svg: &str) -> Option<(f32, Option<f32>)> {
	let start = svg.find("<svg")?;
	let rest = &svg[start..];
	let end = rest.find('>')?;
	let tag = &rest[..=end];
	let width = root_px(tag, "width")?;
	Some((width, root_px(tag, "height")))
}

fn root_px(tag: &str, attr: &str) -> Option<f32> {
	let needle = format!("{attr}=");
	let mut offset = 0;
	while let Some(pos) = tag[offset..].find(&needle) {
		let abs = offset + pos;
		let prev = abs.checked_sub(1).and_then(|i| tag.as_bytes().get(i)).copied();
		let boundary = prev.is_none_or(|b| b.is_ascii_whitespace());
		offset = abs + needle.len();
		if !boundary {
			continue;
		}
		let after = tag[offset..].trim_start();
		let (quote, inner) = match after.as_bytes().first() {
			Some(b'"') => (b'"', &after[1..]),
			Some(b'\'') => (b'\'', &after[1..]),
			_ => continue,
		};
		let close = inner.find(quote as char)?;
		let raw = inner[..close].trim();
		let stripped = raw.strip_suffix("px").or_else(|| raw.strip_suffix("PX")).unwrap_or(raw);
		if let Ok(val) = stripped.parse::<f32>()
			&& val.is_finite()
			&& val > 0.0
		{
			return Some(val);
		}
		return None;
	}
	None
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	#[test]
	fn turn_place_picks_the_sheets_layout_by_room_problem_and_question() {
		assert_eq!(turn_place(1200., false, true), TurnPlace::Beside);
		assert_eq!(turn_place(1000., true, true), TurnPlace::Left);
		assert_eq!(turn_place(1000., true, false), TurnPlace::Left);
		// A docked panel or Activity taking the room below 1000 pt lays one column.
		assert_eq!(turn_place(999., true, true), TurnPlace::Pinned);
		assert_eq!(turn_place(760., false, true), TurnPlace::Under);
		assert_eq!(turn_place(1200., false, false), TurnPlace::Under);
	}

	#[test]
	fn problem_card_takes_a_third_clamped_and_the_widest_for_a_printed_page() {
		assert_eq!(problem_card_w(1008., false), 360.);
		assert_eq!(problem_card_w(1408., false), 479.);
		assert_eq!(problem_card_w(1460., false), 496.);
		assert_eq!(problem_card_w(1700., false), 520.);
		assert_eq!(problem_card_w(1008., true), 520.);
	}

	#[test]
	fn problem_folded_and_strip_cap_follow_the_fold_model() {
		assert!(!problem_folded(false, None), "new problem starts whole");
		assert!(problem_folded(true, None), "folds after learner sends");
		assert!(!problem_folded(true, Some(true)), "Whole problem overrides fold");
		assert!(problem_folded(false, Some(false)), "Less overrides initial whole");
		assert_eq!(strip_open_cap(1000., 120., 80.), 600.);
		assert_eq!(strip_open_cap(600., 120., 80.), 240.);
		assert_eq!(strip_open_cap(300., 120., 80.), OPEN_MIN);
	}

	#[test]
	fn the_folded_excerpt_gives_way_in_a_short_room_down_to_no_lines() {
		assert_eq!(excerpt_lines(0., 120., 200., 28.), 4, "unmeasured shows all four");
		assert_eq!(excerpt_lines(900., 120., 200., 28.), 4);
		assert_eq!(excerpt_lines(540., 120., 200., 28.), 2);
		assert_eq!(excerpt_lines(400., 120., 200., 28.), 2, "a short room keeps two lines of the problem");
	}

	#[test]
	fn step_sheets_groups_plan_steps_openers_and_problems_with_lead_in() {
		let plan_numbers = HashMap::from([("n1".to_owned(), 1), ("n2".to_owned(), 2)]);
		let messages = vec![
			vec![
				SheetPart::text(),
				SheetPart::from_tool_call(&json!({ "id": "q1", "name": "quiz", "arguments": { "nodeId": "n1" } }), false),
			],
			vec![
				SheetPart::text(),
				SheetPart::from_tool_call(&json!({ "id": "q2", "name": "quiz", "arguments": { "nodeId": "n2" } }), false),
			],
		];
		let sheets = step_sheets(&messages, &plan_numbers);
		assert_eq!(sheets.len(), 2);
		assert_eq!(sheets[0].label.as_deref(), Some("1"));
		assert_eq!(sheets[0].counts, SheetCounts::Step);
		assert_eq!(sheets[1].label.as_deref(), Some("2"));
		// Second message's text stays on sheet 0; q2 opens sheet 1.
		assert_eq!(sheets[0].rows, [SheetSlice { message_index: 0, from: 0, to: 2 }, SheetSlice { message_index: 1, from: 0, to: 1 }]);
		assert_eq!(sheets[1].rows, [SheetSlice { message_index: 1, from: 1, to: 2 }]);

		// Problem pulls preceding lead-in text onto the new problem's sheet.
		let homework = vec![
			vec![
				SheetPart::text(),
				SheetPart::from_tool_call(&json!({ "id": "p1", "name": "problem", "arguments": { "number": "1" } }), false),
			],
			vec![
				SheetPart::text(),
				SheetPart::from_tool_call(&json!({ "id": "p2", "name": "problem", "arguments": { "number": "2b" } }), false),
			],
		];
		let hw_sheets = step_sheets(&homework, &HashMap::new());
		assert_eq!(hw_sheets.len(), 2);
		assert_eq!(hw_sheets[0].counts, SheetCounts::Problem);
		assert_eq!(hw_sheets[0].label.as_deref(), Some("1"));
		assert_eq!(hw_sheets[1].label.as_deref(), Some("2b"));
		assert_eq!(hw_sheets[1].rows, [SheetSlice { message_index: 1, from: 0, to: 2 }]);
	}

	#[test]
	fn problem_message_formats_picked_letters_and_optional_work() {
		assert_eq!(problem_message(&[], "  my work  "), "my work");
		assert_eq!(problem_message(&[0], ""), "I picked A.");
		assert_eq!(problem_message(&[2, 0], ""), "I picked A and C.");
		assert_eq!(problem_message(&[2, 0, 1, 0], "  because of symmetry "), "I picked A, B and C.\n\nbecause of symmetry");
	}

	#[test]
	fn themed_figure_recolors_only_variable_svgs_and_reads_root_size() {
		let svg = r#"<svg width="320" height="180" viewBox="0 0 320 180"><path stroke="var(--ink)" fill="var(--paper)"/></svg>"#;
		let recolored = themed_figure(svg, ["#1c1917", "#78716c", "#c2410c", "#faf8f5"]).expect("has theme vars");
		assert!(recolored.contains(r##"stroke="#1c1917""##));
		assert!(recolored.contains(r##"fill="#faf8f5""##));
		assert_eq!(figure_size(&recolored), Some((320., Some(180.))));
		let plain = r#"<svg viewBox="0 0 100 50"><rect fill="blue"/></svg>"#;
		assert_eq!(themed_figure(plain, ["#000", "#666", "#f00", "#fff"]), None);
		assert_eq!(figure_size(plain), None);
	}
}
