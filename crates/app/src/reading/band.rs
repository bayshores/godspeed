//! The bands behind the teacher's words: the highlighter behind bold (`**strong**`) words outside
//! headings, and Find's tone behind the places it found. `TeacherText` paints them behind the
//! words as range highlights, which the text view leaves bare under an inline object, so a formula
//! or a source mark among those words draws its own piece of the band. The view paints its
//! selection under an inline object, so a selected piece also draws the selection's tint.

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

/// Where the bold spans and the objects (formulas, in a line or on their own lines, and the tags
/// source marks are drawn from) of a source lie in it, in bytes.
#[derive(Default)]
pub(super) struct Marked {
	/// Every bold span that is not in a heading, its `**` included.
	pub(super) bold: Vec<Range<usize>>,
	pub(super) objects: Vec<Range<usize>>,
}

/// What `source` holds. The objects are looked for only when `with_objects`. A text that can hold
/// nothing looked for is not parsed.
pub(super) fn marked(source: &str, with_objects: bool) -> Marked {
	let mut marked = Marked::default();
	let with_objects = with_objects && (source.contains('$') || source.contains('<'));
	if !with_objects && !source.contains("**") && !source.contains("__") {
		return marked;
	}
	let Some(root) = parse_mdast(source, &markdown_math_options()) else {
		return marked;
	};
	let mut pending = vec![(&root, false)];
	while let Some((node, in_heading)) = pending.pop() {
		let at = || node.position().map(|at| at.start.offset..at.end.offset);
		match node {
			Node::Strong(_) if !in_heading => marked.bold.extend(at()),
			Node::InlineMath(_) | Node::Math(_) | Node::Html(_) if with_objects => marked.objects.extend(at()),
			_ => {}
		}
		let in_heading = in_heading || matches!(node, Node::Heading(_));
		pending.extend(node.children().into_iter().flatten().map(|child| (child, in_heading)));
	}
	marked
}

/// Find's tone behind a place it found, stronger behind the one it shows.
pub(super) fn find_tone(shown: bool, cx: &App) -> Hsla {
	cx.look().tokens.status.soon.opacity(if shown { 0.6 } else { 0.25 })
}

/// What lies behind the objects of one text, by where they were written in its source. The
/// text sets the bold spans and the objects Find found when a parse lands or Find moves, and the
/// selection as it draws; its inline plug-ins read them while they draw.
#[derive(Default)]
pub(crate) struct Bands(Mutex<Held>);

#[derive(Default)]
struct Held {
	bold: Vec<Range<usize>>,
	/// Each object Find found a place in, and whether it is the place Find shows.
	found: Vec<(Range<usize>, bool)>,
	selected: Option<Range<usize>>,
}

/// The piece of the band behind one inline object.
#[derive(Clone, Copy)]
pub(super) struct Band {
	bold: bool,
	/// Find found a place in it, and whether it is the place Find shows.
	found: Option<bool>,
	selected: bool,
}

impl Bands {
	pub(super) fn set(&self, bold: Vec<Range<usize>>, found: Vec<(Range<usize>, bool)>) {
		let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		(held.bold, held.found) = (bold, found);
	}

	pub(super) fn select(&self, selected: Option<Range<usize>>) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).selected = selected;
	}

	/// Whether Find found a place in `node`, and then whether it is the place Find shows.
	pub(super) fn found(&self, node: &MarkdownNode) -> Option<bool> {
		let at = node.source_range()?;
		self.0.lock().unwrap_or_else(PoisonError::into_inner).found.iter().find(|(object, _)| *object == at).map(|(_, shown)| *shown)
	}

	/// The band for the inline `node`, when it was written among bold words or Find found a place
	/// in it.
	pub(super) fn band(&self, node: &MarkdownNode) -> Option<Band> {
		let at = node.source_range()?;
		let found = self.found(node);
		let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		let bold = held.bold.iter().any(|span| span.start <= at.start && at.end <= span.end);
		let selected = held.selected.as_ref().is_some_and(|selected| selected.start < at.end && at.start < selected.end);
		(bold || found.is_some()).then_some(Band { bold, found, selected })
	}
}

/// `drawn` as an inline object `height` tall with its baseline `baseline` under its top. With a
/// `band` it gets the band behind it, as tall as the band the text view paints behind the words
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
	// The view's own selection tint lies under the object's box. The highlighter covers it, so the
	// tint is drawn again over the whole band; under Find's sheer tone alone it still shows, and
	// only the band's parts above and below the box need it.
	let selection = cx.theme().selection;
	let tint = match (band.selected, band.bold) {
		(false, _) => Vec::new(),
		(true, true) => vec![whole().bg(selection)],
		(true, false) => vec![layer().top_0().h(above).bg(selection), layer().bottom_0().h(below).bg(selection)],
	};
	let behind = layer()
		.id(reg("reading:band"))
		.top(-above)
		.bottom(-below)
		.when(band.bold, |behind| behind.bg(cx.look().tokens.surface.highlight))
		.children(band.found.map(|shown| whole().bg(find_tone(shown, cx))))
		.children(tint)
		.test_support();
	InlineElement::new(div().relative().flex_none().child(behind).child(drawn)).with_baseline(baseline)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn bold(source: &str) -> Vec<&str> {
		let mut ranges = marked(source, false).bold;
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

	#[test]
	fn formulas_and_tags_are_the_objects_and_are_looked_for_only_when_asked() {
		let source = "At $t = 2$ it holds <lh-cite n=\"1\"/>.\n\n$$\nx^2\n$$\n";
		assert!(marked(source, false).objects.is_empty());
		let mut objects: Vec<&str> = marked(source, true).objects.into_iter().map(|range| &source[range]).collect();
		objects.sort_unstable();
		assert_eq!(objects, vec!["$$\nx^2\n$$", "$t = 2$", "<lh-cite n=\"1\"/>"]);
	}
}
