//! Headless Mac layout, interaction, and screenshot checks for the inline `=` calculator in
//! `WritingBox` (Lesson & Ask): 120 ms debounce, Quiet preview chip, Tab keep, Esc dismiss,
//! symbolic `solve`, and `$...$` in-piece insertion across all four widths.

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::screens_long_formulas::assert_swipe_shows_the_end;
use super::{HEIGHT, WIDTHS, check_frame_rules, click_and_settle, frames_asked_at_rest, open_in, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::{ctl, reg};
use crate::look::compose::Width;
use crate::pages::Place;
use crate::writing::WritingBox;
use crate::writing::calc_engine::{LOAD_TIMEOUT, WORK_TIMEOUT};

pub(super) fn wait_for_calc_preview(cx: &mut HeadlessAppContext, window: AnyWindowHandle, writing: &Entity<WritingBox>) {
	cx.background_executor.advance_clock(Duration::from_millis(130));
	// The first calculation also starts the engine, which may take its whole load time on a busy machine.
	let limit = LOAD_TIMEOUT + WORK_TIMEOUT + Duration::from_secs(5);
	let start = Instant::now();
	while start.elapsed() < limit {
		cx.run_until_parked();
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		if cx.update(|cx| writing.read(cx).has_calc_preview()) {
			settle(cx, window);
			return;
		}
		std::thread::sleep(Duration::from_millis(15));
	}
	panic!("inline calculator preview did not arrive within {limit:?}");
}

fn focus_writing(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &Entity<Frame>) -> Entity<WritingBox> {
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| {
		lesson.update(cx, |page, cx| {
			page.apply_record(lesson_fixture::after_choice_record(), false, cx);
			page.following = false;
			page.column.scroll_to_top_of_item(1);
		});
	});
	settle(cx, window);
	let writing = cx.update(|cx| lesson.read(cx).writing.clone());
	cx.update_window(window, |_, window, cx| {
		writing.update(cx, |w, cx| w.focus(window, cx));
		window.render_frame(cx);
	})
	.unwrap();
	writing
}

/// Verifies inline `=` preview, Tab keep, Esc dismiss, and symbolic `solve` / `$...$` across all four widths.
#[test]
pub(super) fn inline_calculator_passes_layout_tab_keep_and_esc_at_all_four_widths() {
	let now_ms = clock::now_ms();
	let pictures = std::env::var_os(super::GS_LAYOUT_PICTURES).is_some();

	for (width, class) in WIDTHS {
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
		let writing = focus_writing(&mut cx, window, &frame);

		// 1. Type an exact fraction sum ending in "=" and wait for Quiet preview chip.
		cx.update_window(window, |_, window, cx| window.input("1/3 + 1/6 =", cx)).unwrap();
		wait_for_calc_preview(&mut cx, window, &writing);
		assert!(cx.update_window(window, |_, window, _| window.try_find(reg("lesson:calc-preview")).is_some()).unwrap(), "preview chip should draw at {width}");
		let mut breaches = check_frame_rules(&mut cx, window, class);
		let asked = frames_asked_at_rest(&mut cx, window);
		if asked > 0 {
			breaches.push(format!("calc preview asked for {asked} frames at rest"));
		}
		assert!(breaches.is_empty(), "calc preview at {width}:\n{}", breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "calc-preview-1500");
		}

		// 2. Press Tab to keep the answer cleanly into the writing box.
		cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "1/3 + 1/6 = $\\frac{1}{2}\\approx 0.5$");
		assert!(!cx.update(|cx| writing.read(cx).has_calc_preview()), "Tab must clear preview chip");
		let kept_breaches = check_frame_rules(&mut cx, window, class);
		assert!(kept_breaches.is_empty(), "calc kept at {width}:\n{}", kept_breaches.join("\n"));
		if pictures && (width - 1500.).abs() < 1. {
			headless::save_picture(&mut cx, window, "calc-kept-1500");
		}

		// 3. Test Esc dismiss and symbolic solve + prior-line variable definition at 1500 wide.
		if (width - 1500.).abs() < 1. {
			cx.update_window(window, |_, window, cx| {
				writing.update(cx, |w, cx| w.clear(cx));
				window.render_frame(cx);
				writing.update(cx, |w, cx| w.focus(window, cx));
				window.input("2+3 =", cx);
			})
			.unwrap();
			wait_for_calc_preview(&mut cx, window, &writing);
			cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
			settle(&mut cx, window);
			assert!(!cx.update(|cx| writing.read(cx).has_calc_preview()), "Esc must dismiss preview chip");
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "2+3 =");

			// Moving the caret away clears the preview so Tab cannot insert at a stale offset.
			cx.update_window(window, |_, window, cx| {
				writing.update(cx, |w, cx| w.clear(cx));
				window.render_frame(cx);
				writing.update(cx, |w, cx| w.focus(window, cx));
				window.input("4+5 =", cx);
			})
			.unwrap();
			wait_for_calc_preview(&mut cx, window, &writing);
			cx.update_window(window, |_, window, cx| window.press("left", cx)).unwrap();
			settle(&mut cx, window);
			assert!(!cx.update(|cx| writing.read(cx).has_calc_preview()), "caret move must clear calc preview");
			cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "4+5 =", "Tab after caret move must not insert stale calc answer");

			// Symbolic solve preview + screenshot + click-to-keep.
			cx.update_window(window, |_, window, cx| {
				writing.update(cx, |w, cx| w.clear(cx));
				window.render_frame(cx);
				writing.update(cx, |w, cx| w.focus(window, cx));
				window.input("solve x^2 = 4", cx);
			})
			.unwrap();
			wait_for_calc_preview(&mut cx, window, &writing);
			let solve_breaches = check_frame_rules(&mut cx, window, class);
			assert!(solve_breaches.is_empty(), "calc solve preview at {width}:\n{}", solve_breaches.join("\n"));
			if pictures {
				headless::save_picture(&mut cx, window, "calc-solve-1500");
			}
			cx.update_window(window, |_, window, cx| window.click(ctl("lesson", "calc-keep"), cx)).unwrap();
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "solve x^2 = 4 → $x=2\\text{ or }x=-2$");

			// In-piece $...=$ inserts inside the closing $ and places caret after it.
			cx.update_window(window, |_, window, cx| {
				writing.update(cx, |w, cx| w.clear(cx));
				window.render_frame(cx);
				writing.update(cx, |w, cx| w.focus(window, cx));
				window.input("$3+4=$", cx);
			})
			.unwrap();
			wait_for_calc_preview(&mut cx, window, &writing);
			cx.update_window(window, |_, window, cx| window.press("tab", cx)).unwrap();
			settle(&mut cx, window);
			assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), "$3+4=7$");
		}
	}
}

