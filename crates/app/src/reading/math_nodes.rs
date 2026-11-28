//! The math in Markdown: `$...$` in a line and `$$...$$` on its own lines. Each formula is laid
//! out when the text is parsed, off the main thread, and drawn by `Formula`. One that cannot
//! be laid out shows as the LaTeX it was written as.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::component::text::{
	InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, markdown_ast,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, Window, div};

use crate::math::{Formula, Laid, Placement, lay_out};

/// What the formulas of one text came to, by each one's place in the text, so that a text parsed
/// again while it streams in counts every formula once.
#[derive(Default)]
pub(crate) struct MathTally(Mutex<BTreeMap<usize, bool>>);

impl MathTally {
	fn note(&self, place: usize, laid_out: bool) {
		self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(place, laid_out);
	}

	/// How many formulas the text holds, and how many of them could not be laid out.
	pub(crate) fn counts(&self) -> (usize, usize) {
		let notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
		(notes.len(), notes.values().filter(|laid_out| !**laid_out).count())
	}
}

/// `view` with its math drawn, and what became of each formula noted in `tally`.
pub(crate) fn with_math(view: TextView, tally: &Arc<MathTally>) -> TextView {
	view.plugin(InlineMath(tally.clone())).plugin(DisplayMath(tally.clone()))
}

/// A short text with its math drawn, parsed where it is drawn: a question, an answer in the
/// record, a question on Progress.
pub(crate) fn math_line(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
	with_math(TextView::markdown(id, text), &Arc::default())
}

/// Lays a formula out and notes how it went. The node's text stays the formula's source with its
/// dollar signs, which is what copying it gives.
fn formula_node(name: &'static str, latex: &str, placement: Placement, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>, tally: &MathTally) -> Option<MarkdownNode> {
	let place = cx.offset() + node.position()?.start.offset;
	let laid = lay_out(latex, placement);
	tally.note(place, laid.is_ok());
	let source = cx.node_source(node).unwrap_or(latex);
	Some(MarkdownNode::new(name, laid).text(source).markdown(source))
}

const INLINE: &str = "inline-math";
const DISPLAY: &str = "display-math";

struct InlineMath(Arc<MathTally>);

impl MarkdownPlugin for InlineMath {
	fn name(&self) -> &str {
		INLINE
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::InlineMath(math) = node else { return None };
		formula_node(INLINE, &math.value, Placement::Inline, node, cx, &self.0)
	}

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, _: &mut Window, _: &mut App) -> Option<InlineElement> {
		// Without an element the view shows the node's text, the formula's source.
		let laid = node.data::<Result<Laid, String>>()?.as_ref().ok()?;
		let formula = Formula::new(laid.clone(), context.font_size(), context.text_style().color);
		let baseline = formula.baseline();
		Some(InlineElement::new(formula).with_baseline(baseline))
	}
}

struct DisplayMath(Arc<MathTally>);

impl MarkdownPlugin for DisplayMath {
	fn is_block(&self) -> bool {
		true
	}

	fn name(&self) -> &str {
		DISPLAY
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::Math(math) = node else { return None };
		formula_node(DISPLAY, &math.value, Placement::Display, node, cx, &self.0)
	}

	fn render(&self, node: &MarkdownNode, window: &mut Window, _: &mut App) -> impl IntoElement {
		let text = window.text_style();
		let drawn: AnyElement = match node.data::<Result<Laid, String>>() {
			Some(Ok(laid)) => Formula::new(laid.clone(), text.font_size.to_pixels(window.rem_size()), text.color).into_any_element(),
			_ => node.as_text().to_string().into_any_element(),
		};
		div().flex().justify_center().py_1().child(drawn)
	}
}
