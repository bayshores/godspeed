//! The Top Bar's space strip with a lesson open: across the window widths where the bar is one
//! line, the lit space tab and its crumb stay inside the strip (rule 9), with a long space name,
//! new files and a long lesson title all on the lit tab.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::progress_views::{FULL, SPARSE, two_full};
use super::rules::{self, Found};
use super::{HEIGHT, open, open_in, settle, views};
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};

#[test]
fn the_lit_tab_with_a_long_lesson_title_stays_inside_the_space_strip() {
	let mut breaches = Vec::new();
	for width in (1100..=1600).step_by(20) {
		let (mut cx, window, frame) = open_in(size(px(width as f32), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.title = SharedString::from("Prepare for Exam 3: memory allocators, malloc implementation and free lists");
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
		breaches.extend(rules::lit_tab_in_strip(&found).into_iter().map(|breach| format!("{width} px: {breach}")));
	}
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

/// Switching between space tabs keeps each tab's element path stable (so hover/focus state is not
/// destroyed), and pressing an already-lit space tab never paints a dark box over its sliding fill.
#[test]
fn pressing_an_active_space_tab_keeps_its_color_and_element_path() {
	let (mut cx, window, _) = open(1280., |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let tab_id = ctl("nav", &format!("space-{SPARSE}"));
	let path_of = |cx: &mut gpui_kit::HeadlessAppContext| {
		cx.update_window(window, |_, window, _| {
			window.elements().into_iter().find(|el| el.path().last() == Some(&tab_id)).map(|el| el.path().to_vec())
		})
		.unwrap()
		.expect("space tab is drawn")
	};
	let before_path = path_of(&mut cx);
	cx.update_window(window, |_, window, cx| window.click(tab_id.clone(), cx)).unwrap();
	settle(&mut cx, window);
	let after_path = path_of(&mut cx);
	assert_eq!(before_path, after_path, "lighting a space tab must not change its Key element path");

	// Sample pixels inside the lit tab at rest and while held down: the sliding fill must remain
	// visible without a dark `#2c2b2a` overlay covering the middle 44 px.
	let bounds = cx.update_window(window, |_, window, _| window.try_find(tab_id.clone()).unwrap().bounds()).unwrap();
	let at_rest = crate::headless::picture(&mut cx, window, "top-bar-lit-tab-rest");
	let center = bounds.center();
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	for _ in 0..16 {
		cx.background_executor.advance_clock(Duration::from_millis(20));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}
	let while_pressed = crate::headless::picture(&mut cx, window, "top-bar-lit-tab-pressed");
	cx.update_window(window, |_, window, cx| {
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();

	// Sample a pure background pixel inside the left padding of the 44 px Key (`left + 4, center.y`).
	let sx = ((f32::from(bounds.left()) + 4.) * at_rest.scale).round() as u32;
	let sy = (f32::from(center.y) * at_rest.scale).round() as u32;
	let rest_px = at_rest.image.get_pixel(sx, sy).0;
	let pressed_px = while_pressed.image.get_pixel(sx, sy).0;
	let diff: i32 = (0..3).map(|c| (rest_px[c] as i32 - pressed_px[c] as i32).abs()).max().unwrap_or(0);
	assert!(diff <= 4, "pressing a lit space tab painted over its sliding fill: rest={rest_px:?} pressed={pressed_px:?}");
}
