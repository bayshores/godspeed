//! Dialogs, menus and a corner card that hold more rows than the window has room for: each stays
//! inside the window with its keys in reach, and its rows scroll, following the arrow keys.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, Point, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::spaces::today_note::local_day;
use gs_json::json;

use super::lesson_fixture::CHAT_ID;
use super::pixels::sample_pixel;
use super::reach::{click_in_sight, open_the_corner_card, press_in_sight};
use super::screens_corner_cards::floating_overdue_snapshot;
use super::screens_deadlines::sample_homework_detail;
use super::screens_lesson_panels::seed_panels;
use super::screens_short_pop_ups::lowest_bar;
use super::scroll_glides::wheel;
use super::{check_dialog_rules, check_overlay, click_and_settle, open_in, resize, settle, tab_to, ticked, views};
use crate::frame::window::MIN_SIZE;
use crate::headless;
use crate::kit::popup::POPUP_EDGE;
use crate::kit::{ctl, pixel, reg};
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::Deadline;
use crate::records::files::parse_space_file;
use crate::records::spaces::Space;

fn bounds(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> Bounds<Pixels> {
	cx.update_window(window, |_, window, _| window.find(id).bounds()).unwrap()
}

/// `inner` lies whole between the top and the foot of `outer`.
fn whole_in(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
	inner.top() >= outer.top() && inner.bottom() <= outer.bottom()
}

#[test]
fn the_move_dialog_with_many_spaces_scrolls_its_rows_in_the_smallest_window() {
	let many = |_| {
		// No deadline, so no corner card lies under the dialog.
		let mut data = views::no_deadlines(clock::now_ms());
		if let Read::Ready(spaces) = &mut data.spaces {
			spaces.extend((1..=20).map(|n| Space::from_summary(&json!({ "id": format!("spc_more_{n}"), "name": format!("Course {n}"), "color": 2 }))));
		}
		data
	};
	let (mut cx, window, frame) = open_in(size(px(1500.), px(1000.)), many, Place::SavedLesson(CHAT_ID.into()));
	seed_panels(&mut cx, &frame);
	settle(&mut cx, window);
	press_in_sight(&mut cx, window, ctl("head", "more"));
	press_in_sight(&mut cx, window, ctl("menu", "lesson-move"));
	resize(&mut cx, window, size(px(MIN_SIZE.0), px(MIN_SIZE.1)));
	settle(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:move-lesson");

	let row = |at: usize| ctl("move-lesson", &format!("space-{at}"));
	let last = cx.update_window(window, |_, window, _| (0..).take_while(|at| window.try_find(row(*at)).is_some()).count()).unwrap() - 1;
	assert!(last >= 20, "the dialog lists {} spaces", last + 1);
	let list = bounds(&mut cx, window, reg("scroll:move-lesson"));
	assert!(!whole_in(bounds(&mut cx, window, row(last)), list), "the list was not held short, so nothing here scrolls");

	// Up from the first row goes round to the last, and Down back to the first: the view follows.
	let picked = (0..=last).find(|at| ticked(&mut cx, window, row(*at)) == Some(true)).expect("no row is picked");
	assert_eq!(picked, 0, "the lesson's own space is not the first row");
	tab_to(&mut cx, window, &row(picked));
	for (key, to) in [("up", last), ("down", 0)] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(ticked(&mut cx, window, row(to)), Some(true), "{key} did not pick row {to}");
		let (shown, list) = (bounds(&mut cx, window, row(to)), bounds(&mut cx, window, reg("scroll:move-lesson")));
		assert!(whole_in(shown, list), "row {to}, picked with {key}, lies at {shown:?}, out of sight in {list:?}");
	}

	press_in_sight(&mut cx, window, row(last));
	assert_eq!(ticked(&mut cx, window, row(last)), Some(true), "the last space cannot be picked with the pointer");
	click_and_settle(&mut cx, window, ctl("move-lesson", "cancel"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:move-lesson")).is_none()).unwrap(), "Cancel did not close the dialog");
}

#[test]
fn whats_new_keeps_got_it_in_the_smallest_window() {
	let (mut cx, window, frame) = open_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), |_| views::with_data(clock::now_ms()), Place::Settings);
	// Every release since an old one, so the notes are longer than the dialog.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_whats_new(Some("0.6.0".to_owned()), window, cx))).unwrap();
	settle(&mut cx, window);
	check_dialog_rules(&mut cx, window, "reg:dialog:whats-new");
	click_and_settle(&mut cx, window, ctl("whats-new", "done"));
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("dialog:whats-new")).is_none()).unwrap(), "Got it did not close the dialog");
}

