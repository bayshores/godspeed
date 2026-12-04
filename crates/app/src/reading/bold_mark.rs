//! The highlighter band behind bold (`**strong**`) words outside headings. `TeacherText` paints it
//! behind the words as range highlights, which the text view leaves bare under an inline object,
//! so a formula or a source mark among bold words draws its own piece of the band.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode};
use gpui_kit::prelude::*;
use gpui_kit::{App, Pixels, TestSupportExt as _, Window, div};
use markdown::mdast::Node;

use super::spans::{markdown_math_options, parse_mdast};
use crate::kit::reg;
use crate::look::ActiveLook as _;

/// The byte range in `source` of every bold span that is not in a heading, its `**` included.
pub(super) fn bold_source_ranges(source: &str) -> Vec<Range<usize>> {
	if !source.contains("**") && !source.contains("__") {
		return Vec::new();
	}
	let Some(root) = parse_mdast(source, &markdown_math_options()) else {
		return Vec::new();
	};
	let mut pending = vec![&root];
	let mut ranges = Vec::new();
	while let Some(node) = pending.pop() {
		match node {
			Node::Heading(_) => {}
			Node::Strong(strong) => ranges.extend(strong.position.as_ref().map(|at| at.start.offset..at.end.offset)),
			_ => pending.extend(node.children().into_iter().flatten()),
		}
	}
	ranges
}

/// The bold spans of one text's source. The text sets them when a parse lands, and its inline
/// plug-ins read them while they draw.
#[derive(Default)]
pub(crate) struct BoldSpans(Mutex<Vec<Range<usize>>>);

impl BoldSpans {
	pub(super) fn set(&self, spans: Vec<Range<usize>>) {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner) = spans;
	}

	/// Whether `node` was written inside a bold span.
	pub(super) fn hold(&self, node: &MarkdownNode) -> bool {
		let Some(at) = node.source_range() else { return false };
		self.0.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|span| span.start <= at.start && at.end <= span.end)
	}
}

/// `drawn` as an inline object `height` tall with its baseline `baseline` under its top. One that
/// is `bold` gets the band behind it, as tall as the band the text view paints behind the words
/// beside it and never shorter than `drawn`. The band takes no room, so no line moves.
pub(super) fn on_bold_band(drawn: impl IntoElement, height: Pixels, baseline: Pixels, bold: bool, context: &InlineRenderContext, window: &Window, cx: &App) -> InlineElement {
	if !bold {
		return InlineElement::new(drawn).with_baseline(baseline);
	}
	// The text view's own line box: the line height, with the font's ascent and descent centered in it.
	let style = context.text_style();
	let line_height = window.pixel_snap(style.line_height.to_pixels(style.font_size, context.rem_size()));
	let line = window.text_system().shape_line(" ".into(), context.font_size(), &[style.to_run(1)], None);
	let line_baseline = (line_height - line.ascent - line.descent) / 2. + line.ascent;
	let above = (line_baseline - baseline).max(Pixels::ZERO);
	let below = (line_height - line_baseline - (height - baseline)).max(Pixels::ZERO);
	let band = div().id(reg("reading:bold-band")).absolute().left_0().right_0().top(-above).bottom(-below).bg(cx.look().tokens.surface.highlight).test_support();
	InlineElement::new(div().relative().flex_none().child(band).child(drawn)).with_baseline(baseline)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn bold(source: &str) -> Vec<&str> {
		let mut ranges = bold_source_ranges(source);
		ranges.sort_by_key(|range| range.start);
		ranges.into_iter().map(|range| &source[range]).collect()
	}

	#[test]
	fn bold_in_prose_is_found_and_bold_in_headings_and_code_is_not() {
		let source = "## A **Heading** Bold\n\nIn probability, **Bayes' rule** relates the **posterior** to `**code**` and __prior__.\n";
		assert_eq!(bold(source), vec!["**Bayes' rule**", "**posterior**", "__prior__"]);
	}

	#[test]
	fn a_span_is_where_it_was_written_whatever_words_repeat_and_holds_its_math() {
		let source = "The base rate matters.\n\n1. **Ask what the base rate does at $t = 2$.** Then the ***posterior odds***.";
		assert_eq!(bold(source), vec!["**Ask what the base rate does at $t = 2$.**", "**posterior odds**"]);
	}
}
