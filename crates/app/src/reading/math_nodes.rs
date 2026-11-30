//! The math in Markdown: `$...$` in a line and `$$...$$` on its own lines. Each formula is laid
//! out when the text is parsed, off the main thread, and drawn by `Formula`. Display equations
//! wider than their column scroll horizontally; wide inline formulas scale down smoothly to fit.
//! One that cannot be laid out shows as the LaTeX it was written as.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::component::text::{
	InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, markdown_ast,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Pixels, SharedString, WeakEntity, Window, canvas, div, px};

use super::repair::{repair_math_for_display, transform_math_delimiters};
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

/// `view` with its math drawn, and what became of each formula noted in `tally`. When `width` is
/// supplied, inline formulas scale to stay inside that measured column width. `owner` keeps scroll
/// element ids distinct across passages in the same window.
pub(crate) fn with_math(view: TextView, tally: &Arc<MathTally>, width: Option<Arc<AtomicU32>>, owner: u64) -> TextView {
	view.plugin(InlineMath { tally: tally.clone(), width, owner }).plugin(DisplayMath { tally: tally.clone(), owner })
}

/// Zero-height width sensor that stores a column's width for `InlineMath` and notifies `owner`
/// once when the column resizes, asking zero frames at rest.
pub(crate) fn width_sensor<T: 'static>(width: Arc<AtomicU32>, owner: WeakEntity<T>) -> AnyElement {
	canvas(
		move |bounds, window, cx| {
			let next = f32::from(bounds.size.width);
			let prev = f32::from_bits(width.load(Ordering::Relaxed));
			if next > 1.0 && (next - prev).abs() > 0.5 {
				width.store(next.to_bits(), Ordering::Relaxed);
				let owner = owner.clone();
				window.defer(cx, move |_, cx| {
					owner.update(cx, |_, cx| cx.notify()).unwrap_or_default();
				});
			}
		},
		|_, (), _, _| {},
	)
	.w_full()
	.h_0()
	.into_any_element()
}

/// A short tool-authored text with its math drawn (a question, an answer in the record, a question
/// on Progress): applies display-only recovery and legacy delimiter conversion before parsing.
pub(crate) fn math_line(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
	let id = id.into();
	let mut hasher = DefaultHasher::new();
	id.hash(&mut hasher);
	let owner = hasher.finish();
	let raw = text.into();
	let prepared = transform_math_delimiters(&repair_math_for_display(raw.as_ref()));
	with_math(TextView::markdown(id, prepared), &Arc::default(), None, owner)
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

struct InlineMath {
	tally: Arc<MathTally>,
	width: Option<Arc<AtomicU32>>,
	owner: u64,
}

impl InlineMath {
	fn max_width(&self, window: &Window) -> Pixels {
		if let Some(bits) = self.width.as_ref().map(|w| w.load(Ordering::Relaxed)) {
			let measured = f32::from_bits(bits);
			if measured > 1.0 {
				return px(measured);
			}
		}
		(window.viewport_size().width - px(64.)).max(px(240.))
	}
}

impl MarkdownPlugin for InlineMath {
	fn name(&self) -> &str {
		INLINE
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::InlineMath(math) = node else { return None };
		formula_node(INLINE, &math.value, Placement::Inline, node, cx, &self.tally)
	}

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, window: &mut Window, _: &mut App) -> Option<InlineElement> {
		// Without an element the view shows the node's text, the formula's source.
		let laid = node.data::<Result<Laid, String>>()?.as_ref().ok()?;
		let place = node.source_range().map_or(0, |r| r.start);
		let formula = Formula::fitting(laid.clone(), context.font_size(), self.max_width(window), context.text_style().color, self.owner, place);
		let baseline = formula.baseline();
		Some(InlineElement::new(formula).with_baseline(baseline))
	}
}

struct DisplayMath {
	tally: Arc<MathTally>,
	owner: u64,
}

impl MarkdownPlugin for DisplayMath {
	fn is_block(&self) -> bool {
		true
	}

	fn name(&self) -> &str {
		DISPLAY
	}

	fn parse(&self, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
		let markdown_ast::Node::Math(math) = node else { return None };
		formula_node(DISPLAY, &math.value, Placement::Display, node, cx, &self.tally)
	}

	fn render(&self, node: &MarkdownNode, window: &mut Window, _: &mut App) -> impl IntoElement {
		let text = window.text_style();
		let place = node.source_range().map_or(0, |r| r.start);
		let drawn: AnyElement = match node.data::<Result<Laid, String>>() {
			Some(Ok(laid)) => Formula::new(laid.clone(), text.font_size.to_pixels(window.rem_size()), text.color).into_any_element(),
			_ => node.as_text().to_string().into_any_element(),
		};
		div()
			.id(ElementId::Name(format!("display-math-{}-{place}", self.owner).into()))
			.w_full()
			.min_w_0()
			.overflow_x_scroll()
			.py_1()
			.child(div().min_w_full().flex().justify_center().child(drawn))
	}
}
