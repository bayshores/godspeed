//! Headless Mac checks of tables in the teacher's text at the narrow chat's width: one whose
//! columns or formulas need more room scrolls sideways inside its own frame, and one that fits
//! wraps its words and never moves.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
	AnyElement, AnyWindowHandle, Bounds, Context, ElementId, Entity, HeadlessAppContext, Pixels, ScrollDelta, ScrollHandle, TestSupportExt as _, Window, div, point, px, size,
};

use super::rules::{Found, no_text_cut_off};
use super::settle;
use crate::headless;
use crate::kit::reg;
use crate::reading::{TeacherText, math_line};

/// The chat column's width in a small window.
pub(super) const NARROW: f32 = 464.;
/// Farther than any table here scrolls.
const FAR: f32 = 4000.;
const FORMULAS: &str = concat!(
	"| Name | Density | Sum | When to use it |\n| --- | --- | --- | --- |\n",
	"| Normal | $f(x)=\\frac{1}{\\sigma\\sqrt{2\\pi}}e^{-\\frac{(x-\\mu)^2}{2\\sigma^2}}$ ",
	"| $\\sum_{k=1}^{n} k^2 = \\frac{n(n+1)(2n+1)}{6} = \\frac{n^3}{3} + \\frac{n^2}{2} + \\frac{n}{6}$ ",
	"| Measurements that gather around one value in the middle |\n",
);

/// A table of 12 columns, `c0` to `c11` in its head and digits under it.
fn digits() -> String {
	let row = |cell: fn(usize) -> String| format!("| {} |\n", (0..12).map(cell).collect::<Vec<_>>().join(" | "));
	format!("{}{}{}", row(|ix| format!("c{ix}")), row(|_| "---".into()), row(|ix| (ix % 10).to_string()))
}

/// A passage in a column that scrolls up and down, with room under it to scroll into.
struct Column {
	scroll: ScrollHandle,
	width: f32,
	passage: Box<dyn Fn() -> AnyElement>,
}

impl Render for Column {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		v_flex()
			.id(reg("scroll:passage"))
			.w(px(self.width))
			.h(px(600.))
			.overflow_y_scroll()
			.track_scroll(&self.scroll)
			.child(div().flex_none().w_full().child((self.passage)()))
			.child(div().flex_none().h(px(900.)))
			.test_support()
	}
}

pub(super) struct Passage {
	cx: HeadlessAppContext,
	window: AnyWindowHandle,
	scroll: ScrollHandle,
}

impl Passage {
	fn open(mut cx: HeadlessAppContext, width: f32, passage: impl Fn() -> AnyElement + 'static) -> Self {
		let scroll = ScrollHandle::new();
		let column = Column { scroll: scroll.clone(), width, passage: Box::new(passage) };
		let (window, _) = headless::open(&mut cx, size(px(720.), px(640.)), |_, cx| cx.new(|_| column));
		let mut this = Self { cx, window, scroll };
		this.settle();
		this
	}

	/// The teacher's `text`, and the entity that holds it.
	pub(super) fn teacher(text: &str, width: f32) -> (Self, Entity<TeacherText>) {
		let mut cx = headless::context();
		let teacher = cx.update(|cx| cx.new(|cx| TeacherText::new(text, None, cx)));
		let shown = teacher.clone();
		(Self::open(cx, width, move || shown.clone().into_any_element()), teacher)
	}

