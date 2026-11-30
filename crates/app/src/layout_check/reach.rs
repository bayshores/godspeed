//! Getting around, clicked as a learner would: rule 7, every place reached from a control on
//! screen, with the sidebar docked and with it slid in over a narrow page; the narrow
//! sidebar and its dim; and Activity, which only the learner's keys open and close.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, ScrollDelta, point, px};
use gs_base::clock;

use super::rules::{self, Found};
use super::{click_and_settle, open, settle, teacher_key, views};
use crate::headless;
use crate::kit::ctl;
use crate::pages::{Place, SpacePage};

/// Each step's clicks, and the place they land at.
fn steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let mut steps = vec![
		(vec![ctl("nav", "study")], Place::Study),
		(vec![ctl("nav", "ask")], Place::Ask(None)),
		(vec![ctl("nav", "home"), ctl("home", "starter-deadline")], Place::SavedLesson("chat_new".into())),
		(vec![ctl("nav", "space-spc_span")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "tab-files")], space("spc_span", SpacePage::Files)),
		(vec![ctl("head", "tab-deadlines")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("head", "tab-graph")], space("spc_span", SpacePage::Graph)),
		(vec![ctl("head", "tab-progress")], space("spc_span", SpacePage::Progress)),
		// A key whose dialog is not built yet leaves the window where it is.
		(vec![ctl("head", "edit-space")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("nav", "add-space")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("nav", "search")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("nav", "home"), ctl("home", "space-spc_lin")], space("spc_lin", SpacePage::Progress)),
	];
	for (thing, place) in [("settings", Place::Settings), ("search-lessons", Place::Home), ("keyboard-shortcuts", Place::Home), ("release-notes", Place::Home), ("report-a-bug", Place::Home)] {
		steps.push((vec![ctl("nav", "home"), ctl("nav", "app"), ctl("menu", thing)], place));
	}
	steps
}

fn is_navigations(control: &ElementId) -> bool {
	matches!(control, ElementId::Name(name) if name.starts_with("ctl:nav:"))
}

/// Scrolls the region `control` is in until the control is wholly in sight (and clear of any
/// floating corner card), as a learner scrolls a long page. A click lands on a control's middle,
/// which a half-shown control may not show.
pub(super) fn scroll_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) {
	cx.update_window(window, |_, window, cx| {
		for _ in 0..4 {
			let Some(found) = window.try_find(control.clone()) else { return };
			let Some(region) = found.path().iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))).cloned() else { return };
			let (shown, wanted) = (window.find(region.clone()).bounds(), found.bounds());
			let covered = window.elements().iter().any(|el| {
				el.path().last().is_some_and(|id| {
					matches!(id, ElementId::Name(name) if matches!(name.as_ref(), "reg:gap-notice" | "reg:overdue-notice" | "reg:space-notice" | "reg:notices"))
				}) && el.bounds().intersects(&wanted)
			});
			if found.visible() && wanted.top() >= shown.top() && wanted.bottom() <= shown.bottom() && !covered {
				return;
			}
			let shown_mid = shown.top() + shown.size.height / 2.;
			let wanted_mid = wanted.top() + wanted.size.height / 2.;
			let delta = shown_mid - wanted_mid;
			window.scroll(region, ScrollDelta::Pixels(point(px(0.), delta)), cx);
			window.render_frame(cx);
			window.render_frame(cx);
		}
	})
	.unwrap();
}

/// Clicks `control` once its region has scrolled it into sight.
pub(super) fn click_in_sight(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: ElementId) {
	scroll_to(cx, window, &control);
	cx.update_window(window, |_, window, cx| window.click(control, cx)).unwrap();
}

/// The key that slides the sidebar in over a narrow page.
fn slide_key() -> ElementId {
	ctl("head", "sidebar")
}

/// Slides the narrow sidebar in where it is not out already: a row that moves the window slides it
/// away, and one that leaves the window where it is leaves it out.
fn slide_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
	if !nav_shown(cx, window) {
		click_and_settle(cx, window, slide_key());
	}
}

/// Walks every step in a window `width` wide. Where the sidebar is hidden, its key slides it in
/// before each of its rows is clicked.
fn walk(width: f32, narrow: bool) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
	for (clicks, place) in steps() {
		for control in &clicks {
			if narrow && is_navigations(control) {
				slide_in(&mut cx, window);
			}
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
	click_and_settle(&mut cx, window, ctl("nav", "ask"));
	for (key, to) in [("cmd-[", space("spc_span")), ("cmd-[", Place::Home), ("cmd-]", space("spc_span")), ("cmd-]", Place::Ask(None))] {
		cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
		settle(&mut cx, window);
		assert_eq!(cx.update(|cx| frame.read(cx).place()), to, "after {key}");
	}
}

#[test]
fn every_place_is_reachable() {
	let (mut cx, window) = walk(1100., false);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	headless::picture(&mut cx, window, "app-menu");
}

#[test]
fn every_place_is_reachable_through_the_narrow_sidebar() {
	walk(720., true);
}

fn nav_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.elements().iter().any(|element| element.path().last().is_some_and(|id| rules::is_region(id, "reg:nav")))).unwrap()
}

#[test]
fn the_narrow_sidebar_slides_in_over_a_dim_that_slides_it_away() {
	let (mut cx, window, _frame) = open(720., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, slide_key());
	let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	// The sidebar covers the page on purpose, so only the rules that hold over it are read.
	let breaches = [rules::inside_the_window(&found, viewport), rules::no_text_cut_off(&found), rules::hollow_boxes(&found)].concat();
	assert!(breaches.is_empty(), "the narrow sidebar:\n{}", breaches.join("\n"));
	headless::picture(&mut cx, window, "narrow-sidebar");
	click_and_settle(&mut cx, window, ElementId::Name("dim".into()));
	assert!(!nav_shown(&mut cx, window), "a click on the dim left the sidebar out");
}

#[test]
fn activity_stays_open_until_the_learner_closes_it() {
	let (hide, close) = (ctl("activity", "hide"), ctl("activity", "close"));
	for (width, close) in [(1500., close), (1100., hide.clone()), (720., hide)] {
		let (mut cx, window, frame) = open(width, |_| views::with_data(clock::now_ms()), Place::Home);
		let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).activity().is_open());
		click_and_settle(&mut cx, window, teacher_key(width));
		assert!(open(&mut cx), "the teacher's key did not open Activity at {width}");
		for control in [ctl("nav", "ask"), ctl("nav", "home")] {
			// Where the sidebar is not docked beside an open Activity, its key slides it in.
			if width < 800. {
				slide_in(&mut cx, window);
			}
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
	let width = |cx: &mut HeadlessAppContext, name: &str| {
		cx.update_window(window, |_, window, _| {
			window.elements().into_iter().find(|element| element.path().last().is_some_and(|id| rules::is_region(id, name))).map(|found| f32::from(found.bounds().size.width))
		})
		.unwrap()
	};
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
}
