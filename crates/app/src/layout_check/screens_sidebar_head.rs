//! The space's sidebar from its key down: its key stays beside the window's buttons, open or shut,
//! and the sidebar comes in under the bar; a pointer resting at the window's left
//! edge peeks it over the page and leaving puts it away; and its rows are one line each, with a
//! row's `···` only under the pointer and its menu on a right-click too.

use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Pixels, Point, point, px, size};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gs_base::clock;

use super::reach::{click_in_sight, region_bounds};
use super::screens_files::{LINKED, with_a_linked_file};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::space_page_motion::{FRAME, next_frame};
use super::{frames_asked_at_rest, hide_sidebar, open_in, settle, show_sidebar, sidebar_shown};
use crate::kit::one_window::chats_rail::CHAT_ROW;
use crate::kit::{ctl, popup};
use crate::pages::{Place, SpacePage};

fn open_space(width: f32) -> (HeadlessAppContext, AnyWindowHandle) {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(width), px(900.)), move |_| one_window_snapshot(now, 0, false, false), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	(cx, window)
}

fn drawn(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> Option<Bounds<Pixels>> {
	let id = id.into();
	cx.update_window(window, |_, window, _| window.try_find(id).map(|found| found.bounds())).unwrap()
}

fn sidebar(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Bounds<Pixels>> {
	cx.update_window(window, |_, window, _| region_bounds(window, "reg:sidebar")).unwrap()
}

/// The left of the first space tab.
fn first_tab(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> f32 {
	cx.update_window(window, |_, window, _| {
		window
			.elements()
			.iter()
			.filter(|el| matches!(el.path().last(), Some(ElementId::Name(name)) if name.starts_with("tab-tile:space:")))
			.map(|el| f32::from(el.bounds().left()))
			.fold(f32::INFINITY, f32::min)
	})
	.unwrap()
}

/// Moves the pointer to `at` and lets `ms` pass, a frame at a time.
fn rest_pointer(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>, ms: u64) {
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, ..Default::default() }), cx)).unwrap();
	for _ in 0..ms.div_ceil(FRAME.as_millis() as u64) {
		next_frame(cx, window);
	}
}

/// The key stands just right of the window's buttons and the tabs after it, open or shut: pressed,
/// the sidebar comes in under the bar, and neither the key nor a tab moves on any frame.
#[test]
fn the_key_and_the_tabs_hold_still_as_the_sidebar_comes_under_the_bar() {
	let (mut cx, window) = open_space(1440.);
	hide_sidebar(&mut cx, window);
	let shut = drawn(&mut cx, window, ctl("head", "sidebar")).expect("the sidebar's key is in the bar");
	let tab = first_tab(&mut cx, window);
	assert!(f32::from(shut.left()) < 140., "shut, the key is not beside the window's buttons: {shut:?}");
	assert!(tab > f32::from(shut.right()), "shut, a tab starts left of the key");

	cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	for at in 0..40 {
		next_frame(&mut cx, window);
		assert_eq!(drawn(&mut cx, window, ctl("head", "sidebar")), Some(shut), "frame {at}: the key moved as the sidebar came");
		assert!((first_tab(&mut cx, window) - tab).abs() < 0.5, "frame {at}: a tab moved as the sidebar came");
	}
	settle(&mut cx, window);
	let panel = sidebar(&mut cx, window).expect("the key opened the sidebar");
	assert!(panel.top() >= shut.bottom(), "the sidebar {panel:?} is not under the bar's key {shut:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "the open sidebar asks for frames at rest");

	cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(drawn(&mut cx, window, ctl("head", "sidebar")), Some(shut), "the key moved as the sidebar went");
}

/// With the sidebar shut, the pointer resting at the window's left edge below the bar brings it over
/// the page after a short wait, and the page stays where it is. It stays while the pointer is on it
/// and goes once the pointer leaves both. Pressing the key while it peeks keeps it open.
#[test]
fn resting_at_the_left_edge_peeks_the_sidebar_and_leaving_puts_it_away() {
	let (mut cx, window) = open_space(1440.);
	hide_sidebar(&mut cx, window);
	let page_left = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| region_bounds(window, "reg:scroll:progress").map(|page| page.left())).unwrap();
	let page = page_left(&mut cx);
	assert!(page.is_some(), "the space's page is not drawn");

	rest_pointer(&mut cx, window, point(px(2.), px(500.)), 80);
	assert!(!sidebar_shown(&mut cx, window), "the sidebar peeked before the pointer rested");
	rest_pointer(&mut cx, window, point(px(2.), px(500.)), 600);
	let panel = sidebar(&mut cx, window).expect("the pointer resting at the left edge did not peek the sidebar");
	assert_eq!(page_left(&mut cx), page, "the page moved for a peek");

	rest_pointer(&mut cx, window, panel.center(), 800);
	assert!(sidebar_shown(&mut cx, window), "the sidebar went while the pointer was on it");
	rest_pointer(&mut cx, window, point(px(1000.), px(500.)), 800);
	assert!(!sidebar_shown(&mut cx, window), "the sidebar stayed after the pointer left it");

	// The window's buttons sit above the band: reaching for them peeks nothing.
	rest_pointer(&mut cx, window, point(px(2.), px(20.)), 600);
	assert!(!sidebar_shown(&mut cx, window), "the pointer at the window's buttons peeked the sidebar");

	rest_pointer(&mut cx, window, point(px(2.), px(500.)), 600);
	let key = drawn(&mut cx, window, ctl("head", "sidebar")).expect("the peeking sidebar shows its key");
	rest_pointer(&mut cx, window, key.center(), 100);
	cx.update_window(window, |_, window, cx| window.click(ctl("head", "sidebar"), cx)).unwrap();
	rest_pointer(&mut cx, window, point(px(1000.), px(500.)), 800);
	assert!(sidebar_shown(&mut cx, window), "the key pressed on a peek did not keep the sidebar open");
}

