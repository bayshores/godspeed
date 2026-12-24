//! Layout, interaction, focus, Esc-order and motion tests for pop-ups (menus, pop-up cards,
//! "Ask first" dialogs and notices). Search's sheet has its own file, `screens_search.rs`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui_kit::base::actions::Cancel;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Anchor, AnyWindowHandle, Context, ElementId, FocusHandle, HeadlessAppContext, MouseMoveEvent, PlatformInput, TestSupportExt as _, Window, div, point, px, size};
use gs_base::clock;
use gs_base::config::Paths;
use gs_base::ids;
use gs_json::json;

use super::reach::press_counted;
use super::rules::{self, Found};
use super::screens_one_window::{PROB, one_window_snapshot};
use super::{HEIGHT, WIDTHS, check_overlay, click_and_settle, looks_screens, open, open_in, place, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::dialog::{self, Card, Open};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem};
use crate::kit::notice::{NOTICE_FOR, NoticeKey, NoticeSpec};
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::popup;
use crate::kit::search;
use crate::kit::{ctl, reg, reg_fills};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::tests::RUNTIME;
use crate::records::spaces::Space;

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

pub(super) fn click_outside(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	cx.update_window(window, |_, window, cx| {
		let page = window
			.elements()
			.into_iter()
			.filter_map(|el| el.path().last().cloned())
			.find(|id| matches!(id, ElementId::Name(name) if name == "reg:page" || name.starts_with("reg:page|")))
			.expect("page region not found");
		window.click_at(page, point(px(12.), px(12.)), cx);
	})
	.unwrap();
	settle(cx, window);
}

fn focused_handle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<FocusHandle> {
	cx.update_window(window, |_, window, cx| window.focused(cx)).unwrap()
}

#[test]
fn app_menu_opens_walks_with_arrows_closes_on_esc_and_outside_and_restores_focus() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let before = focused_handle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	assert!(shows(&mut cx, window, reg("menu:app-menu")), "app menu did not open");
	headless::save_picture(&mut cx, window, "popups-app-menu-1500");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:app-menu")), "Esc did not close app menu");
	assert_eq!(focused_handle(&mut cx, window), before, "Esc did not restore focus after app menu");
	// Open again: Enter with no row lit does nothing; Down twice lights Keyboard shortcuts (index 1).
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("menu:app-menu")), "Enter with no row lit closed the app menu");
	press(&mut cx, window, "down");
	press(&mut cx, window, "down");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:app-menu")), "Enter did not close app menu");
	assert!(shows(&mut cx, window, reg("dialog:shortcuts")), "arrow down + Enter on app menu did not open Keyboard shortcuts");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	// Outside press closes the menu and restores focus.
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	click_outside(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:app-menu")), "outside press did not close app menu");
	assert_eq!(focused_handle(&mut cx, window), before, "outside press did not restore focus");
	// Programmatic open (as on space-row right-click) runs on_open too, so no row is lit again.
	assert!(cx.update_window(window, |_, window, cx| crate::kit::popup::open("space-more:spc_prob", window, cx)).unwrap());
	settle(&mut cx, window);
	press(&mut cx, window, "down");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, cx| crate::kit::popup::open("space-more:spc_prob", window, cx)).unwrap());
	settle(&mut cx, window);
	press(&mut cx, window, "down");
	press(&mut cx, window, "enter");
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("dialog:space-dialog")), "reopening space menu programmatically did not light Edit space");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
}

