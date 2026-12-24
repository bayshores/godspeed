//! The math in Markdown: `$...$` in a line and `$$...$$` on its own lines. Each formula is laid
//! out when the text is parsed, off the main thread, and drawn by `Formula`. Display equations
//! and tables wider than their column scroll horizontally; wide inline formulas scale down smoothly to fit.
//! One that cannot be laid out shows as the LaTeX it was written as.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash as _, Hasher as _};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use gpui_kit::component::text::{
	InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewStyle, markdown_ast,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Overflow, Pixels, SharedString, StyleRefinement, TestSupportExt as _, WeakEntity, Window, canvas, div, px};

use super::band::{Bands, find_tone, on_band};
use super::kept::Kept;
use super::marks::without_tables;
use super::repair::{formula_rows, repair_math_for_display, replace_escaped_dollars, strip_quotes, transform_math_delimiters};
use super::spans::{code_ranges, container_lead, every_node, markdown_math_options, parse_fence_open, parse_mdast, quotes_ahead};
use super::tags::show_tags;
use crate::kit::reg;
use crate::math::{Formula, Laid, MATH_SCALE, Placement, lay_out, sideways};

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

/// `view` with its math drawn, and what became of each formula noted in `tally`. A formula in a
/// line is drawn on the band `bands` holds for it, and one on its own lines in Find's tone when
/// Find found a place in it. When `width` is
/// supplied, inline formulas scale to stay inside that measured column width. `owner` keeps scroll
/// element ids distinct across passages in the same window.
pub(crate) fn with_math(view: TextView, tally: &Arc<MathTally>, bands: &Arc<Bands>, width: Option<Arc<AtomicU32>>, owner: u64) -> TextView {
	view.plugin(InlineMath { tally: tally.clone(), bands: bands.clone(), width, owner }).plugin(DisplayMath { tally: tally.clone(), bands: bands.clone(), owner })
}

