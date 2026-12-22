//! The keys of the app's one list, pressed as a learner would: where each goes, the shortcuts list
//! on `?` at the four widths with every key once, `?` typing in a space's box, Esc closing one thing
//! per press, and the list's way in and out.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, Entity, HeadlessAppContext, px, size};
use gs_base::clock;

use super::progress_views::{FULL, progress_full};
use super::rules::{self, Found};
use super::tab_order;
use super::{HEIGHT, WIDTHS, click_and_settle, open, open_in, settle, sidebar_shown, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::keymap::{ACTIONS, Back};
use crate::kit::keys;
use crate::kit::{ctl, reg};
use crate::pages::{Place, SpacePage};

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
}

fn list() -> ElementId {
	reg("dialog:shortcuts")
}

#[test]
fn each_key_goes_where_todays_key_goes() {
	let progress = |page| Place::Space { id: FULL.into(), page };
	let (mut cx, window, frame) = open(1100., |_| progress_full(clock::now_ms()), progress(SpacePage::Progress));
	press(&mut cx, window, "secondary-g");
	assert_eq!(place(&mut cx, &frame), progress(SpacePage::Graph), "Go to Graph goes to the open space's Graph");
	let shown = sidebar_shown(&mut cx, window);
	press(&mut cx, window, "secondary-b");
	settle(&mut cx, window);
	assert_ne!(sidebar_shown(&mut cx, window), shown, "ToggleSidebar did not turn the sidebar");
	press(&mut cx, window, "secondary-b");
	settle(&mut cx, window);
	assert_eq!(sidebar_shown(&mut cx, window), shown, "ToggleSidebar did not turn the sidebar back");
	press(&mut cx, window, "secondary-,");
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Open Settings");
	press(&mut cx, window, "secondary-shift-f");
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("sheet:search")), "Search chats did not open on a page with no field");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("sheet:search")), "Esc did not close Search chats");
	press(&mut cx, window, "secondary-g");
	assert_eq!(place(&mut cx, &frame), progress(SpacePage::Graph), "Go to Graph from Settings goes to the space open last");
	press(&mut cx, window, "secondary-n");
	assert_eq!(place(&mut cx, &frame), progress(SpacePage::Progress), "Study returns to the open Space composer");
	headless::save_picture(&mut cx, window, "study-key-chip");
	// Pressed at once, while the page left fades out, and again once the composer has the keys: a
	// key with a modifier is the app's in a field too.
	for when in ["while the page changes", "in Space's box"] {
		press(&mut cx, window, "secondary-shift-f");
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg("sheet:search")), "Search chats did not open {when}");
		press(&mut cx, window, "escape");
		settle(&mut cx, window);
	}
	assert!(cx.update(|cx| frame.read(cx).ask_page().read(cx).typed(cx).is_empty()), "the key typed in the box");
	// Rename lesson belongs to an active session, and does nothing on Space landing.
	press(&mut cx, window, "f2");
	assert_eq!(place(&mut cx, &frame), progress(SpacePage::Progress), "Rename session moved away from Space");
	let (mut cx, window, frame) = open(1100., |_| views::new_learner(), Place::NewSpace);
	press(&mut cx, window, "secondary-g");
	assert_eq!(place(&mut cx, &frame), Place::Graph, "with no space, Go to Graph opens the unspaced Graph");
}

#[test]
fn a_question_mark_in_studys_box_types_and_opens_nothing() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| frame.read(cx).ask_page().clone().update(cx, |ask, cx| ask.focus_writing(window, cx))).unwrap();
	cx.update_window(window, |_, window, cx| window.input("?", cx)).unwrap();
	let typed = cx.update(|cx| frame.read(cx).ask_page().read(cx).typed(cx));
	assert_eq!(typed, "?", "the question mark was not typed");
	assert!(!shows(&mut cx, window, list()), "the shortcuts list opened while the box had the keys");
	// Esc leaves the box, and then `?` is the list's key.
	press(&mut cx, window, "escape");
	cx.update_window(window, |_, window, cx| window.input("?", cx)).unwrap();
	assert!(shows(&mut cx, window, list()), "`?` did not open the list once the box was left");
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).typed(cx)), "?", "the second question mark was typed too");
}

/// The list opened by its key over an open menu closes the menu, which is drawn over a dialog and
/// would hide the list's close key. The keys go back to the page once the list is closed.
#[test]
fn the_list_closes_an_open_menu_and_gives_the_keys_back_to_the_page() {
	let (mut cx, window, _frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Settings);
	settle(&mut cx, window);
	let shown = |cx: &mut HeadlessAppContext| [shows(cx, window, list()), shows(cx, window, ctl("menu", "settings"))];
	for closes in ["the close key", "Esc"] {
		click_and_settle(&mut cx, window, ctl("nav", "app"));
		assert_eq!(shown(&mut cx), [false, true], "the menu did not open before {closes}");
		press(&mut cx, window, "?");
		settle(&mut cx, window);
		assert_eq!(shown(&mut cx), [true, false], "`?` did not open the list alone before {closes}");
		if closes == "Esc" {
			press(&mut cx, window, "escape");
			settle(&mut cx, window);
		} else {
			click_and_settle(&mut cx, window, ctl("shortcuts", "close"));
		}
		assert_eq!(shown(&mut cx), [false, false], "{closes} did not close the list");
	}
	press(&mut cx, window, "?");
	settle(&mut cx, window);
	assert_eq!(shown(&mut cx), [true, false], "`?` did nothing after the list was closed");
}

