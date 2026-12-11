//! Headless Mac tests for native OS menus and menu-driven actions (`os::menus`):
//! verifies menu bar routing (`GoHome`, `Study`, `GoProgress`,
//! `GoToGraph`, `CheckForUpdates`, `SearchChats`, `ShowShortcuts`, `AboutApp`), zoom ladder
//! shortcuts (`⌘=`, `⌘-`, `⌘0`) including magnifier reset, No-space Go routing, and About dialog
//! layout rules and `Esc` dismissal.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Action, AnyWindowHandle, AppContext as _, Bounds, ElementId, Entity, HeadlessAppContext, WindowBounds, WindowOptions, point, px, size};
use gs_base::clock;

use super::progress_views::{FULL, progress_full};
use super::rules::{self, Found};
use super::{HEIGHT, frames_asked_at_rest, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::keymap::{GoToGraph, OpenSettings, SearchChats, ShowShortcuts, Study};
use crate::kit::reg;
use crate::magnifier::Camera;
use crate::os::menus::{AboutApp, CheckForUpdates, EnsureWindow, GoHome, GoProgress, ZoomIn, ZoomOut, ZoomReset, register_reopen_handlers};
use crate::pages::{Place, SpacePage};

fn dispatch(cx: &mut HeadlessAppContext, window: AnyWindowHandle, action: impl Action) {
	cx.update_window(window, |_, window, cx| window.dispatch_action(Box::new(action), cx)).unwrap();
	settle(cx, window);
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
	settle(cx, window);
}

fn place(cx: &mut HeadlessAppContext, frame: &Entity<Frame>) -> Place {
	cx.update(|cx| frame.read(cx).place())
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
	dispatch(&mut cx, window, GoHome);
	assert_eq!(place(&mut cx, &frame), Place::Home);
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

	// 4. With no open spaces, Go menu routes Graph to Place::Graph and Progress to Home.
	let (mut cx, window, frame) = open(1100., |_| views::new_learner(), Place::Home);
	settle(&mut cx, window);
	dispatch(&mut cx, window, GoProgress);
	assert_eq!(place(&mut cx, &frame), Place::Home);
	dispatch(&mut cx, window, GoToGraph);
	assert_eq!(place(&mut cx, &frame), Place::Graph);

	// 5. Reopening from zero windows executes menu actions directly on frame 0 (no lost action).
	let mut cx = headless::context();
	let opened = Rc::new(RefCell::new(None));
	let slot = opened.clone();
	let ensure: EnsureWindow = Rc::new(move |cx| {
		let options = WindowOptions {
			window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1100.), px(HEIGHT))))),
			focus: false,
			show: false,
			..Default::default()
		};
		let pair = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Frame::fixed(views::new_learner(), window, cx))).ok()?;
		*slot.borrow_mut() = Some(pair.clone());
		Some(pair)
	});
	cx.update(|cx| {
		register_reopen_handlers(&ensure, cx);
		cx.dispatch_action(&OpenSettings);
	});
	let (reopened_window, reopened_frame) = opened.borrow().clone().expect("OpenSettings from zero windows should reopen the main window");
	assert_eq!(place(&mut cx, &reopened_frame), Place::Settings, "OpenSettings must land on frame 0 without waiting for focus/draw");

	// Close the window and test a dialog action (AboutApp) from zero windows too.
	cx.update_window(reopened_window, |_, window, _| window.remove_window()).unwrap();
	*opened.borrow_mut() = None;
	cx.update(|cx| cx.dispatch_action(&AboutApp));
	let (about_window, _) = opened.borrow().clone().expect("AboutApp from zero windows should reopen the main window");
	settle(&mut cx, about_window);
	assert!(shows(&mut cx, about_window, reg("dialog:about")), "AboutApp from zero windows must open About godspeed on frame 0");

	// Search's sheet hangs from its key, which the window's first draw (inside `open_window`) puts in place.
	cx.update_window(about_window, |_, window, _| window.remove_window()).unwrap();
	*opened.borrow_mut() = None;
	cx.update(|cx| cx.dispatch_action(&SearchChats));
	let (search_window, _) = opened.borrow().clone().expect("SearchChats from zero windows should reopen the main window");
	settle(&mut cx, search_window);
	assert!(shows(&mut cx, search_window, reg("sheet:search")), "SearchChats from zero windows must open Search on frame 0");
}