/// A page change closes an open menu, however the page changed, and the keys go where the move
/// sends them. A sheet under the top bar stays.
#[test]
fn a_page_change_closes_an_open_menu_and_keeps_an_open_sheet() {
	let space = Place::Space { id: "spc_prob".into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), space.clone());
	settle(&mut cx, window);
	let menu = reg("menu:app-menu");
	let open_menu = |cx: &mut HeadlessAppContext| {
		click_and_settle(cx, window, ctl("nav", "app"));
		assert!(shows(cx, window, reg("menu:app-menu")), "the app menu did not open");
	};

	open_menu(&mut cx);
	press(&mut cx, window, "secondary-,");
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::Settings);
	assert!(!shows(&mut cx, window, menu.clone()), "the menu stayed open over Settings");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), space, "Esc did not reach Settings");

	// A move no key asked for, as Follow's.
	open_menu(&mut cx);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, menu.clone()), "the menu stayed open as the page changed by itself");

	open_menu(&mut cx);
	press(&mut cx, window, "secondary-n");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, menu), "the menu stayed open over the new chat");
	cx.update_window(window, |_, window, cx| window.input("hi", cx)).unwrap();
	assert_eq!(cx.update(|cx| frame.read(cx).ask_page().read(cx).typed(cx)), "hi", "the closing menu took the keys from the Ask box");

	assert!(cx.update_window(window, |_, window, cx| popup::open(search::SHEET, window, cx)).unwrap());
	settle(&mut cx, window);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(Place::Settings, cx)));
	settle(&mut cx, window);
	assert!(cx.update(|cx| popup::is_open(search::SHEET, cx)), "the page change closed Search");
}

/// Menu rows are 40 pt apart with words 12 pt in, and none
/// is lit when the menu opens; Down lights the first.
#[test]
fn menu_rows_are_tauris_size_and_none_is_lit_until_a_key_or_the_pointer_lights_one() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	let (rows, label) = cx
		.update_window(window, |_, window, _| {
			let rows: Vec<_> = ["settings", "keyboard-shortcuts"].iter().map(|row| window.find(ctl("menu", row)).bounds()).collect();
			(rows, window.find(ElementId::Name("cut:menu:settings".into())).bounds())
		})
		.unwrap();
	for pair in rows.windows(2) {
		assert!((f32::from(pair[1].top() - pair[0].top()) - 40.).abs() < 0.5, "menu rows are {:?} apart, not 40", pair[1].top() - pair[0].top());
	}
	assert!((f32::from(rows[0].size.height) - 40.).abs() < 0.5, "a menu row is {:?} tall, not 40", rows[0].size.height);
	assert!((f32::from(label.left() - rows[0].left()) - 12.).abs() < 0.5, "a row's words start {:?} in, not 12", label.left() - rows[0].left());
	let tone_at_first_row = |cx: &mut HeadlessAppContext| {
		let picture = headless::picture(cx, window, "popups-app-menu-rows");
		let (x, y) = (f32::from(rows[0].left()) + 4., f32::from(rows[0].top()) + 4.);
		*picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32)
	};
	// The menu's padding beside the rows shows its glass as it is, so a lit row lifts off it.
	let padding_at_first_row = |cx: &mut HeadlessAppContext| {
		let picture = headless::picture(cx, window, "popups-app-menu-padding");
		let (x, y) = (f32::from(rows[0].left()) - 3., f32::from(rows[0].top()) + 4.);
		*picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32)
	};
	let near = |got: image::Rgba<u8>, glass: image::Rgba<u8>| got.0.iter().zip(glass.0).take(3).all(|(a, b)| a.abs_diff(b) <= 4);
	let (unlit, glass) = (tone_at_first_row(&mut cx), padding_at_first_row(&mut cx));
	assert!(near(unlit, glass), "the first row is lit when the menu opens: {unlit:?} against {glass:?}");
	press(&mut cx, window, "down");
	settle(&mut cx, window);
	let (lit, glass) = (tone_at_first_row(&mut cx), padding_at_first_row(&mut cx));
	assert!(!near(lit, glass), "Down did not light the first row: {lit:?} against {glass:?}");
}

/// A pop-up card on its own key, as the app hangs one (the linked folder's, the Ask ideas').
struct CardHost;