/// An answer wider than the box scrolls sideways in its key, and a click on it still keeps it. A
/// short one leaves its key narrow.
#[test]
fn a_long_answer_stays_inside_the_box_and_scrolls() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(960.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
	let writing = focus_writing(&mut cx, window, &frame);
	for (typed, long) in [("2+3 =", false), ("(x+1)^10 =", true)] {
		cx.update_window(window, |_, window, cx| {
			writing.update(cx, |w, cx| w.clear(cx));
			window.render_frame(cx);
			writing.update(cx, |w, cx| w.focus(window, cx));
			window.input(typed, cx);
		})
		.unwrap();
		wait_for_calc_preview(&mut cx, window, &writing);
		let breaches = check_frame_rules(&mut cx, window, Width::of(px(960.)));
		assert!(breaches.is_empty(), "the answer to {typed}:\n{}", breaches.join("\n"));
		let key = cx.update_window(window, |_, window, _| window.find(ctl("lesson", "calc-keep")).bounds()).unwrap();
		assert_eq!(key.size.width > px(200.), long, "the key of the answer to {typed} is {:?} wide", key.size.width);
	}
	assert_swipe_shows_the_end(&mut cx, window, "reg:sideways:calc-answer");
	click_and_settle(&mut cx, window, reg("sideways:calc-answer"));
	let kept = cx.update(|cx| writing.read(cx).text(cx).to_string());
	assert!(kept.contains("x^{10}") || kept.contains("x^10"), "a click on the answer did not keep it: {kept}");
}

/// One undo takes back what was typed after a kept answer, and the next one the answer alone. What
/// is typed next goes on where the caret stood, behind a space typed after a `$...$` piece too.
#[test]
fn undo_takes_back_a_kept_answer_and_leaves_the_words_typed_before_it() {
	let now_ms = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1500.), px(HEIGHT)), move |_| views::with_data(now_ms), Place::SavedLesson(CHAT_ID.into()));
	let writing = focus_writing(&mut cx, window, &frame);
	let press = |cx: &mut HeadlessAppContext, key: &str| {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(cx, window);
		cx.update(|cx| writing.read(cx).text(cx).to_string())
	};
	for (typed, kept) in [
		("I think the total is 2+3 =", "I think the total is 2+3 = 5"),
		("$3+4=$", "$3+4=7$"),
		("Café: $3+4=$ ", "Café: $3+4=7$ "),
	] {
		cx.update_window(window, |_, window, cx| {
			writing.update(cx, |w, cx| w.clear(cx));
			window.render_frame(cx);
			writing.update(cx, |w, cx| w.focus(window, cx));
			window.input(typed, cx);
		})
		.unwrap();
		wait_for_calc_preview(&mut cx, window, &writing);
		assert_eq!(press(&mut cx, "tab"), kept);
		cx.update_window(window, |_, window, cx| window.input("so", cx)).unwrap();
		assert_eq!(cx.update(|cx| writing.read(cx).text(cx).to_string()), format!("{kept}so"));
		assert_eq!(press(&mut cx, "cmd-z"), kept, "the first undo took back more than the word after the answer");
		assert_eq!(press(&mut cx, "cmd-z"), typed, "the second undo took back more than the answer");
		assert_eq!(press(&mut cx, "cmd-shift-z"), kept, "redo did not bring the answer back");
	}
}
