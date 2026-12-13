//! Cutting the end of a moving top-bar tile where the next tile or the row's end meets it, so a
//! tile joining or leaving is uncovered or covered cleanly and never draws over the keys after the
//! row.

use std::collections::HashMap;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ContentMask, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, SharedString, TestSupportExt as _, Window, div, point, px};

use crate::kit::bar_tile::GAP;

/// A tile as drawn this frame: its key, its place at rest, its left edge and width as drawn, and
/// whether it rides out of the row.
pub(super) struct Placed {
	pub(super) key: SharedString,
	pub(super) rest: f32,
	pub(super) left: f32,
	pub(super) width: f32,
	pub(super) riding: bool,
}

/// How much of each tile's right end lies under the tiles after it, or past the row's `end` while
/// it travels or the row is `holding` its tabs, and is not drawn. Two tabs that join the row
/// together ride in from the same place, so a tile is cut at the nearest of all the tiles after it,
/// not only the next. Otherwise a tile at rest is never cut at the end, as the open tab whose name
/// gives way in too little room.
pub(super) fn under_next(placed: &[Placed], end: f32, holding: bool) -> HashMap<SharedString, f32> {
	let mut cuts = HashMap::new();
	let mut nearest_after = f32::INFINITY;
	for tile in placed.iter().rev() {
		let past_the_end = tile.left + tile.width - if holding { end } else { end.max(tile.rest + tile.width) };
		cuts.insert(tile.key.clone(), (tile.left + tile.width + GAP - nearest_after).max(past_the_end).clamp(0., tile.width));
		nearest_after = nearest_after.min(tile.left);
	}
	cuts
}

/// For the layout checks, each tile's span as it is drawn: none outside tests.
pub(super) fn drawn_spans(placed: &[Placed], hidden_end: &HashMap<SharedString, f32>) -> Vec<AnyElement> {
	if !cfg!(test) {
		return Vec::new();
	}
	placed
		.iter()
		.map(|Placed { key, left, width, .. }| {
			let width = width - hidden_end.get(key).copied().unwrap_or(0.);
			div().id(ElementId::Name(format!("tab-shown:{key}").into())).absolute().left(px(*left)).top_0().w(px(width)).h_full().test_support().into_any_element()
		})
		.collect()
}

/// `tile` drawn without its last `hide` points, which lie under the next tile while the row moves.
/// Its layout, and so the open tab's measure, stays whole.
pub(super) fn cut_end(tile: AnyElement, hide: f32) -> AnyElement {
	if hide <= 0. { tile } else { CutEnd { child: tile, hide }.into_any_element() }
}

struct CutEnd {
	child: AnyElement,
	hide: f32,
}

impl CutEnd {
	/// The part drawn: all but the end, with room above, below and before for a ring or a squeeze.
	fn shown(&self, bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
		let room = px(8.);
		ContentMask { bounds: Bounds::from_corners(point(bounds.left() - room, bounds.top() - room), point(bounds.right() - px(self.hide), bounds.bottom() + room)) }
	}
}

impl Element for CutEnd {
	type RequestLayoutState = ();
	type PrepaintState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		(self.child.request_layout(window, cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
		let mask = self.shown(bounds);
		window.with_content_mask(Some(mask), |window| self.child.prepaint(window, cx));
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
		let mask = self.shown(bounds);
		window.with_content_mask(Some(mask), |window| self.child.paint(window, cx));
	}
}
