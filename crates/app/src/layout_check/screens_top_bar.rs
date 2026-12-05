//! The Top Bar's space strip with a lesson open: across the window widths where the bar is one
//! line, the lit space tab and its crumb stay inside the strip (rule 9), with a long space name,
//! new files and a long lesson title all on the lit tab.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::progress_views::{FULL, SPARSE, two_full};
use super::rules::{self, Found};
use super::{HEIGHT, open, open_in, settle, views};
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::magnifier::Camera;
use crate::os::menus::{ZoomIn, ZoomOut};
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

fn bar_boxes(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Bounds<Pixels>, BTreeMap<String, Bounds<Pixels>>) {
	cx.update_window(window, |_, window, _| {
		let found = Found::all(&window.elements());
		let bar = window.find(reg("top-bar")).bounds();
		let mut map = BTreeMap::new();
		for item in rules::within(found, "reg:top-bar") {
			map.insert(item.name, item.bounds);
		}
		(bar, map)
	})
	.unwrap()
}

fn assert_boxes_match(label: &str, want: &BTreeMap<String, Bounds<Pixels>>, got: &BTreeMap<String, Bounds<Pixels>>) {
	assert_eq!(want.keys().collect::<Vec<_>>(), got.keys().collect::<Vec<_>>(), "{label}: top bar elements changed");
	for (name, a) in want {
		let b = got[name];
		let delta = [a.origin.x - b.origin.x, a.origin.y - b.origin.y, a.size.width - b.size.width, a.size.height - b.size.height]
			.into_iter()
			.map(|d| f32::from(d).abs())
			.fold(0.0_f32, f32::max);
		assert!(delta <= 0.1, "{label}: `{name}` changed bounds from {a:?} to {b:?}");
	}
}

fn diff_pixels_in_rows(a: &Picture, b: &Picture, y_from: u32, y_to: u32) -> usize {
	let w = a.image.width().min(b.image.width());
	let y_end = y_to.min(a.image.height()).min(b.image.height());
	let mut diff = 0;
	for y in y_from..y_end {
		for x in 0..w {
			if a.image.get_pixel(x, y) != b.image.get_pixel(x, y) {
				diff += 1;
			}
		}
	}
	diff
}

fn step_zoom(cx: &mut HeadlessAppContext, window: AnyWindowHandle, delta: i32) {
	cx.update_window(window, |_, window, cx| {
		for _ in 0..delta.unsigned_abs() {
			if delta > 0 {
				window.dispatch_action(Box::new(ZoomIn), cx);
			} else {
				window.dispatch_action(Box::new(ZoomOut), cx);
			}
		}
	})
	.unwrap();
	settle(cx, window);
}

fn assert_bar_invariant_across_zoom(cx: &mut HeadlessAppContext, window: AnyWindowHandle, label: &str) {
	let base_body = cx.update(|cx| cx.look().tokens.base_type.body.size);
	let (bar_bounds, base_boxes) = bar_boxes(cx, window);
	assert!(base_boxes.len() > 4, "{label}: expected multiple elements in reg:top-bar");
	let base_pic = headless::picture(cx, window, &format!("{label}-100"));
	let bar_px_h = (f32::from(bar_bounds.bottom()) * base_pic.scale).floor() as u32;
	let img_h = base_pic.image.height();

	// Step along TEXT_SIZES = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] without ZoomReset so
	// an active page magnifier stays visible in the bar during the check.
	for (delta, factor, tag) in [(-2, 0.75_f32, "75"), (5, 1.5, "150"), (2, 2.0, "200")] {
		step_zoom(cx, window, delta);
		let (got_body, got_base) = cx.update(|cx| {
			let tokens = &cx.look().tokens;
			(tokens.type_.body.size, tokens.base_type.body.size)
		});
		assert_eq!(got_base, base_body, "{label} at {tag}%: base_type.body must stay fixed");
		assert_eq!(got_body, px((f32::from(base_body) * factor).round()), "{label} at {tag}%: ZoomIn/ZoomOut did not reach Frame");

		let (_, got_boxes) = bar_boxes(cx, window);
		assert_boxes_match(&format!("{label} at {tag}%"), &base_boxes, &got_boxes);

		let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
		let bar_items = rules::within(found, "reg:top-bar");
		let breaches = [
			rules::inside_the_window(&bar_items, viewport),
			rules::not_covered(&bar_items),
			rules::no_text_cut_off(&bar_items),
			rules::lit_tab_in_strip(&bar_items),
		]
		.concat();
		assert!(breaches.is_empty(), "{label} at {tag}%:\n{}", breaches.join("\n"));

		let zoomed_pic = headless::picture(cx, window, &format!("{label}-{tag}"));
		let bar_diff = diff_pixels_in_rows(&base_pic, &zoomed_pic, 0, bar_px_h);
		assert_eq!(bar_diff, 0, "{label} at {tag}%: top bar pixels changed ({bar_diff} px differ)");
		let page_diff = diff_pixels_in_rows(&base_pic, &zoomed_pic, bar_px_h + 2, img_h);
		assert!(page_diff > 500, "{label} at {tag}%: expected page content to scale ({page_diff} px differ)");
	}
	step_zoom(cx, window, -5);
}

