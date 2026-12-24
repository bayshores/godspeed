//! Headless Mac tests for native OS menus and menu-driven actions (`os::menus`):
//! verifies menu bar routing (`Study`, `GoProgress`,
//! `GoToGraph`, `CheckForUpdates`, `SearchChats`, `ShowShortcuts`, `AboutApp`), zoom ladder
//! shortcuts (`⌘=`, `⌘-`, `⌘0`) including magnifier reset, No-space Go routing, About dialog
//! layout rules and `Esc` dismissal, and the main window that a menu, the menu bar item and the
//! services bring forward or open.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Action, AnyWindowHandle, App, AppContext as _, Bounds, ElementId, Empty, Entity, HeadlessAppContext, WindowBounds, WindowOptions, point, px, size};
use gs_base::clock;
use gs_shell_rpc::ToShell;

use super::progress_views::{FULL, progress_full};
use super::rules::{self, Found};
use super::screens_deadlines::prepare_deadline_detail;
use super::{HEIGHT, click_and_settle, frames_asked_at_rest, open, place, settle, views};
use crate::frame::{Frame, window as frame_window};
use crate::headless;
use crate::kit::keymap::{GoToGraph, OpenSettings, SearchChats, ShowShortcuts, Study};
use crate::kit::{ctl, reg};
use crate::magnifier::Camera;
use crate::os::mac::countdown::CountdownAction;
use crate::os::menus::{AboutApp, BringAllToFront, CheckForUpdates, EnsureWindow, GoProgress, ZoomIn, ZoomOut, ZoomReset, register_reopen_handlers};
use crate::os::shell_bridge;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Snapshot;

fn dispatch(cx: &mut HeadlessAppContext, window: AnyWindowHandle, action: impl Action) {
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(action), cx)).unwrap();
	settle(cx, window);
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	settle(cx, window);
}

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn check_dialog_region(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str, label: &str) {
	let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
	let part = rules::within(found, region);
	assert!(!part.is_empty(), "{label}: region {region} not drawn");
	let breaches = [
		rules::inside_the_window(&part, viewport),
		rules::not_covered(&part),
		rules::no_text_cut_off(&part),
		rules::hollow_boxes(&part),
	]
	.concat();
	assert!(breaches.is_empty(), "{label}:\n{}", breaches.join("\n"));
}

fn hidden_window() -> WindowOptions {
	WindowOptions {
		window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1100.), px(HEIGHT))))),
		focus: false,
		show: false,
		..Default::default()
	}
}

type Opened = Rc<RefCell<Vec<(AnyWindowHandle, Entity<Frame>)>>>;

/// The app's way to its main window, over a feed of `data`, and every main window it had to open.
fn main_window_of(data: fn() -> Snapshot) -> (EnsureWindow, Opened) {
	let opened = Opened::default();
	let slot = opened.clone();
	let ensure: EnsureWindow = Rc::new(move |cx| {
		frame_window::bring_or_open(cx, |cx| {
			let pair = gpui_kit::open_window(hidden_window(), cx, |window, cx| cx.new(|cx| Frame::fixed(data(), window, cx))).unwrap();
			slot.borrow_mut().push(pair.clone());
			Some(pair)
		})
	});
	(ensure, opened)
}

/// The main window opened last, of `count` so far.
fn newest(opened: &Opened, count: usize) -> (AnyWindowHandle, Entity<Frame>) {
	let opened = opened.borrow();
	assert_eq!(opened.len(), count, "main windows opened so far");
	opened.last().unwrap().clone()
}

/// Runs `f` as the Mac runs a menu item: what it puts off is done before this returns, which
/// `HeadlessAppContext::update` leaves undone.
fn as_the_mac<R>(cx: &mut HeadlessAppContext, f: impl FnOnce(&mut App) -> R) -> R {
	cx.update(|cx| cx.to_async()).update(f)
}