/// The card is measured apart from the page, so it is asked again after the window shrinks under it.
#[test]
fn the_overdue_card_with_many_deadlines_stays_under_the_top_bar_and_scrolls() {
	let now = clock::now_ms();
	let many = |_| {
		let mut data = floating_overdue_snapshot(now, true);
		if let Read::Ready(lists) = &mut data.deadlines {
			lists.open.extend((1..=20).map(|n| {
				Deadline::from_record(&json!({ "id": format!("dl_late_{n}"), "spaceId": "spc_prob", "spaceName": "Introduction to probability", "name": format!("Problem set {}", n + 4), "kind": "homework", "date": local_day(now - DAY_MS) }))
			}));
		}
		data
	};
	let (mut cx, window, _) = open_in(size(px(1100.), px(900.)), many, Place::Space { id: "spc_span".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	for (width, height) in [(1100., 900.), MIN_SIZE] {
		resize(&mut cx, window, size(px(width), px(height)));
		settle(&mut cx, window);
		open_the_corner_card(&mut cx, window);
		let card = bounds(&mut cx, window, reg("overdue-notice"));
		let bar = cx.update_window(window, |_, window, _| lowest_bar(window)).unwrap();
		assert!(card.top() >= bar && card.bottom() <= px(height), "the card lies at {card:?} in {width}x{height}, whose bars end at {bar:?}");
		for key in ["done", "not-yet"] {
			let key = ctl("overdue-notice", key);
			let shown = bounds(&mut cx, window, key.clone());
			assert!(whole_in(shown, card), "{key:?} lies at {shown:?}, outside the card at {card:?}");
		}
		// The oldest deadline is the first row; the rest are late by one day, in their own order.
		for id in ["dl_late_20", "dl_ps4"] {
			let row = ctl("overdue-notice", &format!("check-{id}"));
			let before = ticked(&mut cx, window, row.clone());
			assert!(before.is_some(), "{id} is no check box");
			click_in_sight(&mut cx, window, row.clone());
			settle(&mut cx, window);
			let (shown, list) = (bounds(&mut cx, window, row.clone()), bounds(&mut cx, window, reg("scroll:overdue-notice")));
			assert!(whole_in(shown, list), "{id} lies at {shown:?}, out of sight in {list:?}");
			assert_ne!(ticked(&mut cx, window, row), before, "a press on {id} did not change its tick");
		}
	}
}

/// Where the rows of `list` fade out, the glass is the pop-up's own: no step across the list's top
/// or foot, nor from its side to the pop-up's edge beside it, clear of the pop-up's round corners.
pub(super) fn fades_into_the_glass_around_it(cx: &mut HeadlessAppContext, window: AnyWindowHandle, list: Bounds<Pixels>) {
	let picture = headless::capture(cx, window);
	let (side, corner) = (list.left() + px(3.), 14);
	let ends = [(list.top(), 1.), (list.bottom(), -1.)].into_iter().flat_map(|(end, inward)| {
		let across = [(side + px(20.), end + px(inward)), (side + px(20.), end - px(inward))];
		(corner..pixel::DITHER_BAND as usize).map(move |down| end + px(down as f32 * inward)).map(move |y| [(side, y), (list.left() - px(2.), y)]).chain([across])
	});
	for pair in ends {
		let [one, other] = pair.map(|(x, y)| sample_pixel(&picture, x, y).0);
		assert!(one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= 4), "at {pair:?} by the list at {list:?} the glass goes from {one:?} to {other:?}");
	}
}

fn walk(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str, times: usize) {
	for _ in 0..times {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	}
	settle(cx, window);
}

/// Turns the wheel far `up`, or down where that is below 0, over `at`.
fn spin(cx: &mut HeadlessAppContext, window: AnyWindowHandle, at: Point<Pixels>, up: f32) {
	wheel(cx, window, at, up * 5000.);
	settle(cx, window);
}

#[test]
fn the_menu_with_many_closed_spaces_ends_inside_the_window_and_scrolls_to_the_last() {
	let many = |_| {
		let mut data = views::no_deadlines(clock::now_ms());
		if let Read::Ready(spaces) = &mut data.spaces {
			spaces.extend((1..=20).map(|n| Space::from_summary(&json!({ "id": format!("spc_old_{n}"), "name": format!("Course {n}"), "color": 2, "closed": true }))));
		}
		data
	};
	let (mut cx, window, _) = open_in(size(px(MIN_SIZE.0), px(MIN_SIZE.1)), many, Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	check_overlay(&mut cx, window, "reg:menu:app-menu", "the Menu with twenty closed spaces");
	let (menu, key) = (bounds(&mut cx, window, reg("menu:app-menu")), bounds(&mut cx, window, ctl("nav", "app")));
	assert!(menu.top() >= key.bottom() && menu.bottom() <= px(MIN_SIZE.1) - POPUP_EDGE, "the Menu lies at {menu:?}, under a key at {key:?}, in {MIN_SIZE:?}");

	let ids = cx.update_window(window, |_, window, _| (1..=20).filter(|n| window.try_find(ctl("menu", &format!("reopen-spc_old_{n}"))).is_some()).count()).unwrap();
	assert_eq!(ids, 20, "the Menu does not list every closed space");
	headless::save_picture(&mut cx, window, "menu-many-closed-spaces");
	let (first, last) = (ctl("menu", "settings"), ctl("menu", "reopen-spc_old_20"));
	let list = bounds(&mut cx, window, reg("scroll:menu:app-menu"));
	assert!(!whole_in(bounds(&mut cx, window, last.clone()), list), "the Menu was not held short, so nothing here scrolls");
	let row = cx.update(|cx| cx.look().tokens.menu.row);
	assert_eq!((list.size.height / row).fract(), 0.75, "the Menu does not end partway through a row, so nothing shows that it goes on");
	spin(&mut cx, window, list.center(), -1.);
	assert!(whole_in(bounds(&mut cx, window, last.clone()), list), "the wheel does not reach the last closed space");
	spin(&mut cx, window, list.center(), 1.);
	assert!(whole_in(bounds(&mut cx, window, first), list), "the wheel does not go back to the first row");

	click_in_sight(&mut cx, window, last);
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, _| window.try_find(reg("menu:app-menu")).is_none()).unwrap(), "a press on the last closed space did nothing");
}

