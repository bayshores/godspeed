//! The Tab order, pressed as a learner would: on each page Tab from the top reaches every control
//! once, in reading order, and Shift+Tab walks the same way back. The ring shows after Tab and not
//! after a click.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px};
use gs_base::clock;

use super::lesson_views::{self, LessonShows};
use super::progress_views::{FULL, progress_full};
use super::rules;
use super::screens_graph::prepare_space_graph;
use super::{click_and_settle, open, settle, views};
use crate::frame::Frame;
use crate::headless;
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::pages::{Place, SpacePage};

/// The controls that take no keys, each for its reason: a fact square is reached on the Graph,
/// since a grid of hundreds of squares as Tab stops would make the page's other keys far off; the
/// studied days only show a tooltip, which the pointer alone opens, and take no press.
pub(super) const TAKE_NO_KEYS: [&str; 2] = [":fact-", "ctl:head:studied"];

/// The controls that walk their own parts while they keep the keys, so back-to-back presses in one
/// are one stop: Tab in the deadline's time field walks its hour and then its minute, as Chrome's
/// time input does.
const WALK_THEIR_PARTS: [&str; 1] = ["ctl:deadline-dialog:time"];

/// Less than this up and to the left at once is taken as the same row or column.
const SLACK: f32 = 2.;

fn kit_control(id: &ElementId) -> Option<String> {
	match id {
		ElementId::Name(name) if name.starts_with("ctl:") => Some(name.to_string()),
		_ => None,
	}
}

/// One control the page draws that takes the keys: its id, its bounds, whether it sits inside a
/// scrolling region, and the innermost scroll container's id and visible viewport bounds.
struct Control {
	name: String,
	bounds: Bounds<Pixels>,
	scrolls: bool,
	scroll_box: Option<(ElementId, Bounds<Pixels>)>,
	inset_ring: bool,
}

fn innermost_scroll(path: &[ElementId], scroll_regions: &[(Vec<ElementId>, ElementId, Bounds<Pixels>)]) -> Option<(ElementId, Bounds<Pixels>)> {
	scroll_regions
		.iter()
		.filter(|(scroll_path, _, _)| path.len() > scroll_path.len() && path.starts_with(scroll_path))
		.max_by_key(|(scroll_path, _, _)| scroll_path.len())
		.map(|(_, id, bounds)| (id.clone(), *bounds))
}

/// Every non-disabled control the page draws that takes the keys, in the order of the elements,
/// each once. When `within` is given, only controls inside that region are read.
fn controls_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle, within: Option<&str>) -> Vec<Control> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let region = within.and_then(|name| elements.iter().find(|element| element.path().last().is_some_and(|id| rules::is_region(id, name))).map(|element| element.path().to_vec()));
		let inset_rings: std::collections::HashSet<&str> = elements
			.iter()
			.filter_map(|el| match el.path().last() {
				Some(ElementId::Name(name)) => name.strip_prefix("inset-ring:"),
				_ => None,
			})
			.collect();
		let groups: Vec<&[ElementId]> = elements.iter().filter(|element| element.role() == Some(gpui_kit::Role::RadioGroup)).map(|element| element.path()).collect();
		let sliders: Vec<&[ElementId]> = elements.iter().filter(|element| element.role() == Some(gpui_kit::Role::Slider)).map(|element| element.path()).collect();
		let radios: Vec<(&[ElementId], bool)> =
			elements.iter().filter(|element| element.role() == Some(gpui_kit::Role::RadioButton)).map(|element| (element.path(), element.checked() == Some(true))).collect();
		let scroll_regions: Vec<(Vec<ElementId>, ElementId, Bounds<Pixels>)> = elements
			.iter()
			.filter_map(|element| {
				let last = element.path().last()?;
				matches!(last, ElementId::Name(name) if name.starts_with("reg:scroll:")).then(|| (element.path().to_vec(), last.clone(), element.bounds()))
			})
			.collect();
		let unpainted = unpainted_page(&elements);
		let mut found: Vec<Control> = Vec::new();
		for element in &elements {
			if let Some(prefix) = &region
				&& !element.path().starts_with(prefix)
			{
				continue;
			}
			if element.disabled() == Some(true) || unpainted.as_ref().is_some_and(|page| element.path().contains(page)) {
				continue;
			}
			if sliders.iter().any(|slider| element.path().len() > slider.len() && element.path().starts_with(slider)) {
				continue;
			}
			// A list box's options are walked with the arrows from the field that keeps the keys.
			if element.role() == Some(gpui_kit::Role::ListBoxOption) {
				continue;
			}
			if element.role() == Some(gpui_kit::Role::RadioButton) {
				let group = groups.iter().find(|group| element.path().starts_with(group));
				let mates: Vec<&(&[ElementId], bool)> = radios.iter().filter(|(path, _)| group.is_some_and(|group| path.starts_with(group)) || *path == element.path()).collect();
				let picked: Vec<bool> = mates.iter().map(|(_, picked)| *picked).collect();
				let at = mates.iter().position(|(path, _)| *path == element.path()).unwrap_or(0);
				if !radio_stop(&picked, at) {
					continue;
				}
			}
			let Some(name) = element.path().last().and_then(kit_control) else { continue };
			if !TAKE_NO_KEYS.iter().any(|part| name.contains(part)) && !found.iter().any(|seen| seen.name == name) {
				let inset_ring = inset_rings.contains(name.as_str());
				let scroll_box = innermost_scroll(element.path(), &scroll_regions);
				found.push(Control { name, bounds: element.bounds(), scrolls: scroll_box.is_some(), scroll_box, inset_ring });
			}
		}
		found
	})
	.unwrap()
}

