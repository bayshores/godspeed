//! Code in the teacher's text: fenced blocks number each logical line in a 24 px right-aligned
//! column ending 16 px before the code, and soft-wrap long lines cleanly inside the block while
//! keeping every subsequent line number aligned with its logical line. Inline code lies on the tone
//! with 6 px of room on either side and one 2 px step cut from each corner.
//!
//! GPUI Kit's code block has no gutter, so the block keeps the column's room in its left padding,
//! and a canvas in the block's corner (where the Copy key sits) paints the numbers. Keeping
//! `overflow.y = Scroll` keeps the Kit's scroll wrapper active so the canvas reads the block's
//! exact painted bounds from `codeblock-scroll` and shapes each logical line at the same wrap
//! width GPUI's `StyledText` uses.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, BoxShadow, ContentMask, ElementId, Hsla, Overflow, Pixels, ScrollHandle, SharedString, StyleRefinement, TextAlign, TextRun, Window, canvas, font, point, px, relative, transparent_black};
use markdown::mdast::Node;

use super::diagram::is_diagram;
use super::spans::{markdown_math_options, parse_mdast};
use crate::look::ActiveLook as _;

/// The code's line height, as a share of its size (`--text-sm--line-height`).
const LEADING: f32 = 1.5;
/// The block's room above the code and on either side of it.
const TOP: f32 = 14.;
const SIDE: f32 = 16.;
/// The base numbers' column at 100% zoom and the room between it and the code (`before:w-6`, `before:mr-4`).
const COLUMN: f32 = 24.;
const GAP: f32 = 16.;
/// Inline code's size as a share of the text it lies in (`text-[0.9em]`), its room on either side
/// of its words (`px-1.5`), and the step cut from its corners.
const INLINE_SIZE: f32 = 0.9;
const INLINE_SIDE: f32 = 6.;
const INLINE_STEP: f32 = 2.;

/// Cached per-logical-line wrapped heights so scrolling a code block does not re-shape its text.
#[derive(Default)]
struct WrappedHeightsCache {
	code: SharedString,
	size: Pixels,
	leading: Pixels,
	wrap_width_bits: u32,
	family: SharedString,
	heights: Vec<Pixels>,
}

/// The size of a code block's type and of its line numbers, so the numbers stay on their lines: the
/// look's small type (Tauri's `--text-sm`), which follows the text size setting.
fn code_size(cx: &App) -> Pixels {
	cx.look().tokens.type_.small.size
}

/// Width of the right-aligned line-number gutter: exact 24 px at 100% zoom (`<= 13.5 px`), scaling
/// with the code font size so 3-digit line numbers never clip left at 150-200% zoom.
fn column_width(size: Pixels) -> f32 {
	if f32::from(size) <= 13.5 { COLUMN } else { (f32::from(size) * 2.2).ceil().max(COLUMN) }
}

/// The code block's look on top of `block`: soft-wrapped lines inside the reading column, its type
/// at the code size, and the numbers' room when `numbered`.
pub(super) fn block_style(block: StyleRefinement, numbered: bool, cx: &App) -> StyleRefinement {
	let size = code_size(cx);
	let left = if numbered { SIDE + column_width(size) + GAP } else { SIDE };
	let mut block = block.pt(px(TOP)).pl(px(left)).pr(px(SIDE)).text_size(size).line_height(relative(LEADING));
	// Vertical scroll mode keeps the Kit's `codeblock-scroll` wrapper active (exposing block bounds
	// for line numbers and pinning the Copy key) while allowing long lines to wrap within `w_full`.
	block.overflow.y = Some(Overflow::Scroll);
	block
}

/// Inline code's box on the `tone`, its type sized from `body`. The Kit takes a size, not a share,
/// so code in a heading is sized from the body too. A box style takes one fill with round corners,
/// so the fill is four hard shadows, each the box less the step, moved a step up, down, left and
/// right: together they cover the box but for a step square at each corner, as Tauri's two crossed
/// fills do.
pub(super) fn inline_style(tone: Hsla, body: Pixels) -> StyleRefinement {
	let step = |x: f32, y: f32| BoxShadow { color: tone, offset: point(px(x), px(y)), blur_radius: px(0.), spread_radius: px(-INLINE_STEP), inset: false };
	let mut style = StyleRefinement::default().text_size(body * INLINE_SIZE).px(px(INLINE_SIDE)).bg(transparent_black());
	style.box_shadow = Some(vec![step(0., INLINE_STEP), step(0., -INLINE_STEP), step(INLINE_STEP, 0.), step(-INLINE_STEP, 0.)]);
	style
}