#[test]
pub(super) fn os_menu_actions_route_places_zoom_and_about_dialog_cleanly() {
	let space = |page| Place::Space { id: FULL.into(), page };
	let (mut cx, window, frame) = open(1100., |_| progress_full(clock::now_ms()), space(SpacePage::Progress));
	settle(&mut cx, window);

	// 1. Go menu & Settings/Updates actions route to the active space's pages and Settings.
	dispatch(&mut cx, window, GoToGraph);
	assert_eq!(place(&mut cx, &frame), space(SpacePage::Graph));
	dispatch(&mut cx, window, GoProgress);
	assert_eq!(place(&mut cx, &frame), space(SpacePage::Progress));
	dispatch(&mut cx, window, Study);
	assert_eq!(place(&mut cx, &frame), space(SpacePage::Progress), "Study focuses the composer in the active Space");
	dispatch(&mut cx, window, CheckForUpdates);
	assert_eq!(place(&mut cx, &frame), Place::Settings);

	// 2. Dialog menu actions (Search Chats, Keyboard Shortcuts, About godspeed) open & dismiss on Esc.
	dispatch(&mut cx, window, SearchChats);
	assert!(shows(&mut cx, window, reg("sheet:search")), "File -> Search Chats did not open");
	press(&mut cx, window, "escape");
	assert!(!shows(&mut cx, window, reg("sheet:search")), "Esc did not close Search Chats");

	dispatch(&mut cx, window, ShowShortcuts);
	assert!(shows(&mut cx, window, reg("dialog:shortcuts")), "Help -> Keyboard Shortcuts did not open");
	press(&mut cx, window, "escape");
	assert!(!shows(&mut cx, window, reg("dialog:shortcuts")), "Esc did not close Keyboard Shortcuts");

	dispatch(&mut cx, window, AboutApp);
	assert!(shows(&mut cx, window, reg("dialog:about")), "godspeed -> About godspeed did not open");
	check_dialog_region(&mut cx, window, "reg:dialog:about", "about dialog");
	press(&mut cx, window, "escape");
	cx.background_executor.advance_clock(Duration::from_secs(1));
	cx.run_until_parked();
	settle(&mut cx, window);
	assert!(!shows(&mut cx, window, reg("dialog:about")), "Esc did not close About godspeed");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "About dialog leave left motion at rest");

	// 3. View zoom actions & shortcuts step along TEXT_SIZES and reset any active magnifier.
	let size_of = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).view_state().text_size);
	assert!((size_of(&mut cx) - 1.0).abs() < 1e-4);
	dispatch(&mut cx, window, ZoomIn);
	assert!((size_of(&mut cx) - 1.1).abs() < 1e-4);
	press(&mut cx, window, "secondary-=");
	assert!((size_of(&mut cx) - 1.25).abs() < 1e-4);
	dispatch(&mut cx, window, ZoomOut);
	assert!((size_of(&mut cx) - 1.1).abs() < 1e-4);
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_magnifier(Camera { x: -40., y: -20., zoom: 1.5 }, cx)));
	dispatch(&mut cx, window, ZoomReset);
	assert!((size_of(&mut cx) - 1.0).abs() < 1e-4);
	assert!((cx.update(|cx| frame.read(cx).magnifier().zoom) - 1.0).abs() < 1e-4, "Actual Size did not reset page magnifier");

	// 4. With no open spaces, Go menu routes Graph to Place::Graph and Progress to the "+" page.
	let (mut cx, window, frame) = open(1100., |_| views::new_learner(), Place::NewSpace);
	settle(&mut cx, window);
	dispatch(&mut cx, window, GoProgress);
	assert_eq!(place(&mut cx, &frame), Place::NewSpace);
	dispatch(&mut cx, window, GoToGraph);
	assert_eq!(place(&mut cx, &frame), Place::Graph);

	// 5. Reopening from zero windows executes menu actions directly on frame 0 (no lost action).
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(views::new_learner);
	as_the_mac(&mut cx, |cx| {
		register_reopen_handlers(&ensure, cx);
		cx.dispatch_action(&OpenSettings);
	});
	let (reopened_window, reopened_frame) = newest(&opened, 1);
	assert_eq!(place(&mut cx, &reopened_frame), Place::Settings, "OpenSettings must land on frame 0 without waiting for focus/draw");

	// Close the window and test a dialog action (AboutApp) from zero windows too.
	cx.update_window(reopened_window, |_, window, _| window.remove_window()).unwrap();
	as_the_mac(&mut cx, |cx| cx.dispatch_action(&AboutApp));
	let (about_window, _) = newest(&opened, 2);
	settle(&mut cx, about_window);
	assert!(shows(&mut cx, about_window, reg("dialog:about")), "AboutApp from zero windows must open About godspeed on frame 0");

	// Search's sheet hangs from its key, which the window's first draw (inside `open_window`) puts in place.
	cx.update_window(about_window, |_, window, _| window.remove_window()).unwrap();
	as_the_mac(&mut cx, |cx| cx.dispatch_action(&SearchChats));
	let (search_window, _) = newest(&opened, 3);
	settle(&mut cx, search_window);
	assert!(shows(&mut cx, search_window, reg("sheet:search")), "SearchChats from zero windows must open Search on frame 0");
}

