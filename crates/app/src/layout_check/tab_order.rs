//! The Tab order, pressed as a learner would: on each page Tab from the top reaches every control
//! once, in reading order, and Shift+Tab walks the same way back. The ring shows after Tab and not
//! after a click.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px};
use gs_base::clock;

use super::lesson_views::{self, LessonShows};
use super::progress_views::{FULL, progress_full};
use super::rules;
use super::{click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};

/// The controls that take no keys, each for its reason: a fact square is reached on the Graph,
/// since a grid of hundreds of squares as Tab stops would make the page's other keys far off; the
/// studied days and a space's meter on Home only show a tooltip, which the pointer alone opens,
/// and take no press.
const TAKE_NO_KEYS: [&str; 3] = [":fact-", "ctl:head:studied", "-meter"];

/// Less than this up and to the left at once is taken as the same row or column.
const SLACK: f32 = 2.;

fn kit_control(id: &ElementId) -> Option<String> {
	match id {
		ElementId::Name(name) if name.starts_with("ctl:") => Some(name.to_string()),
		_ => None,
	}
}

/// One control the page draws that takes the keys: its id, its bounds and whether it sits inside a
/// scrolling region.
struct Control {
	name: String,
	bounds: Bounds<Pixels>,
	scrolls: bool,
}

fn in_scroll(path: &[ElementId]) -> bool {
	path.iter().any(|id| matches!(id, ElementId::Name(name) if name.starts_with("reg:scroll:")))
}

/// Every non-disabled control the page draws that takes the keys, in the order of the elements,
/// each once. When `within` is given, only controls inside that region are read.
fn controls_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, within: Option<&str>) -> Vec<Control> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let region = within.and_then(|name| elements.iter().find(|element| element.path().last().is_some_and(|id| rules::is_region(id, name))).map(|element| element.path().to_vec()));
		let mut found: Vec<Control> = Vec::new();
		for element in &elements {
			if let Some(prefix) = &region
				&& !element.path().starts_with(prefix)
			{
				continue;
			}
			if element.disabled() == Some(true) {
				continue;
			}
			let Some(name) = element.path().last().and_then(kit_control) else { continue };
			if !TAKE_NO_KEYS.iter().any(|part| name.contains(part)) && !found.iter().any(|seen| seen.name == name) {
				found.push(Control { name, bounds: element.bounds(), scrolls: in_scroll(element.path()) });
			}
		}
		found
	})
	.unwrap()
}

/// The control the keys are in, the nearest one round the element that has them, and the controls
/// round it.
fn focused_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Vec<String>> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let holder = elements.iter().filter(|element| element.path().iter().any(|id| kit_control(id).is_some()) && element.focused() == Some(true)).max_by_key(|element| element.path().len())?;
		Some(holder.path().iter().rev().filter_map(kit_control).collect())
	})
	.unwrap()
}

