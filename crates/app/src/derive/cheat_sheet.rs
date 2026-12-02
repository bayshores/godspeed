//! Pure layout, version-label and pointed-region helpers for Cheat Sheet Studio, matching
//! `studio-states.tsx` and `sheet-box-model.ts`; the canvas's math is in `sheet_canvas`.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::time::{local, parse_date};
use gs_core::study::cheat_sheet::page_size_label;
use gs_json::{Json, json};

use crate::derive::lesson_layout::TALK_MIN_H;

/// Prompt sent when clicking "Make it again" on a sheet written by an older build.
pub(crate) const REMAKE_PROMPT: &str = "Make my cheat sheet again from what I asked before.";

/// Canvas width below which the studio stacks the chat panel under the PDF canvas.
pub(crate) const STUDIO_STACK_BELOW: f32 = 768.0;

/// The share of the chat panel's height the open rules may take as a box.
const RULES_SHARE: f32 = 1.0 / 3.0;

/// How the open rules sit in the chat panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RulesOpen {
	/// A box at most this tall above the thread.
	Box(f32),
	/// All the room the rules share with the thread, which is not drawn while they are open.
	Whole(f32),
}

/// The open rules' shape: a box of a third of the chat panel `panel_h`, set `gap` under the key,
/// that leaves the thread `TALK_MIN_H` of the `shared_h` the two share, or, where that box would
/// hold less than `two_rows_h` (two rule rows), all of `shared_h`.
pub(crate) fn rules_open_shape(panel_h: f32, shared_h: f32, gap: f32, two_rows_h: f32) -> RulesOpen {
	let cap = (panel_h * RULES_SHARE).min(shared_h - gap - TALK_MIN_H);
	if cap >= two_rows_h { RulesOpen::Box(cap) } else { RulesOpen::Whole(shared_h.max(0.)) }
}

/// A PDF page's dimensions in points (72 per inch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetPageSize {
	pub(crate) width_pt: f32,
	pub(crate) height_pt: f32,
}

/// Normalized rectangle on a kept version's page (`page` is 1-based; coordinates are 0..=1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetRegion {
	pub(crate) n: usize,
	pub(crate) page: usize,
	pub(crate) x: f32,
	pub(crate) y: f32,
	pub(crate) w: f32,
	pub(crate) h: f32,
}

impl SheetRegion {
	/// Serializes this region to the JSON shape expected by `gs_services::cheat_sheets::ask`.
	pub(crate) fn to_json(self) -> Json {
		json!({
			"n": self.n,
			"page": self.page,
			"x": f64::from(self.x),
			"y": f64::from(self.y),
			"w": f64::from(self.w),
			"h": f64::from(self.h),
		})
	}
}

/// A captured region of a sheet page together with its cropped PNG preview ready to attach.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PointedRegion {
	pub(crate) region: SheetRegion,
	pub(crate) png: Arc<[u8]>,
	pub(crate) file_name: SharedString,
}

/// True when the studio room is too narrow for side-by-side canvas and chat.
pub(crate) fn stacks_studio(room_width: f32) -> bool {
	room_width > 0.0 && room_width < STUDIO_STACK_BELOW
}

/// Caption under one page of a version: `"Front"` / `"Back"` for 2 pages, else `"Page N"`.
pub(crate) fn page_caption(index: usize, pages: usize) -> SharedString {
	if pages == 2 {
		if index == 0 { "Front".into() } else { "Back".into() }
	} else {
		SharedString::from(format!("Page {}", index + 1))
	}
}

/// Human label for a pointed region: `"the front of version 3"`, `"page 1 of version 2"`.
pub(crate) fn pointed_label(region: &SheetRegion, pages: usize) -> SharedString {
	let page = if pages == 2 {
		if region.page == 1 { "the front".to_owned() } else { "the back".to_owned() }
	} else {
		format!("page {}", region.page)
	};
	SharedString::from(format!("{page} of version {}", region.n))
}