/// A demo being tested has a hidden window of its own, and a main window in the Dock has no focus.
#[test]
fn a_menu_item_runs_in_the_main_window_whatever_else_is_open() {
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(views::new_learner);
	as_the_mac(&mut cx, |cx| {
		cx.open_window(hidden_window(), |_, cx| cx.new(|_| Empty)).unwrap();
		register_reopen_handlers(&ensure, cx);
		cx.dispatch_action(&OpenSettings);
	});
	let (window, frame) = newest(&opened, 1);
	assert_eq!(place(&mut cx, &frame), Place::Settings, "a demo's hidden window was taken for the main one");

	as_the_mac(&mut cx, |cx| {
		assert!(cx.active_window().is_none(), "the main window has no focus, as in the Dock");
		cx.dispatch_action(&GoToGraph);
	});
	assert_eq!(place(&mut cx, &frame), Place::Graph, "the item ran in the open window without the focus");
	assert_eq!(cx.update(|cx| cx.active_window()), Some(window), "the window came forward");

	// No part of the main window takes this one, so it reaches the app while the window is updated.
	dispatch(&mut cx, window, BringAllToFront);
	newest(&opened, 1);
	assert_eq!(cx.update(|cx| cx.windows().len()), 2);
}

/// A menu item that acts on the page does nothing while a dialog of the main window is open.
#[test]
fn a_menu_item_leaves_the_page_behind_an_open_dialog_alone() {
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(|| progress_full(clock::now_ms()));
	as_the_mac(&mut cx, |cx| {
		register_reopen_handlers(&ensure, cx);
		cx.dispatch_action(&OpenSettings);
	});
	let (window, frame) = newest(&opened, 1);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_shortcuts(window, cx))).unwrap();
	settle(&mut cx, window);
	as_the_mac(&mut cx, |cx| {
		assert!(cx.active_window().is_none(), "the main window has no focus, as in the Dock");
		cx.dispatch_action(&GoToGraph);
	});
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Go to Graph moved the page behind the open dialog");
	assert!(shows(&mut cx, window, reg("dialog:shortcuts")), "Go to Graph closed the open dialog");
}

/// The list and About open on top of a dialog that is open, one of the two at a time, and Esc
/// closes them before it. A dialog that opens after them lies on top of them.
#[test]
fn the_shortcuts_list_and_about_open_on_top_of_an_open_dialog() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Settings);
	settle(&mut cx, window);
	let show_sync = |cx: &mut HeadlessAppContext| {
		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))).unwrap();
		settle(cx, window);
	};
	// The dialogs drawn: Sync files, the list, About.
	let drawn = |cx: &mut HeadlessAppContext| ["dialog:sync-files", "dialog:shortcuts", "dialog:about"].map(|name| shows(cx, window, reg(name)));
	show_sync(&mut cx);
	dispatch(&mut cx, window, AboutApp);
	assert_eq!(drawn(&mut cx), [true, false, true], "About did not open over Sync files");
	dispatch(&mut cx, window, ShowShortcuts);
	assert_eq!(drawn(&mut cx), [true, true, false], "the list did not open in place of About");
	// A press lands on what is drawn on top.
	click_and_settle(&mut cx, window, ctl("shortcuts", "close"));
	assert_eq!(drawn(&mut cx), [true, false, false], "Sync files lies over the list's close key");
	dispatch(&mut cx, window, ShowShortcuts);
	press(&mut cx, window, "escape");
	assert_eq!(drawn(&mut cx), [true, false, false], "Esc did not close the list alone");
	press(&mut cx, window, "escape");
	assert_eq!(drawn(&mut cx), [false, false, false], "Sync files did not get the keys back");

	dispatch(&mut cx, window, ShowShortcuts);
	show_sync(&mut cx);
	click_and_settle(&mut cx, window, ctl("sync-files", "close"));
	assert_eq!(drawn(&mut cx), [false, true, false], "the list lies over the dialog opened after it");
	press(&mut cx, window, "escape");

	// Closed by itself under the list, as after its save, Sync files leaves the list the keys.
	show_sync(&mut cx);
	dispatch(&mut cx, window, ShowShortcuts);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.close_sync_dialog(window, cx))).unwrap();
	settle(&mut cx, window);
	assert_eq!(drawn(&mut cx), [false, true, false]);
	press(&mut cx, window, "escape");
	assert_eq!(drawn(&mut cx), [false, false, false], "Esc did not close the list");
	assert_eq!(place(&mut cx, &frame), Place::Settings, "Esc went to the page behind the list");
	press(&mut cx, window, "escape");
	assert_ne!(place(&mut cx, &frame), Place::Settings, "the window did not get the keys back");
}