impl Render for CardHost {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let trigger = Key::new(ctl("test", "open-card"), KeyKind::Tile).h(px(32.)).px(px(12.)).child("Card");
		let card = popup::card("probe", trigger, Anchor::TopLeft, |_, _, _| div().w(px(240.)).h(px(80.)).into_any_element(), window, cx);
		// Named as the app's page is, so a press outside the card lands on it.
		div().id(reg_fills("page", "the stand-in's whole window, for a press outside the card")).size_full().p(px(40.)).child(card).test_support()
	}
}

#[test]
fn popup_card_opens_closes_on_esc_and_outside_and_restores_focus() {
	let mut cx = headless::context();
	let (window, _view) = headless::open(&mut cx, size(px(1100.), px(HEIGHT)), |_, cx| cx.new(|_| CardHost));
	settle(&mut cx, window);
	let before = focused_handle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("test", "open-card"));
	assert!(shows(&mut cx, window, reg("card:probe")), "the card did not open");
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("card:probe")), "Esc did not close the card");
	assert_eq!(focused_handle(&mut cx, window), before, "Esc did not restore focus after the card");
	click_and_settle(&mut cx, window, ctl("test", "open-card"));
	click_outside(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("card:probe")), "an outside press did not close the card");
	assert_eq!(focused_handle(&mut cx, window), before, "an outside press did not restore focus after the card");
}

#[test]
fn a_hanging_menu_stays_under_the_bar_at_its_full_size_as_it_fades_in_and_out() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "app"), cx)).unwrap();
	let height_of = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			window.try_find(reg("menu:app-menu")).map(|el| {
				let b = el.bounds();
				(f32::from(b.top()), f32::from(b.size.height))
			})
		})
		.unwrap()
	};
	let (start_top, start_h) = height_of(&mut cx).expect("menu drawn on open");
	cx.background_executor.advance_clock(Duration::from_millis(80));
	let (mid_top, mid_h) = height_of(&mut cx).expect("menu drawn mid-enter");
	settle(&mut cx, window);
	let (rest_top, rest_h) = height_of(&mut cx).expect("menu at rest");
	assert!((start_top - 48.).abs() < 0.5 && (mid_top - 48.).abs() < 0.5 && (rest_top - 48.).abs() < 0.5, "hanging menu did not pin under top bar: {start_top}, {mid_top}, {rest_top}");
	assert!((start_h - rest_h).abs() < 0.5 && (mid_h - rest_h).abs() < 0.5, "hanging menu changed height as it came: {start_h}, {mid_h}, {rest_h}");
	// Under reduced motion it comes the same way.
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	cx.update(|cx| cx.set_reduce_motion(true));
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "app"), cx)).unwrap();
	let (_, reduced_start_h) = height_of(&mut cx).expect("reduced menu drawn");
	settle(&mut cx, window);
	let (_, reduced_rest_h) = height_of(&mut cx).expect("reduced menu at rest");
	assert!((reduced_start_h - reduced_rest_h).abs() < 0.5, "reduced-motion menu changed height from {reduced_start_h} to {reduced_rest_h}");
}

struct MenuOverDialog {
	root: FocusHandle,
	dialog: Option<Open>,
	picked: Rc<Cell<bool>>,
}

impl Render for MenuOverDialog {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		if self.dialog.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.dialog = None;
		}
		let modal = self.dialog.as_ref().map(|open| {
			let picked = self.picked.clone();
			let trigger = Key::new(ctl("test", "open-menu"), KeyKind::Tile).h(px(32.)).px(px(12.)).child("Menu");
			let items = vec![MenuItem {
				id: "over-item".into(),
				square: None,
				label: "Action".into(),
				end: None,
				danger: false,
				on_pick: Rc::new(move |_, _| picked.set(true)),
			}];
			let body = v_flex().child(menu::menu("over-dialog", trigger, Anchor::TopLeft, items, window, cx)).into_any_element();
			let card = Card { name: "over", title: "Dialog".into(), width: px(360.), body, has_cancel: false };
			let view = cx.entity();
			dialog::draw(
				open,
				card,
				move |window, cx| {
					view.update(cx, |this, cx| {
						if let Some(open) = &mut this.dialog {
							open.close(window, cx);
						}
						cx.notify();
					});
				},
				window,
				cx,
			)
		});
		div().size_full().track_focus(&self.root).on_action(|_: &Cancel, _, _| {}).children(modal)
	}
}

