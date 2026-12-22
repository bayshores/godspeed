//! The Top Bar's tab row with a lesson open: across the window widths where the bar is one line,
//! the open tab and its crumb stay inside the row (rule 9), with a long space name, new files and a
//! long lesson title all on the lit tab.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, HeadlessAppContext, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, SharedString, px, size};
use gs_base::clock;

use super::lesson_fixture::{self, CHAT_ID};
use super::progress_views::{FULL, SPARSE, two_full};
use super::rules::{self, Found};
use super::{HEIGHT, open, open_in, settle, views};
use crate::derive::search::LessonSummary;
use crate::headless::{self, Picture};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::magnifier::Camera;
use crate::os::menus::{GoProgress, ZoomIn, ZoomOut};
use crate::pages::lesson_panels::LessonDialogKind;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::progress::SpaceProgress;

#[test]
fn the_open_tab_with_a_long_lesson_title_stays_inside_the_tab_row() {
	let mut breaches = Vec::new();
	for width in (860..=1600).step_by(20) {
		let (mut cx, window, frame) = open_in(size(px(width as f32), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson(CHAT_ID.into()));
		let page = cx.update(|cx| frame.read(cx).lesson().clone());
		let mut record = lesson_fixture::arrival_record();
		record.title = SharedString::from("Prepare for Exam 3: memory allocators, malloc implementation and free lists");
		cx.update(|cx| page.update(cx, |page, cx| page.apply_record(record, false, cx)));
		settle(&mut cx, window);
		let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
		breaches.extend(rules::tabs_in_row(&found).into_iter().map(|breach| format!("{width} px: {breach}")));
	}
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
}

/// Switching between space tabs keeps each tab's element path stable (so hover/focus state is not
/// destroyed), and pressing an already-lit space tab only whitens its lit glass, never darkens it.
#[test]
fn pressing_an_active_space_tab_keeps_its_color_and_element_path() {
	let (mut cx, window, _) = open(1440., |_| two_full(clock::now_ms()), Place::Space { id: FULL.into(), page: SpacePage::Progress });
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

	// Sample pixels inside the lit tab at rest and while held down: the lit glass must stay as it is,
	// with no pressed fill over it.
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

	// Sample the lit glass inside the tab's left padding (`left + 6, center.y`).
	let sx = ((f32::from(bounds.left()) + 6.) * at_rest.scale).round() as u32;
	let sy = (f32::from(center.y) * at_rest.scale).round() as u32;
	let rest_px = at_rest.image.get_pixel(sx, sy).0;
	let pressed_px = while_pressed.image.get_pixel(sx, sy).0;
	assert!((0..3).all(|c| pressed_px[c] + 2 >= rest_px[c]), "pressing a lit space tab darkened its lit glass: rest={rest_px:?} pressed={pressed_px:?}");
}

type BoxMap = BTreeMap<String, Bounds<Pixels>>;

fn region_boxes(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region_id: &str) -> Option<(Bounds<Pixels>, BoxMap)> {
	cx.update_window(window, |_, window, _| {
		let bar = window.try_find(gpui_kit::ElementId::Name(region_id.to_owned().into()))?.bounds();
		let found = Found::all(&window.elements());
		let mut map = BTreeMap::new();
		for item in rules::within(found, region_id) {
			map.insert(item.name, item.bounds);
		}
		Some((bar, map))
	})
	.unwrap()
}

fn bar_boxes(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> (Bounds<Pixels>, BoxMap) {
	region_boxes(cx, window, "reg:top-bar").expect("reg:top-bar is drawn")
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
	// The sidebar widens with a larger text size and stands beside the page only while the page keeps
	// room, so the bar would fit what it leaves; shut, the bar's own scale is what changes.
	super::shut_sidebar(cx, window);
	let base_body = cx.update(|cx| cx.look().tokens.base_type.body.size);
	let (bar_bounds, base_boxes) = bar_boxes(cx, window);
	let base_menu_row = region_boxes(cx, window, "reg:menu-row");
	assert!(base_boxes.len() > 4, "{label}: expected multiple elements in reg:top-bar");
	let base_pic = headless::picture(cx, window, &format!("{label}-100"));
	let two_lines = f32::from(bar_bounds.size.height) > 70.;
	let row_h = |factor: f32| -> f32 { (48. * factor.clamp(1.0, 1.25)).round().min(56.) };

	// Step along TEXT_SIZES = [0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] without ZoomReset so
	// an active page magnifier stays visible in the bar during the check.
	let mut capped_boxes: Option<BTreeMap<String, Bounds<Pixels>>> = None;
	let mut capped_menu_row: Option<BTreeMap<String, Bounds<Pixels>>> = None;
	for (delta, factor, tag) in [(-2, 0.75_f32, "75"), (5, 1.5, "150"), (2, 2.0, "200")] {
		step_zoom(cx, window, delta);
		let (got_body, got_base, got_bar_body, bar_ui_line) = cx.update(|cx| {
			let tokens = &cx.look().tokens;
			(tokens.type_.body.size, tokens.base_type.body.size, tokens.bar_type.body.size, tokens.bar_type.ui.line)
		});
		assert_eq!(got_base, base_body, "{label} at {tag}%: base_type.body must stay fixed");
		assert_eq!(got_body, px((f32::from(base_body) * factor).round()), "{label} at {tag}%: ZoomIn/ZoomOut did not reach Frame");
		assert_eq!(
			got_bar_body,
			px((f32::from(base_body) * factor.clamp(1.0, 1.25)).round()),
			"{label} at {tag}%: bar_type.body must stay clamped to 1.0x..=1.25x"
		);

		let (got_bar, got_boxes) = bar_boxes(cx, window);
		// Larger tiles may need the second line, and a bar on two lines keeps it as they grow.
		let (row, got_h) = (row_h(factor), f32::from(got_bar.size.height));
		let lines = if (got_h - row).abs() <= 0.5 { 1 } else if (got_h - 2. * row).abs() <= 0.5 { 2 } else { 0 };
		assert!(lines > 0, "{label} at {tag}%: bar height was {got_h}, neither {row} nor {}", 2. * row);
		assert!(!(two_lines && factor > 1. && lines == 1), "{label} at {tag}%: back on one line as its tiles grew");
		assert!(got_boxes.contains_key("ctl:head:zoom"), "{label} at {tag}%: text-size zoom must show zoom chip in top bar");
		if factor < 1.0 {
			for (name, a) in &base_boxes {
				// The zoom chip takes room from the tabs, so one may fold into "N more".
				let Some(b) = got_boxes.get(name) else {
					assert!(folded_tab_part(name, &got_boxes), "{label} at {tag}%: missing {name}");
					continue;
				};
				assert!(
					(f32::from(a.origin.y - b.origin.y)).abs() <= 0.5 && (f32::from(a.size.height - b.size.height)).abs() <= 0.5,
					"{label} at {tag}%: `{name}` changed vertical size/position from {a:?} to {b:?}"
				);
			}
		} else if let Some(prev) = &capped_boxes {
			assert_boxes_match(&format!("{label} capped bar at {tag}%"), prev, &got_boxes);
		} else {
			capped_boxes = Some(got_boxes);
		}

		if let Some((_, base_row_boxes)) = &base_menu_row {
			let (got_row, got_row_boxes) = region_boxes(cx, window, "reg:menu-row").expect("reg:menu-row stayed visible");
			let want_row_h = f32::from((bar_ui_line + px(4.)).max(px(28.)) + px(4.));
			assert!((f32::from(got_row.size.height) - want_row_h).abs() <= 0.5, "{label} at {tag}%: menu row height was {:?}, expected {want_row_h}", got_row.size.height);
			if factor < 1.0 {
				assert_boxes_match(&format!("{label} menu row at {tag}%"), base_row_boxes, &got_row_boxes);
			} else if let Some(prev) = &capped_menu_row {
				assert_boxes_match(&format!("{label} capped menu row at {tag}%"), prev, &got_row_boxes);
			} else {
				capped_menu_row = Some(got_row_boxes);
			}
		}

		let (bar_items, row_items, viewport) = cx
			.update_window(window, |_, window, _| {
				let elements = window.elements();
				let bar = rules::within(Found::all(&elements), "reg:top-bar");
				let row = base_menu_row.as_ref().map(|_| rules::within(Found::all(&elements), "reg:menu-row"));
				(bar, row, window.viewport_size())
			})
			.unwrap();
		let mut breaches = [
			rules::inside_the_window(&bar_items, viewport),
			rules::not_covered(&bar_items),
			rules::no_text_cut_off(&bar_items),
			rules::tabs_in_row(&bar_items),
		]
		.concat();
		if let Some(row_items) = row_items {
			breaches.extend(rules::inside_the_window(&row_items, viewport));
			breaches.extend(rules::not_covered(&row_items));
			breaches.extend(rules::no_text_cut_off(&row_items));
		}
		assert!(breaches.is_empty(), "{label} at {tag}%:\n{}", breaches.join("\n"));

		let zoomed_pic = headless::picture(cx, window, &format!("{label}-{tag}"));
		let bar_px_h = (f32::from(got_bar.bottom()) * zoomed_pic.scale).floor() as u32;
		let img_h = zoomed_pic.image.height();
		let page_diff = diff_pixels_in_rows(&base_pic, &zoomed_pic, bar_px_h + 2, img_h);
		assert!(page_diff > 500, "{label} at {tag}%: expected page content to scale ({page_diff} px differ)");
	}
	step_zoom(cx, window, -5);
}

/// Stepping `ZoomIn` / `ZoomOut` (`⌘+` / `⌘−`) scales page content while keeping top-bar text
/// gently capped at `1.0×..=1.25×` (`48..=56 px` per row) and showing the `zoom` chip cleanly.
#[test]
fn top_bar_stays_at_one_scale_across_zoom_steps() {
	let now = clock::now_ms();

	// 1. A wide space page (single-line bar): spaces with work tags, +, Files ⌘B, Menu.
	let (mut cx, window, frame) = open(1440., move |_| views::with_data(now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.freeze_clock(now, cx)));
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-space-1440");
	// With the Windows/Linux menu row visible above the top bar, both bars stay cleanly on the capped bar scale.
	cx.update(|cx| frame.update(cx, crate::frame::Frame::show_menu_row));
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-menu-row-1440");

	// 2. Narrow Space Progress (two-line bar at 800 px): Edit space, compact tabs, Sync, Files ⌘B, Menu.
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

	// 5. Plain chat on LessonPage with space crumb and top-bar More menu.
	let (mut cx, window, frame) = open_in(size(px(1440.), px(HEIGHT)), move |_| views::with_data(now), Place::SavedLesson("talk_zoom".into()));
	cx.update(|cx| {
		let page = frame.read(cx).lesson().clone();
		let record = lesson_fixture::plain_chat_record("talk_zoom", "Prepare me for the Probability midterm", Some(FULL), false);
		page.update(cx, |p, cx| p.apply_record(record, false, cx));
		frame.update(cx, |frame, cx| frame.freeze_clock(now, cx));
	});
	settle(&mut cx, window);
	assert_bar_invariant_across_zoom(&mut cx, window, "top-bar-zoom-plain-chat-1440");
}

/// Clicking the active space tab's visible `More` button opens Close/Delete space, and clicking
/// `zoom_word` resets both text-size zoom and page magnifier back to 100%.
#[test]
fn space_tab_more_and_zoom_chip_work_from_the_top_bar() {
	let now = clock::now_ms();
	// Below 720 points a space's page puts its words on a line of their own.
	for (width, expected_h, pic) in [(1440., 48., "shell-top-bar-1440"), (900., 48., "shell-top-bar-900"), (640., 96., "shell-top-bar-640")] {
		let (mut cx, window, _) = open(width, move |_| two_full(now), Place::Space { id: FULL.into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let (bar_bounds, _) = bar_boxes(&mut cx, window);
		assert!((f32::from(bar_bounds.size.height) - expected_h).abs() <= 0.5, "{width} px top bar height was {:?}, expected {expected_h}", bar_bounds.size.height);
		headless::save_picture(&mut cx, window, pic);
	}

	let (mut cx, window, frame) = open(1100., move |_| two_full(now), Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);

	// 1100 px is now a single-line 48 px top bar with a visible space-more trigger on the active space.
	let (bar_bounds, _) = bar_boxes(&mut cx, window);
	assert!((f32::from(bar_bounds.size.height) - 48.).abs() <= 0.5, "1100 px top bar must be single-line 48 px");
	let more_id = ctl("nav", &format!("space-more-{FULL}"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(more_id.clone()).is_some()).unwrap(), "active space tab must show visible More button");
	cx.update_window(window, |_, window, cx| window.click(more_id, cx)).unwrap();
	settle(&mut cx, window);
	assert!(
		cx.update_window(window, |_, window, _| window.try_find(reg(&format!("menu:space-more:{FULL}"))).is_some()).unwrap(),
		"clicking space More must open Close/Delete space menu"
	);
	headless::save_picture(&mut cx, window, "shell-top-bar-1100-more");

	// Zooming text size + magnifier shows zoom_word, and clicking it resets both to 100%.
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	settle(&mut cx, window);
	step_zoom(&mut cx, window, 2);
	headless::save_picture(&mut cx, window, "shell-top-bar-zoom-125");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(Camera { x: 0., y: 0., zoom: 1.5 }, cx)));
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "zoom")).is_some()).unwrap(), "zoom chip must appear when zoomed");
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "zoom"), cx)).unwrap();
	settle(&mut cx, window);
	assert!((cx.update(|cx| frame.read(cx).view_state().text_size) - 1.0).abs() < 0.01, "clicking zoom chip must reset text_size to 100%");
	assert!((cx.update(|cx| frame.read(cx).magnifier().zoom) - 1.0).abs() < 0.01, "clicking zoom chip must reset magnifier to 100%");
	assert!(cx.update_window(window, |_, window, _| window.try_find(ctl("head", "zoom")).is_none()).unwrap(), "zoom chip must hide once back at 100%");
}