/// The Mac's menu bar stays while first-run setup covers the window: About opens over setup at
/// once, and an item that acts on a page does nothing, as setup draws none.
#[test]
fn a_menu_item_over_first_run_setup_opens_its_dialog_there_and_leaves_the_page_alone() {
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(|| progress_full(clock::now_ms()));
	as_the_mac(&mut cx, |cx| {
		register_reopen_handlers(&ensure, cx);
		cx.dispatch_action(&BringAllToFront);
	});
	let (window, frame) = newest(&opened, 1);
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.open_onboarding_fixture(window, cx))).unwrap();
	settle(&mut cx, window);
	let before = place(&mut cx, &frame);
	let items: [(&dyn Action, &str); 2] = [(&AboutApp, "dialog:about"), (&ShowShortcuts, "dialog:shortcuts")];
	for (action, dialog) in items {
		as_the_mac(&mut cx, |cx| cx.dispatch_action(action));
		settle(&mut cx, window);
		assert!(shows(&mut cx, window, reg(dialog)), "{dialog} did not open over first-run setup");
		press(&mut cx, window, "escape");
		cx.background_executor.advance_clock(Duration::from_secs(1));
		cx.run_until_parked();
		settle(&mut cx, window);
		assert!(!shows(&mut cx, window, reg(dialog)), "Esc did not close {dialog} over first-run setup");
	}
	as_the_mac(&mut cx, |cx| {
		cx.dispatch_action(&GoToGraph);
		cx.dispatch_action(&OpenSettings);
	});
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), before, "a menu item moved the page behind first-run setup");
}

/// The words not saved yet in a dialog stay: the row only brings the window forward.
#[test]
fn a_countdown_row_leaves_an_open_edit_dialog_as_it_is() {
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(|| views::with_data(clock::now_ms()));
	let row = |cx: &mut HeadlessAppContext, deadline: &str| {
		let action = CountdownAction::OpenPage(format!("/space/deadline/{deadline}?space=spc_prob"));
		cx.update(|cx| shell_bridge::handle_countdown_action(action, &ensure, cx));
	};
	row(&mut cx, "dl_mid");
	let (window, frame) = newest(&opened, 1);
	prepare_deadline_detail(&mut cx, window, &frame);
	click_and_settle(&mut cx, window, ctl("head", "edit-deadline"));
	let dialog = cx.update(|cx| frame.read(cx).deadline_detail().read(cx).dialog.clone()).expect("the Edit dialog opened");
	let name = cx.update(|cx| dialog.read(cx).name_input.clone());
	cx.update_window(window, |_, window, cx| name.update(cx, |input, cx| input.replace_all("Midterm, new room", window, cx))).unwrap();
	settle(&mut cx, window);

	row(&mut cx, "dl_quiz");
	settle(&mut cx, window);
	assert_eq!(place(&mut cx, &frame), Place::Deadline("dl_mid".into()), "the page moved behind the dialog");
	assert!(shows(&mut cx, window, reg("dialog:deadline-dialog")), "the dialog closed with its words");
	assert_eq!(cx.update(|cx| name.read(cx).value().to_string()), "Midterm, new room");

	cx.update(|cx| frame.read(cx).deadline_detail().clone().update(cx, |page, _| page.dialog = None));
	settle(&mut cx, window);
	row(&mut cx, "dl_quiz");
	assert_eq!(place(&mut cx, &frame), Place::Deadline("dl_quiz".into()), "with no dialog open the row opens its deadline");
}

#[test]
fn a_countdown_row_and_a_page_from_the_terminal_move_the_open_window_and_the_teachers_does_not() {
	let mut cx = headless::context();
	let (ensure, opened) = main_window_of(|| progress_full(clock::now_ms()));
	let (shell, rx) = shell_bridge::open_shell_link();
	cx.update(|cx| shell_bridge::start(rx, ensure.clone(), cx));

	shell.send(ToShell::ShowWindow { page: "/graph?space=none".into(), learner_asked: false });
	cx.run_until_parked();
	let (_, frame) = newest(&opened, 1);
	assert_eq!(place(&mut cx, &frame), Place::Graph, "a window opened for the teacher's page shows it");

	cx.update(|cx| shell_bridge::handle_countdown_action(CountdownAction::OpenPage(format!("/space/deadline/dl_quiz4?space={FULL}")), &ensure, cx));
	assert_eq!(place(&mut cx, &frame), Place::Deadline("dl_quiz4".into()), "a countdown row opens its deadline");

	shell.send(ToShell::ShowWindow { page: "/graph?space=none".into(), learner_asked: false });
	cx.run_until_parked();
	assert_eq!(place(&mut cx, &frame), Place::Deadline("dl_quiz4".into()), "an open window follows the teacher by itself");

	shell.send(ToShell::ShowWindow { page: "/graph?space=none".into(), learner_asked: true });
	cx.run_until_parked();
	assert_eq!(place(&mut cx, &frame), Place::Graph);
	newest(&opened, 1);
}