/// Stepping `ZoomIn` / `ZoomOut` (`⌘+` / `⌘−`) scales page content while keeping every top-bar
/// element, control, input and pixel identical at 100% scale across single-line and two-line bars.
#[test]
fn top_bar_stays_at_one_scale_across_zoom_steps() {
	let now = clock::now_ms();

	// 1. Wide Home (single-line bar): date, Home, Ask, spaces with work tags, +, Files ⌘B, Noise, Menu, clock.
	let (mut cx, window, frame) = open(1440., move |_| views::with_data(now), Place::Home);
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.freeze_clock(now, cx)));
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-home-1440");
	// With the Windows/Linux menu row visible above the top bar, both bars stay pixel-identical.
	cx.update(|cx| frame.update(cx, crate::frame::Frame::show_menu_row));
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-menu-row-1440");

	// 2. Narrow Space Progress (two-line bar at 800 px): Edit space, compact tabs, Files ⌘B, Noise, Menu.
	let (mut cx, window, frame) = open(800., move |_| two_full(now), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.freeze_clock(now, cx)));
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-space-800");

	// 3. Lesson with long title crumb, magnifier zoom word, and Find open with match count.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson(CHAT_ID.into()));
	let page = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.apply_record(lesson_fixture::arrival_record(), false, cx)));
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.freeze_clock(now, cx)));
	// Show the magnifier percentage word ("125%") and open Find with a query (return focus to Frame so no caret blinks).
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(Camera { x: 0., y: 0., zoom: 1.25 }, cx)));
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| page.toggle_find(window, cx));
		if let Some(find) = &page.read(cx).find {
			let field = find.field.clone();
			field.update(cx, |input, cx| input.set_value("step", window, cx));
		}
		frame.update(cx, |frame, cx| frame.take_keys(window, cx));
	})
	.unwrap();
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-lesson-find-1440");

	// 4. Lesson inline rename field in the top bar (selected text keeps focus inside Frame without a blinking caret).
	cx.update_window(window, |_, window, cx| {
		page.update(cx, |page, cx| {
			page.toggle_find(window, cx);
			page.start_rename(window, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-lesson-rename-1440");

	// 5. Active Talk chat in Study with Study › ■ <Title> crumb and top-bar More word.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::Study(Some("talk_zoom".into())));
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		let models = frame.read(cx).feed().read(cx).data().models.models.clone();
		let load = crate::records::ask::AskChatLoad {
			title: "Prepare me for the Probability midterm".into(),
			space_id: Some(FULL.into()),
			model: Some("opus".into()),
			effort: None,
			lines: vec![crate::derive::talk::TalkLine { key: "t1".into(), who: crate::derive::talk::Speaker::Teacher, text: "When is your midterm?".into(), files: Vec::new() }],
			asks_date: true,
			running: false,
			failure: None,
			desk: crate::records::ask::AskDesk::default(),
		};
		ask.update(cx, |p, cx| {
			p.set_fixture(
				crate::pages::ask::AskFixture { chats: Vec::new(), active_id: Some("talk_zoom".into()), active: Some(load), models, health: crate::records::ask::AgentHealthSummary::default(), earlier: Vec::new() },
				cx,
			);
		});
		frame.update(cx, |frame, cx| frame.freeze_clock(now, cx));
	});
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-study-talk-1440");
}