/// The space page's scroll while the open file hides it whole: laid out but not painted, its keys
/// bind no focus and Tab reaches none of them.
fn unpainted_page(elements: &[gpui_kit::test::ElementSnapshot]) -> Option<ElementId> {
	let page = crate::kit::space_page::PAGE;
	let mark = format!("reg:{page}:{}", crate::kit::space_page::HIDDEN_UNDER_FILE);
	if !elements.iter().any(|element| element.path().last().is_some_and(|id| rules::is_region(id, &mark))) {
		return None;
	}
	elements.iter().find_map(|element| element.path().last().filter(|id| rules::is_region(id, &format!("reg:scroll:{page}"))).cloned())
}

/// The control the keys are in, the nearest one round the element that has them, and the controls
/// round it.
fn focused_in(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Option<Vec<String>> {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let unpainted = unpainted_page(&elements);
		let holder = elements
			.iter()
			.filter(|element| !unpainted.as_ref().is_some_and(|page| element.path().contains(page)) && element.path().iter().any(|id| kit_control(id).is_some()) && element.focused() == Some(true)).max_by_key(|element| element.path().len())?;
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
fn tab_round(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: Option<&gpui_kit::Entity<Frame>>, how_many: usize) -> Round<Vec<String>> {
	if let Some(frame) = frame {
		cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	}
	let mut round = Round { stops: Vec::new(), back: false };
	for _ in 0..=how_many {
		press(cx, window, "tab");
		let mut controls = focused_in(cx, window).unwrap_or_default().into_iter();
		let at = controls.next().unwrap_or_else(|| "nothing of the kit".to_owned());
		if round.take(at, controls.collect()) {
			break;
		}
	}
	round
}

/// A Tab round as it is pressed: the stops in order, each with what the caller keeps of it, and
/// whether the keys came back to the first stop.
struct Round<T> {
	stops: Vec<(String, T)>,
	back: bool,
}

impl<T> Round<T> {
	/// Takes the next stop the keys reached, and says whether the round has come back to its first.
	/// The first comes back once the keys have left it, or at once when it is the only stop; a
	/// control that walks its own parts holds the keys for several presses as one stop.
	fn take(&mut self, at: String, around: T) -> bool {
		if let Some((first, _)) = self.stops.first()
			&& *first == at
			&& (self.stops.iter().any(|(name, _)| name != first) || !walks_its_parts(first))
		{
			self.back = true;
			return true;
		}
		if !(self.stops.last().is_some_and(|(last, _)| *last == at) && walks_its_parts(&at)) {
			self.stops.push((at, around));
		}
		false
	}

	/// What is wrong with the round, given the page's control `names`: the keys never came back to
	/// the first stop (held in a trap), or a control missed, one that is no control of the page,
	/// or one reached twice.
	fn breaches(&self, names: &[&str]) -> Vec<String> {
		let reached: Vec<String> = self.stops.iter().map(|(name, _)| name.clone()).collect();
		let held = (!self.back).then(|| format!("tab reach: Tab never came back to the first control, held after {:?}", reached.last()));
		held.into_iter().chain(reach_breach(names, &reached)).collect()
	}
}

/// Whether the radio `at` of a group whose radios are `picked` or not is the group's one Tab stop:
/// its picked radio, or its first when none is picked, as in a browser, where the arrows move the
/// pick.
fn radio_stop(picked: &[bool], at: usize) -> bool {
	match picked.iter().position(|&is| is) {
		Some(chosen) => chosen == at,
		None => at == 0,
	}
}

fn walks_its_parts(name: &str) -> bool {
	WALK_THEIR_PARTS.contains(&name)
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
	let round = tab_round(cx, window, frame, 4 * controls.len() + 4);
	// A row's own key shows only while the row or the key has the keys, so it is reached right
	// after its row, inside it or beside it, and counts as one of the page's controls.
	let mut own_keys = Vec::new();
	for (at, (name, around)) in round.stops.iter().enumerate() {
		if !controls.iter().any(|seen| seen.name == *name)
			&& at > 0
			&& (around.contains(&round.stops[at - 1].0) || beside_its_row(&round.stops[at - 1].0, name))
			&& let Some(row) = controls.iter().find(|seen| seen.name == round.stops[at - 1].0)
		{
			let (bounds, scrolls, scroll_box, inset_ring) = (row.bounds, row.scrolls, row.scroll_box.clone(), row.inset_ring);
			controls.push(Control { name: name.clone(), bounds, scrolls, scroll_box, inset_ring });
			own_keys.push(name.clone());
		}
	}
	let names: Vec<&str> = controls.iter().map(|control| control.name.as_str()).collect();
	let breaches = round.breaches(&names);
	let reached: Vec<String> = round.stops.into_iter().map(|(name, _)| name).collect();
	TabWalk { controls, reached, own_keys, breaches }
}

/// Whether `key` is a key of the row `row` drawn beside it, not inside it: on the same page, it
/// names the same thing after its own kind, as `ctl:sidebar:more-f1` does for `ctl:sidebar:file-f1`.
fn beside_its_row(row: &str, key: &str) -> bool {
	let thing = |name: &str| name.rsplit_once(':').and_then(|(page, kind_and_thing)| Some((page.to_owned(), kind_and_thing.split_once('-')?.1.to_owned())));
	thing(row).is_some_and(|row| Some(&row) == thing(key).as_ref())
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
		let margin = if control.inset_ring { px(0.) } else { outside };
		if let Some(breach) = rules::ring_inside_the_window(&control.name, control.bounds, control.scrolls, margin, viewport) {
			walk.breaches.push(breach);
		}
	}
	walk.breaches
}

/// Tab from the top on `place` reaches every control once in reading order, and Shift+Tab from the
/// last walks the same controls back. Returns the reached control ids in order.
fn walks(width: f32, data: fn(i64) -> crate::records::feed::Snapshot, place: Place, prepare: impl FnOnce(&mut HeadlessAppContext, AnyWindowHandle, &gpui_kit::Entity<Frame>)) -> Vec<String> {
	let (mut cx, window, frame) = open(width, |_| data(clock::now_ms()), place.clone());
	prepare(&mut cx, window, &frame);
	settle(&mut cx, window);
	let walk = walk_controls(&mut cx, window, Some(&frame), None);
	assert!(walk.breaches.is_empty(), "{place:?}: {}", walk.breaches.join("; "));
	// Up and to the left at once is out of reading order, inside the sidebar, the head and the page
	// alike, and the three come in that order since each is drawn whole before the next.
	// When leaving a scroll viewport for a sibling outside it (such as an in-stream check card
	// scrolled below the viewport to the pinned foot composer beneath it), clamp the scrolled
	// control's vertical edge to its viewport so scroll-overflow coordinates never masquerade as
	// an upward jump.
	let control_of = |name: &String| walk.controls.iter().find(|seen| seen.name == *name).unwrap();
	for pair in walk.reached.windows(2) {
		let (from_c, to_c) = (control_of(&pair[0]), control_of(&pair[1]));
		let same_scroll = from_c.scroll_box.as_ref().map(|(id, _)| id) == to_c.scroll_box.as_ref().map(|(id, _)| id);
		let clamp_top = |c: &Control| match &c.scroll_box {
			Some((_, sb)) if !same_scroll => c.bounds.top().max(sb.top()).min(sb.bottom()),
			_ => c.bounds.top(),
		};
		let back = clamp_top(to_c) < clamp_top(from_c) - px(SLACK) && to_c.bounds.left() < from_c.bounds.left() - px(SLACK);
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
		if back.last() != Some(&at) || !walks_its_parts(&at) {
			back.push(at);
		}
	}
	back.reverse();
	assert_eq!(back, ahead, "{place:?}: Shift+Tab did not walk the same way back");
	walk.reached
}

#[test]
fn a_key_beside_a_row_is_its_own_only_when_it_names_the_same_thing() {
	assert!(beside_its_row("ctl:sidebar:file-f1", "ctl:sidebar:more-f1"), "a row's ··· beside it is its own key");
	assert!(!beside_its_row("ctl:sidebar:file-f1", "ctl:sidebar:more-f2"), "another row's ··· is not this row's key");
	assert!(!beside_its_row("ctl:head:menu", "ctl:sidebar:more-f1"), "a key after an unrelated control is no row's key");
}

#[test]
fn only_a_control_that_walks_its_parts_is_one_stop_and_a_trap_or_a_second_stop_fails() {
	const TIME: &str = "ctl:deadline-dialog:time";
	let names = ["ctl:d:close", TIME, "ctl:d:save"];
	let walked = |presses: &[&str]| {
		let mut round = Round { stops: Vec::new(), back: false };
		for at in presses {
			if round.take((*at).to_owned(), ()) {
				break;
			}
		}
		round.breaches(&names)
	};
	assert!(walked(&["ctl:d:close", TIME, TIME, "ctl:d:save", "ctl:d:close"]).is_empty(), "the hour and minute of the time field are one stop");
	assert!(walked(&[TIME, TIME, "ctl:d:close", "ctl:d:save", TIME]).is_empty(), "a time field that comes first is one stop and ends the round");
	assert!(!walked(&["ctl:d:close", TIME, "ctl:d:save", TIME, "ctl:d:close"]).is_empty(), "a control reached again later is reached twice");
	assert!(!walked(&["ctl:d:close", TIME, "ctl:d:save", "ctl:d:save", "ctl:d:close"]).is_empty(), "a second stop inside a control is a second stop");
	assert!(!walked(&["ctl:d:close", TIME, "ctl:d:save", "ctl:d:save", "ctl:d:save", "ctl:d:save"]).is_empty(), "keys held in the last control never come back");
}

#[test]
fn a_radio_group_is_one_stop_at_its_picked_radio_or_its_first_when_none_is_picked() {
	assert_eq!((0..3).map(|at| radio_stop(&[false, true, false], at)).collect::<Vec<_>>(), [false, true, false]);
	assert_eq!((0..3).map(|at| radio_stop(&[false, false, false], at)).collect::<Vec<_>>(), [true, false, false]);
}

/// The part of the frame a control is in, by its id's page part.
fn region(name: &str) -> &str {
	name.split(':').nth(1).unwrap_or_default()
}

#[test]
pub(super) fn tab_reaches_every_control_of_progress_once_in_order() {
	walks(1500., progress_full, Place::Space { id: FULL.into(), page: SpacePage::Progress }, |_, _, _| {});
}

#[test]
pub(super) fn tab_reaches_every_control_of_a_lesson_once_in_order() {
	let reached = walks(1500., views::with_data, Place::SavedLesson(super::lesson_fixture::CHAT_ID.into()), |cx, window, frame| {
		lesson_views::prepare(LessonShows::Picked, cx, window, frame);
	});
	for expected in [
		"ctl:lesson:choice-0",
		"ctl:lesson:sure-1",
		"ctl:lesson:skip",
		"ctl:lesson:answer",
		"ctl:lesson:writing",
		"ctl:ow-right:tab-plan",
		"ctl:ow-right:tab-deadlines",
		"ctl:lesson:plan-toggle-compact",
	] {
		assert!(reached.iter().any(|id| id == expected), "Tab on lesson skipped {expected}; reached {reached:?}");
	}
}

#[test]
pub(super) fn tab_reaches_every_control_of_settings_once_in_order() {
	walks(720., views::with_data, Place::Settings, |_, _, _| {});
}

/// How many pixels are the ring's tone in the ring's band along the key's top edge: inside the key
/// for an `inset` ring, outside it for the ring most keys have.
fn ring_pixels(cx: &mut HeadlessAppContext, window: AnyWindowHandle, key: &ElementId, inset: bool, name: &str) -> usize {
	let (bounds, ring) = cx.update_window(window, |_, window, cx| (window.find(key.clone()).bounds(), cx.look().tokens.ring)).unwrap();
	let top = if inset { bounds.top() } else { bounds.top() - ring.outside };
	let band = Bounds::from_corners(gpui_kit::point(bounds.left() + px(6.), top), gpui_kit::point(bounds.right() - px(6.), top + ring.width));
	let picture = headless::picture(cx, window, name);
	let total = (f32::from(band.size.width) * f32::from(band.size.height) * picture.scale * picture.scale) as usize;
	total - headless::differing(&picture, band, headless::pixel_of(ring.color), 40)
}

/// Presses Tab from the top of the page until the control `name` has the keys, and lets its ring
/// come in.
fn tab_to(cx: &mut HeadlessAppContext, window: AnyWindowHandle, frame: &gpui_kit::Entity<Frame>, name: &str) {
	cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.take_keys(window, cx))).unwrap();
	for _ in 0..40 {
		if focused(cx, window).as_deref() == Some(name) {
			break;
		}
		press(cx, window, "tab");
	}
	assert_eq!(focused(cx, window).as_deref(), Some(name), "Tab did not reach {name}");
	settle(cx, window);
}

