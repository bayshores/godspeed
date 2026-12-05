//! Shared viewport culling for long scrolling lists: coalesces off-screen items into exact
//! height spacers while keeping visible items and any pinned item (selected row, open menu, active
//! stream) mounted, without allocating intermediate height or pin vectors per frame.

use std::collections::HashMap;

use gpui_kit::{ScrollHandle, SharedString};

/// Visibility band in scroll-content coordinates used to cull off-screen items into gaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewportBand {
	pub(crate) top: f32,
	pub(crate) bottom: f32,
}

impl ViewportBand {
	/// Builds a visibility band from `handle`'s last measured viewport and scroll offset, padded
	/// by `overscan` points above and below. Returns `None` before the first layout measures the
	/// viewport height.
	pub(crate) fn from_scroll(handle: &ScrollHandle, overscan: f32) -> Option<Self> {
		let view_h = f32::from(handle.bounds().size.height);
		if view_h <= 1.0 {
			return None;
		}
		let scroll_y = (-f32::from(handle.offset().y)).max(0.0);
		Some(Self { top: (scroll_y - overscan).max(0.0), bottom: scroll_y + view_h + overscan })
	}

	fn overlaps(self, y: f32, height: f32) -> bool {
		y + height >= self.top && y <= self.bottom
	}
}

/// One slot in a culled render plan: either a coalesced empty gap or a mounted item index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ViewportSlot {
	Gap(f32),
	Item(usize),
}

/// Walks `count` items starting at `start_y`, calling `measure(index) -> (height, pinned)` for
/// each item, and coalesces unpinned off-screen items into contiguous `ViewportSlot::Gap` entries.
pub(crate) fn plan_viewport(count: usize, start_y: f32, band: ViewportBand, mut measure: impl FnMut(usize) -> (f32, bool)) -> Vec<ViewportSlot> {
	let mut slots = Vec::new();
	let mut cursor = start_y;
	let mut hidden_height = 0.0f32;
	for index in 0..count {
		let (height, pinned) = measure(index);
		if pinned || band.overlaps(cursor, height) {
			if hidden_height > 0.0 {
				slots.push(ViewportSlot::Gap(hidden_height));
				hidden_height = 0.0;
			}
			slots.push(ViewportSlot::Item(index));
		} else {
			hidden_height += height;
		}
		cursor += height;
	}
	if hidden_height > 0.0 {
		slots.push(ViewportSlot::Gap(hidden_height));
	}
	slots
}

/// Remembers measured heights for variable-height blocks (such as lesson blocks) across scroll
/// frames without triggering redundant layout invalidations. Clears automatically when the document
/// id or viewport width bucket changes.
#[derive(Default)]
pub(crate) struct BlockHeightCache {
	doc_id: Option<SharedString>,
	width_bucket: i32,
	heights: HashMap<usize, f32>,
}

impl BlockHeightCache {
	/// Ensures the cache matches `(doc_id, width_bucket)`, clearing stale measurements on change.
	pub(crate) fn sync(&mut self, doc_id: Option<&SharedString>, width_bucket: i32) {
		if self.doc_id.as_ref() != doc_id || self.width_bucket != width_bucket {
			self.doc_id = doc_id.cloned();
			self.width_bucket = width_bucket;
			self.heights.clear();
		}
	}

	/// Last measured height for `index`, or `fallback` before that block has been laid out.
	pub(crate) fn height_or(&self, index: usize, fallback: f32) -> f32 {
		self.heights.get(&index).copied().unwrap_or(fallback)
	}

	/// Records a freshly measured height for `index` (ignoring degenerate zero heights).
	pub(crate) fn record(&mut self, index: usize, height: f32) {
		if height > 0.5 && height.is_finite() {
			self.heights.insert(index, height);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn plan_viewport_preserves_total_height_coalesces_gaps_and_keeps_pinned_items() {
		let heights: Vec<f32> = (0..120).map(|i| if i % 7 == 0 { 96.0 } else { 44.0 }).collect();
		let total: f32 = heights.iter().sum();
		let mut seen = vec![false; heights.len()];

		let mut scroll_y = 0.0f32;
		while scroll_y <= total + 200.0 {
			let band = ViewportBand { top: (scroll_y - 300.0).max(0.0), bottom: scroll_y + 800.0 + 300.0 };
			let plan = plan_viewport(heights.len(), 12.0, band, |i| (heights[i], i == 0 || i == 95));
			let mut rebuilt = 0.0f32;
			let mut prev_gap = false;
			for slot in &plan {
				match *slot {
					ViewportSlot::Gap(h) => {
						assert!(!prev_gap, "adjacent gaps must coalesce");
						assert!(h > 0.0);
						rebuilt += h;
						prev_gap = true;
					}
					ViewportSlot::Item(idx) => {
						seen[idx] = true;
						rebuilt += heights[idx];
						prev_gap = false;
					}
				}
			}
			assert!(plan.contains(&ViewportSlot::Item(0)), "pinned first item must stay mounted");
			assert!(plan.contains(&ViewportSlot::Item(95)), "pinned item 95 must stay mounted");
			assert!((rebuilt - total).abs() < 0.01, "scroll {scroll_y}: expected {total}, got {rebuilt}");
			scroll_y += 350.0;
		}
		assert!(seen.iter().all(|&hit| hit), "every item must mount during a full scroll");
	}

	#[test]
	fn block_height_cache_records_and_invalidates_on_doc_or_width_change() {
		let mut cache = BlockHeightCache::default();
		let a = SharedString::from("chat_1");
		let b = SharedString::from("chat_2");
		cache.sync(Some(&a), 760);
		assert_eq!(cache.height_or(3, 120.0), 120.0);
		cache.record(3, 214.5);
		assert_eq!(cache.height_or(3, 120.0), 214.5);
		cache.record(3, 0.0);
		assert_eq!(cache.height_or(3, 120.0), 214.5, "zero height is ignored");

		// Same doc + width keeps measured heights; different width or doc clears them.
		cache.sync(Some(&a), 760);
		assert_eq!(cache.height_or(3, 120.0), 214.5);
		cache.sync(Some(&a), 640);
		assert_eq!(cache.height_or(3, 120.0), 120.0);
		cache.record(3, 190.0);
		cache.sync(Some(&b), 640);
		assert_eq!(cache.height_or(3, 120.0), 120.0);
	}
}
