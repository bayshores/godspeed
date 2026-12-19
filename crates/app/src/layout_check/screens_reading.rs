//! Headless Mac layout and behavior checks for hardened reading & math: wide display equations
//! scrolling cleanly at narrow through wide widths, long inline formulas fitting inside a narrow
//! column, legacy/glued math delimiters rendering, C++ code highlighting, and fenced code blocks'
//! Copy key copying to clipboard, flipping to "Copied", settling back, and asking 0 frames at rest.

use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Context, ElementId, Entity, HeadlessAppContext, ScrollHandle, TestSupportExt as _, Window, div, px, size};

use super::rules::{Found, inside_the_window, no_text_cut_off, not_covered};
use super::{HEIGHT, frames_asked_at_rest, settle};
use crate::headless;
use crate::kit::words::{Role, Words};
use crate::kit::reg_fills;
use crate::look::ActiveLook as _;
use crate::motion::scroll::Glide;
use crate::reading::{TeacherText, math_line, reveal_in};

const PAGE: &str = "reading";
const READING_WIDTHS: [f32; 4] = [520., 760., 1100., 1500.];

const CPP_CODE: &str = "#include <vector>\n// Sum the first n squares\nstd::vector<int> squares(int n) {\n    std::vector<int> out;\n    for (auto i = 1; i <= n; ++i) {\n        out.push_back(i * i);\n    }\n    return out;\n}";

const PASSAGE: &str = concat!(
	"Consider the legacy inline expression \\(f(x) = \\sum_{i=1}^{n} x_i^2\\) and a long inline identity ",
	"$\\mathbb{E}[X_1 + X_2 + X_3 + X_4 + X_5 + X_6 + X_7 + X_8] = \\sum_{k=1}^{8} \\int_0^1 x_k p_k(x_k)\\,dx_k + \\frac{\\alpha + \\beta + \\gamma}{1 + \\delta^2}$ ",
	"with bounds $0<r<n$ and price $\\$5 + \\$10$.\n\n",
	"$$\\begin{aligned}\n",
	"\\mathbf{A}\\mathbf{B} &= \\begin{bmatrix} a_{11} & a_{12} & a_{13} & a_{14} & a_{15} & a_{16} \\\\ a_{21} & a_{22} & a_{23} & a_{24} & a_{25} & a_{26} \\end{bmatrix} \\begin{bmatrix} b_{11} & b_{12} & b_{13} & b_{14} \\\\ b_{21} & b_{22} & b_{23} & b_{24} \\end{bmatrix} \\\\\n",
	"T(n) &= 2T(n/2) + \\Theta(n\\log n) + \\frac{1}{N}\\sum_{i=1}^{N}\\nabla\\ell_i(\\mathbf{x})\n",
	"\\end{aligned}$$\n\n",
	"```cpp\n",
	"#include <vector>\n",
	"// Sum the first n squares\n",
	"std::vector<int> squares(int n) {\n",
	"    std::vector<int> out;\n",
	"    for (auto i = 1; i <= n; ++i) {\n",
	"        out.push_back(i * i);\n",
	"    }\n",
	"    return out;\n",
	"}\n",
	"```"
);

const REPAIRED_QUESTION: &str = "What is $\\\\frac{dy}{dx}$ for $60\\\\%$ of $a\to b$?";

struct ReadingHarness {
	scroll: ScrollHandle,
	text: Entity<TeacherText>,
}

impl ReadingHarness {
	fn new(cx: &mut Context<Self>) -> Self {
		let scroll = ScrollHandle::new();
		let text = cx.new(|cx| TeacherText::new(PASSAGE, Some(reveal_in(scroll.clone(), Glide::default())), cx));
		Self { scroll, text }
	}
}

impl Render for ReadingHarness {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		let (frame_bg, page_bg, raised, text_one, text_two, card_radius) = (
			tokens.surface.bar,
			tokens.surface.page,
			tokens.surface.raised,
			tokens.text.one,
			tokens.text.two,
			tokens.radius.raised,
		);
		let column = v_flex()
			.id(reg_fills("scroll:reading", "reading column stretches to fill the viewport height"))
			.flex_1()
			.min_w_0()
			.h_full()
			.overflow_y_scroll()
			.track_scroll(&self.scroll)
			.p(px(24.))
			.gap(px(16.))
			.bg(page_bg)
			.child(Words::new("Reading and math", Role::Title, text_one).named(PAGE, "title"))
			.child(div().id("reading-passage").w_full().min_w_0().test_support().child(self.text.clone()))
			.child(
				v_flex()
					.w_full()
					.min_w_0()
					.p(px(16.))
					.gap(px(6.))
					.bg(raised)
					.rounded(card_radius)
					.child(Words::new("Tool-authored check", Role::Section, text_two).named(PAGE, "check-head"))
					.child(div().id("reading-repaired-wrap").w_full().min_w_0().text_color(text_one).test_support().child(math_line("reading-repaired", REPAIRED_QUESTION))),
			)
			.test_support();
		div()
			.id(reg_fills("reading:shell", "outer window frame fills the viewport"))
			.size_full()
			.p(px(8.))
			.bg(frame_bg)
			.child(column)
			.test_support()
	}
}

