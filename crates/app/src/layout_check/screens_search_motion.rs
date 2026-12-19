//! Search's results as a query is typed: the sheet's edge glides, rows and "No chats match." swap
//! by fading over each other so no frame holds no words, and a row answers a press as a key does.

use std::time::Instant;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px, size};
use gs_base::clock;

use super::{frames_asked_at_rest, open_in, sample_pixel, settle, step_frame, views};
use crate::headless;
use crate::derive::search::LessonSummary;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;

fn probability() -> Place {
	Place::Space { id: "spc_prob".into(), page: SpacePage::Progress }
}

/// `views::with_data` and thirty more chats in Probability, "Practice set 0" to "Practice set 29".
fn many(_: Instant) -> Snapshot {
	let mut snap = views::with_data(clock::now_ms());
	if let Read::Ready(lessons) = &mut snap.lessons {
		for at in 0..30 {
			lessons.push(LessonSummary { id: format!("chat_many_{at}").into(), title: format!("Practice set {at}").into(), space_id: Some("spc_prob".into()), updated_at: "2026-12-01T12:00:00Z".into(), folder: None });
		}
	}
	snap
}

/// Search open in a tall window over `many`.
fn opened() -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), many, probability());
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "search"), cx)).unwrap();
	settle(&mut cx, window);
	(cx, window)
}

fn type_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, text: &str) {
	cx.update_window(window, |_, window, cx| window.input(text, cx)).unwrap();
}

fn sheet_h(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| window.try_find(reg("sheet:search")).map_or(0., |sheet| f32::from(sheet.bounds().size.height))).unwrap()
}

/// The words of the results drawn now: the chats' titles and the line that says there is none,
/// split into the ones coming in or at rest and the ones on their way out.
fn words_drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (usize, usize) {
	cx.update_window(window, |_, window, _| {
		let names = window.elements().into_iter().filter_map(|el| match el.path().last() {
			Some(ElementId::Name(name)) if name.starts_with("cut:search:lesson-") || name.starts_with("txt:search:empty") => Some(name.to_string()),
			_ => None,
		});
		names.fold((0, 0), |(now, leaving), name| if name.contains("-was") { (now, leaving + 1) } else { (now + 1, leaving) })
	})
	.unwrap()
}

/// Types `text` one letter at a time, 24 frames at 120 a second after each, and gives every frame's
/// sheet height.
fn typed_heights(cx: &mut HeadlessAppContext, window: AnyWindowHandle, text: &str) -> Vec<Vec<f32>> {
	text.chars()
		.enumerate()
		.map(|(at, letter)| {
			type_in(cx, window, &letter.to_string());
			(0..24)
				.map(|frame| {
					step_frame(cx, window);
					if frame % 4 == 0 {
						headless::save_picture(cx, window, &format!("search-type-{at:02}-{frame:02}"));
					}
					sheet_h(cx, window)
				})
				.collect()
		})
		.collect()
}

#[test]
fn the_sheets_edge_glides_as_the_results_change_and_never_jumps() {
	let (mut cx, window) = opened();
	let before = sheet_h(&mut cx, window);
	// From every chat down to a few: the edge has far to go.
	let steps = typed_heights(&mut cx, window, "practice set 29");
	let mut at = before;
	for (letter, heights) in steps.iter().enumerate() {
		let end = *heights.last().unwrap();
		let far = (end - at).abs();
		let biggest = heights.iter().fold((at, 0.0_f32), |(was, most), height| (*height, most.max((height - was).abs()))).1;
		if far > 40. {
			assert!(biggest <= far * 0.2, "after letter {letter} the sheet moved {biggest} points in one frame of {far}: {heights:?}");
			assert!(heights.iter().filter(|height| (**height - at).abs() > 1. && (**height - end).abs() > 1.).count() >= 3, "after letter {letter} the sheet's edge did not glide between {at} and {end}: {heights:?}");
		}
		at = end;
	}
	assert!(at < before - 200., "the sheet kept its height ({before} then {at}) though the list shortened");
	settle(&mut cx, window);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "Search asked for frames at rest after the typing");
}

#[test]
fn rows_and_the_words_for_none_fade_over_each_other_and_no_frame_has_no_words() {
	let (mut cx, window) = opened();
	type_in(&mut cx, window, "practice set 2");
	settle(&mut cx, window);
	// Rows to fewer rows, rows to none, and none back to rows.
	for (at, (change, what)) in [(Change::Type("9"), "rows to a row"), (Change::Type("zz"), "a row to none"), (Change::Back(3), "none to a row")].into_iter().enumerate() {
		match change {
			Change::Type(text) => type_in(&mut cx, window, text),
			Change::Back(times) => (0..times).for_each(|_| cx.update_window(window, |_, window, cx| window.press("backspace", cx)).unwrap()),
		}
		let mut crossed = false;
		for frame in 0..30 {
			step_frame(&mut cx, window);
			if frame % 2 == 0 && frame <= 20 {
				headless::save_picture(&mut cx, window, &format!("search-fade-{at}-{frame:02}"));
			}
			let (now, leaving) = words_drawn(&mut cx, window);
			assert!(now + leaving > 0, "{what}: frame {frame} draws no words");
			crossed |= now > 0 && leaving > 0;
		}
		assert!(crossed, "{what}: the old words never showed with the new ones");
		settle(&mut cx, window);
		assert_eq!(words_drawn(&mut cx, window).1, 0, "{what}: words that left are still drawn after the change");
	}
}

enum Change {
	Type(&'static str),
	Back(usize),
}

/// The pixel at (`x`, `y`) of the window now, as the sum of its three color channels.
fn light(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str, at: (f32, f32)) -> u32 {
	let picture = headless::picture(cx, window, name);
	sample_pixel(&picture, px(at.0), px(at.1)).0.iter().take(3).map(|channel| u32::from(*channel)).sum()
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, input: PlatformInput) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(input, cx)).unwrap();
	for _ in 0..12 {
		step_frame(cx, window);
	}
}

#[test]
fn a_row_answers_a_press_with_a_whiter_tone_and_a_squeeze_that_lets_go() {
	let (mut cx, window) = opened();
	type_in(&mut cx, window, "practice set 1");
	settle(&mut cx, window);
	let row = cx.update_window(window, |_, window, _| window.find(ctl("search", "lesson-chat_many_1")).bounds()).unwrap();
	let at = row.center();
	// An empty place in the row's middle, and its first column.
	let (middle, edge) = ((f32::from(at.x), f32::from(at.y)), (f32::from(row.left()) + 1., f32::from(at.y)));
	send(&mut cx, window, PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }));
	let under_pointer = (light(&mut cx, window, "search-row-over", middle), light(&mut cx, window, "search-row-over-edge", edge));
	send(&mut cx, window, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }));
	let held = (light(&mut cx, window, "search-row-held", middle), light(&mut cx, window, "search-row-held-edge", edge));
	assert!(held.0 > under_pointer.0 + 6, "a held row is no whiter in its middle than under the pointer: {under_pointer:?} then {held:?}");
	assert!(held.1.abs_diff(under_pointer.1) <= 3, "a held row's first column changed ({under_pointer:?} then {held:?}), so it did not squeeze about its center");
	// Let go outside the row: the row comes back and nothing opens.
	send(&mut cx, window, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: point(px(40.), px(500.)), click_count: 1, ..Default::default() }));
	let freed = light(&mut cx, window, "search-row-freed", middle);
	assert!(freed.abs_diff(under_pointer.0) <= 3, "the row did not let go: {under_pointer:?} then {freed}");
}
