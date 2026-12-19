//! Headless Mac checks of code in the teacher's text, read from the drawn picture: a fenced block
//! numbers each logical line in a column before the code, soft-wraps long lines cleanly inside the
//! block while keeping subsequent line numbers aligned, and pseudocode that numbers its own lines
//! gets neither numbers nor their room; inline code keeps 6 points of room on either side and cut
//! corners.

use gpui_kit::base::Theme as BaseTheme;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Context, ElementId, Entity, HeadlessAppContext, Pixels, TestSupportExt as _, TextRun, Window, div, font, point, px, size};

use super::{HEIGHT, settle};
use crate::headless::{self, Picture};
use crate::look::ActiveLook as _;
use crate::reading::TeacherText;

/// The block's room above its code, its rows, and where its numbers' column, the gap after it and
/// the code start from its left edge (`reading/code_lines.rs`).
const TOP: f32 = 14.;
const ROW: f32 = 13. * 1.5;
const COLUMN: (f32, f32) = (16., 40.);
const GAP: (f32, f32) = (41., 54.);

struct Passage {
	text: Entity<TeacherText>,
}

impl Render for Passage {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		div()
			.size_full()
			.p(px(24.))
			.bg(tokens.surface.page)
			.text_size(tokens.type_.reading.size)
			.text_color(tokens.text.one)
			.child(div().id("code-passage").w_full().test_support().child(self.text.clone()))
	}
}

fn open_passage(text: &'static str, width: f32) -> (HeadlessAppContext, AnyWindowHandle) {
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |_, cx| {
		let text = cx.new(|cx| TeacherText::new(text, None, cx));
		cx.new(|_| Passage { text })
	});
	for _ in 0..3 {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	settle(&mut cx, window);
	(cx, window)
}