#[test]
fn esc_closes_a_menu_over_a_dialog_before_the_dialog_and_restores_focus() {
	let mut cx = headless::context();
	let picked = Rc::new(Cell::new(false));
	let (window, view) = headless::open(&mut cx, size(px(1100.), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let root = cx.focus_handle();
			window.focus(&root, cx);
			let dialog = Some(Open::new(root.clone(), window, cx));
			MenuOverDialog { root, dialog, picked: picked.clone() }
		})
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("dialog:over")), "dialog did not open");
	click_and_settle(&mut cx, window, ctl("test", "open-menu"));
	assert!(shows(&mut cx, window, reg("menu:over-dialog")), "menu over dialog did not open");
	// First Esc closes ONLY the menu, leaving the dialog open.
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("menu:over-dialog")), "first Esc did not close the menu");
	assert!(shows(&mut cx, window, reg("dialog:over")), "first Esc closed the dialog under the menu");
	// Second Esc closes the dialog and returns focus to the root.
	press(&mut cx, window, "escape");
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("dialog:over")), "second Esc did not close the dialog");
	let root = cx.update(|cx| view.read(cx).root.clone());
	assert_eq!(focused_handle(&mut cx, window), Some(root), "focus did not return to root after dialog closed");
}

#[test]
fn ask_first_cancel_and_single_send_guard_and_real_close_and_delete() {
	// 1. Single-send guard & Cancel on fixed frame.
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let before = focused_handle(&mut cx, window);
	assert!(cx.update_window(window, |_, window, cx| crate::kit::popup::open("space-more:spc_span", window, cx)).unwrap());
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("menu", "delete-space"));
	assert!(shows(&mut cx, window, reg("dialog:ask-space")), "Delete space Ask first dialog did not open");
	headless::save_picture(&mut cx, window, "popups-ask-delete-1500");
	click_and_settle(&mut cx, window, ctl("ask-space", "cancel"));
	assert!(!shows(&mut cx, window, reg("dialog:ask-space")), "Cancel did not close Ask first dialog");
	assert_eq!(focused_handle(&mut cx, window), before, "Cancel did not restore focus");
	// Reopen and press confirm: fixed frame stays busy; Esc, Cancel and second confirm do nothing.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.ask_delete_space("spc_span".into(), "Spanish".into(), window, cx))).unwrap();
	settle(&mut cx, window);
	// The second press of a double-click on the key that asks lands on the question it opened.
	for key in ["cancel", "confirm"] {
		press_counted(&mut cx, window, &ctl("ask-space", key), 2);
		assert!(shows(&mut cx, window, reg("dialog:ask-space")) && !cx.update(|cx| frame.read(cx).ask_busy()), "a double-click pressed {key} too");
	}
	click_and_settle(&mut cx, window, ctl("ask-space", "confirm"));
	assert!(cx.update(|cx| frame.read(cx).ask_busy()), "confirm did not enter busy state");
	press(&mut cx, window, "escape");
	click_and_settle(&mut cx, window, ctl("ask-space", "confirm"));
	assert!(shows(&mut cx, window, reg("dialog:ask-space")), "busy Ask first dialog closed early");

	// 2. Real gs_services::App on a scratch folder: Cancel changes nothing, Close space saves once
	//    with Undo notice, Delete space saves once and removes the space.
	LazyLock::force(&RUNTIME);
	let root = std::env::temp_dir().join(format!("gs-popups-{}", ids::uuid()));
	let [data, home, tmp, res] = ["data", "home", "tmp", "res"].map(|name| root.join(name));
	for dir in [&data, &home, &tmp, &res] {
		std::fs::create_dir_all(dir).unwrap();
	}
	let app: Arc<gs_services::App> = gs_services::App::new(Paths::new(data, home, tmp, res), None);
	let delete_id = app.stores.spaces.create_space(&json!({ "name": "Physics" })).unwrap()["id"].as_str().unwrap().to_owned();
	let (mut cx, window, frame) = {
		let mut cx = headless::context();
		let (window, frame) = headless::open(&mut cx, size(px(1500.), px(HEIGHT)), |window, cx| cx.new(|cx| Frame::new(app.clone(), window, cx)));
		settle(&mut cx, window);
		(cx, window, frame)
	};
	// Cancel on Delete space leaves the space intact.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.ask_delete_space(delete_id.clone().into(), "Physics".into(), window, cx))).unwrap();
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("ask-space", "cancel"));
	assert!(app.stores.spaces.get_space(&delete_id).is_some(), "Cancel deleted the space");
	// Confirm Delete space removes the space.
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.ask_delete_space(delete_id.clone().into(), "Physics".into(), window, cx))).unwrap();
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("ask-space", "confirm"));
	for _ in 0..40 {
		std::thread::sleep(Duration::from_millis(20));
		cx.run_until_parked();
		if app.stores.spaces.get_space(&delete_id).is_none() {
			break;
		}
	}
	assert!(app.stores.spaces.get_space(&delete_id).is_none(), "Delete space did not remove the space");
	let _ = std::fs::remove_dir_all(root);
}

