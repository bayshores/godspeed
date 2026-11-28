//! Getting around, clicked as a learner would: rule 7, every place of the trial reached from a
//! control on screen, in Quiet with the sidebar docked and with it slid in over a narrow page; the
//! narrow sidebar and its dim; and Activity, which only the learner's keys open and close.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext};
use gs_base::clock;

use super::rules::{self, Found};
use super::{click_and_settle, open, settle, teacher_key, views};
use crate::headless;
use crate::kit::ctl;
use crate::look::LookKind;
use crate::pages::{Place, SpacePage};

/// Each step's clicks, and the place they land at.
fn steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let mut steps = vec![
		(vec![ctl("nav", "ask")], Place::Ask),
		(vec![ctl("nav", "home"), ctl("home", "starter-deadline")], Place::Lesson),
		(vec![ctl("nav", "space-spc_span")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "tab-files")], space("spc_span", SpacePage::Files)),
		(vec![ctl("head", "tab-deadlines")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("head", "tab-graph")], space("spc_span", SpacePage::Graph)),
		(vec![ctl("head", "tab-progress")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "edit-space")], Place::Outside("Edit space")),
		(vec![ctl("nav", "add-space")], Place::Outside("New space")),
		(vec![ctl("nav", "search")], Place::Outside("Search")),
		(vec![ctl("nav", "home"), ctl("home", "space-spc_lin")], space("spc_lin", SpacePage::Progress)),
	];
	for (thing, name) in [("settings", "Settings"), ("search-lessons", "Search lessons"), ("keyboard-shortcuts", "Keyboard shortcuts"), ("release-notes", "Release notes"), ("report-a-bug", "Report a bug")] {
		steps.push((vec![ctl("nav", "home"), ctl("nav", "app"), ctl("menu", thing)], Place::Outside(name)));
	}
	steps
}

fn is_sidebars(control: &ElementId) -> bool {
	matches!(control, ElementId::Name(name) if name.starts_with("ctl:nav:"))
}

/// Walks every step in a window `width` wide. Where the sidebar is hidden, the head's sidebar key
/// slides it in before each of its rows is clicked.
fn walk(width: f32, narrow: bool) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open(LookKind::Quiet, width, |_| views::with_data(clock::now_ms()), Place::Home);
	for (clicks, place) in steps() {
		for control in &clicks {
			if narrow && is_sidebars(control) {
				click_and_settle(&mut cx, window, ctl("head", "sidebar"));
			}
			click_and_settle(&mut cx, window, control.clone());
		}
		assert_eq!(cx.update(|cx| frame.read(cx).place()), place, "after clicking {clicks:?} in a window {width} wide");
	}
	(cx, window)
}

#[test]
fn every_place_is_reachable_in_quiet() {
	let (mut cx, window) = walk(1100., false);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	headless::picture(&mut cx, window, "app-menu-quiet");
}

#[test]
fn every_place_is_reachable_through_the_narrow_sidebar() {
	walk(720., true);
}

#[test]
fn the_narrow_sidebar_slides_in_over_a_dim_that_slides_it_away() {
	let (mut cx, window, _frame) = open(LookKind::Quiet, 720., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, ctl("head", "sidebar"));
	let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
	let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
	// The sidebar covers the page on purpose, so only the rules that hold over it are read.
	let breaches = [rules::inside_the_window(&found, viewport), rules::no_text_cut_off(&found)].concat();
	assert!(breaches.is_empty(), "the narrow sidebar:\n{}", breaches.join("\n"));
	headless::picture(&mut cx, window, "narrow-sidebar-quiet");
	click_and_settle(&mut cx, window, ElementId::Name("dim".into()));
	let shown = cx.update_window(window, |_, window, _| window.elements().iter().any(|element| element.path().last() == Some(&ElementId::Name("reg:nav".into())))).unwrap();
	assert!(!shown, "a click on the dim left the sidebar out");
}

#[test]
fn activity_stays_open_until_the_learner_closes_it() {
	for (width, close) in [(1500., "close"), (1100., "hide"), (720., "hide")] {
		let narrow = width < 800.;
		let (mut cx, window, frame) = open(LookKind::Quiet, width, |_| views::with_data(clock::now_ms()), Place::Home);
		let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).activity().is_open());
		click_and_settle(&mut cx, window, teacher_key(width));
		assert!(open(&mut cx), "the teacher's key did not open Activity at {width}");
		let mut others = vec![ctl("nav", "ask"), ctl("trial", "look:Tool"), ctl("trial", "look:Quiet")];
		if narrow {
			others.insert(0, ctl("head", "sidebar"));
		}
		for control in others {
			click_and_settle(&mut cx, window, control);
		}
		assert!(open(&mut cx), "Activity closed by itself at {width}");
		click_and_settle(&mut cx, window, ctl("activity", close));
		assert!(!open(&mut cx), "{close} did not close Activity at {width}");
	}
}

/// Activity's width grows while the page beside it narrows, and its contents fade in after.
#[test]
fn activity_opens_by_growing_beside_the_page() {
	let (mut cx, window, _frame) = open(LookKind::Quiet, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	cx.update_window(window, |_, window, cx| window.click(ctl("nav", "teacher"), cx)).unwrap();
	cx.background_executor.advance_clock(Duration::from_millis(140));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	headless::picture(&mut cx, window, "activity-opening-quiet");
}
