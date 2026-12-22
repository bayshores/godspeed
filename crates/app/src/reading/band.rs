//! Find's bands behind inline objects in the teacher's words. `TeacherText` paints Find's tone
//! behind matching words as range highlights, which the text view leaves bare under an inline
//! object, so a formula or a source mark draws its own piece of the band.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode};
use gpui_kit::prelude::*;
use gpui_kit::{App, Hsla, Pixels, TestSupportExt as _, Window, div};
use markdown::mdast::Node;

use super::spans::{markdown_math_options, parse_mdast};
use crate::kit::reg;
use crate::look::ActiveLook as _;

/// Where the inline and display objects (formulas and the tags source marks are drawn from) of a
/// source lie in it, in bytes. A text that can hold none is not parsed.
pub(super) fn marked_objects(source: &str) -> Vec<Range<usize>> {
	if !source.contains('$') && !source.contains('<') {
		return Vec::new();
	}
	let Some(root) = parse_mdast(source, &markdown_math_options()) else {
		return Vec::new();
	};
	let mut objects = Vec::new();
	let mut pending = vec![&root];
	while let Some(node) = pending.pop() {
		if matches!(node, Node::InlineMath(_) | Node::Math(_) | Node::Html(_))
			&& let Some(at) = node.position().map(|at| at.start.offset..at.end.offset)
		{
			objects.push(at);
		}
		pending.extend(node.children().into_iter().flatten());
	}
	objects
}

/// Find's tone behind a place it found, stronger behind the one it shows, and dark enough there
/// that the page's light words still read on it.
pub(super) fn find_tone(shown: bool, cx: &App) -> Hsla {
	cx.look().tokens.status.soon.opacity(if shown { 0.25 } else { 0.1 })
}

/// What lies behind the objects of one text, by where they were written in its source. The text
/// sets the objects Find found when a parse lands or Find moves, and the selection as it draws;
/// its inline plug-ins read them while they draw.
#[derive(Default)]
pub(crate) struct Bands(Mutex<Held>);

#[derive(Default)]
struct Held {
	/// Each object Find found a place in, and whether it is the place Find shows.
	found: Vec<(Range<usize>, bool)>,
	selected: Option<Range<usize>>,
}

/// The piece of Find's band behind one inline object.
#[derive(Clone, Copy)]
pub(super) struct Band {
	/// Whether the object holds the place Find shows.
	found: bool,
	selected: bool,
}

impl Bands {
	pub(super) fn set(&self, found: Vec<(Range<usize>, bool)>) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).found = found;
	}

	pub(super) fn select(&self, selected: Option<Range<usize>>) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).selected = selected;
	}

	/// Whether Find found a place in `node`, and then whether it is the place Find shows.
	pub(super) fn found(&self, node: &MarkdownNode) -> Option<bool> {
		let at = node.source_range()?;
		self.0.lock().unwrap_or_else(PoisonError::into_inner).found.iter().find(|(object, _)| *object == at).map(|(_, shown)| *shown)
	}

	/// The band for the inline `node` when Find found a place in it.
	pub(super) fn band(&self, node: &MarkdownNode) -> Option<Band> {
		let at = node.source_range()?;
		let found = self.found(node)?;
		let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		let selected = held.selected.as_ref().is_some_and(|selected| selected.start < at.end && at.start < selected.end);
		Some(Band { found, selected })
	}
}

/// `drawn` as an inline object `height` tall with its baseline `baseline` under its top. With a
/// `band` it gets Find's band behind it, as tall as the band the text view paints behind the words
/// beside it and never shorter than `drawn`. The band takes no room, so no line moves.
pub(super) fn on_band(drawn: impl IntoElement, height: Pixels, baseline: Pixels, band: Option<Band>, context: &InlineRenderContext, window: &Window, cx: &App) -> InlineElement {
	let Some(band) = band else {
		return InlineElement::new(drawn).with_baseline(baseline);
	};
	// The text view's own line box: its line height snapped to the screen's pixels, not the rounded
	// one `context` holds, with the font's ascent and descent centered in it.
	let style = context.text_style();
	let line_height = window.pixel_snap(style.line_height.to_pixels(style.font_size, context.rem_size()));
	let line = window.text_system().shape_line(" ".into(), context.font_size(), &[style.to_run(1)], None);
	let line_baseline = (line_height - line.ascent - line.descent) / 2. + line.ascent;
	let above = (line_baseline - baseline).max(Pixels::ZERO);
	let below = (line_height - line_baseline - (height - baseline)).max(Pixels::ZERO);
	let layer = || div().absolute().left_0().right_0();
	let whole = || layer().top_0().bottom_0();
	// The view's own selection tint lies under the object's box, so under Find's sheer tone only
	// the band's parts above and below the box need it.
	let selection = cx.theme().selection;
	let tint = if band.selected {
		vec![layer().top_0().h(above).bg(selection), layer().bottom_0().h(below).bg(selection)]
	} else {
		Vec::new()
	};
	let behind = layer()
		.id(reg("reading:band"))
		.top(-above)
		.bottom(-below)
		.child(whole().bg(find_tone(band.found, cx)))
		.children(tint)
		.test_support();
	InlineElement::new(div().relative().flex_none().child(behind).child(drawn)).with_baseline(baseline)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn formulas_and_tags_are_found_as_objects() {
		let source = "At $t = 2$ it holds <lh-cite n=\"1\"/>.\n\n$$\nx^2\n$$\n";
		let mut objects: Vec<&str> = marked_objects(source).into_iter().map(|range| &source[range]).collect();
		objects.sort_unstable();
		assert_eq!(objects, vec!["$$\nx^2\n$$", "$t = 2$", "<lh-cite n=\"1\"/>"]);
		assert!(marked_objects("Plain **bold** text without objects.").is_empty());
	}
}