/// Whether any code block in `markdown`, the passage as the Kit is handed it, shows numbers.
pub(super) fn wants_room(markdown: &str) -> bool {
	let Some(root) = parse_mdast(markdown, &markdown_math_options()) else { return true };
	let mut pending = vec![&root];
	while let Some(node) = pending.pop() {
		if let Node::Code(code) = node
			&& !code.lang.as_deref().is_some_and(is_diagram)
			&& first_number(code.meta.as_deref(), &code.value).is_some()
		{
			return true;
		}
		pending.extend(node.children().into_iter().flatten());
	}
	false
}

/// The canvas that numbers `block`'s lines, placed in its corner, for a passage that keeps the
/// numbers' room; none for a block that shows no numbers.
pub(super) fn numbers(block: &CodeBlock, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let code = block.code();
	let first = first_number(block.meta().as_deref(), &code)?;
	// The Kit keys a scrolling block's handle by the start of its source span under this name, so
	// only a block with a span (a parsed fence) is numbered; a block without one, from a raw HTML
	// `<pre>`, it keys by an index this view cannot see.
	let span_start = block.span?.start;
	let id: ElementId = ("codeblock-scroll", span_start).into();
	let scroll = window.use_keyed_state(id, cx, |_, _| ScrollHandle::default()).read(cx).clone();
	let cache = window
		.use_keyed_state(("codeblock-line-heights", span_start), cx, |_, _| Rc::new(RefCell::new(WrappedHeightsCache::default())))
		.read(cx)
		.clone();
	let (ink, size) = (cx.look().tokens.text.two.opacity(0.5), code_size(cx));
	let col_w = column_width(size);
	let mono_family = BaseTheme::global(cx).tokens.typography.mono.clone();
	let face = font(mono_family.clone());
	let paint = move |_, (), window: &mut Window, cx: &mut App| {
		let (bounds, offset) = (scroll.bounds(), scroll.offset());
		if bounds.size.width <= px(0.) {
			return;
		}
		let leading = window.pixel_snap(size * LEADING);
		let wrap_width = (bounds.size.width - px(SIDE + col_w + GAP + SIDE)).max(px(1.));
		let wrap_bits = f32::from(wrap_width).to_bits();
		let heights = {
			let mut cached = cache.borrow_mut();
			if cached.code != code || cached.size != size || cached.leading != leading || cached.wrap_width_bits != wrap_bits || cached.family != mono_family {
				let code_run = TextRun { len: code.len(), font: face.clone(), color: ink, background_color: None, underline: None, strikethrough: None };
				let next = match window.text_system().shape_text(code.clone(), size, &[code_run], Some(wrap_width), None) {
					Ok(lines) => lines.iter().map(|line| line.size(leading).height).collect(),
					Err(err) => {
						eprintln!("[reading] could not wrap code lines for numbering: {err:?}");
						vec![leading; code.split('\n').count()]
					}
				};
				cached.code = code.clone();
				cached.size = size;
				cached.leading = leading;
				cached.wrap_width_bits = wrap_bits;
				cached.family = mono_family.clone();
				cached.heights = next;
			}
			cached.heights.clone()
		};
		window.with_content_mask(Some(ContentMask { bounds }), |window| {
			let mut y = px(TOP);
			for at in 0..code.split('\n').count() {
				let number: SharedString = (first + at).to_string().into();
				let run = TextRun { len: number.len(), font: face.clone(), color: ink, background_color: None, underline: None, strikethrough: None };
				let shaped = window.text_system().shape_line(number, size, &[run], None);
				let origin = bounds.origin + offset + point(px(SIDE), y);
				if let Err(err) = shaped.paint(origin, leading, TextAlign::Right, Some(px(col_w)), window, cx) {
					eprintln!("[reading] a code line's number could not be drawn: {err:?}");
				}
				y += heights.get(at).copied().unwrap_or(leading);
			}
		});
	};
	Some(canvas(|_, _, _| {}, paint).absolute().inset_0().into_any_element())
}

