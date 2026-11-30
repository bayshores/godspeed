//! Pure layout and projection models for the lesson page, matching `docs/architecture/05.2-the-lesson-page.md`:
//! - `turn_place`: where Your turn stands (`Left` 58% split, `Pinned`, `Beside`, `Tight`, `Alone`, `Under`)
//! - `problem_folded` & `fold_room`: pinned problem folding on single-column rooms
//! - `resting_top` & `whole_line_top`: scroll rest positioning without cutting lines
//! - `step_sheets`: grouping chat messages into step and problem sheets with hanging labels
//! - `problem_message`: formatting picked problem choices and optional work text for Send
//! - `themed_figure` & `figure_size`: recoloring teacher-drawn SVG figures into Quiet's palette

use std::collections::HashMap;

use gpui_kit::SharedString;
use gs_json::Json;

use crate::derive::lesson::letter;

/// Room width from which the lesson opens as two columns (two pages or 58% left problem split).
pub(crate) const WIDE_ROOM: f32 = 1000.0;
/// Room height under the step line below which the right page does not keep a finished task.
pub(crate) const KEEP_ROOM: f32 = 520.0;
/// Width share taken by an open problem in `TurnPlace::Left`.
pub(crate) const LEFT_SHARE: f32 = 0.58;
/// Three lines of a problem's text: the minimum height a folded pinned problem keeps.
pub(crate) const FOLD_MIN: f32 = 96.0;
/// A part this far down Your turn (in windows) rests from its own start rather than the sheet's.
pub(crate) const PART_DEPTH: f32 = 0.6;
/// A line cut this far below its top snaps whole; deeper cuts are left alone.
pub(crate) const SNAP_REACH: f32 = 48.0;

/// Where the turn's task stands on the lesson page (`turn-place.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TurnPlace {
	/// Wide room (`>= 1000` pt), open book: right page at its foot over the writing row.
	Beside,
	/// As `Beside`, with under `520` pt of room under the step line (finished task not kept there).
	Tight,
	/// Wide room while the lesson text draws nothing yet: centred at the turn's width.
	Alone,
	/// Wide room (`>= 1000` pt) with an open problem and no waiting question: 58% left split.
	Left,
	/// Single column (`< 1000` pt) with an open problem and no waiting question: pinned under step line.
	Pinned,
	/// Single column in every other case: under the text over the docked writing row.
	Under,
}

/// Inputs that determine `TurnPlace` for the current lesson room.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TurnPlaceInput {
	/// Width left for the lesson page itself (after sidebar, Activity, and any docked panel).
	pub(crate) room_width: f32,
	/// Height left under the step line.
	pub(crate) room_height: f32,
	/// An open homework/practice problem waits and no question overrides it.
	pub(crate) pin_problem: bool,
	/// Whether the reading column draws at least one block.
	pub(crate) has_text: bool,
	/// Whether the wide book is open (waiting question, open problem, or kept finished task).
	pub(crate) book_open: bool,
}

/// Decides where the turn's task stands (`05.2-the-lesson-page.md`, Where the turn stands).
pub(crate) fn turn_place(input: TurnPlaceInput) -> TurnPlace {
	let wide = input.room_width >= WIDE_ROOM;
	if input.pin_problem {
		return if wide { TurnPlace::Left } else { TurnPlace::Pinned };
	}
	if !wide {
		return TurnPlace::Under;
	}
	if !input.book_open {
		return TurnPlace::Under;
	}
	if !input.has_text {
		return TurnPlace::Alone;
	}
	if input.room_height < KEEP_ROOM { TurnPlace::Tight } else { TurnPlace::Beside }
}

/// Whether a pinned problem is folded (`turn-fold-model.ts`): honors the learner's choice for this
/// problem, otherwise folds once the learner has sent something so the teacher's reply has room.
pub(crate) fn problem_folded(sent: bool, whole: Option<bool>) -> bool {
	match whole {
		Some(choice) => !choice,
		None => sent,
	}
}

/// Maximum height a folded pinned problem gets: half of the room left under the step line after
/// subtracting `rest` (pin chrome, padding, writing row), clamped to at least `FOLD_MIN`.
pub(crate) fn fold_room(room: f32, rest: f32) -> f32 {
	((room - rest) / 2.0).floor().max(FOLD_MIN)
}

/// Vertical padding above what the page rests on and below its last sheet.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pads {
	pub(crate) top: f32,
}

/// The turn's sheet box measured from the page's top (`lesson-scroll-model.ts`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SheetBox {
	pub(crate) top: f32,
	pub(crate) beside: bool,
}

