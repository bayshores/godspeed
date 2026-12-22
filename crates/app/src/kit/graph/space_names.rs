//! All spaces in the picture: the name over each space, a square in its color and its name as a
//! space is named everywhere in the app (a hollow square for Unsorted, the facts in no space), "No
//! facts yet" under a space with none, and the fade of the spaces other than the open one as the
//! picture widens and narrows.

use gpui_kit::{App, Bounds, Hsla, Pixels, SharedString, TextAlign, TruncateFrom, Window, fill, outline, point, px, size};
use gs_core::contracts::space::UNSORTED;

use super::canvas_paint::PaintState;
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
use crate::look::tint::of_space;
use crate::records::feed::Feed;

/// A space's name and color over its part of the All spaces picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpaceName {
	pub(crate) space: Option<SharedString>,
	pub(crate) name: SharedString,
	/// None for Unsorted.
	pub(crate) color: Option<Hsla>,
}

/// The names of the spaces `blocks` holds, as the feed knows them.
pub(crate) fn space_names(blocks: &[Option<SharedString>], feed: &Feed) -> Vec<SpaceName> {
	let spaces = feed.data().spaces.ready();
	blocks
		.iter()
		.filter_map(|block| match block {
			None => Some(SpaceName { space: None, name: UNSORTED.into(), color: None }),
			Some(id) => spaces?.iter().find(|space| &space.id == id).map(|space| SpaceName { space: Some(id.clone()), name: space.name.clone(), color: Some(of_space(space)) }),
		})
		.collect()
}

impl PaintState {
	/// How much of the topic `topic_id` shows: all of it in the open space, the other spaces'
	/// fade elsewhere.
	pub(super) fn shown(&self, topic_id: &str) -> f32 {
		if self.others >= 1. || self.scene.sky.in_anchor(self.scope.as_deref(), topic_id) { 1. } else { self.others }
	}

	/// The highest a topic's name may stand: inside the picture, and in All spaces under its
	/// space's name.
	pub(super) fn names_top(&self, topic_id: &str) -> f32 {
		let sky = &self.scene.sky;
		let block = sky.by_topic.get(topic_id).and_then(|at| sky.blocks.iter().find(|block| block.clusters.contains(at)));
		block.map_or(8., |block| (self.proj.screen(block.name_at.0, block.name_at.1).1 - NAME_GAP).max(8.))
	}
}

/// Height of a space's name over its topics, in points.
const NAME_H: f32 = 20.;
/// The gap between a space's name and its topics.
const NAME_GAP: f32 = 12.;
const SQUARE: f32 = 10.;
/// The least room between a cut name and the next space's square, in points.
const APART: f32 = 16.;
/// Under the name of a space with no facts yet.
const NO_FACTS_YET: &str = "No facts yet";

/// Paints each space's name over its topics, fading with the other spaces.
pub(super) fn paint_space_names(st: &PaintState, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let shown = st.others * st.graph_share;
	if shown <= 0.005 {
		return;
	}
	let tokens = &cx.look().tokens;
	let (words, rim, corner) = (tokens.text.one.opacity(shown), tokens.text.three.opacity(shown), tokens.radius.square);
	let font = gpui_kit::Font { family: tokens.fonts.ui.into(), weight: tokens.type_.key.weight, ..gpui_kit::Font::default() };
	let quiet = (gpui_kit::Font { weight: tokens.type_.ui.weight, ..font.clone() }, tokens.text.two.opacity(shown));
	let font_px = tokens.type_.ui.size;
	for block in &st.scene.sky.blocks {
		let Some(label) = st.space_names.iter().find(|name| name.space.as_deref() == block.space.as_deref()) else { continue };
		let (sx, sy) = st.proj.screen(block.name_at.0, block.name_at.1);
		let top = bounds.origin + point(px(sx), px(sy - NAME_GAP - NAME_H));
		let square = Bounds::new(top + point(px(0.), px((NAME_H - SQUARE) / 2.)), size(px(SQUARE), px(SQUARE)));
		match label.color {
			Some(color) => window.paint_quad(fill(square, color.opacity(shown)).corner_radii(corner)),
			None => window.paint_quad(outline(square, rim, gpui_kit::BorderStyle::Solid).corner_radii(corner).border_widths(px(2.))),
		}
		// A name keeps its size however small the picture is drawn, so it is cut with "…" before
		// the next space in its row or the picture's edge.
		let next = st.scene.sky.blocks.iter().filter(|other| (other.y - block.y).abs() < 0.5 && other.x > block.x).map(|other| st.proj.screen(other.x, other.y).0 - APART);
		let room = next.fold(f32::from(bounds.size.width) - 8., f32::min) - (sx + SQUARE + 8.);
		let (name, _) = window.text_system().line_wrapper(font.clone(), font_px).truncate_line(label.name.clone(), px(room.max(0.)), "…", &[], TruncateFrom::End);
		let line = shape_single_line(&name, font_px, font.clone(), words, window);
		let _ = line.paint(top + point(px(SQUARE + 8.), px(0.)), px(NAME_H), TextAlign::Left, None, window, cx);
		// A space with no facts yet says so under its name.
		if block.clusters.is_empty() {
			let (empty, _) = window.text_system().line_wrapper(quiet.0.clone(), font_px).truncate_line(NO_FACTS_YET.into(), px(room.max(0.)), "…", &[], TruncateFrom::End);
			let line = shape_single_line(&empty, font_px, quiet.0.clone(), quiet.1, window);
			let _ = line.paint(top + point(px(SQUARE + 8.), px(NAME_H)), px(NAME_H), TextAlign::Left, None, window, cx);
		}
	}
}