/// The control the keys are in.
fn focused(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<String> {
	focused_in(cx, window).and_then(|controls| controls.into_iter().next())
}

fn press(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &str) {
	cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
}

/// Presses Tab until the first control comes round again, and gives the controls in the order
/// reached, each with the controls round it. When `frame` is given, starts from the frame's own
/// keys; otherwise starts from where the keys already are (inside an open dialog).
fn tab_round(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: Option<&gpui_kit::Entity<Frame>>, how_many: usize) -> Vec<(String, Vec<String>)> {
	if let Some(frame) = frame {
		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	}
	let mut reached: Vec<(String, Vec<String>)> = Vec::new();
	for _ in 0..=how_many {
		press(cx, window, "tab");
		let mut controls = focused_in(cx, window).unwrap_or_default().into_iter();
		let at = controls.next().unwrap_or_else(|| "nothing of the kit".to_owned());
		if reached.first().is_some_and(|(first, _)| *first == at) {
			return reached;
		}
		reached.push((at, controls.collect()));
	}
	reached
}

/// Result of walking Tab once around every control in scope.
struct TabWalk {
	controls: Vec<Control>,
	reached: Vec<String>,
	own_keys: Vec<String>,
	breaches: Vec<String>,
}

/// Walks Tab once around `controls_in`, discovers row-own keys shown while their row has the keys,
/// and reports any missed or unexpected controls.
fn walk_controls(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: Option<&gpui_kit::Entity<Frame>>, within: Option<&str>) -> TabWalk {
	let mut controls = controls_in(cx, window, within);
	if controls.is_empty() {
		return TabWalk { controls, reached: Vec::new(), own_keys: Vec::new(), breaches: Vec::new() };
	}
	let round = stops(tab_round(cx, window, frame, 4 * controls.len() + 4));
	// A row's own key shows only while the row or the key has the keys, so it is reached right
	// after its row, inside it, and counts as one of the page's controls.
	let mut own_keys = Vec::new();
	for (at, (name, around)) in round.iter().enumerate() {
		if !controls.iter().any(|seen| seen.name == *name)
			&& at > 0
			&& around.contains(&round[at - 1].0)
			&& let Some(row) = controls.iter().find(|seen| seen.name == round[at - 1].0)
		{
			let (bounds, scrolls) = (row.bounds, row.scrolls);
			controls.push(Control { name: name.clone(), bounds, scrolls });
			own_keys.push(name.clone());
		}
	}
	let reached: Vec<String> = round.into_iter().map(|(name, _)| name).collect();
	let names: Vec<&str> = controls.iter().map(|control| control.name.as_str()).collect();
	let breaches = reach_breach(&names, &reached).into_iter().collect();
	TabWalk { controls, reached, own_keys, breaches }
}

/// The stops of a Tab walk. A control that keeps the keys over back-to-back presses is one stop,
/// as a time field is while Tab walks its hour and minute (Chrome's time input does the same).
fn stops<T>(mut round: Vec<(String, T)>) -> Vec<(String, T)> {
	round.dedup_by(|next, before| next.0 == before.0);
	round
}

/// What is wrong with a Tab walk that `reached` the stops in that order, given the page's control
/// `names`: one missed, one that is no control of the page, or one reached twice.
fn reach_breach(names: &[&str], reached: &[String]) -> Option<String> {
	let missed: Vec<&&str> = names.iter().filter(|name| !reached.iter().any(|at| at == *name)).collect();
	let extra: Vec<&String> = reached.iter().filter(|at| !names.contains(&at.as_str())).collect();
	(!missed.is_empty() || !extra.is_empty() || reached.len() != names.len()).then(|| format!("tab reach: Tab missed {missed:?}, reached {extra:?} that is no control of the page, in {reached:?}"))
}

/// Checks Tab reach on the current frame: every non-disabled control takes the keys, and its focus
/// ring lies inside the window. Returns one breach line per failure.
pub(super) fn check_reach(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<Frame>) -> Vec<String> {
	reach_of(cx, window, Some(frame), None)
}

/// As `check_reach`, for the controls inside an open dialog region such as `"reg:dialog:shortcuts"`.
pub(super) fn check_dialog_reach(cx: &mut HeadlessAppContext, window: AnyWindowHandle, region: &str) -> Vec<String> {
	reach_of(cx, window, None, Some(region))
}

/// Walks Tab once around `controls_in` and checks that every control takes the keys and its focus
/// ring lies inside the window.
fn reach_of(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: Option<&gpui_kit::Entity<Frame>>, within: Option<&str>) -> Vec<String> {
	let mut walk = walk_controls(cx, window, frame, within);
	let (outside, viewport) = cx.update_window(window, |_, window, cx| (cx.look().tokens.ring.outside, window.viewport_size())).unwrap();
	for control in &walk.controls {
		if let Some(breach) = rules::ring_inside_the_window(&control.name, control.bounds, control.scrolls, outside, viewport) {
			walk.breaches.push(breach);
		}
	}
	walk.breaches
}

/// Tab from the top on `place` reaches every control once in reading order, and Shift+Tab from the
/// last walks the same controls back.
fn walks(width: f32, data: fn(i64) -> crate::records::feed::Snapshot, place: Place, prepare: impl FnOnce(&mut HeadlessAppContext, AnyWindowHandle, &gpui_kit::Entity<Frame>)) {
	let (mut cx, window, frame) = open(width, |_| data(clock::now_ms()), place.clone());
	prepare(&mut cx, window, &frame);
	settle(&mut cx, window);
	let walk = walk_controls(&mut cx, window, Some(&frame), None);
	assert!(walk.breaches.is_empty(), "{place:?}: {}", walk.breaches.join("; "));
	// Up and to the left at once is out of reading order, inside the sidebar, the head, the page and
	// Activity alike, and the four come in that order since each is drawn whole before the next.
	let bounds = |name: &String| walk.controls.iter().find(|seen| seen.name == *name).map(|control| control.bounds).unwrap();
	for pair in walk.reached.windows(2) {
		let (from, to) = (bounds(&pair[0]), bounds(&pair[1]));
		let back = to.top() < from.top() - px(SLACK) && to.left() < from.left() - px(SLACK);
		let new_region = region(&pair[0]) != region(&pair[1]);
		assert!(!back || new_region, "{place:?}: Tab went back up from {} to {}", pair[0], pair[1]);
	}
	// The round ended on the first control again, so Shift+Tab goes to the last. Going back, a row
	// has the keys before its own keys show, so Shift+Tab passes them; Tab reaches them from it.
	let ahead: Vec<String> = walk.reached.iter().filter(|name| !walk.own_keys.contains(name)).cloned().collect();
	let mut back: Vec<String> = Vec::new();
	for _ in 0..4 * ahead.len() {
		if back.len() == ahead.len() {
			break;
		}
		press(&mut cx, window, "shift-tab");
		let at = focused(&mut cx, window).unwrap_or_default();
		if back.last() != Some(&at) {
			back.push(at);
		}
	}
	back.reverse();
	assert_eq!(back, ahead, "{place:?}: Shift+Tab did not walk the same way back");
}

#[test]
fn a_control_walking_its_own_parts_is_one_stop_and_a_later_return_still_fails() {
	let names = ["ctl:d:close", "ctl:d:time", "ctl:d:save"];
	let walk = |round: &[&str]| -> Vec<String> { stops(round.iter().map(|name| ((*name).to_owned(), ())).collect()).into_iter().map(|(name, ())| name).collect() };
	let segments = walk(&["ctl:d:close", "ctl:d:time", "ctl:d:time", "ctl:d:save"]);
	assert_eq!(reach_breach(&names, &segments), None, "the hour and minute of one field are one stop");
	let again = walk(&["ctl:d:close", "ctl:d:time", "ctl:d:save", "ctl:d:time"]);
	assert!(reach_breach(&names, &again).is_some(), "a control reached again later is reached twice");
}

/// The part of the frame a control is in, by its id's page part.
fn region(name: &str) -> &str {
	name.split(':').nth(1).unwrap_or_default()
}

#[test]
pub(super) fn tab_reaches_every_control_of_home_once_in_order() {
	walks(1100., views::with_data, Place::Home, |_, _, _| {});
}

#[test]
pub(super) fn tab_reaches_every_control_of_progress_once_in_order() {
	walks(1500., progress_full, Place::Space { id: FULL.into(), page: SpacePage::Progress }, |_, _, _| {});
}

#[test]
pub(super) fn tab_reaches_every_control_of_a_lesson_once_in_order() {
	walks(1500., views::with_data, Place::SavedLesson(super::lesson_fixture::CHAT_ID.into()), |cx, window, frame| lesson_views::prepare(LessonShows::Picked, cx, window, frame));
}

#[test]
pub(super) fn tab_reaches_every_control_of_a_page_not_built_once_in_order() {
	walks(720., views::with_data, Place::Settings, |_, _, _| {});
}

/// How many pixels in the band `outside` the key's top edge, across its middle, are the ring's tone.
fn ring_pixels(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &ElementId, name: &str) -> usize {
	let (bounds, ring) = cx.update_window(window, |_, window, cx| (window.find(key.clone()).bounds(), cx.look().tokens.ring)).unwrap();
	let band = Bounds::from_corners(gpui_kit::point(bounds.left() + px(6.), bounds.top() - ring.outside), gpui_kit::point(bounds.right() - px(6.), bounds.top()));
	let picture = headless::picture(cx, window, name);
	let total = (f32::from(band.size.width) * f32::from(band.size.height) * picture.scale * picture.scale) as usize;
	total - headless::differing(&picture, band, headless::pixel_of(ring.color), 40)
}

#[test]
pub(super) fn the_ring_shows_after_tab_and_not_after_a_click() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Home);
	settle(&mut cx, window);
	let key = ctl("nav", "home");
	click_and_settle(&mut cx, window, key.clone());
	assert_ne!(focused(&mut cx, window).as_deref(), Some("ctl:nav:home"), "a click gave the key the keys");
	assert_eq!(ring_pixels(&mut cx, window, &key, "ring-after-click"), 0, "the ring shows after a click");
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	for _ in 0..20 {
		if focused(&mut cx, window).as_deref() == Some("ctl:nav:home") {
			break;
		}
		press(&mut cx, window, "tab");
	}
	assert_eq!(focused(&mut cx, window).as_deref(), Some("ctl:nav:home"), "Tab did not reach Home");
	settle(&mut cx, window);
	assert!(ring_pixels(&mut cx, window, &key, "ring-after-tab") > 0, "no ring after Tab");
}