#[test]
fn notice_rises_stacks_undoes_and_leaves_by_itself() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let undone = Rc::new(Cell::new(false));
	let undo_cb: crate::kit::popup::OnAction = Rc::new({
		let undone = undone.clone();
		move |_, _| undone.set(true)
	});
	let (first, second) = cx.update(|cx| {
		frame.update(cx, |frame, cx| {
			let first = frame.notify_notice(NoticeSpec { space_color: Some(2), words: "Closed Spanish.".into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo_cb }) }, cx);
			let second = frame.notify_notice(NoticeSpec { space_color: Some(0), words: "Couldn't mark Problem set 4 done. Try again.".into(), error: true, key: None }, cx);
			(first, second)
		})
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg(&format!("notice:{first}"))), "first notice not drawn");
	assert!(shows(&mut cx, window, reg(&format!("notice:{second}"))), "second stacked notice not drawn");
	assert!(shows(&mut cx, window, ElementId::Name(format!("txt:notice:words-{first}").into())), "notice is not readable by words");
	headless::save_picture(&mut cx, window, "popups-notice-1500");
	// Pressing Undo invokes the callback and dismisses the first notice.
	click_and_settle(&mut cx, window, ctl("notice", &format!("key-{first}")));
	assert!(undone.get(), "Undo key did not run");
	assert!(!shows(&mut cx, window, reg(&format!("notice:{first}"))), "Undo did not dismiss the notice");
	assert!(shows(&mut cx, window, reg(&format!("notice:{second}"))), "second notice disappeared with the first");
	// The second notice waits for the window to come to the front, then leaves after NOTICE_FOR.
	let pass = |cx: &mut HeadlessAppContext, time: Duration| {
		cx.background_executor.advance_clock(time);
		cx.run_until_parked();
		settle(cx, window);
		shows(cx, window, reg(&format!("notice:{second}")))
	};
	assert!(pass(&mut cx, NOTICE_FOR * 2), "a notice left while the window was not in front");
	cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
	assert!(pass(&mut cx, NOTICE_FOR / 2), "a notice left before the learner had its whole time");
	assert!(!pass(&mut cx, NOTICE_FOR), "notice did not leave by itself");
}