fn open_reading(width: f32) -> (HeadlessAppContext, AnyWindowHandle, Entity<ReadingHarness>) {
	let mut cx = headless::context();
	let (window, view) = headless::open(&mut cx, size(px(width), px(HEIGHT)), |_, cx| cx.new(ReadingHarness::new));
	for _ in 0..3 {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	settle(&mut cx, window);
	(cx, window, view)
}

fn find_copy_control(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> ElementId {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.into_iter()
			.filter_map(|el| el.path().last().cloned())
			.find(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:reading:copy-code-")))
			.expect("fenced code block Copy key not found")
	})
	.unwrap()
}

/// Checks wide display math, long inline math and code-block Copy across 520, 760, 1100 and 1500 pt.
#[test]
pub(super) fn reading_screens_pass_layout_at_the_four_widths() {
	let mut failures: Vec<String> = Vec::new();
	for width in READING_WIDTHS {
		let (mut cx, window, view) = open_reading(width);
		let readout = cx.update(|cx| view.read(cx).text.read(cx).readout(cx));
		if readout != Some(Ok(5)) {
			failures.push(format!("reading at {width}: expected 5 laid-out formulas, got {readout:?}"));
		}

		let (found, win_size, passage_bounds, column_bounds) = cx
			.update_window(window, |_, window, _| {
				let elements = window.elements();
				(
					Found::all(&elements),
					window.viewport_size(),
					window.find("reading-passage").bounds(),
					window.find(reg_fills("scroll:reading", "reading column stretches to fill the viewport height")).bounds(),
				)
			})
			.unwrap();
		if f32::from(passage_bounds.right()) > f32::from(column_bounds.right()) + 0.5 {
			failures.push(format!(
				"reading at {width}: passage overflowed column ({:.1} > {:.1})",
				f32::from(passage_bounds.right()),
				f32::from(column_bounds.right())
			));
		}
		for breach in inside_the_window(&found, win_size).into_iter().chain(not_covered(&found)).chain(no_text_cut_off(&found)) {
			failures.push(format!("reading at {width}: {breach}"));
		}
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			failures.push(format!("reading at {width}: asked for {asked} frames at rest"));
		}
		if (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "reading-math-cpp-1500");
		}
	}
	assert!(failures.is_empty(), "reading layout breaches:\n{}", failures.join("\n"));
}

#[test]
fn code_block_copy_key_copies_flips_settles_and_rests() {
	let (mut cx, window, _) = open_reading(1500.);
	let copy_id = find_copy_control(&mut cx, window);
	let suffix = match &copy_id {
		ElementId::Name(name) => name.strip_prefix("ctl:reading:copy-code-").unwrap().to_owned(),
		_ => unreachable!(),
	};
	let copy_label = ElementId::Name(format!("txt:reading:copy-code-copy-{suffix}").into());
	let copied_label = ElementId::Name(format!("txt:reading:copy-code-copied-{suffix}").into());
	let has = |cx: &mut HeadlessAppContext, id: ElementId| cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap();

	assert!(has(&mut cx, copy_label.clone()), "Copy label must show at rest");
	assert!(!has(&mut cx, copied_label.clone()), "Copied label must not show before click");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Copy key must ask 0 frames before click");

	cx.update_window(window, |_, window, cx| window.click(copy_id.clone(), cx)).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

	let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some(CPP_CODE), "clipboard did not match fenced code block");

	assert!(has(&mut cx, copied_label.clone()), "Copy key did not flip to Copied");
	headless::save_picture(&mut cx, window, "reading-copied-1500");

	// Advance past the 1.5 s confirmation window and confirm the label resets and rests quietly.
	cx.background_executor.advance_clock(Duration::from_millis(1600));
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(has(&mut cx, copy_label), "Copy key did not return to Copy after 1.5 s");
	assert!(!has(&mut cx, copied_label), "Copied label stayed visible after 1.5 s");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Copy key asked frames after settling back to Copy");
}

struct TwoPassages {
	first: Entity<TeacherText>,
	second: Entity<TeacherText>,
}

impl Render for TwoPassages {
	fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		v_flex().size_full().p(px(16.)).gap(px(16.)).bg(cx.look().tokens.surface.page).child(self.first.clone()).child(self.second.clone())
	}
}

#[test]
fn two_passages_with_code_blocks_at_offset_zero_copy_independently() {
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(900.), px(600.)), |_, cx| {
		let first = cx.new(|cx| TeacherText::new("```cpp\nint a = 1;\n```", None, cx));
		let second = cx.new(|cx| TeacherText::new("```cpp\nint b = 2;\n```", None, cx));
		cx.new(|_| TwoPassages { first, second })
	});
	for _ in 0..3 {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	settle(&mut cx, window);

	let keys: Vec<String> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.into_iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) => name.strip_prefix("ctl:reading:copy-code-").map(str::to_owned),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	assert_eq!(keys.len(), 2, "expected 2 distinct Copy controls, got {keys:?}");
	assert_ne!(keys[0], keys[1], "two passages at offset 0 must not share a Copy control id");

	let first_ctl = ElementId::Name(format!("ctl:reading:copy-code-{}", keys[0]).into());
	cx.update_window(window, |_, window, cx| window.click(first_ctl, cx)).unwrap();
	cx.run_until_parked();
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();

	let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
	assert_eq!(copied.as_deref(), Some("int a = 1;"));
	let has = |cx: &mut HeadlessAppContext, id: String| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name(id.into())).is_some()).unwrap();
	assert!(has(&mut cx, format!("txt:reading:copy-code-copied-{}", keys[0])), "first passage did not flip to Copied");
	assert!(has(&mut cx, format!("txt:reading:copy-code-copy-{}", keys[1])), "second passage must stay Copy");
	assert!(!has(&mut cx, format!("txt:reading:copy-code-copied-{}", keys[1])), "second passage must not flip to Copied");
}