/// A window on a space whose sidebar is shut, with a file of its linked folder.
fn open_shut() -> (HeadlessAppContext, AnyWindowHandle) {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_in(size(px(1440.), px(900.)), move |_| with_a_linked_file(now), Place::Space { id: PROB.into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	hide_sidebar(&mut cx, window);
	(cx, window)
}

/// Rests the pointer at the window's left edge until the sidebar peeks.
fn peek(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	rest_pointer(cx, window, point(px(2.), px(500.)), 600);
	assert!(sidebar_shown(cx, window), "the pointer resting at the left edge did not peek the sidebar");
}

/// Opens the linked file's menu in the sidebar and gives where its Rename row is drawn.
fn open_file_menu(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Point<Pixels> {
	let row = drawn(cx, window, ctl("sidebar", &format!("file-{LINKED}"))).expect("the sidebar shows the linked file");
	rest_pointer(cx, window, row.center(), 300);
	let more = ctl("sidebar", &format!("more-{LINKED}"));
	click_in_sight(cx, window, more);
	for _ in 0..10 {
		next_frame(cx, window);
	}
	drawn(cx, window, ctl("menu", &format!("file-rename-{LINKED}"))).expect("the file's menu has a Rename row").center()
}

/// Typing in the peeking sidebar with the pointer still on it keeps it.
#[test]
fn typing_in_the_peeking_sidebar_keeps_it() {
	let (mut cx, window) = open_shut();
	peek(&mut cx, window);
	cx.update_window(window, |_, window, cx| {
		window.click(ctl("sidebar", "find"), cx);
		window.input("L", cx);
	})
	.unwrap();
	for _ in 0..40 {
		next_frame(&mut cx, window);
	}
	assert!(sidebar_shown(&mut cx, window), "the sidebar went while the learner typed in it");
	assert!(drawn(&mut cx, window, ctl("sidebar", "find-clear")).is_some(), "the letter did not reach the Find field");
}

/// A file's menu lies over the peeking sidebar: the pointer on the menu, or anywhere while it is
/// open, keeps the sidebar. Once the menu closes with the pointer away, the sidebar goes.
#[test]
fn a_files_open_menu_keeps_the_peeking_sidebar_until_it_closes() {
	let (mut cx, window) = open_shut();
	peek(&mut cx, window);
	let rename = open_file_menu(&mut cx, window);
	let menu = format!("file-menu:{LINKED}");
	for at in [rename, point(px(1000.), px(500.))] {
		rest_pointer(&mut cx, window, at, 800);
		assert!(sidebar_shown(&mut cx, window) && cx.update(|cx| popup::is_open(&menu, cx)), "the sidebar went with its menu open, the pointer at {at:?}");
	}
	cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
	assert!(!cx.update(|cx| popup::is_open(&menu, cx)), "Esc did not close the file's menu");
	for _ in 0..40 {
		next_frame(&mut cx, window);
	}
	assert!(!sidebar_shown(&mut cx, window), "the sidebar stayed after its menu closed with the pointer away");
}

/// A name half changed goes with the peeking sidebar: the next peek shows the file's row again.
#[test]
fn a_rename_left_in_the_peeking_sidebar_ends_as_it_goes() {
	let (mut cx, window) = open_shut();
	peek(&mut cx, window);
	open_file_menu(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("menu", &format!("file-rename-{LINKED}")), cx)).unwrap();
	for _ in 0..40 {
		next_frame(&mut cx, window);
	}
	assert!(drawn(&mut cx, window, ctl("sidebar", "rename-save")).is_some(), "Rename did not put the field in the peeking sidebar's row");
	rest_pointer(&mut cx, window, point(px(1000.), px(500.)), 800);
	assert!(!sidebar_shown(&mut cx, window), "the sidebar stayed after the pointer left it");
	peek(&mut cx, window);
	assert!(drawn(&mut cx, window, ctl("sidebar", "rename-save")).is_none(), "the next peek still shows the rename field");
	assert!(drawn(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))).is_some(), "the next peek does not show the file's row");
}

