//! Line numbers down the left of a fenced code block, as the Tauri app's code blocks show them:
//! 13 px numbers in the muted ink at half strength, right-aligned in a 24 px column that ends
//! 16 px before the code. GPUI Kit's code block has no gutter, so the block keeps the column's
//! room in its left padding, and a canvas in the block's corner (where the Copy key sits) paints
//! the numbers there. The block clips to itself, so that canvas reads the block's edges from the
//! clip it paints under. A line the block wraps is numbered once, on its first row.

use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Font, Hsla, IndentAdjustment, LineFragment, Pixels, SharedString, StyleRefinement, TextAlign, TextRun, Window, canvas, font, point, px, relative};

use crate::look::ActiveLook as _;

/// The code's size and its numbers' (Tauri's `--text-sm` and `before:text-[13px]`).
const SIZE: f32 = 13.;
/// The code's line height, as a share of its size.
const LEADING: f32 = 1.6;
/// The block's room above the code and on either side of it.
const TOP: f32 = 14.;
const SIDE: f32 = 16.;
/// The numbers' column and the room between it and the code (`before:w-6`, `before:mr-4`).
const COLUMN: f32 = 24.;
const GAP: f32 = 16.;

/// The code block's room for the numbers, its type and its clip, on top of `block`.
pub(super) fn with_room(block: StyleRefinement) -> StyleRefinement {
	block.overflow_hidden().pt(px(TOP)).pl(px(SIDE + COLUMN + GAP)).pr(px(SIDE)).text_size(px(SIZE)).line_height(relative(LEADING))
}

/// The canvas that numbers `block`'s lines, placed over its corner; none for a block that shows
/// no numbers.
pub(super) fn numbers(block: &CodeBlock, cx: &App) -> Option<AnyElement> {
	let code = block.code();
	let first = first_number(block.meta().as_deref(), &code)?;
	let ink = cx.look().tokens.text.two.opacity(0.5);
	let face = font(BaseTheme::global(cx).tokens.typography.mono.clone());
	Some(canvas(|_, _, _| {}, move |corner, (), window, cx| paint(&code, first, &face, ink, corner.top(), window, cx)).absolute().inset_0().into_any_element())
}

/// Paints the numbers of the block whose corner element starts at `corner_top`.
fn paint(code: &str, first: usize, face: &Font, ink: Hsla, corner_top: Pixels, window: &mut Window, cx: &mut App) {
	let block = window.content_mask().bounds;
	// The Kit sets the corner half a rem inside the block's top.
	let top = corner_top - window.rem_size() * 0.5 + px(TOP);
	let width = block.size.width - px(SIDE * 2. + COLUMN + GAP);
	let (size, leading) = (px(SIZE), px(SIZE * LEADING));
	let mut wrapper = window.text_system().line_wrapper(face.clone(), size);
	let mut row = 0;
	for (at, line) in code.split('\n').enumerate() {
		let number: SharedString = (first + at).to_string().into();
		let run = TextRun { len: number.len(), font: face.clone(), color: ink, background_color: None, underline: None, strikethrough: None };
		let shaped = window.text_system().shape_line(number, size, &[run], None);
		let origin = point(block.left() + px(SIDE), top + leading * row as f32);
		if let Err(err) = shaped.paint(origin, leading, TextAlign::Right, Some(px(COLUMN)), window, cx) {
			eprintln!("[reading] a code line's number could not be drawn: {err:?}");
		}
		row += rows(line, |rest| wrapper.wrap_line(&[LineFragment::text(rest)], width, IndentAdjustment::SameIndent).next().map(|cut| cut.ix));
	}
}

/// How many rows the block lays `line` out on, given where the line wrapper breaks the start of
/// a rest of it. As the Kit's text flow does, each row asks the wrapper afresh from where it
/// starts, and a break keeps up to two closing marks and the spaces after them on the row before.
fn rows(line: &str, mut wrap: impl FnMut(&str) -> Option<usize>) -> usize {
	let (mut start, mut count) = (0, 1);
	while let Some(cut) = wrap(&line[start..]).filter(|cut| *cut > 0) {
		let end = start + cut;
		if end >= line.len() {
			break;
		}
		start = end + hanging(&line[end..]);
		if start >= line.len() {
			break;
		}
		count += 1;
	}
	count
}

/// How much of `rest`, the text after a break, stays on the row before it.
fn hanging(rest: &str) -> usize {
	let marks: usize = rest.chars().take(2).take_while(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\u{201D}' | '\u{2019}')).map(char::len_utf8).sum();
	let after = &rest[marks..];
	if after.starts_with(|c: char| !c.is_whitespace()) {
		return 0;
	}
	marks + after.len() - after.trim_start_matches(' ').len()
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
	use super::{first_number, hanging, numbers_own_lines, rows};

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
	fn a_wrapped_line_counts_its_rows_and_keeps_closing_marks_on_the_row_before() {
		let every_ten = |rest: &str| (rest.len() > 10).then_some(10);
		assert_eq!(rows("", every_ten), 1);
		assert_eq!(rows("short", every_ten), 1);
		assert_eq!(rows(&"x".repeat(25), every_ten), 3);
		assert_eq!(hanging(");  next"), 4);
		assert_eq!(hanging("next"), 0);
		assert_eq!(hanging(".x"), 0);
	}
}