/// What an empty chat says, before and after a sheet version exists.
pub(crate) fn empty_chat_line(made: bool) -> &'static str {
	if made {
		"Ask about the sheet, point at a part that confuses you, or say what to change."
	} else {
		"Say which paper, one side or both, and what must be on it. Your weak topics and mistakes go first."
	}
}

/// Placeholder shown inside the cheat sheet chat box.
pub(crate) fn sheet_box_placeholder(made: bool) -> &'static str {
	if made { "A question or a change" } else { "Your request" }
}

/// Paper size summary delegating to `gs_core::study::cheat_sheet::page_size_label`.
pub(crate) fn paper_label(pages: &[SheetPageSize]) -> SharedString {
	let raw: Vec<Json> = pages.iter().map(|p| json!({ "widthPt": f64::from(p.width_pt), "heightPt": f64::from(p.height_pt) })).collect();
	SharedString::from(page_size_label(&raw))
}

/// Line shown above a version on the canvas (`versionLabel` in `studio-states.tsx`).
pub(crate) fn version_label(prompt: &str, at: &str, from_folder: bool, newest: bool) -> SharedString {
	let when = if newest {
		"Current".to_owned()
	} else {
		short_timestamp(at).unwrap_or_else(|| "Earlier".to_owned())
	};
	let note = if from_folder {
		"From the working folder"
	} else if !prompt.trim().is_empty() {
		prompt.trim()
	} else {
		"From the files you sent"
	};
	SharedString::from(format!("{when}, {note}"))
}

fn short_timestamp(iso: &str) -> Option<String> {
	let ms = parse_date(iso)?;
	Some(local(ms).strftime("%b %-d, %-I:%M %p").to_string())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn open_rules_take_a_third_keep_the_thread_its_floor_or_take_the_whole_room() {
		assert_eq!(rules_open_shape(900., 708., 8., 70.), RulesOpen::Box(300.), "a tall panel gives the rules a third");
		assert_eq!(rules_open_shape(600., 308., 8., 70.), RulesOpen::Box(140.), "past the third the thread keeps 160");
		assert_eq!(rules_open_shape(600., 237., 8., 70.), RulesOpen::Whole(237.), "a box under two rows takes the whole room");
		assert_eq!(rules_open_shape(296., 72., 8., 70.), RulesOpen::Whole(72.), "a short panel shows the rules instead of the chat");
		assert_eq!(rules_open_shape(0., 0., 8., 70.), RulesOpen::Whole(0.), "before the panel is measured");
	}

	#[test]
	fn captions_pointed_labels_and_paper_sizes_match_today() {
		assert_eq!(page_caption(0, 2).as_ref(), "Front");
		assert_eq!(page_caption(1, 2).as_ref(), "Back");
		assert_eq!(page_caption(0, 1).as_ref(), "Page 1");
		assert_eq!(page_caption(2, 3).as_ref(), "Page 3");

		let front = SheetRegion { n: 3, page: 1, x: 0.1, y: 0.2, w: 0.3, h: 0.4 };
		assert_eq!(pointed_label(&front, 2).as_ref(), "the front of version 3");
		assert_eq!(pointed_label(&SheetRegion { page: 2, ..front }, 2).as_ref(), "the back of version 3");
		assert_eq!(pointed_label(&front, 1).as_ref(), "page 1 of version 3");

		let letter = SheetPageSize { width_pt: 612.0, height_pt: 792.0 };
		assert_eq!(paper_label(&[letter, letter]).as_ref(), "Letter, front and back");
	}

	#[test]
	fn version_labels_and_the_studio_stacking_behave_cleanly() {
		assert_eq!(version_label("Add Bayes", "2026-11-10T15:00:00Z", false, true).as_ref(), "Current, Add Bayes");
		assert_eq!(version_label("", "2026-11-10T15:00:00Z", true, true).as_ref(), "Current, From the working folder");
		assert_eq!(version_label("", "2026-11-10T15:00:00Z", false, true).as_ref(), "Current, From the files you sent");
		assert!(!version_label("v1", "2026-11-10T15:00:00Z", false, false).starts_with("Current"));

		assert!(stacks_studio(720.0));
		assert!(!stacks_studio(1100.0));
	}
}