/// Whether `name`, gone from the bar, belongs to a tab that folded into "N more" (or to "N more"
/// itself, any of its parts): a space's tab, its name, or the tags of a space whose tab
/// is gone. Menu, "+" and Noise never count.
fn folded_tab_part(name: &str, shown: &BoxMap) -> bool {
	if name.contains(":more-spaces") {
		return true;
	}
	// A tab's right-click anchor folds with the tab.
	if let Some(id) = name.strip_prefix("reg:pop-key:space-more:") {
		return !shown.contains_key(&format!("ctl:nav:space-{id}"));
	}
	let Some(thing) = ["ctl:nav:", "txt:nav:", "cut:nav:"].iter().find_map(|prefix| name.strip_prefix(prefix)) else { return false };
	let tag_of = ["work-", "days-"].iter().find_map(|tag| thing.strip_prefix(tag));
	match tag_of {
		Some(id) => !shown.contains_key(&format!("ctl:nav:space-{id}")),
		None => thing.starts_with("space-") && !thing.starts_with("space-more-"),
	}
}

/// The two full spaces, where the sparse one lists only the chat `chat_only`.
pub(super) fn one_chat_in_sparse(_: Instant) -> Snapshot {
	let mut data = two_full(clock::now_ms());
	data.progress.insert(SPARSE.into(), Read::Ready(SpaceProgress::default()));
	if let Read::Ready(chats) = &mut data.lessons {
		chats.retain(|chat| chat.space_id.as_deref() != Some(SPARSE));
		chats.push(LessonSummary { id: "chat_only".into(), title: "Vectors".into(), space_id: Some(SPARSE.into()), updated_at: "2026-12-16T10:00:00Z".into(), folder: None });
	}
	data
}

