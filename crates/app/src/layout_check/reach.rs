//! Getting around, clicked as a learner would: rule 7, every place of the trial reached from a
//! control on screen, in each look with its navigation docked and with it slid in over a narrow
//! page, and in Command through its place tiles and through its palette; the narrow navigation and
//! its dim; Tool's tree, which opens and folds a space and is put away by its key; and Activity,
//! which only the learner's keys open and close.

use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, ElementId, HeadlessAppContext, ScrollDelta, point, px};
use gs_base::clock;

use super::rules::{self, Found};
use super::{click_and_settle, open, settle, teacher_key, views};
use crate::headless;
use crate::kit::ctl;
use crate::look::LookKind;
use crate::pages::{Place, SpacePage};

/// Each step's clicks, and the place they land at.
fn steps(kind: LookKind) -> Vec<(Vec<ElementId>, Place)> {
	match kind {
		LookKind::Quiet => quiet_steps(),
		LookKind::Tool => tool_steps(),
		LookKind::Command => command_steps(),
	}
}

fn quiet_steps() -> Vec<(Vec<ElementId>, Place)> {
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

fn tool_steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let home = |control: &str| vec![ctl("nav", "home"), ctl("home", control)];
	vec![
		(vec![ctl("nav", "ask")], Place::Ask),
		(home("lead-main"), Place::Lesson),
		(home("lead-title"), space("spc_prob", SpacePage::Deadlines)),
		(home("unfinished-0"), Place::Lesson),
		(home("work-on-0"), Place::Lesson),
		(home("space-spc_lin"), space("spc_lin", SpacePage::Progress)),
		(home("space-spc_prob-files"), space("spc_prob", SpacePage::Files)),
		(vec![ctl("nav", "space-spc_span")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("nav", "spc_span-files")], space("spc_span", SpacePage::Files)),
		(vec![ctl("nav", "spc_span-deadlines")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("nav", "spc_span-graph")], space("spc_span", SpacePage::Graph)),
		(vec![ctl("nav", "spc_span-progress")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "edit-space")], Place::Outside("Edit space")),
		(vec![ctl("nav", "no-space")], Place::Outside("Lessons with no space")),
		(vec![ctl("nav", "add-space")], Place::Outside("New space")),
		(vec![ctl("title", "search")], Place::Outside("Search lessons")),
		(vec![ctl("title", "keyboard")], Place::Outside("Keyboard shortcuts")),
		(vec![ctl("title", "settings")], Place::Outside("Settings")),
		(vec![ctl("status", "noise")], Place::Outside("Noise")),
		(vec![ctl("status", "deadline")], space("spc_prob", SpacePage::Deadlines)),
	]
}

/// Command's places through its tiles, the page head, the foot bar and Home's own controls.
fn command_steps() -> Vec<(Vec<ElementId>, Place)> {
	let space = |id: &str, page| Place::Space { id: id.into(), page };
	let home = |control: &str| vec![ctl("bar", "home"), ctl("home", control)];
	vec![
		(vec![ctl("bar", "ask")], Place::Ask),
		(home("lead-main"), Place::Lesson),
		(home("lead-title"), space("spc_prob", SpacePage::Deadlines)),
		(home("unfinished-0"), Place::Lesson),
		// Linear algebra's tile holds "Try again" at its middle, where a click lands.
		(home("space-spc_span"), space("spc_span", SpacePage::Progress)),
		(home("space-spc_prob-files"), space("spc_prob", SpacePage::Files)),
		(vec![ctl("bar", "space-spc_lin")], space("spc_lin", SpacePage::Progress)),
		(vec![ctl("bar", "space-spc_span")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "tab-files")], space("spc_span", SpacePage::Files)),
		(vec![ctl("head", "tab-deadlines")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("head", "tab-graph")], space("spc_span", SpacePage::Graph)),
		(vec![ctl("head", "tab-progress")], space("spc_span", SpacePage::Progress)),
		(vec![ctl("head", "edit-space")], Place::Outside("Edit space")),
		(vec![ctl("bar", "plus"), ctl("menu", "plus-no-space")], Place::Outside("Lessons with no space")),
		(vec![ctl("bar", "plus"), ctl("menu", "plus-add-space")], Place::Outside("New space")),
		(vec![ctl("bar", "settings")], Place::Outside("Settings")),
		(vec![ctl("bar", "home"), ctl("foot", "deadline")], space("spc_span", SpacePage::Deadlines)),
		(vec![ctl("bar", "home"), ctl("foot", "actions")], Place::Outside("Actions")),
		(vec![ctl("bar", "home"), ctl("home", "lead-main"), ctl("head", "back")], Place::Home),
	]
}