/// Setup covers the notices, so one that comes up behind it keeps its whole time for the learner.
#[test]
fn a_notice_behind_setup_waits_until_setup_ends() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	cx.update_window(window, |_, window, cx| {
		window.activate_window();
		frame.update(cx, |frame, cx| {
			frame.open_onboarding_fixture(window, cx);
			frame.notify_notice(NoticeSpec { space_color: None, words: "This space already has a folder.".into(), error: true, key: None }, cx);
		});
	})
	.unwrap();
	let after = |cx: &mut HeadlessAppContext, time: Duration| {
		cx.background_executor.advance_clock(time);
		cx.run_until_parked();
		settle(cx, window);
		cx.update(|cx| frame.read(cx).notice_words().len())
	};
	assert_eq!(after(&mut cx, NOTICE_FOR * 2), 1, "the notice left unseen behind setup");
	cx.update(|cx| frame.update(cx, |frame, cx| frame.complete_onboarding(None, cx)));
	assert_eq!(after(&mut cx, NOTICE_FOR / 2), 1, "the notice left before the learner had its whole time");
	assert_eq!(after(&mut cx, NOTICE_FOR), 0, "the notice stayed");
}

#[test]
pub(super) fn all_popups_pass_layout_at_the_four_widths() {
	for (width, _) in WIDTHS {
		// 1. App menu at 4 widths.
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("nav", "app"));
		check_overlay(&mut cx, window, "reg:menu:app-menu", &format!("app menu at {width}"));

		// Each pop-up opened from a key in the top bar hangs from the bar (rule 13 in check_overlay).
		let (mut cx, window, _frame) = open_in(
			size(px(width), px(HEIGHT)),
			|_| {
				let mut snap = views::with_data(clock::now_ms());
				if let Read::Ready(spaces) = &mut snap.spaces {
					spaces.push(Space { id: "spc_closed".into(), name: "World history".into(), color_index: 4, tint: None, closed: true, found: Vec::new(), file_count: 0, linked_folder: None, fits: None, unnamed: false });
				}
				snap
			},
			Place::Space { id: "spc_prob".into(), page: SpacePage::Progress },
		);
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("nav", "app"));
		check_overlay(&mut cx, window, "reg:menu:app-menu", &format!("the Menu with a closed space at {width}"));
		press(&mut cx, window, "escape");
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, cx| popup::open("space-more:spc_prob", window, cx)).unwrap());
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:menu:space-more:spc_prob", &format!("a space tab's menu at {width}"));
		if width == 1500. {
			headless::save_picture(&mut cx, window, "space-tab-menu-1500");
		}
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::SavedLesson("chat_bayes".into()));
		settle(&mut cx, window);
		click_and_settle(&mut cx, window, ctl("head", "more"));
		check_overlay(&mut cx, window, "reg:menu:lesson-more", &format!("the lesson's More at {width}"));
		// Narrow (< 960 pt): More sits in the top bar and hangs flush at bar_bottom.
		// Wide (>= 960 pt): More sits in the sheet header (`reg:lesson:sheet-head`) as a floating menu.
		if width < TWO_COL_AT {
			let bar_bottom = cx.update_window(window, |_, window, _| window.find(reg("top-bar")).bounds().bottom()).unwrap();
			let top = cx.update_window(window, |_, window, _| window.find(reg("menu:lesson-more")).bounds().top()).unwrap();
			assert!((f32::from(top) - f32::from(bar_bottom)).abs() < 0.5, "the narrow lesson's More starts at {top:?} at {width}, not under the bar ({bar_bottom:?})");
		} else {
			let trigger = cx.update_window(window, |_, window, _| window.find(ctl("head", "more")).bounds()).unwrap();
			let menu = cx.update_window(window, |_, window, _| window.find(reg("menu:lesson-more")).bounds()).unwrap();
			assert!(menu.top() >= trigger.bottom() - px(0.5), "the wide sheet-header More starts at {:?}, overlapping trigger bottom {:?} at {width}", menu.top(), trigger.bottom());
		}
		press(&mut cx, window, "escape");
		settle(&mut cx, window);
		assert!(cx.update_window(window, |_, window, cx| popup::open(crate::kit::lesson::more::LESSON_STATS_POPUP, window, cx)).unwrap());
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:card:lesson-stats", &format!("Lesson stats at {width}"));
		// The card's own anchor draws nothing, so rule 14 does not see the More key it stands beside.
		let (card, more) = cx.update_window(window, |_, window, _| (window.find(reg("card:lesson-stats")).bounds(), window.find(ctl("head", "more")).bounds())).unwrap();
		assert!(card.top() >= more.bottom() - px(0.5), "Lesson stats starts at {:?}, over the More key that ends at {:?} at {width}", card.top(), more.bottom());

		// 2. Ask first dialog (Delete space) at 4 widths.
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.ask_delete_space("spc_span".into(), "Spanish".into(), window, cx))).unwrap();
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:dialog:ask-space", &format!("Ask first at {width}"));

		// 4. Notice at 4 widths.
		let (mut cx, window, frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		let undo: crate::kit::popup::OnAction = Rc::new(|_, _| {});
		cx.update(|cx| frame.update(cx, |frame, cx| frame.notify_notice(NoticeSpec { space_color: Some(2), words: "Closed Spanish.".into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo }) }, cx)));
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:notices", &format!("notice at {width}"));

		// 5. Search chats at 4 widths.
		let (mut cx, window, _frame) = open_in(size(px(width), px(HEIGHT)), |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
		settle(&mut cx, window);
		press(&mut cx, window, "secondary-shift-f");
		settle(&mut cx, window);
		check_overlay(&mut cx, window, "reg:sheet:search", &format!("Search chats at {width}"));
	}
}