	fn settle(&mut self) {
		for _ in 0..3 {
			self.cx.run_until_parked();
			self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		settle(&mut self.cx, self.window);
	}

	pub(super) fn found(&mut self) -> Vec<Found> {
		self.cx.update_window(self.window, |_, window, _| Found::all(&window.elements())).unwrap()
	}

	/// The name and place of the only table's frame.
	fn frame(&mut self) -> (String, Bounds<Pixels>) {
		let mut frames: Vec<_> = self.found().into_iter().filter(|each| each.name.starts_with("reg:sideways:table-")).map(|each| (each.name, each.bounds)).collect();
		assert_eq!(frames.len(), 1, "one table is drawn");
		frames.remove(0)
	}

	fn cell(&mut self, row: usize, column: usize) -> Bounds<Pixels> {
		let id = reg(&format!("table-cell-{row}-{column}"));
		self.cx.update_window(self.window, |_, window, _| window.find(id).bounds()).unwrap()
	}

	/// Moves two fingers over the middle of the table.
	fn swipe(&mut self, across: f32, down: f32) {
		let frame = ElementId::Name(self.frame().0.into());
		self.cx.update_window(self.window, |_, window, cx| window.scroll(frame, ScrollDelta::Pixels(point(px(across), px(down))), cx)).unwrap();
	}

	/// Whether a cell of the head stands whole inside the table's frame, across.
	fn shows_whole(&mut self, column: usize) -> bool {
		let (frame, cell) = (self.frame().1, self.cell(0, column));
		cell.left() >= frame.left() - px(0.5) && cell.right() <= frame.right() + px(0.5)
	}

	/// How far the table is scrolled sideways.
	fn moved(&mut self) -> Pixels {
		self.frame().1.left() - self.cell(0, 0).left()
	}
}

#[test]
fn a_sideways_swipe_brings_the_last_of_twelve_columns_into_the_frame() {
	let table = digits();
	let nested = format!("- A list\n\n{}", table.lines().map(|line| format!("  {line}\n")).collect::<String>());
	let quoted = table.lines().map(|line| format!("> {line}\n")).collect::<String>();
	for (place, text) in [("alone", &table), ("in a list", &nested), ("in a quote", &quoted)] {
		let (mut passage, _teacher) = Passage::teacher(text, NARROW);
		let frame = passage.frame().1;
		assert!(frame.right() <= px(NARROW + 0.5), "{place}: the table's frame is wider than the chat: {frame:?}");
		assert!(passage.shows_whole(0) && !passage.shows_whole(11), "{place}: the table does not start at its first column");
		passage.swipe(-FAR, 0.);
		assert!(passage.shows_whole(11), "{place}: the last column cannot be reached");
		assert_eq!(passage.frame().1, frame, "{place}: the frame moved with the columns");
		assert_eq!(passage.scroll.offset(), point(px(0.), px(0.)), "{place}: the chat moved with the table");
		passage.swipe(FAR, 0.);
		assert!(passage.shows_whole(0), "{place}: the first column cannot be reached again");
	}
}

#[test]
fn a_table_a_tool_wrote_scrolls_sideways_too() {
	let table = digits();
	let mut passage = Passage::open(headless::context(), NARROW, move || math_line("tool-table", table.clone()).into_any_element());
	assert!(!passage.shows_whole(11));
	passage.swipe(-FAR, 0.);
	// Its frame has a line around it, which the scroll area leaves out of how far it goes: the end
	// of the last cell's empty edge stays under that line, and its words are clear of it.
	let (frame, cell) = (passage.frame().1, passage.cell(0, 11));
	assert!(cell.right() <= frame.right() + px(2.), "the last column cannot be reached: {cell:?} in {frame:?}");
}

#[test]
fn each_wide_formula_in_a_table_can_be_brought_into_view_whole() {
	let (mut passage, _teacher) = Passage::teacher(FORMULAS, NARROW);
	assert_eq!(no_text_cut_off(&passage.found()), Vec::<String>::new(), "a formula is wider than its cell");
	for formula in 0..2 {
		passage.swipe(FAR, 0.);
		let mut whole = false;
		for _ in 0..40 {
			let formulas: Vec<Found> = passage.found().into_iter().filter(|each| each.name == "txt:math").collect();
			assert_eq!(formulas.len(), 2, "both formulas are drawn as math");
			let drawn = &formulas[formula];
			whole = drawn.shown().size.width >= drawn.bounds.size.width - px(0.5);
			if whole {
				break;
			}
			passage.swipe(-20., 0.);
		}
		assert!(whole, "formula {formula} is never in view whole");
	}
}

#[test]
fn a_table_that_fits_fills_the_chat_and_never_moves() {
	let sentence = "A long sentence that wraps over several lines in its own column of the table. ".repeat(3);
	let sentences = format!("| One | Two |\n| --- | --- |\n| {sentence} | {sentence} |\n");
	let row = |cell: &str| format!("|{}\n", format!(" {cell} |").repeat(7));
	let words = format!("{}{}{}", row("Capacity"), row("---"), row("some words"));
	// Seven columns at the 64 points a column of words keeps are exactly as wide as this chat.
	for (text, width, last) in [(sentences, NARROW, 1), (words, 448., 6)] {
		let (mut passage, _teacher) = Passage::teacher(&text, width);
		let (first, end) = (passage.cell(1, 0), passage.cell(1, last));
		assert_eq!(first.left(), px(0.));
		assert!((end.right() - px(width)).abs() <= px(0.5), "the table does not end where the chat does: {end:?}");
		assert!((first.size.width - end.size.width).abs() <= px(1.5), "the columns do not share the width: {first:?} {end:?}");
		passage.swipe(-FAR, 0.);
		assert_eq!(passage.cell(1, 0), first, "a table that fits moved");
	}
}

#[test]
fn an_up_and_down_swipe_over_a_table_scrolls_the_chat() {
	let (mut passage, _teacher) = Passage::teacher(&digits(), NARROW);
	passage.swipe(-10., -40.);
	assert_eq!(passage.scroll.offset().y, px(-40.), "the chat does not scroll with the pointer on a table");
	assert_eq!(passage.moved(), px(0.), "the table moved with the chat");
}

#[test]
fn a_table_keeps_its_place_while_the_reply_grows() {
	let (mut passage, teacher) = Passage::teacher(&digits(), NARROW);
	passage.swipe(-60., 0.);
	assert_eq!(passage.moved(), px(60.));
	passage.cx.update(|cx| teacher.update(cx, |teacher, cx| teacher.push("| 7 | 7 |\n\nThe next words.", cx)));
	passage.settle();
	assert_eq!(passage.cell(2, 0).left(), passage.cell(0, 0).left(), "the new row is not in the table");
	assert_eq!(passage.moved(), px(60.), "the table went back to its start");
}

#[test]
fn find_brings_a_column_scrolled_out_of_sight_into_the_frame() {
	let (mut passage, teacher) = Passage::teacher(&digits(), NARROW);
	for (word, column) in [("c11", 11), ("c0", 0)] {
		passage.cx.update(|cx| {
			teacher.update(cx, |teacher, cx| {
				teacher.mark(word, cx);
				teacher.show(Some(0), cx);
			})
		});
		passage.settle();
		assert!(passage.shows_whole(column), "the place of {word} is out of sight");
	}
}

#[test]
fn a_table_first_drawn_for_a_place_already_in_view_starts_at_its_first_column() {
	for (word, column) in [("c2", 2), ("c11", 11)] {
		let mut cx = headless::context();
		let teacher = cx.update(|cx| cx.new(|cx| TeacherText::new(&digits(), None, cx)));
		cx.run_until_parked();
		cx.update(|cx| {
			teacher.update(cx, |teacher, cx| {
				teacher.mark(word, cx);
				teacher.show(Some(0), cx);
			})
		});
		let mut passage = Passage::open(cx, NARROW, move || teacher.clone().into_any_element());
		assert!(passage.shows_whole(column), "the place of {word} is out of sight");
		assert_eq!(passage.shows_whole(0), column == 2, "{word}: the table moved for nothing, or not at all");
	}
}
