//! Source marks in the teacher's text. The teacher writes `[[<file id>/<place>/<file name>]]` or a
//! web address in double brackets after a sentence (gs-core reads the marks). The text shows each
//! source as a small number that can be clicked, numbered in the order the sources first appear.

use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::prelude::*;
use gpui_kit::{App, TestSupportExt as _, Window, div, px};
use gs_core::messages::citations::{CiteMark, replace_cite_marks};
use tokio::sync::mpsc::UnboundedSender;

use crate::look::ActiveLook as _;

/// The inline HTML a mark becomes on its way into the Markdown view, which parses it as one node.
const TAG: &str = "<lh-cite n=\"";
const TAG_END: &str = "\"/>";

/// A source a mark points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
	File { file_id: String, range: String, name: String },
	Web { url: String },
}

impl Source {
	/// How the source reads in a line of text: "Week 6 slides.pdf, p. 12".
	pub(crate) fn label(&self) -> String {
		match self {
			Self::File { range, name, .. } => format!("{name}, {range}"),
			Self::Web { url } => url.clone(),
		}
	}

	/// Two marks of one place in one file are one source, whatever name each gives the file.
	fn same(&self, other: &Self) -> bool {
		match (self, other) {
			(Self::File { file_id, range, .. }, Self::File { file_id: their_id, range: their_range, .. }) => file_id == their_id && range == their_range,
			(Self::Web { url }, Self::Web { url: their_url }) => url == their_url,
			_ => false,
		}
	}
}

/// The text with each mark swapped for a numbered tag, and the sources by number (tag n is
/// `sources[n - 1]`). A passage id the server never checked shows nothing.
pub(crate) fn number_marks(text: &str) -> (String, Vec<Source>) {
	let mut sources: Vec<Source> = Vec::new();
	let shown = replace_cite_marks(text, |mark| {
		let source = match mark {
			CiteMark::Passage { .. } => return String::new(),
			CiteMark::File { file_id, range, name, .. } => Source::File { file_id, range, name },
			CiteMark::Web { url } => Source::Web { url },
		};
		let number = match sources.iter().position(|known| known.same(&source)) {
			Some(at) => at + 1,
			None => {
				sources.push(source);
				sources.len()
			}
		};
		format!("{TAG}{number}{TAG_END}")
	});
	(shown, sources)
}

/// The part of a streamed `text` whose marks are whole: all but a mark still being written at its
/// end (or a lone `[` that may begin one), which would otherwise flash as brackets.
pub(crate) fn whole_marks(text: &str) -> &str {
	let open = text.rfind("[[").filter(|&at| !text[at..].contains("]]") && !text[at..].contains('\n'));
	match open {
		Some(at) => &text[..at],
		None => text.strip_suffix('[').unwrap_or(text),
	}
}

/// Draws each numbered tag as a mark that sends its number to `opened` when clicked.
pub(crate) struct SourceMarks(pub(crate) UnboundedSender<usize>);

impl MarkdownPlugin for SourceMarks {
	fn name(&self) -> &str {
		"source-mark"
	}

	fn parse(&self, node: &markdown_ast::Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::Html(html) = node else { return None };
		let number: usize = html.value.strip_prefix(TAG)?.strip_suffix(TAG_END)?.parse().ok()?;
		let shown = format!("[{number}]");
		Some(MarkdownNode::new("source-mark", number).text(shown.clone()).markdown(shown))
	}

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
		let number = *node.data::<usize>()?;
		let opened = self.0.clone();
		let tokens = &cx.look().tokens;
		let mark = div()
			.id(("source-mark", number))
			.test_support()
			.ml(px(2.))
			.px(px(4.))
			.rounded(tokens.radius.block)
			.bg(tokens.surface.sheet)
			.border_1()
			.border_color(tokens.surface.border)
			.font_family(tokens.fonts.pixel)
			.text_color(tokens.text.two)
			.text_size(context.font_size() * 0.72)
			.cursor_pointer()
			.child(number.to_string())
			.on_click(move |_, _, _| {
				if opened.send(number).is_err() {
					eprintln!("[reading] source mark {number} was clicked after its text closed");
				}
			});
		Some(InlineElement::new(mark))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn marks_of_one_place_share_a_number_and_unchecked_passages_show_nothing() {
		let text = "One [[f_0123456789ab/p. 2/a.pdf]]. Two [[https://example.com/x]]. Again [[f_0123456789ab/p. 2/a copy.pdf]]. Raw [[f_0123456789ab:7]].";
		let (shown, sources) = number_marks(text);
		assert_eq!(shown, format!("One {TAG}1{TAG_END}. Two {TAG}2{TAG_END}. Again {TAG}1{TAG_END}. Raw ."));
		assert_eq!(sources.iter().map(Source::label).collect::<Vec<_>>(), ["a.pdf, p. 2", "https://example.com/x"]);
	}

	#[test]
	fn a_mark_being_written_waits_and_other_brackets_do_not() {
		assert_eq!(whole_marks("See [[f_0123456789ab/p. 2"), "See ");
		assert_eq!(whole_marks("See ["), "See ");
		assert_eq!(whole_marks("See [[a]] and [[b]]"), "See [[a]] and [[b]]");
		assert_eq!(whole_marks("A list [[x\nnext line"), "A list [[x\nnext line");
	}

	#[test]
	fn a_mark_inside_code_or_math_stays_as_written() {
		let text = "`[[f_0123456789ab/p. 2/a.pdf]]` and $[[f_0123456789ab/p. 2/a.pdf]]$";
		assert_eq!(number_marks(text), (text.to_owned(), Vec::new()));
	}
}