/// A space whose sidebar lists only one chat opens into that chat from its tab, and its tab pressed
/// in that chat keeps it there. That space is now the one the window starts in. The Progress menu
/// item, which names the page, still opens the page.
#[test]
fn a_tab_opens_a_space_that_lists_only_one_chat_into_that_chat() {
	let (mut cx, window, frame) = open(1440., one_chat_in_sparse, Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let tab = ctl("nav", &format!("space-{SPARSE}"));
	let chat = Place::SavedLesson("chat_only".into());
	for press in ["first", "second"] {
		cx.update_window(window, |_, window, cx| window.click(tab.clone(), cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), chat, "the {press} press of the tab left the space's one chat");
	}
	assert_eq!(cx.update(|cx| frame.read(cx).last_space().cloned()), Some(SPARSE.into()), "the space opened into its chat is not the one the window starts in");
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(GoProgress), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPARSE.into(), page: SpacePage::Progress }, "the Progress menu item did not open the space's page");
}

/// Deleting the only chat of a space leaves for the space's page, though the chat list read before
/// the delete still holds the chat. Back skips the deleted chat, and Forward returns.
#[test]
fn deleting_the_only_chat_of_a_space_opens_its_page() {
	let (mut cx, window, frame) = open(1440., one_chat_in_sparse, Place::Space { id: FULL.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", &format!("space-{SPARSE}")), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::SavedLesson("chat_only".into()));
	let lesson = cx.update(|cx| frame.read(cx).lesson().clone());
	cx.update_window(window, |_, window, cx| {
		lesson.update(cx, |page, cx| {
			page.open_dialog(LessonDialogKind::DeleteLesson, window, cx);
			page.confirm_dialog(window, cx);
		});
	})
	.unwrap();
	settle(&mut cx, window);
	assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: SPARSE.into(), page: SpacePage::Progress }, "deleting the space's only chat did not open the space's page");
	for (page, way) in [(FULL, "Back"), (SPARSE, "Forward")] {
		cx.update(|cx| frame.update(cx, |frame, cx| if page == FULL { frame.back(cx) } else { frame.forward(cx) }));
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), Place::Space { id: page.into(), page: SpacePage::Progress }, "{way} did not skip the deleted chat");
	}
}
