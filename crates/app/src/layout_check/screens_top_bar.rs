//! The Top Bar's space strip with a lesson open: across the window widths where the bar is one
//! line, the lit space tab and its crumb stay inside the strip (rule 9), with a long space name,
//! new files and a long lesson title all on the lit tab.

use gpui_kit::test::TestQueryExt as _;
use gpui_kit::{SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::rules::{self, Found};
use super::{HEIGHT, open_in, settle, views};
use crate::pages::Place;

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