/// The one code block's box, when the passage ends with it: its Copy key sits half a rem inside
/// its top, and the passage ends at its foot. Also the Copy key's own box.
fn block_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Bounds<Pixels>, Bounds<Pixels>) {
	cx.update_window(window, |_, window, _| {
		let passage = window.find("code-passage").bounds();
		let copy = window
			.elements()
			.into_iter()
			.filter_map(|el| el.path().last().cloned())
			.find(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:reading:copy-code-")))
			.expect("the code block's Copy key was not drawn");
		let copy = window.find(copy).bounds();
		(Bounds::from_corners(point(passage.left(), copy.top() - window.rem_size() * 0.5), passage.bottom_right()), copy)
	})
	.unwrap()
}

/// Which of the block's rows hold ink between `from` and `to` points from its left edge.
fn inked_rows(picture: &Picture, block: Bounds<Pixels>, (from, to): (f32, f32)) -> Vec<usize> {
	let well = *picture.image.get_pixel(((f32::from(block.left()) + 6.) * picture.scale) as u32, ((f32::from(block.top()) + 6.) * picture.scale) as u32);
	(0..rows_of(block))
		.filter(|row| {
			let top = block.top() + px(TOP + ROW * *row as f32 + 3.);
			let cell = Bounds::from_corners(point(block.left() + px(from), top), point(block.left() + px(to), top + px(ROW - 6.)));
			headless::differing(picture, cell, well, 32) > 0
		})
		.collect()
}

fn rows_of(block: Bounds<Pixels>) -> usize {
	((f32::from(block.size.height) - 2. * TOP) / ROW).round() as usize
}

#[test]
fn a_code_block_numbers_each_line_in_a_column_before_the_code() {
	let (mut cx, window) = open_passage("```cpp\nint a = 1;\nint b = 2;\n\nreturn a + b;\n```", 760.);
	let (block, _) = block_of(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "reading-code-numbers");
	assert_eq!(rows_of(block), 4, "the block should lay its four lines on four rows");
	assert_eq!(inked_rows(&picture, block, COLUMN), vec![0, 1, 2, 3], "every line, the empty one too, gets its number");
	assert!(inked_rows(&picture, block, GAP).is_empty(), "nothing may lie in the 16 points between the numbers and the code");
	assert_eq!(inked_rows(&picture, block, (56., 120.)), vec![0, 1, 3], "the code starts 56 points in");
	assert!(inked_rows(&picture, block, (16., 30.)).is_empty(), "a one-digit number sits at the column's right end");
}

/// At rest the corner of a code block is empty: where the Copy key will be shows the block's own
/// fill, not a darker box behind a key that is not drawn.
#[test]
fn a_code_blocks_corner_is_empty_at_rest() {
	let (mut cx, window) = open_passage("```cpp\nint a = 1;\n```", 760.);
	let (_, copy) = block_of(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "reading-code-corner");
	let beside = *picture.image.get_pixel(((f32::from(copy.left()) - 8.) * picture.scale) as u32, (f32::from(copy.center().y) * picture.scale) as u32);
	let dark = headless::differing(&picture, copy, beside, 6);
	assert_eq!(dark, 0, "{dark} pixels where the Copy key will be differ from the block's fill at rest");
}

#[test]
fn a_long_line_soft_wraps_and_keeps_subsequent_line_numbers_aligned() {
	let (mut cx, window) = open_passage(
		"```\nshort\n// words that run on and on, words that run on and on, words that run on and on, words that run on and on\nend\n```",
		520.,
	);
	let (block, _) = block_of(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "reading-code-long-line");
	let rows = rows_of(block);
	assert!(rows > 3, "a long line at 520 px must soft-wrap onto multiple visual rows, got {rows}");
	let last_row = rows - 1;
	assert_eq!(
		inked_rows(&picture, block, COLUMN),
		vec![0, 1, last_row],
		"each logical line gets its number on its starting visual row with wrapped continuation rows blank",
	);
	assert_eq!(inked_rows(&picture, block, (56., 120.)), (0..rows).collect::<Vec<_>>(), "code wraps onto every visual row without clipping");
}

#[test]
fn pseudocode_that_numbers_its_own_lines_gets_neither_numbers_nor_their_room() {
	let (mut cx, window) = open_passage("```\n1. if n == 0:\n2.     return 1\n3. return n\n```", 760.);
	let (block, _) = block_of(&mut cx, window);
	let picture = headless::picture(&mut cx, window, "reading-code-own-numbers");
	assert_eq!(inked_rows(&picture, block, (16., 22.)), vec![0, 1, 2], "the code should start 16 points in, where the numbers would be");
}

#[test]
fn inline_code_is_nine_tenths_of_the_text_with_six_points_of_room_on_either_side_and_cut_corners() {
	let (mut cx, window) = open_passage("`        `", 760.);
	let (passage, body, mono) = cx
		.update_window(window, |_, window, cx| (window.find("code-passage").bounds(), cx.look().tokens.type_.reading.size, BaseTheme::global(cx).tokens.typography.mono.clone()))
		.unwrap();
	let spaces = cx
		.update_window(window, |_, window, _| {
			let size = body * 0.9;
			let run = TextRun { len: 8, font: font(mono), color: gpui_kit::black(), background_color: None, underline: None, strikethrough: None };
			window.text_system().shape_line("        ".into(), size, &[run], None).width
		})
		.unwrap();
	let picture = headless::picture(&mut cx, window, "reading-inline-code");
	let page = *picture.image.get_pixel(4, 4);
	let middle = passage.center().y;
	let line = Bounds::from_corners(point(passage.left(), middle), point(passage.right(), middle + px(1.)));
	let drawn = headless::differing(&picture, line, page, 2) as f32 / (picture.scale * picture.scale);
	let wanted = f32::from(spaces) + 12.;
	assert!((drawn - wanted).abs() <= 1.5, "inline code's box is {drawn:.1} points wide, wanted {wanted:.1} (its words and 6 points each side)");
	// Its corners: the box's top left pixel is the page's, and two points in from it is the tone.
	let image = &picture.image;
	let tone = |x: u32, y: u32| image.get_pixel(x, y).0.iter().zip(page.0).take(3).any(|(a, b)| a.abs_diff(b) > 2);
	let in_box: Vec<(u32, u32)> = (0..image.height()).flat_map(|y| (0..image.width()).map(move |x| (x, y))).filter(|&(x, y)| tone(x, y)).collect();
	let (left, top) = (in_box.iter().map(|p| p.0).min().unwrap(), in_box.iter().map(|p| p.1).min().unwrap());
	let step = (2. * picture.scale) as u32;
	assert!(!tone(left, top), "inline code's top left corner should be cut");
	assert!(tone(left + step, top) && tone(left, top + step), "inline code's corner cut should be one 2 point step");
}