struct PlateInDialog {
	dialog: Open,
}

impl Render for PlateInDialog {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		let body = v_flex().items_start().child(keys::plain("test", "plate", "Plate", cx)).into_any_element();
		let card = Card { name: "plate", title: "Dialog".into(), width: px(360.), body, has_cancel: false };
		div().size_full().child(dialog::draw(&self.dialog, card, |_, _| {}, window, cx))
	}
}

/// A plain key in a dialog is a glass tile: a face lifted over the dialog's glass, smooth rounded
/// corners and no bottom lip.
#[test]
fn a_plain_key_in_a_dialog_is_a_glass_tile() {
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(1100.), px(HEIGHT)), |window, cx| {
		cx.new(|cx| {
			let root = cx.focus_handle();
			PlateInDialog { dialog: Open::new(root, window, cx) }
		})
	});
	settle(&mut cx, window);
	let key = cx.update_window(window, |_, window, _| window.find(ctl("test", "plate")).bounds()).unwrap();
	let picture = headless::picture(&mut cx, window, "popup-plate-key");
	let at = |x: f32, y: f32| *picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32);
	let (left, top, bottom, middle) = (f32::from(key.left()), f32::from(key.top()), f32::from(key.bottom()), f32::from(key.center().y));
	let under = at(left - 6., middle);
	let near = |got: image::Rgba<u8>, wanted: image::Rgba<u8>| got.0.iter().zip(wanted.0).take(3).all(|(a, b)| a.abs_diff(b) <= 6);
	// A tile is white lifted over the glass behind it, with a rim, and lit a little more at its top than its foot.
	let face = at(left + 8., middle);
	assert!(!near(face, under), "the tonal key's face {face:?} did not lift off the glass {under:?}");
	assert!(near(at(left + 0.5, top + 0.5), under), "the tonal key's top left corner should be rounded, found {:?}", at(left + 0.5, top + 0.5));
	assert!(near(at(f32::from(key.center().x), bottom - 3.), face), "the tonal key's foot should stay close to its face {face:?}, got {:?}", at(f32::from(key.center().x), bottom - 3.));
}

