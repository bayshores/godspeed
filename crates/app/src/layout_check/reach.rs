//! Getting around, clicked as a learner would: rule 7, every place reached from a control on
//! screen, with the sidebar docked and with it slid in over a narrow page; the narrow
//! sidebar and its dim; and Activity, which only the learner's keys open and close.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, Pixels, PlatformInput, ScrollDelta, Window, point, px};
use gs_base::clock;

use super::rules;
use super::{click_and_settle, open, settle, teacher_key, views};
use crate::headless;
use crate::derive::activity::ReadyLesson;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};
use crate::records::activity::ActivitySnapshot;

/// Each step's clicks, and the place they land at.
fn steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let mut steps = vec![
		(vec![ctl("home", "continue")], Place::SavedLesson("chat_trees".into())),
		(vec![ctl("nav", "space-spc_prob")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("head", "space-graph")], space("spc_prob", SpacePage::Graph)),
		(vec![ctl("head", "space-graph")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("progress", "add-deadline")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("nav", "space-more-spc_prob"), ctl("menu", "edit-space")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("nav", "add-space")], space("spc_prob", SpacePage::Progress)),
		(vec![ctl("nav", "home"), ctl("nav", "space-spc_lin")], space("spc_lin", SpacePage::Progress)),
	];
	for (thing, place) in [("settings", Place::Settings), ("search-sessions", Place::Home), ("keyboard-shortcuts", Place::Home), ("release-notes", Place::Home), ("report-a-bug", Place::Home)] {
		steps.push((vec![ctl("nav", "home"), ctl("nav", "app"), ctl("menu", thing)], place));
	}
	steps
}

/// The corner cards, which stay until answered.
const CARDS: [&str; 5] = ["reg:gap-notice", "reg:overdue-notice", "reg:space-notice", "reg:update-banner", "reg:old-setup-notice"];
/// The notices that leave by themselves, which a control is shown clear of but may end under.
const NOTICES: &str = "reg:notices";

/// Scrolls the region `control` is in until the control is wholly in sight (and clear of any
/// floating corner card), as a learner scrolls a long page. A click lands on a control's middle,
/// which a half-shown control may not show. A control its region cannot scroll out from under a
/// corner card is a breach: the page's scroll lacks `corner_room::foot`.
pub(super) fn scroll_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) {
	let still_covered = cx
		.update_window(window, |_, window, cx| {
			// A card the control is part of does not cover it.
			let under = |window: &Window, own: &[ElementId], wanted: Bounds<Pixels>, notices: bool| {
				let covers = |name: &str| CARDS.contains(&name) || (notices && name == NOTICES);
				window.elements().iter().any(|el| {
					el.path().last().is_some_and(|id| !own.contains(id) && matches!(id, ElementId::Name(name) if covers(name.as_ref()))) && el.bounds().intersects(&wanted)
				})
			};
			for tries in 0..=4 {
				let found = window.try_find(control.clone())?;
				let region = found.path().iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))).cloned()?;
				let (shown, wanted) = (window.find(region.clone()).bounds(), found.bounds());
				if found.visible() && wanted.top() >= shown.top() && wanted.bottom() <= shown.bottom() && !under(window, found.path(), wanted, true) {
					return None;
				}
				if tries == 4 {
					return under(window, found.path(), wanted, false).then(|| format!("{control:?}"));
				}
				let shown_mid = shown.top() + shown.size.height / 2.;
				let wanted_mid = wanted.top() + wanted.size.height / 2.;
				let delta = shown_mid - wanted_mid;
				window.scroll(region, ScrollDelta::Pixels(point(px(0.), delta)), cx);
				window.render_frame(cx);
				window.render_frame(cx);
			}
			None
		})
		.unwrap();
	if let Some(name) = still_covered {
		panic!("{name} stays under a corner card at the end of its scroll: give its page's scroll corner_room::foot");
	}
}