#[test]
fn a_long_file_list_opens_on_its_picked_file_and_follows_the_arrow_keys() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open_in(size(px(1280.), px(820.)), move |_| views::with_data(now), Place::Deadline("dl_hw4".into()));
	let mut homework = sample_homework_detail(now);
	homework.files = (1..=30).map(|n| parse_space_file(&json!({ "id": format!("f_{n}"), "name": format!("Homework {n}.pdf"), "path": format!("Homework {n}.pdf"), "origin": "copied", "kind": "study", "status": "ready" }))).collect();
	homework.deadline.assignment_file_id = Some("f_20".into());
	let page = cx.update(|cx| frame.read(cx).deadline_detail().clone());
	cx.update(|cx| page.update(cx, |page, cx| page.set_fixture(homework, cx)));
	settle(&mut cx, window);

	press_in_sight(&mut cx, window, ctl("deadline", "hw-assignment"));
	let (row, scroll) = (|n: usize| ctl("menu", &if n == 0 { "assign-none".to_owned() } else { format!("assign-f_{n}") }), reg("scroll:menu:hw-assignment"));
	// Whole in the list and, away from its ends, clear of the fades that cut it.
	let in_sight = |cx: &mut HeadlessAppContext, n: usize, what: &str| {
		let (at, list) = (bounds(cx, window, row(n)), bounds(cx, window, scroll.clone()));
		let fade = px(if (1..30).contains(&n) { pixel::DITHER_BAND - 1. } else { 0. });
		assert!(at.top() >= list.top() + fade && at.bottom() <= list.bottom() - fade, "{what}: row {n} lies at {at:?} in the list at {list:?}");
	};
	assert!(!whole_in(bounds(&mut cx, window, row(1)), bounds(&mut cx, window, scroll.clone())), "the list was not held short, so nothing here scrolls");
	in_sight(&mut cx, 20, "the picked file as the list opens");
	headless::save_picture(&mut cx, window, "long-list-opened-on-its-pick");

	walk(&mut cx, window, "home", 1);
	in_sight(&mut cx, 0, "Home");
	walk(&mut cx, window, "down", 25);
	in_sight(&mut cx, 25, "Down 25 times");
	let list = bounds(&mut cx, window, scroll.clone());
	fades_into_the_glass_around_it(&mut cx, window, list);
	headless::save_picture(&mut cx, window, "long-list-walked-down");
	walk(&mut cx, window, "end", 1);
	in_sight(&mut cx, 30, "End");
	walk(&mut cx, window, "down", 1);
	in_sight(&mut cx, 0, "Down from the last row");
	walk(&mut cx, window, "up", 1);
	in_sight(&mut cx, 30, "Up from the first row");
	// The wheel moves the list off the lit row, and it stays where the wheel left it.
	let list = bounds(&mut cx, window, scroll.clone());
	spin(&mut cx, window, list.center(), 1.);
	in_sight(&mut cx, 0, "the wheel after the keys");
}