/// A column's measured width, kept under `key` across frames, for `width_sensor` to write and
/// `math_line_within` to read.
pub(crate) fn column_width(key: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Arc<AtomicU32> {
	window.use_keyed_state(key, cx, |_, _| Arc::new(AtomicU32::new(0))).read(cx).clone()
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

/// Whether text a tool wrote holds math to draw: `$..$`, `\(..\)` or `\[..\]`.
pub(crate) fn has_math(text: &str) -> bool {
	text.contains('$') || text.contains("\\(") || text.contains("\\[")
}

/// A short tool-authored text with its math drawn (a question, an answer in the record, a question
/// on Progress): applies display-only recovery and legacy delimiter conversion before parsing.
pub(crate) fn math_line(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
	line_with_math(id.into(), text.into(), None)
}

/// `math_line` in a column whose width `width_sensor` measures into `width`: its inline formulas
/// scale to stay inside the column rather than the window.
pub(crate) fn math_line_within(id: impl Into<ElementId>, text: impl Into<SharedString>, width: Arc<AtomicU32>) -> TextView {
	line_with_math(id.into(), text.into(), Some(width))
}

/// A tool-written text whose math fits the column it is drawn in: `math_line_within` with its own
/// `width_sensor`, the width kept under `key`, whose change draws the view again.
pub(crate) fn fitted_math(key: &str, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> gpui_kit::Div {
	let kept = window.use_keyed_state(ElementId::Name(format!("{key}:w").into()), cx, |_, _| Arc::new(AtomicU32::new(0)));
	let width = kept.read(cx).clone();
	div().w_full().min_w_0().child(width_sensor(width.clone(), kept.downgrade())).child(math_line_within(ElementId::Name(key.to_owned().into()), text, width))
}

/// One-line tool text with inline math plus the minimum box height needed so tall formulas
/// (2x2 matrices, stacked fractions) are never sliced vertically by `max_lines(1)`.
pub(crate) fn one_line_math(id: impl Into<ElementId>, raw: impl Into<SharedString>, text_size: Pixels, line_height: Pixels) -> (TextView, Pixels) {
	let id = id.into();
	let raw = raw.into();
	let (prepared, max_ascent_em, max_descent_em) = prepare_one_line_math(raw.as_ref());
	let mut hasher = DefaultHasher::new();
	id.hash(&mut hasher);
	let owner = hasher.finish();
	let view = with_math(TextView::markdown(id, prepared), &Arc::default(), &Arc::default(), None, owner).max_lines(1);
	let em = f32::from(text_size) * MATH_SCALE;
	let ts = f32::from(text_size);
	let lh = f32::from(line_height);
	// `TextView::max_lines(1)` centers the text's baseline inside `line_height` and clips at
	// `line_height`. Grow `line_height` symmetrically around that baseline so tall inline formulas
	// (2x2 matrices, fractions) fit completely inside the single line without vertical slicing.
	let needed = if max_ascent_em > 0.0 || max_descent_em > 0.0 {
		let above = em * max_ascent_em;
		let below = em * max_descent_em;
		let base_shift = ts * 0.45;
		let for_top = 2.0 * above - base_shift;
		let for_bottom = 2.0 * below + base_shift;
		for_top.max(for_bottom).max(above + below + 4.0).max(lh).ceil() + 2.0
	} else {
		lh
	};
	(view, px(needed))
}

/// Flattens display math (`$$...$$`, `\[...\]`) to inline `$...$` and collapses line breaks so a
/// one-line preview keeps its formulas on the single shown line. A table goes, and a code block
/// becomes code within the words, so its fence loses the language named after it and its dollar
/// signs stay.
fn flatten_one_line_math(raw: &str) -> String {
	let prepared = without_tables(show_tags(&transform_math_delimiters(&repair_math_for_display(raw))));
	let code = if prepared.contains("$$") { code_ranges(&prepared) } else { Vec::new() };
	// Where the next `$$` that is not in code stands in `tail`, the end of `prepared` from some place on.
	let next_dollars = |tail: &str| {
		let from = prepared.len() - tail.len();
		tail.match_indices("$$").map(|(at, _)| at).find(|at| !code.iter().any(|range| range.contains(&(from + at))))
	};
	let mut out = String::with_capacity(prepared.len());
	let mut rest = prepared.as_str();
	while let Some(start) = next_dollars(rest) {
		let line = rest[..start].rfind('\n').map_or(0, |at| at + 1);
		let (_, quotes) = container_lead(&rest[line..start]);
		// On one line only the first quote mark is one; those of the lines after it would be words.
		out.push_str(&rest[..line]);
		out.push_str(if line == 0 { &rest[..start] } else { strip_quotes(&rest[line..start], quotes).0 });
		let after = &rest[start + 2..];
		if let Some(end) = next_dollars(after) {
			out.push('$');
			out.push_str(&replace_escaped_dollars(&formula_rows(&after[..end], quotes).join(" ")));
			out.push('$');
			rest = &after[end + 2..];
			if let Some(next) = rest.strip_prefix('\n') {
				out.push('\n');
				rest = strip_quotes(next, quotes).0;
			}
		} else {
			out.push_str("$$");
			rest = after;
		}
	}
	out.push_str(rest);
	let lines = out.split(['\r', '\n']).map(str::trim).filter(|s| !s.is_empty());
	lines.map(|line| parse_fence_open(line).map_or(line, |(_, ticks)| &line[..ticks])).collect::<Vec<_>>().join(" ")
}

fn measure_inline_math_extents(markdown: &str) -> (f32, f32) {
	let Some(root) = parse_mdast(markdown, &markdown_math_options()) else {
		return (0.0, 0.0);
	};
	let (mut max_ascent, mut max_descent) = (0.0_f32, 0.0_f32);
	for node in every_node(&root) {
		if let markdown_ast::Node::InlineMath(math) = node
			&& let Ok(laid) = lay_out(&math.value, Placement::Inline)
		{
			max_ascent = max_ascent.max(laid.ascent().max(0.0));
			max_descent = max_descent.max(laid.descent().max(0.0));
		}
	}
	(max_ascent, max_descent)
}

fn prepare_one_line_math(raw: &str) -> (SharedString, f32, f32) {
	static KEPT: LazyLock<Mutex<Kept<(SharedString, f32, f32)>>> = LazyLock::new(Mutex::default);
	KEPT.lock().unwrap_or_else(PoisonError::into_inner).get_or(raw, |raw| {
		let flat = flatten_one_line_math(raw);
		let (ascent, descent) = measure_inline_math_extents(&flat);
		(flat.into(), ascent, descent)
	})
}

/// Applies display-only math recovery and legacy delimiter conversion, once for each text.
fn prepare_math_markdown(raw: &str) -> SharedString {
	static KEPT: LazyLock<Mutex<Kept<SharedString>>> = LazyLock::new(Mutex::default);
	KEPT.lock().unwrap_or_else(PoisonError::into_inner).get_or(raw, |raw| show_tags(&transform_math_delimiters(&repair_math_for_display(raw))).into())
}

/// The style of a Markdown table that scrolls sideways once its columns cannot get narrower, so
/// that no column or formula in it is cut off for good. Its corners are square, whatever radius the
/// Kit's theme carries for its calendar: the Kit fills round ones with the page's color.
pub(super) fn sideways_table() -> StyleRefinement {
	let mut table = StyleRefinement::default().rounded(px(0.));
	table.overflow.x = Some(Overflow::Scroll);
	table
}

fn line_with_math(id: ElementId, raw: SharedString, width: Option<Arc<AtomicU32>>) -> TextView {
	let mut hasher = DefaultHasher::new();
	id.hash(&mut hasher);
	let owner = hasher.finish();
	let prepared = prepare_math_markdown(raw.as_ref());
	let view = TextView::markdown(id, prepared).style(TextViewStyle::default().table(sideways_table()));
	with_math(view, &Arc::default(), &Arc::default(), width, owner)
}

/// `formula` as it is copied: the quote marks that start its later lines in a quote are no part of
/// it. `before` is the text ahead of it.
fn without_quote_marks(formula: &str, before: &str) -> String {
	let quotes = quotes_ahead(before);
	if quotes == 0 || !formula.contains('\n') {
		return formula.to_owned();
	}
	formula_rows(formula, quotes).join("\n")
}

/// Lays a formula out and notes how it went. The node's text stays the formula's source with its
/// dollar signs, which is what copying it gives.
fn formula_node(name: &'static str, latex: &str, placement: Placement, node: &markdown_ast::Node, cx: &MarkdownParseContext<'_>, tally: &MathTally) -> Option<MarkdownNode> {
	let place = cx.offset() + node.position()?.start.offset;
	let laid = lay_out(latex, placement);
	tally.note(place, laid.is_ok());
	let source = without_quote_marks(cx.node_source(node).unwrap_or(latex), &cx.source()[..node.position()?.start.offset]);
	Some(MarkdownNode::new(name, laid).text(source.clone()).markdown(source))
}

const INLINE: &str = "inline-math";
const DISPLAY: &str = "display-math";
/// What a formula deep in lists is still given of the column.
const LEAST_ROOM: Pixels = px(40.);

struct InlineMath {
	tally: Arc<MathTally>,
	bands: Arc<Bands>,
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

	fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, window: &mut Window, cx: &mut App) -> Option<InlineElement> {
		// Without an element the view shows the node's text, the formula's source.
		let laid = node.data::<Result<Laid, String>>()?.as_ref().ok()?;
		let place = node.source_range().map_or(0, |r| r.start);
		let room = (self.max_width(window) - context.inset()).max(LEAST_ROOM);
		let formula = Formula::fitting(laid.clone(), context.font_size(), room, context.text_style().color, self.owner, place);
		let (height, baseline) = (formula.box_height(), formula.baseline());
		Some(on_band(formula, height, baseline, self.bands.band(node), context, window, cx))
	}
}

struct DisplayMath {
	tally: Arc<MathTally>,
	bands: Arc<Bands>,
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

	fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let text = window.text_style();
		let place = node.source_range().map_or(0, |r| r.start);
		let drawn: AnyElement = match node.data::<Result<Laid, String>>() {
			Some(Ok(laid)) => Formula::new(laid.clone(), text.font_size.to_pixels(window.rem_size()), text.color).into_any_element(),
			_ => node.as_text().to_string().into_any_element(),
		};
		let drawn = match self.bands.found(node) {
			Some(shown) => div().id(reg("reading:band")).flex_none().bg(find_tone(shown, cx)).child(drawn).test_support().into_any_element(),
			None => drawn,
		};
		// The row lets the inner box take the formula's width, so a wide one scrolls from its start
		// instead of spilling past both edges; a narrow one centres.
		sideways(&format!("math-display-{}-{place}", self.owner))
			.w_full()
			.flex()
			.py_1()
			.child(div().flex_none().min_w_full().flex().justify_center().child(drawn))
			.test_support()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_code_block_is_code_on_one_line_without_its_language() {
		assert_eq!(flatten_one_line_math("What does it print?\n```python\nx = 3\n\nprint(x)\n```"), "What does it print? ``` x = 3 print(x) ```");
		assert_eq!(flatten_one_line_math("```c\nint x;\n```\nWhat is `x`?"), "``` int x; ``` What is `x`?");
	}

	#[test]
	fn a_table_leaves_only_the_words_around_it_on_one_line() {
		assert_eq!(flatten_one_line_math("Which row is *wrong*?\n\n| n | $n^2$ |\n|---|---|\n| 2 | 5 |\n\nPick one."), "Which row is *wrong*? Pick one.");
	}

	#[test]
	fn dollar_signs_in_code_stay_on_one_line() {
		assert_eq!(flatten_one_line_math("What do `echo $$` and `kill $$` do?"), "What do `echo $$` and `kill $$` do?");
		assert_eq!(flatten_one_line_math("`$$` opens $$x$$"), "`$$` opens $x$");
		assert_eq!(flatten_one_line_math("What does it make?\n```sql\nAS $$\nBEGIN\n$$\n```"), "What does it make? ``` AS $$ BEGIN $$ ```");
	}

	#[test]
	fn a_formula_with_a_money_sign_stays_whole_on_one_line() {
		for source in [r"A ticket costs \(\$5\).", r"A ticket costs $$\$5$$.", "A ticket costs\n$$\n\\$5\n$$\n."] {
			let line = flatten_one_line_math(source);
			let root = parse_mdast(&line, &markdown_math_options()).expect("the line parses");
			let Some([markdown_ast::Node::Paragraph(line)]) = root.children().map(Vec::as_slice) else { panic!("one paragraph, not {root:?}") };
			let [_, markdown_ast::Node::InlineMath(math), markdown_ast::Node::Text(after)] = line.children.as_slice() else { panic!("words, a formula and words, not {line:?}") };
			assert_eq!((math.value.as_str(), after.value.trim()), (r"\text{\textdollar}5", "."), "{source}");
		}
	}

	#[test]
	fn a_quoted_formula_keeps_no_quote_mark_on_one_line() {
		assert_eq!(flatten_one_line_math("> \\[x = 1\\]"), "> $x = 1$");
		assert_eq!(flatten_one_line_math("> So \\[x\n> > 1\\] ok"), "> So $x > 1$ ok");
	}
}
