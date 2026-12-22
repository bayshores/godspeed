//! Dialogs and a corner card that hold more rows than the smallest window has room for: each stays
//! inside the window with its keys in reach, and its rows scroll.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;
use gs_base::time::DAY_MS;
use gs_core::spaces::today_note::local_day;
use gs_json::json;

use super::lesson_fixture::CHAT_ID;
use super::reach::{click_in_sight, open_the_corner_card, press_in_sight};
use super::screens_corner_cards::floating_overdue_snapshot;
use super::screens_lesson_panels::seed_panels;
use super::screens_short_pop_ups::lowest_bar;
use super::{check_dialog_rules, click_and_settle, open_in, resize, settle, tab_to, ticked, views};
use crate::frame::window::MIN_SIZE;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::deadlines::Deadline;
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