#[test]
pub(super) fn the_ring_shows_after_tab_and_not_after_a_click() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let (key, name) = (ctl("nav", "space-spc_prob"), "ctl:nav:space-spc_prob");
	click_and_settle(&mut cx, window, key.clone());
	assert_ne!(focused(&mut cx, window).as_deref(), Some(name), "a click gave the key the keys");
	assert_eq!(ring_pixels(&mut cx, window, &key, true, "ring-after-click"), 0, "the ring shows after a click");
	tab_to(&mut cx, window, &frame, name);
	assert!(ring_pixels(&mut cx, window, &key, true, "ring-after-tab") > 0, "no ring after Tab");
}

/// The room of a word in the top bar cuts it only while the word comes, goes or grows: at rest the
/// ring round it, which lies outside the key, shows along its side and not only at its corners.
#[test]
fn the_ring_round_a_word_of_the_bar_is_not_cut_by_its_room() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	let key = ctl("head", "space-graph");
	assert_eq!(ring_pixels(&mut cx, window, &key, false, "bar-word-ring-before-tab"), 0, "the ring shows before Tab");
	tab_to(&mut cx, window, &frame, "ctl:head:space-graph");
	assert!(ring_pixels(&mut cx, window, &key, false, "bar-word-ring-after-tab") > 0, "the word's room cuts the ring round it");
}

#[test]
fn the_ring_round_a_key_of_the_graphs_foot_is_not_cut_by_its_room() {
	let (mut cx, window, frame) = open(1100., |_| views::with_data(clock::now_ms()), Place::Space { id: "spc_prob".into(), page: SpacePage::Graph });
	prepare_space_graph(&mut cx, window, &frame);
	let key = ctl("graph", "all-spaces");
	assert_eq!(ring_pixels(&mut cx, window, &key, false, "graph-foot-ring-before-tab"), 0, "the ring shows before Tab");
	tab_to(&mut cx, window, &frame, "ctl:graph:all-spaces");
	assert!(ring_pixels(&mut cx, window, &key, false, "graph-foot-ring-after-tab") > 0, "the key's room cuts the ring round it");
}
