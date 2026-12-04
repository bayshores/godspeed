//! The highlighter band behind bold (`**strong**`) words outside headings. `TeacherText` paints it
//! behind the words as range highlights, which the text view leaves bare under an inline object,
//! so a formula or a source mark among bold words draws its own piece of the band. The view paints
//! its selection under an inline object, so a selected piece also draws the selection's tint.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use gpui_kit::component::ActiveTheme as _;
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

/// The bold spans of one text's source and the part of the source that is selected. The text sets
/// the spans when a parse lands and the selection as it draws, and its inline plug-ins read both
/// while they draw.
#[derive(Default)]
pub(crate) struct BoldSpans(Mutex<Held>);

#[derive(Default)]
struct Held {
	spans: Vec<Range<usize>>,
	selected: Option<Range<usize>>,
}

/// The piece of the band behind an inline object among bold words.
#[derive(Clone, Copy)]
pub(super) enum Band {
	Bare,
	Selected,
}

impl BoldSpans {
	pub(super) fn set(&self, spans: Vec<Range<usize>>) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).spans = spans;
	}

	pub(super) fn select(&self, selected: Option<Range<usize>>) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).selected = selected;
	}

	/// The band for `node`, when it was written inside a bold span.
	pub(super) fn band(&self, node: &MarkdownNode) -> Option<Band> {
		let at = node.source_range()?;
		let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		held.spans.iter().any(|span| span.start <= at.start && at.end <= span.end).then(|| match &held.selected {
			Some(selected) if selected.start < at.end && at.start < selected.end => Band::Selected,
			_ => Band::Bare,
		})
	}
}

/// `drawn` as an inline object `height` tall with its baseline `baseline` under its top. With a
/// `band` it gets the band behind it, as tall as the band the text view paints behind the words
/// beside it and never shorter than `drawn`. The band takes no room, so no line moves.
pub(super) fn on_bold_band(drawn: impl IntoElement, height: Pixels, baseline: Pixels, band: Option<Band>, context: &InlineRenderContext, window: &Window, cx: &App) -> InlineElement {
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
	let tint = matches!(band, Band::Selected).then(|| div().size_full().bg(cx.theme().selection));
	let behind = div().id(reg("reading:bold-band")).absolute().left_0().right_0().top(-above).bottom(-below).bg(cx.look().tokens.surface.highlight).children(tint).test_support();
	InlineElement::new(div().relative().flex_none().child(behind).child(drawn)).with_baseline(baseline)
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