/// Command's places through its palette, each opened from the command bar.
fn palette_steps() -> Vec<(Vec<ElementId>, Place)> {
	let row = |thing: &str| vec![ctl("bar", "command"), ctl("palette", thing)];
	vec![
		(row("place-ask"), Place::Ask),
		(row("place-home"), Place::Home),
		(row("suggested-main"), Place::Lesson),
		(row("space-spc_span"), Place::Space { id: "spc_span".into(), page: SpacePage::Progress }),
		(row("lesson-0"), Place::Lesson),
		(row("action-add-deadline"), Place::Space { id: "spc_prob".into(), page: SpacePage::Deadlines }),
		(row("action-add-space"), Place::Outside("New space")),
		(row("action-add-files"), Place::Space { id: "spc_prob".into(), page: SpacePage::Files }),
		(row("action-open-ask"), Place::Ask),
		(row("action-keyboard-shortcuts"), Place::Outside("Keyboard shortcuts")),
		(row("action-settings"), Place::Outside("Settings")),
		(row("actions"), Place::Outside("Actions")),
	]
}

fn is_navigations(control: &ElementId) -> bool {
	matches!(control, ElementId::Name(name) if name.starts_with("ctl:nav:"))
}

/// Scrolls the region `control` is in to its end where the control is not wholly in sight, as a
/// learner scrolls a long page. A click lands on a control's middle, which a half-shown control may
/// not show.
pub(super) fn scroll_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, control: &ElementId) {
	cx.update_window(window, |_, window, cx| {
		let Some(found) = window.try_find(control.clone()) else { return };
		let Some(region) = found.path().iter().rev().find(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:"))).cloned() else { return };
		let (shown, wanted) = (window.find(region.clone()).bounds(), found.bounds());
		if !found.visible() || wanted.top() < shown.top() || wanted.bottom() > shown.bottom() {
			window.scroll(region, ScrollDelta::Pixels(point(px(0.), px(-2000.))), cx);
		}
	})
	.unwrap();
}

/// The key that slides the navigation in over a narrow page; Command has no navigation to slide.
fn slide_key(kind: LookKind) -> Option<ElementId> {
	match kind {
		LookKind::Quiet => Some(ctl("head", "sidebar")),
		LookKind::Tool => Some(ctl("title", "spaces")),
		LookKind::Command => None,
	}
}

/// The control that goes to Ask.
fn ask_key(kind: LookKind) -> ElementId {
	if kind == LookKind::Command { ctl("bar", "ask") } else { ctl("nav", "ask") }
}

/// Walks every step of `kind` in a window `width` wide. Where the navigation is hidden, its key
/// slides it in before each of its rows is clicked.
fn walk(kind: LookKind, width: f32, narrow: bool) -> (HeadlessAppContext, AnyWindowHandle) {
	walk_steps(kind, width, narrow, steps(kind))
}

fn walk_steps(kind: LookKind, width: f32, narrow: bool, steps: Vec<(Vec<ElementId>, Place)>) -> (HeadlessAppContext, AnyWindowHandle) {
	let (mut cx, window, frame) = open(kind, width, |_| views::with_data(clock::now_ms()), Place::Home);
	for (clicks, place) in steps {
		for control in &clicks {
			if let Some(slide) = slide_key(kind).filter(|_| narrow && is_navigations(control)) {
				click_and_settle(&mut cx, window, slide);
			}
			scroll_to(&mut cx, window, control);
			click_and_settle(&mut cx, window, control.clone());
		}
		assert_eq!(cx.update(|cx| frame.read(cx).place()), place, "after clicking {clicks:?} in a window {width} wide");
	}
	(cx, window)
}

#[test]
fn every_place_is_reachable_in_quiet() {
	let (mut cx, window) = walk(LookKind::Quiet, 1100., false);
	click_and_settle(&mut cx, window, ctl("nav", "app"));
	headless::picture(&mut cx, window, "app-menu-quiet");
}

#[test]
fn every_place_is_reachable_through_the_narrow_sidebar() {
	walk(LookKind::Quiet, 720., true);
}

#[test]
fn every_place_is_reachable_in_tool() {
	walk(LookKind::Tool, 1100., false);
}

#[test]
fn every_place_is_reachable_through_tools_narrow_tree() {
	walk(LookKind::Tool, 720., true);
}

#[test]
fn every_place_is_reachable_through_commands_tiles() {
	walk(LookKind::Command, 1100., false);
}

#[test]
fn every_place_is_reachable_through_commands_narrow_bar() {
	walk(LookKind::Command, 720., true);
}

#[test]
fn every_place_is_reachable_through_commands_palette() {
	let (mut cx, window) = walk_steps(LookKind::Command, 1500., false, palette_steps());
	click_and_settle(&mut cx, window, ctl("bar", "command"));
	headless::picture(&mut cx, window, "palette-command");
}

#[test]
fn every_place_is_reachable_through_commands_palette_at_a_narrow_window() {
	walk_steps(LookKind::Command, 720., true, palette_steps());
}

fn nav_shown(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> bool {
	cx.update_window(window, |_, window, _| window.elements().iter().any(|element| element.path().last() == Some(&ElementId::Name("reg:nav".into())))).unwrap()
}

#[test]
fn the_narrow_navigation_slides_in_over_a_dim_that_slides_it_away() {
	for kind in LookKind::ALL {
		let Some(slide) = slide_key(kind) else { continue };
		let (mut cx, window, _frame) = open(kind, 720., |_| views::with_data(clock::now_ms()), Place::Home);
		click_and_settle(&mut cx, window, slide);
		let found = cx.update_window(window, |_, window, _| Found::all(&window.elements())).unwrap();
		let viewport = cx.update_window(window, |_, window, _| window.viewport_size()).unwrap();
		// The navigation covers the page on purpose, so only the rules that hold over it are read.
		let breaches = [rules::inside_the_window(&found, viewport), rules::no_text_cut_off(&found)].concat();
		assert!(breaches.is_empty(), "the narrow navigation in {}:\n{}", kind.name(), breaches.join("\n"));
		headless::picture(&mut cx, window, &format!("narrow-sidebar-{}", kind.name().to_lowercase()));
		click_and_settle(&mut cx, window, ElementId::Name("dim".into()));
		assert!(!nav_shown(&mut cx, window), "a click on the dim left the navigation out in {}", kind.name());
	}
}

/// A space's chevron lists its pages under it and folds them away; the space you go to opens by
/// itself; and the Spaces key puts the whole tree away, giving the page its room, and back.
#[test]
fn tools_tree_opens_and_folds_a_space_and_its_key_puts_it_away() {
	let (mut cx, window, _frame) = open(LookKind::Tool, 1500., |_| views::with_data(clock::now_ms()), Place::Home);
	let found = |cx: &mut HeadlessAppContext, thing: &str| cx.update_window(window, |_, window, _| window.try_find(ctl("nav", thing)).is_some()).unwrap();
	assert!(!found(&mut cx, "spc_span-files"), "a space's pages are listed before it was opened");
	click_and_settle(&mut cx, window, ctl("nav", "chevron-spc_span"));
	assert!(found(&mut cx, "spc_span-files"), "the chevron did not list the space's pages");
	headless::picture(&mut cx, window, "tree-open-tool");
	click_and_settle(&mut cx, window, ctl("nav", "chevron-spc_span"));
	assert!(!found(&mut cx, "spc_span-files"), "the chevron did not fold the space's pages");
	click_and_settle(&mut cx, window, ctl("nav", "space-spc_lin"));
	assert!(found(&mut cx, "spc_lin-graph"), "the space gone to did not open by itself");
	click_and_settle(&mut cx, window, ctl("title", "spaces"));
	assert!(!nav_shown(&mut cx, window), "the Spaces key left the tree out");
	let page = cx.update_window(window, |_, window, _| f32::from(window.find(crate::kit::reg("page")).bounds().size.width)).unwrap();
	assert!((page - 1500.).abs() < 1., "with the tree put away the page is {page} wide");
	click_and_settle(&mut cx, window, ctl("title", "spaces"));
	assert!(nav_shown(&mut cx, window), "the Spaces key did not bring the tree back");
}

#[test]
fn activity_stays_open_until_the_learner_closes_it() {
	let tool_teacher = teacher_key(LookKind::Tool, 1500.);
	let (hide, close) = (ctl("activity", "hide"), ctl("activity", "close"));
	let ways = [
		(LookKind::Quiet, 1500., close.clone()),
		(LookKind::Quiet, 1100., hide.clone()),
		(LookKind::Quiet, 720., hide.clone()),
		(LookKind::Tool, 1500., tool_teacher),
		(LookKind::Tool, 1100., hide.clone()),
		(LookKind::Tool, 720., hide.clone()),
		(LookKind::Command, 1500., close),
		(LookKind::Command, 1100., hide.clone()),
		(LookKind::Command, 720., hide),
	];
	for (kind, width, close) in ways {
		let (mut cx, window, frame) = open(kind, width, |_| views::with_data(clock::now_ms()), Place::Home);
		let open = |cx: &mut HeadlessAppContext| cx.update(|cx| frame.read(cx).activity().is_open());
		click_and_settle(&mut cx, window, teacher_key(kind, width));
		assert!(open(&mut cx), "the teacher's key did not open Activity in {} at {width}", kind.name());
		// Where the navigation is not docked beside an open Activity, its key slides it in.
		let docked = width >= if kind == LookKind::Tool { 1180. } else { 800. };
		let mut others: Vec<ElementId> = slide_key(kind).filter(|_| !docked).into_iter().collect();
		others.extend([ask_key(kind), ctl("trial", "look:Tool"), ctl("trial", "look:Quiet"), ctl("trial", &format!("look:{}", kind.name()))]);
		for control in others {
			click_and_settle(&mut cx, window, control);
		}
		assert!(open(&mut cx), "Activity closed by itself in {} at {width}", kind.name());
		click_and_settle(&mut cx, window, close.clone());
		assert!(!open(&mut cx), "{close:?} did not close Activity in {} at {width}", kind.name());
	}
}

/// At medium, Tool's tree folds away while Activity is open, so the page keeps its room, and comes
/// back when Activity closes.
#[test]
fn tools_tree_gives_way_to_activity_at_medium() {
	let (mut cx, window, _frame) = open(LookKind::Tool, 1100., |_| views::with_data(clock::now_ms()), Place::Home);
	click_and_settle(&mut cx, window, teacher_key(LookKind::Tool, 1100.));
	assert!(!nav_shown(&mut cx, window), "the tree stayed beside Activity at medium");
	click_and_settle(&mut cx, window, ctl("activity", "hide"));
	assert!(nav_shown(&mut cx, window), "the tree did not come back when Activity closed");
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
