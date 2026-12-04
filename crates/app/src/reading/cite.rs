//! Source marks in the teacher's text. The teacher writes `[[<file id>/<place>/<file name>]]` or a
//! web address in double brackets after a sentence (gs-core reads the marks). Each source renders as
//! a borderless superscript `font-ui` number (`0.7em`) in `tokens.active_spot` with `110ms` subtle
//! hover tint.

use std::sync::Arc;

use gpui_kit::component::text::{InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::prelude::*;
use gpui_kit::{App, TestSupportExt as _, Window, div, px, relative};
use gs_core::messages::citations::{CiteMark, replace_cite_marks};
use tokio::sync::mpsc::UnboundedSender;

use super::bold_mark::{BoldSpans, on_bold_band};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// The inline HTML a mark becomes on its way into the Markdown view, which parses it as one node.
const TAG: &str = "<lh-cite n=\"";
const TAG_END: &str = "\"/>";
/// Relative font size of superscript citation numbers (`0.7em`, `globals.css:881`).
pub(crate) const CITE_FONT_SCALE: f32 = 0.7;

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

/// Draws each numbered tag as a borderless superscript `font-ui` number (`0.7em`) in `active_spot`,
/// on the highlighter band where it lies in one of `bold`'s spans. A clicked one sends its number
/// to `opened`.
pub(crate) struct SourceMarks {
	pub(crate) opened: UnboundedSender<usize>,
	pub(crate) bold: Arc<BoldSpans>,
}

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

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, window: &mut Window, cx: &mut App) -> Option<InlineElement> {
		let number = *node.data::<usize>()?;
		let opened = self.opened.clone();
		let hovered_state = window.use_keyed_state(("source-mark-hover", number), cx, |_, _| false);
		let hovered = *hovered_state.read(cx);
		let (ui_font, spot, fg, hover_mv) = {
			let look = cx.look();
			(look.tokens.fonts.ui, look.tokens.active_spot, look.tokens.text.one, look.moves.hover)
		};
		let mv = if hovered { hover_mv.enter } else { hover_mv.leave };
		let (bg, ink) = window.with_element_namespace(("source-mark", number), |window| {
			let bg = motion::to("cite-bg", if hovered { fg.opacity(0.10) } else { fg.opacity(0.) }, mv, Travel::Tone, window, cx);
			let ink = motion::to("cite-ink", if hovered { fg } else { spot }, mv, Travel::Tone, window, cx);
			(bg, ink)
		});
		let hover_write = hovered_state.clone();
		let super_size = context.font_size() * CITE_FONT_SCALE;
		// Keep the baseline strictly below the integer outer height so layout rounding never drops
		// the inline object, lifting the mark cleanly above the text baseline as a superscript.
		let outer_h = (f32::from(context.font_size()) * 1.15).ceil().max(16.);
		let mark = div()
			.id(("source-mark", number))
			.test_support()
			.px(px(2.))
			.bg(bg)
			.font_family(ui_font)
			.text_color(ink)
			.text_size(super_size)
			.line_height(relative(1.1))
			.cursor_pointer()
			.on_hover(move |over, _, cx| {
				if *hover_write.read(cx) != *over {
					hover_write.update(cx, |h, cx| {
						*h = *over;
						cx.notify();
					});
				}
			})
			.child(number.to_string())
			.on_click(move |_, _, _| {
				if opened.send(number).is_err() {
					eprintln!("[reading] source mark {number} was clicked after its text closed");
				}
			});
		let outer = div().ml(px(1.)).h(px(outer_h)).flex().items_start().child(mark);
		Some(on_bold_band(outer, px(outer_h), px(outer_h - 1.), self.bold.band(node), context, window, cx))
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