/// One rendered line box measured from the page's top.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineBox {
	pub(crate) top: f32,
	pub(crate) bottom: f32,
}

/// Inputs for `resting_top`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RestPage {
	pub(crate) view: f32,
	pub(crate) pads: Pads,
	pub(crate) sheet: Option<SheetBox>,
	pub(crate) part: Option<f32>,
	pub(crate) reply: Option<f32>,
}

/// Where the lesson page rests as a scroll offset (`lesson-scroll-model.ts`).
pub(crate) fn resting_top(end: f32, page: RestPage) -> f32 {
	let Some(sheet) = page.sheet else {
		return match page.reply {
			None => end,
			Some(reply) => (reply - page.pads.top).min(end).max(0.0),
		};
	};
	if sheet.beside {
		return end;
	}
	let deep_part = page.part.filter(|part| *part > page.view * PART_DEPTH);
	let start = page.reply.unwrap_or(match deep_part {
		None => sheet.top,
		Some(part) => sheet.top + part,
	});
	(start - page.pads.top).min(end).max(0.0)
}

/// Moves `rest` up just enough that the viewport's top edge does not cut a line through its letters.
pub(crate) fn whole_line_top(rest: f32, lines: &[LineBox]) -> f32 {
	let mut snapped: Option<f32> = None;
	for line in lines {
		if line.top < rest && line.bottom > rest && rest - line.top <= SNAP_REACH {
			snapped = Some(snapped.map_or(line.top, |best| best.min(line.top)));
		}
	}
	snapped.map_or(rest, |top| top.max(0.0))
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
	fn turn_place_covers_all_six_variants_and_docked_room_fallback() {
		let mk = |w, h, pin, text, open| TurnPlaceInput { room_width: w, room_height: h, pin_problem: pin, has_text: text, book_open: open };
		assert_eq!(turn_place(mk(1200., 800., false, true, true)), TurnPlace::Beside);
		assert_eq!(turn_place(mk(1200., 500., false, true, true)), TurnPlace::Tight);
		assert_eq!(turn_place(mk(1200., 800., false, false, true)), TurnPlace::Alone);
		assert_eq!(turn_place(mk(1000., 800., true, true, true)), TurnPlace::Left);
		assert_eq!(turn_place(mk(1000., 800., true, false, true)), TurnPlace::Left);
		// A docked panel or Activity reducing room below 1000 pt falls back to single column.
		assert_eq!(turn_place(mk(999., 800., true, true, true)), TurnPlace::Pinned);
		assert_eq!(turn_place(mk(760., 800., true, true, true)), TurnPlace::Pinned);
		assert_eq!(turn_place(mk(760., 800., false, true, true)), TurnPlace::Under);
		assert_eq!(turn_place(mk(1200., 800., false, true, false)), TurnPlace::Under);
	}

	#[test]
	fn problem_folded_and_fold_room_follow_turn_fold_model() {
		assert!(!problem_folded(false, None), "new problem starts whole");
		assert!(problem_folded(true, None), "folds after learner sends");
		assert!(!problem_folded(true, Some(true)), "Whole problem overrides fold");
		assert!(problem_folded(false, Some(false)), "Less overrides initial whole");
		assert_eq!(fold_room(700., 200.), 250.);
		assert_eq!(fold_room(240., 200.), FOLD_MIN);
		assert_eq!(fold_room(100., 200.), FOLD_MIN);
	}

	#[test]
	fn resting_top_and_whole_line_top_match_lesson_scroll_model() {
		let pads = Pads { top: 24. };
		// No sheet in page: end by default, or start of a long reply.
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: None, part: None, reply: None }), 1200.);
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: None, part: None, reply: Some(400.) }), 376.);
		// Sheet beside text: always rests at end.
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: Some(SheetBox { top: 500., beside: true }), part: None, reply: None }), 1200.);
		// Sheet under text: rests on sheet top, or deep part (> 60% of view), or reply start.
		let under = Some(SheetBox { top: 500., beside: false });
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: under, part: Some(100.), reply: None }), 476.);
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: under, part: Some(420.), reply: None }), 896.);
		assert_eq!(resting_top(1200., RestPage { view: 600., pads, sheet: under, part: Some(420.), reply: Some(300.) }), 276.);
		// Whole line snapping: snaps lines cut within SNAP_REACH (48), leaves deeper cuts alone.
		let lines = [LineBox { top: 80., bottom: 112. }, LineBox { top: 200., bottom: 280. }];
		assert_eq!(whole_line_top(100., &lines), 80.);
		assert_eq!(whole_line_top(260., &lines), 260.);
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