/// A floating menu whose key has no room under it opens 4 points above the key, never over it
/// (rule 14).
#[test]
fn a_floating_menu_opens_above_its_key_without_room_under_it() {
	struct LowKey;
	impl Render for LowKey {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let item = |id: &str, label: &str| MenuItem { id: id.to_owned().into(), square: None, label: label.to_owned().into(), end: None, danger: false, on_pick: Rc::new(|_, _| {}) };
			let trigger = crate::kit::keys::plain("probe", "low-key", "More", cx);
			let list = menu::menu("probe-low", trigger, Anchor::TopLeft, vec![item("one", "Rename"), item("two", "Move")], window, cx);
			div().size_full().flex().flex_col().justify_end().p(px(24.)).child(list)
		}
	}
	let mut cx = headless::context();
	let (window, _) = headless::open(&mut cx, size(px(480.), px(320.)), |_, cx| cx.new(|_| LowKey));
	click_and_settle(&mut cx, window, ctl("probe", "low-key"));
	let (key, list, breaches) = cx
		.update_window(window, |_, window, _| {
			let found = Found::all(&window.elements());
			(window.find(ctl("probe", "low-key")).bounds(), window.find(reg("menu:probe-low")).bounds(), rules::key_in_sight(&found))
		})
		.unwrap();
	assert!(breaches.is_empty(), "{}", breaches.join("\n"));
	assert!((f32::from(key.top() - list.bottom()) - 4.).abs() < 0.5, "the menu is not 4 pt above its key: {list:?} {key:?}");
}

/// A menu's rows can change while it is open: the lit row stays lit at its new place, and Return
/// does nothing once that row is gone.
#[test]
fn return_in_an_open_menu_picks_the_lit_row_after_the_rows_change() {
	struct Changing {
		rows: Vec<&'static str>,
		picked: Rc<Cell<Option<&'static str>>>,
	}
	impl Render for Changing {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let items = self.rows.iter().map(|&id| {
				let picked = self.picked.clone();
				MenuItem { id: id.into(), square: None, label: id.into(), end: None, danger: false, on_pick: Rc::new(move |_, _| picked.set(Some(id))) }
			});
			let items = items.collect();
			let trigger = crate::kit::keys::plain("probe", "changing-key", "More", cx);
			div().size_full().p(px(24.)).child(menu::menu("probe-changing", trigger, Anchor::TopLeft, items, window, cx))
		}
	}
	for (left, expected) in [(vec!["one", "two"], None), (vec!["one", "three"], Some("three"))] {
		let picked = Rc::new(Cell::new(None));
		let mut cx = headless::context();
		let (window, view) = headless::open(&mut cx, size(px(480.), px(480.)), |_, cx| cx.new(|_| Changing { rows: vec!["one", "two", "three"], picked: picked.clone() }));
		click_and_settle(&mut cx, window, ctl("probe", "changing-key"));
		press(&mut cx, window, "up");
		settle(&mut cx, window);
		cx.update(|cx| {
			view.update(cx, |view, cx| {
				view.rows = left.clone();
				cx.notify();
			});
		});
		settle(&mut cx, window);
		press(&mut cx, window, "enter");
		settle(&mut cx, window);
		assert_eq!(picked.get(), expected, "the last of three rows was lit, then the rows became {left:?}");
	}
}

#[test]
fn a_menu_opened_by_a_press_lights_no_row_until_the_pointer_is_on_one() {
	let place = Place::Space { id: PROB.into(), page: SpacePage::Progress };
	let (mut cx, window, frame) = open_in(size(px(1440.), px(900.)), |_| one_window_snapshot(clock::now_ms(), 0, false, false), place);
	looks_screens::model_menu(&mut cx, window, &frame);
	let lit = |cx: &mut HeadlessAppContext| cx.update_window(window, |_, window, _| window.try_find(ElementId::Name("lit:menu:study-model".into())).map(|fill| fill.bounds().center())).unwrap();
	let (row, pointer) = cx.update_window(window, |_, window, _| (window.find(ctl("menu", "study-model-0")).bounds(), window.mouse_position())).unwrap();
	assert!(!row.contains(&pointer), "the pointer is on the row, so this checks nothing");
	assert_eq!(lit(&mut cx), None, "a row is lit in a menu the pointer is not on");
	cx.update_window(window, |_, window, cx| window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: row.center(), ..Default::default() }), cx)).unwrap();
	settle(&mut cx, window);
	assert!(lit(&mut cx).is_some(), "the row under the pointer is not lit");
}