/// Scrolls every key inside a page's scroll into sight, so `scroll_to` fails on any key its page
/// leaves under a corner card.
pub(super) fn every_key_clears_the_corner(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	let keys: Vec<ElementId> = cx
		.update_window(window, |_, window, _| {
			let in_scroll = |path: &[ElementId]| path.iter().any(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:")));
			window
				.elements()
				.iter()
				.filter(|el| in_scroll(el.path()) && el.path().last().is_some_and(|id| matches!(id, ElementId::Name(name) if name.starts_with("ctl:"))))
				.filter_map(|el| el.path().last().cloned())
				.collect()
		})
		.unwrap();
	for key in &keys {
		scroll_to(cx, window, key);
	}
}

/// Clicks `control` once its region has scrolled it into sight, where it is drawn.
pub(super) fn click_in_sight(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	scroll_to(cx, window, &control);
	cx.update_window(window, |_, window, cx| match sized_up(window, &control).map(|drawn| drawn.center()) {
		Some(position) => {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
		}
		None => window.click(control, cx),
	})
	.unwrap();
}

/// Where `control` is drawn when it is among a space page's parts drawn one size up about their
/// corner: a test sees an element where it was laid out, before the size up.
pub(super) fn sized_up(window: &Window, control: &ElementId) -> Option<Bounds<Pixels>> {
	rules::SizedUp::of(&window.elements())?.drawn(&window.try_find(control.clone())?)
}

/// Walks every step in a window `width` wide.
fn walk(width: f32) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
	for (clicks, place) in steps() {
		for control in &clicks {
			scroll_to(&mut cx, window, control);
			click_and_settle(&mut cx, window, control.clone());
		}
		assert_eq!(cx.update(|cx| frame.read(cx).place()), place, "after clicking {clicks:?} in a window {width} wide");
		// Close any dialog opened by the step (Search lessons, Keyboard shortcuts) before the next click.
		cx.update_window(window, |_, window, cx| window.press("escape", cx)).unwrap();
		settle(&mut cx, window);
	}
	(cx, window)
}

/// ⌘[ goes back through the places visited, past one whose space is gone, and ⌘] forward again,
/// also from a page where no field holds the keys.
#[test]
fn back_and_forward_keys_walk_the_places_visited() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Home);
	let space = |id: &str| Place::Space { id: id.into(), page: SpacePage::Progress };
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_span"));
	// A space closed since its page was visited.
	cx.update(|cx| frame.update(cx, |frame, cx| frame.go(space("spc_closed"), cx)));
	// The row settles before the next click, as a learner sees a tab before clicking it.
	settle(&mut cx, window);
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_prob"));
	for (key, to) in [("cmd-[", space("spc_span")), ("cmd-[", Place::Home), ("cmd-]", space("spc_span")), ("cmd-]", space("spc_prob"))] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), to, "after {key}");
	}
	// A mouse's side buttons do the same.
	for (button, to) in [(NavigationDirection::Back, space("spc_span")), (NavigationDirection::Forward, space("spc_prob"))] {
		cx.update_window(window, |_, window, cx| {
			let position = window.bounds().size.center();
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Navigate(button), position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }), cx);
		})
		.unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), to, "after the {button:?} button");
	}
}

#[test]
fn every_place_is_reachable() {
	let (mut cx, window) = walk(1100.);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	headless::picture(&mut cx, window, "app-menu");
}

#[test]
fn every_place_is_reachable_at_narrow_width() {
	walk(720.);
}

#[test]
fn top_bar_and_right_strip_hold_exact_geometry_across_widths() {
	for (width, expected_bar_h) in [(720., 48.), (900., 48.), (1100., 48.), (1500., 48.), (2200., 48.)] {
		let (mut cx, window, _frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
		settle(&mut cx, window);
		let (bar_h, strip_w) = cx
			.update_window(window, |_, window, _| {
				let (bar, strip) = (region_bounds(window, "reg:top-bar").expect("top-bar region"), region_bounds(window, "reg:strip").expect("strip region"));
				(f32::from(bar.size.height), f32::from(strip.size.width))
			})
			.unwrap();
		assert!((bar_h - expected_bar_h).abs() <= 1., "top bar at {width} was {bar_h}, expected {expected_bar_h}");
		assert!((strip_w - 28.).abs() <= 1., "right strip at {width} was {strip_w}, expected 28");
	}
}

/// The teacher's name runs down the closed strip turned sideways, as Tauri's `vertical-rl` sets
/// it: one line of 13 px mono, so its box is a line's thickness wide (the stacked upright letters
/// it replaces were a letter wide and 12 px a letter tall), inside the strip, and drawn.
#[test]
fn the_strip_writes_the_teachers_name_sideways() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	let (strip, name) = cx
		.update_window(window, |_, window, _| {
			(region_bounds(window, "reg:strip").expect("strip region"), window.try_find(ElementId::Name("txt:strip:name".into())).map(|found| found.bounds()))
		})
		.unwrap();
	let name = name.expect("the closed strip shows the teacher's name");
	let (wide, tall) = (f32::from(name.size.width), f32::from(name.size.height));
	assert!((13. ..=20.).contains(&wide), "the name is {wide} wide, not one 13 px line");
	assert!(tall > wide * 2., "the name is {tall} tall and {wide} wide, not a word down the strip");
	assert!(name.left() >= strip.left() && name.right() <= strip.right(), "the name at {name:?} spills out of the strip at {strip:?}");
	let picture = headless::picture(&mut cx, window, "strip-name");
	let background = picture.image.get_pixel((f32::from(strip.left() + px(1.)) * picture.scale) as u32, (f32::from(strip.bottom() - px(2.)) * picture.scale) as u32);
	assert!(headless::differing(&picture, name, *background, 48) > 40, "the name's box is empty");
}