/// The number of a block's first line, or none when it shows no numbers: its fence says
/// `noLineNumbers`, or the code numbers its own lines. `startLine=N` starts at `N`.
fn first_number(meta: Option<&str>, code: &str) -> Option<usize> {
	let meta = meta.unwrap_or_default();
	if meta.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == "noLineNumbers") || numbers_own_lines(code) {
		return None;
	}
	let start = meta.split_once("startLine=").and_then(|(_, rest)| rest[..rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len()].parse().ok());
	Some(start.filter(|start| *start >= 1).unwrap_or(1))
}

/// Whether the code numbers its own lines ("1. if n == 0:"), as class pseudocode often does: at
/// least two lines and half the lines that hold anything start with a rising number and a `.`,
/// `)` or `:`. Its numbers would then disagree with the ones the teacher cites.
fn numbers_own_lines(code: &str) -> bool {
	let lines: Vec<&str> = code.split('\n').filter(|line| !line.trim().is_empty()).collect();
	let numbers: Vec<f64> = lines.iter().filter_map(|line| own_number(line)).collect();
	numbers.len() >= 2 && numbers.len() * 2 >= lines.len() && numbers.windows(2).all(|pair| pair[1] > pair[0])
}

fn own_number(line: &str) -> Option<f64> {
	let rest = line.trim_start();
	let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
	let mut after = rest[digits..].chars();
	let marked = matches!(after.next(), Some('.' | ')' | ':')) && after.next().is_some_and(char::is_whitespace);
	if digits > 0 && marked { rest[..digits].parse().ok() } else { None }
}

#[cfg(test)]
mod tests {
	use gpui_kit::px;

	use super::{column_width, first_number, numbers_own_lines, wants_room};

	#[test]
	fn line_number_column_keeps_exact_24_at_default_zoom_and_scales_for_large_zoom() {
		assert_eq!(column_width(px(13.)), 24.);
		assert!(column_width(px(26.)) >= 56., "200% zoom needs room for 3-digit line numbers, got {}", column_width(px(26.)));
	}

	#[test]
	fn a_block_starts_at_one_or_its_start_line_and_shows_none_when_told_or_numbered() {
		assert_eq!(first_number(None, "int a;"), Some(1));
		assert_eq!(first_number(Some("title=x startLine=12"), "int a;"), Some(12));
		assert_eq!(first_number(Some("startLine=0"), "int a;"), Some(1));
		assert_eq!(first_number(Some("noLineNumbers"), "int a;"), None);
		assert_eq!(first_number(Some("noLineNumbersAtAll"), "int a;"), Some(1));
		assert_eq!(first_number(None, "1. if n == 0:\n2.   return 1\n3. return n"), None);
	}

	#[test]
	fn code_numbers_its_own_lines_only_with_two_rising_numbers_on_half_its_lines() {
		assert!(numbers_own_lines("1) a\n\n2) b\nc"));
		assert!(!numbers_own_lines("1. a\nb\nc\nd\n2. e"));
		assert!(!numbers_own_lines("2. a\n1. b"));
		assert!(!numbers_own_lines("1. only one"));
		assert!(!numbers_own_lines("1.5 is a number\n2.5 too"));
	}

	#[test]
	fn a_passage_keeps_the_numbers_room_while_any_of_its_blocks_shows_numbers() {
		assert!(!wants_room("Plain words and `inline code`."));
		assert!(wants_room("Words.\n\n```cpp\nint a;\n```"));
		assert!(wants_room("1. A step:\n\n       indented code\n"));
		assert!(!wants_room("```\n1. a\n2. b\n```\n\n```mermaid\ngraph TD\n```\n\n```js noLineNumbers\nx\n```"));
		assert!(wants_room("```\n1. a\n2. b\n```\n\n```\nx\n```"));
	}
}