/// While the list is open its page holds still under the keys that go somewhere, and a page the
/// window goes to by itself leaves the keys in the list, so Esc still closes it.
#[test]
fn the_page_behind_the_list_holds_still_and_the_list_keeps_the_keys() {
	let graph = Place::Space { id: FULL.into(), page: SpacePage::Graph };
	let (mut cx, window, frame) = open(1100., |_| progress_full(clock::now_ms()), graph.clone());
	settle(&mut cx, window);
	for key in ["secondary-,", "?"] {
		press(&mut cx, window, key);
		settle(&mut cx, window);
	}
	assert!(shows(&mut cx, window, list()), "`?` did not open the list");
	for key in ["secondary-g", "secondary-n", "secondary-shift-f"] {
		press(&mut cx, window, key);
		settle(&mut cx, window);
		assert_eq!(place(&mut cx, &frame), Place::Settings, "{key} moved the page behind the list");
		assert!(shows(&mut cx, window, list()) && !shows(&mut cx, window, reg("sheet:search")), "{key} closed the list or opened Search over it");
	}
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(Back), cx)).unwrap();
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Back moved the page behind the list");

	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(graph.clone(), cx)));
	settle(&mut cx, window);
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, list()), "Esc did not close the list once the page behind it had changed");
	assert_eq!(place(&mut cx, &frame), graph, "Esc left the page behind the list");
	press(&mut cx, window, "secondary-,");
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Open Settings did nothing once the list was closed");
}

/// The list's card bounds between frames of its hanging reveal: `(top, height)`.
fn card_box(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<(f32, f32)> {
	cx.update_window(window, |_, window, cx| {
		window.render_frame(cx);
		window.try_find(list()).map(|card| {
			let b = card.bounds();
			(f32::from(b.top()), f32::from(b.size.height))
		})
	})
	.unwrap()
}

#[test]
fn the_list_rises_in_and_leaves() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Settings);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_shortcuts(window, cx))).unwrap();
	let (first_top, first_h) = card_box(&mut cx, window).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(100));
	let (mid_top, mid_h) = card_box(&mut cx, window).unwrap();
	settle(&mut cx, window);
	let (rest_top, rest_h) = card_box(&mut cx, window).unwrap();
	assert!((first_top - 48.).abs() < 0.5 && (mid_top - 48.).abs() < 0.5 && (rest_top - 48.).abs() < 0.5, "hanging dialog did not stay pinned under top bar: {first_top}, {mid_top}, {rest_top}");
	assert!(first_h < mid_h && mid_h < rest_h, "hanging dialog did not reveal top-down: {first_h}, {mid_h}, {rest_h}");
	click_and_settle(&mut cx, window, ctl("shortcuts", "close"));
	assert!(card_box(&mut cx, window).is_none(), "the close key did not close the list");
}

/// Tab goes to the next control everywhere, so the list names it only where it does something else.
#[test]
fn the_list_names_tab_only_for_the_calculator() {
	let on_tab: Vec<_> = ACTIONS.iter().filter(|action| action.key == "tab").map(|action| action.id).collect();
	assert_eq!(on_tab, ["calculator-keep"]);
}

#[test]
pub(super) fn the_shortcuts_list_shows_every_key_once_at_the_four_widths() {
	let shown: Vec<_> = ACTIONS.iter().filter(|action| action.here()).collect();
	for (width, _) in WIDTHS {
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press(&mut cx, window, "escape");
		press(&mut cx, window, "?");
		settle(&mut cx, window);
		let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
		let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
		let card = rules::within(found, "reg:dialog:shortcuts");
		let names = rules::names(&card);
		for action in &shown {
			let caps = keys::cap_names(action.id).len();
			assert!(caps > 0, "{} has no key to show", action.id);
			let names_of_caps = (0..caps).map(|at| format!("txt:shortcuts:{}-key-{at}", action.id));
			for name in std::iter::once(format!("txt:shortcuts:{}", action.id)).chain(names_of_caps) {
				assert_eq!(names.iter().filter(|seen| **seen == name).count(), 1, "{name} is not in the list once at {width}");
			}
		}
		let rows = names.iter().filter(|name| name.starts_with("txt:shortcuts:") && !name.contains("-key-")).count();
		// Each row, the title and the two groups' heads.
		assert_eq!(rows, shown.len() + 3, "the list at {width} has a row no action of the list has: {names:?}");
		// The dialog covers the page on purpose, so the rules read the card alone.
		let mut breaches = [rules::inside_the_window(&card, viewport), rules::not_covered(&card), rules::no_text_cut_off(&card), rules::hollow_boxes(&card)].concat();
		breaches.extend(tab_order::check_dialog_reach(&mut cx, window, "reg:dialog:shortcuts"));
		assert!(breaches.is_empty(), "the shortcuts list at {width}:\n{}", breaches.join("\n"));
		headless::save_picture(&mut cx, window, &format!("shortcuts-{width}"));
	}
}