#[test]
fn activity_stays_open_until_the_learner_closes_it() {
	let (hide, close) = (ctl("activity", "hide"), ctl("activity", "close"));
	for (width, close) in [(1500., close), (1100., hide.clone()), (720., hide)] {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
		let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).activity().is_open());
		click_and_settle(&mut cx, window, teacher_key(width));
		assert!(open(&mut cx), "the teacher's key did not open Activity at {width}");
		for control in [ctl("nav", "space-spc_prob"), ctl("nav", "home")] {
			click_and_settle(&mut cx, window, control);
		}
		assert!(open(&mut cx), "Activity closed by itself at {width}");
		click_and_settle(&mut cx, window, close.clone());
		assert!(!open(&mut cx), "{close:?} did not close Activity at {width}");
	}
}

/// Activity's width grows while the page beside it narrows, and its contents fade in after.
#[test]
fn activity_opens_by_growing_beside_the_page() {
	let (mut cx, window, _frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	let width = |cx: &mut HeadlessAppContext, name: &str| cx.update_window(window, |_, window, _| region_bounds(window, name).map(|found| f32::from(found.size.width))).unwrap();
	let page = width(&mut cx, "reg:page").expect("the page is drawn");
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "teacher"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(140));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	headless::picture(&mut cx, window, "activity-opening");
	let (growing, narrowed) = (width(&mut cx, "reg:activity").unwrap_or(0.), width(&mut cx, "reg:page").unwrap_or(page));
	assert!(growing > 0. && growing < 360., "140 ms in, Activity is {growing} wide");
	// The page gives up Activity's width and its share of the gap between them.
	let given = page - narrowed;
	assert!(given >= growing && given <= growing + 12., "the page is {narrowed} wide beside Activity at {growing}, from {page}");
	// Its contents are held at the strip while it grows, so its close key already lies inside it.
	let (panel, close) = cx.update_window(window, |_, window, _| (region_bounds(window, "reg:activity"), window.try_find(ctl("activity", "close")).map(|found| found.bounds()))).unwrap();
	let (panel, close) = (panel.expect("Activity is drawn"), close.expect("its close key is drawn"));
	assert!(close.left() >= panel.left() && close.right() <= panel.right(), "140 ms in, the close key at {close:?} is cut off by Activity at {panel:?}");
}

/// The strip is one key, as in Tauri: a press anywhere down it, the peek's key at its foot too,
/// opens Activity and closes it again.
#[test]
fn a_press_anywhere_on_the_strip_opens_and_closes_activity() {
	let (mut cx, window, frame) = open(1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let ready = vec![ReadyLesson { id: "chat_a".into(), title: "Conditional probability".into() }];
	cx.update(|cx| frame.update(cx, |frame, cx| frame.set_activity_fixture(ActivitySnapshot::default(), Vec::new(), ready, Vec::new(), cx)));
	settle(&mut cx, window);
	let peek = cx.update_window(window, |_, window, _| window.try_find(ctl("nav", "teacher-peek")).map(|found| found.bounds())).unwrap().expect("the peek's key is drawn");
	let strip = cx.update_window(window, |_, window, _| region_bounds(window, "reg:strip")).unwrap().expect("the strip is drawn");
	let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).activity().is_open());
	for (at, wanted, what) in [(peek.center(), true, "on the peek's key"), (point(strip.center().x, strip.top() + strip.size.height * 0.4), false, "0.4 of the way down"), (point(strip.center().x, strip.top() + strip.size.height * 0.7), true, "0.7 of the way down")] {
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		settle(&mut cx, window);
		assert_eq!(open(&mut cx), wanted, "a press {what} on the strip");
	}
}

/// Where the region `name` lies, when it is drawn.
pub(super) fn region_bounds(window: &Window, name: &str) -> Option<Bounds<Pixels>> {
	window.elements().into_iter().find(|element| element.path().last().is_some_and(|id| rules::is_region(id, name))).map(|found| found.bounds())
}