/// A name half changed in the sidebar beside the page ends as the window leaves the space's pages,
/// so the way back shows the file's row again.
#[test]
fn a_rename_left_in_the_sidebar_ends_as_the_window_leaves_the_space() {
	let now = clock::now_ms();
	let page = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), move |_| with_a_linked_file(now), page.clone());
	settle(&mut cx, window);
	show_sidebar(&mut cx, window);
	open_file_menu(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("menu", &format!("file-rename-{LINKED}")), cx)).unwrap();
	settle(&mut cx, window);
	assert!(drawn(&mut cx, window, ctl("sidebar", "rename-save")).is_some(), "Rename did not put the field in the row");
	for place in [Place::Settings, page] {
		cx.update(|cx| frame.update(cx, |frame, cx| frame.go(place, cx)));
		settle(&mut cx, window);
	}
	assert!(drawn(&mut cx, window, ctl("sidebar", "rename-save")).is_none(), "the space's page came back with the rename field still open");
	assert!(drawn(&mut cx, window, ctl("sidebar", &format!("file-{LINKED}"))).is_some(), "the space's page came back without the file's row");
}

/// Every chat and file row is one line, whatever its name's length.
#[test]
fn the_sidebars_rows_are_one_line() {
	let (mut cx, window) = open_space(1440.);
	show_sidebar(&mut cx, window);
	let rows: Vec<(String, f32)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("ctl:sidebar:chat-") || name.starts_with("ctl:sidebar:file-") => Some((name.to_string(), f32::from(el.bounds().size.height))),
					_ => None,
				})
				.collect()
		})
		.unwrap();
	assert!(rows.len() > 3, "the sidebar shows too few rows to check: {rows:?}");
	let tall: Vec<&(String, f32)> = rows.iter().filter(|(_, height)| *height > CHAT_ROW + 0.5).collect();
	assert!(tall.is_empty(), "rows taller than one line: {tall:?}");
}

/// A file row's `···` is not drawn at rest, but on the open row alone; it shows under the pointer
/// and goes when the pointer leaves, and a right-click on the row opens the same menu.
#[test]
fn a_rows_more_key_shows_under_the_pointer_and_a_right_click_opens_its_menu() {
	let (mut cx, window) = open_space(1440.);
	show_sidebar(&mut cx, window);
	rest_pointer(&mut cx, window, point(px(1000.), px(500.)), 300);
	let rows: Vec<(String, Bounds<Pixels>, bool)> = cx
		.update_window(window, |_, window, _| {
			window
				.elements()
				.iter()
				.filter_map(|el| match el.path().last() {
					Some(ElementId::Name(name)) if name.starts_with("ctl:sidebar:file-") => {
						let id = name.trim_start_matches("ctl:sidebar:file-").to_owned();
						let more = window.try_find(ctl("sidebar", &format!("more-{id}"))).is_some();
						Some((id, el.bounds(), more))
					}
					_ => None,
				})
				.collect()
		})
		.unwrap();
	assert!(rows.iter().filter(|(_, _, more)| *more).count() <= 1, "more than the open row shows its ··· at rest: {rows:?}");
	let (row_id, row, _) = rows.iter().find(|(_, _, more)| !more).cloned().expect("the sidebar shows a file that is not open");
	let more = ctl("sidebar", &format!("more-{row_id}"));
	rest_pointer(&mut cx, window, row.center(), 300);
	assert!(drawn(&mut cx, window, more.clone()).is_some(), "a row's ··· does not show under the pointer");
	rest_pointer(&mut cx, window, point(px(1000.), px(500.)), 300);
	assert!(drawn(&mut cx, window, more).is_none(), "a row's ··· stays after the pointer left");

	let menu = format!("file-menu:{row_id}");
	rest_pointer(&mut cx, window, row.center(), 100);
	cx.update_window(window, |_, window, cx| {
		let at = row.center();
		window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, click_count: 1, ..Default::default() }), cx);
		window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, click_count: 1, ..Default::default() }), cx);
	})
	.unwrap();
	settle(&mut cx, window);
	assert!(cx.update(|cx| popup::is_shown(&menu, cx)), "a right-click on a file row did not open its menu");
}
