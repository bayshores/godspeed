//! Pure layout, version-label, zoom, and region-pointing helpers for Cheat Sheet Studio,
//! matching `canvas-model.ts`, `studio-states.tsx`, and `sheet-box-model.ts`.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_base::time::{local, parse_date};
use gs_core::study::cheat_sheet::page_size_label;
use gs_json::{Json, json};

/// Prompt sent when clicking "Make it again" on a sheet written by an older build.
pub(crate) const REMAKE_PROMPT: &str = "Make my cheat sheet again from what I asked before.";

/// Canvas width below which the studio stacks the chat panel under the PDF canvas.
pub(crate) const STUDIO_STACK_BELOW: f32 = 768.0;

/// Minimum width and height in CSS pixels for a dragged region box on a page.
const MIN_REGION_PX: f32 = 8.0;

/// Discrete zoom ladder used by the toolbar's `-` and `+` buttons.
const ZOOM_STEPS: &[f32] = &[0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0];

/// A PDF page's dimensions in points (72 per inch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetPageSize {
	pub(crate) width_pt: f32,
	pub(crate) height_pt: f32,
}

impl SheetPageSize {
	/// Aspect ratio (`width / height`), falling back to US Letter (`8.5 / 11`).
	pub(crate) fn aspect(self) -> f32 {
		if self.width_pt > 1.0 && self.height_pt > 1.0 {
			self.width_pt / self.height_pt
		} else {
			612.0 / 792.0
		}
	}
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

/// Moves one step up (`dir > 0`) or down (`dir < 0`) along the toolbar zoom ladder.
pub(crate) fn zoom_step(zoom: f32, dir: i8) -> f32 {
	let eps = 0.001;
	if dir > 0 {
		ZOOM_STEPS.iter().copied().find(|&s| s > zoom + eps).unwrap_or(3.0)
	} else {
		ZOOM_STEPS.iter().rev().copied().find(|&s| s < zoom - eps).unwrap_or(0.25)
	}
}

/// Clamps two local page coordinates (in pixels within `page_size`) into normalized `[0..=1]`
/// fractions, returning `None` when the dragged box is smaller than `MIN_REGION_PX` on either side.
pub(crate) fn clamp_region(a: (f32, f32), b: (f32, f32), page_size: (f32, f32)) -> Option<(f32, f32, f32, f32)> {
	let (pw, ph) = page_size;
	if pw < MIN_REGION_PX || ph < MIN_REGION_PX {
		return None;
	}
	let left = a.0.min(b.0).clamp(0.0, pw);
	let top = a.1.min(b.1).clamp(0.0, ph);
	let right = a.0.max(b.0).clamp(0.0, pw);
	let bottom = a.1.max(b.1).clamp(0.0, ph);
	if right - left < MIN_REGION_PX || bottom - top < MIN_REGION_PX {
		return None;
	}
	Some((left / pw, top / ph, (right - left) / pw, (bottom - top) / ph))
}

#[cfg(test)]
mod tests {
	use super::*;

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
	fn version_labels_zoom_steps_and_region_clamping_behave_cleanly() {
		assert_eq!(version_label("Add Bayes", "2026-11-10T15:00:00Z", false, true).as_ref(), "Current, Add Bayes");
		assert_eq!(version_label("", "2026-11-10T15:00:00Z", true, true).as_ref(), "Current, From the working folder");
		assert_eq!(version_label("", "2026-11-10T15:00:00Z", false, true).as_ref(), "Current, From the files you sent");
		assert!(!version_label("v1", "2026-11-10T15:00:00Z", false, false).starts_with("Current"));

		assert_eq!(zoom_step(1.0, 1), 1.25);
		assert_eq!(zoom_step(1.0, -1), 0.75);
		assert_eq!(zoom_step(3.0, 1), 3.0);
		assert_eq!(zoom_step(0.25, -1), 0.25);

		assert_eq!(clamp_region((10.0, 20.0), (14.0, 24.0), (400.0, 500.0)), None);
		let (x, y, w, h) = clamp_region((-10.0, 50.0), (100.0, 250.0), (400.0, 500.0)).expect("valid region");
		assert!((x - 0.0).abs() < 1e-5 && (y - 0.1).abs() < 1e-5 && (w - 0.25).abs() < 1e-5 && (h - 0.4).abs() < 1e-5);
		assert!(stacks_studio(720.0));
		assert!(!stacks_studio(1100.0));
	}
}
