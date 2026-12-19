//! The rows of a list that come and go in their rooms (`Presence`). A row new to a list that was
//! already drawn comes from nothing: its room opens and then it fades in. A row that has left the
//! list stays where it stood, not shown, until it has faded and its room has closed. In one change
//! the rows that go fade first; then the rooms that shut and the rooms that open do so together on
//! one curve, so a row that stays moves one way only. Rows are told
//! apart by their id across the whole list, so a row that moves inside it is drawn once, and it
//! glides from the place it stood to its new place while the rows between make room (under Reduce
//! Motion, it fades in at its new place).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{AnyElement, App, ElementId, Pixels, SharedString, Window, px};

use super::Travel;
use super::moment::Moment;
use super::room::Presence;
use crate::derive::leaving_rows::with_leaving;
use crate::look::moves::{Curve, Move};

/// The room named `id`. One that `arrives` is asked for once with nothing shown first, so it comes
/// from nothing rather than appearing at rest.
pub(crate) fn enter(id: &ElementId, shown: bool, arrives: bool, window: &mut Window, cx: &mut App) -> Presence {
	if arrives {
		Presence::of(id, false, window, cx);
	}
	Presence::of(id, shown, window, cx)
}

/// As `enter`, for a row of a list in its change (`Presence::in_list`).
fn enter_in_list(id: &ElementId, shown: bool, arrives: bool, change: (bool, bool), window: &mut Window, cx: &mut App) -> Presence {
	if arrives {
		Presence::in_list(id, false, change, window, cx);
	}
	Presence::in_list(id, shown, change, window, cx)
}

/// The ids drawn on the frame before under `state`, or `None` on the first frame (or once the state
/// lapsed, so a page shown again stands at rest), and `ids` kept for the next. An id that is not
/// among them has just come.
pub(crate) fn drawn_last_frame(state: &str, ids: Vec<SharedString>, window: &mut Window, cx: &mut App) -> Option<Vec<SharedString>> {
	let kept = window.use_keyed_state(ElementId::Name(format!("{state}:drawn").into()), cx, |_, _| None::<Vec<SharedString>>);
	kept.update(cx, |kept, _| kept.replace(ids))
}

/// One line of a list that comes and goes in a room of its own, `gap` under the list's gap: the
/// room is asked for while `shown`, and `build` makes the line while it is drawn (none while it
/// has nothing to show). `moving` is set while the line comes or goes.
pub(crate) fn room_line(
	id: &ElementId,
	shown: bool,
	gap: Pixels,
	moving: &Cell<bool>,
	build: impl FnOnce(&mut Window, &mut App) -> Option<AnyElement>,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let room = Presence::of(id, shown, window, cx);
	moving.set(moving.get() || room.moving());
	if !room.drawn() {
		return None;
	}
	let line = build(window, cx)?;
	room.row(id, gap, line, window, cx)
}

/// One row of a list as `listed` draws it.
pub(crate) struct Slot<T> {
	pub(crate) row: T,
	/// Whether the row is in the list now and its group is open: not leaving.
	pub(crate) shown: bool,
	pub(crate) room: Presence,
	/// How open its room is, 0 to 1, for a list that works out where rows stand from their heights.
	pub(crate) share: f32,
}

/// The rows of one space's list as last drawn, each with whether it was drawn (a row in a shut group
/// is in the list but not drawn).
type Kept<T> = (SharedString, Rc<Vec<(T, bool)>>);

/// The rows of a list to draw, in order, each with its room: those of `now` that are `wanted` (the
/// other rows of `now` are in the list but not drawn, as the files of a shut group) and the rows
/// drawn last frame that have left it, until their room has closed. `key` tells a row's id.
/// Nothing leaves or arrives on a layer a switch sends away (not `live`) or when `scope` (the
/// space) is not the one drawn last frame. `moving` is set while a row comes or goes. A list that is
/// `passing` glides its rows to a new order even when rows come or go with it.
pub(crate) fn listed<T: Clone + 'static>(
	(state, scope, live, passing): (&str, &SharedString, bool, bool),
	now: &[(&T, bool)],
	key: impl Fn(&T) -> SharedString,
	room_id: impl Fn(&SharedString) -> ElementId,
	moving: &Cell<bool>,
	window: &mut Window,
	cx: &mut App,
) -> Vec<Slot<T>> {
	let last = window.use_keyed_state(ElementId::Name(format!("{state}:listed").into()), cx, |_, _| Kept::<T>::default());
	let was: Option<Rc<Vec<(T, bool)>>> = live.then(|| last.read(cx)).filter(|last| &last.0 == scope).map(|last| last.1.clone());
	let was_rows: &[(T, bool)] = was.as_deref().map_or(&[], Vec::as_slice);
	let was_keys: Vec<SharedString> = was_rows.iter().map(|(row, _)| key(row)).collect();
	let now_keys: Vec<SharedString> = now.iter().map(|(row, _)| key(row)).collect();
	let before: HashMap<&SharedString, usize> = was_keys.iter().enumerate().map(|(at, key)| (key, at)).collect();

	let order = with_leaving(&was_keys, &now_keys, |one, other| one == other);
	// While a row that is going still fades, no room opens or shuts: they do so together after.
	let unwanted: HashSet<SharedString> = now.iter().filter(|(_, wanted)| !wanted).map(|(row, _)| key(row)).collect();
	let coming = order.iter().any(|(id, here)| *here && !unwanted.contains(id) && (!before.get(id).is_some_and(|at| was_rows[*at].1) || Presence::filling(&room_id(id), window, cx)));
	let hold = order.iter().any(|(id, here)| (!here || unwanted.contains(id)) && before.contains_key(id) && Presence::fading(&room_id(id), window, cx));
	let mut slots = Vec::new();
	let mut ids = Vec::new();
	let mut kept: Vec<(&T, SharedString, bool)> = Vec::new();
	let mut next = 0;
	for (id, here) in order {
		let earlier = before.get(&id).map(|at| &was_rows[*at]);
		let (row, wanted) = if here {
			next += 1;
			let (row, wanted) = now[next - 1];
			(row, wanted)
		} else {
			let Some((row, drawn)) = earlier else { continue };
			if !drawn {
				continue;
			}
			(row, false)
		};
		let drawn_before = earlier.is_some_and(|(_, drawn)| *drawn);
		if !wanted && !drawn_before {
			kept.push((row, id, false));
			continue;
		}
		let arrives = wanted && was.is_some() && !drawn_before;
		let room = enter_in_list(&room_id(&id), wanted, arrives, (hold, coming), window, cx);
		moving.set(moving.get() || room.moving());
		if room.drawn() {
			ids.push(id.clone());
		}
		if here || room.drawn() {
			kept.push((row, id, room.drawn()));
		}
		if room.drawn() {
			slots.push(Slot { row: row.clone(), shown: wanted, room, share: room.room });
		}
	}
	if live {
		// Stored as drawn each frame, so a row that leaves is drawn as it last stood.
		let rows = Rc::new(kept.into_iter().map(|(row, _, drawn)| (row.clone(), drawn)).collect());
		last.update(cx, |last, _| *last = (scope.clone(), rows));
	}
	// Rows that cross while others come and go pass over one another and over the rooms those open, which
	// only a list that says so (`passing`) lets them do.
	let keys = (live && was.is_some()).then_some((was_keys.as_slice(), now_keys.as_slice())).filter(|(was, now)| passing || was.iter().collect::<HashSet<_>>() == now.iter().collect());
	if glide_reordered(state, keys, &ids, &room_id, &mut slots, window, cx) {
		moving.set(true);
	}
	slots
}

/// Where each row of `order` that takes room stands: the room the rows before it take.
fn tops<'a>(order: impl Iterator<Item = &'a SharedString>, take: &HashMap<&SharedString, f32>) -> HashMap<&'a SharedString, f32> {
	let mut above = 0.;
	let mut tops = HashMap::new();
	for id in order {
		if let Some(take) = take.get(id) {
			tops.insert(id, above);
			above += take;
		}
	}
	tops
}

/// A reorder's glide. Slower than a box's, as the rows the moving one passes shift by it while rooms
/// open and close, and no row may move more than 0.15 of its way in a frame.
const TURN: Move = Move::ms(320, Curve::EASE_OUT);

/// How far each row stands from where its place in the list puts it while the list glides to a new
/// order: the shifts set when the order last changed, when that glide began, and the shifts drawn
/// on the last frame.
#[derive(Default)]
struct Reorder {
	offsets: HashMap<SharedString, f32>,
	began: Option<Moment>,
	shown: HashMap<SharedString, f32>,
}

/// The rows of a list that stand in another order than last frame glide from where they stood: each
/// is shifted by the room that the rows it passed take, and the shift goes to nothing. A change of
/// order on the way carries on from the shifts drawn, so nothing jumps. `keys` are the keys of last
/// frame's rows and this frame's, none when last frame's rows do not count; `ids` are the ids of
/// `slots`. Whether any row is still on its way.
fn glide_reordered<T>(
	state: &str,
	keys: Option<(&[SharedString], &[SharedString])>,
	ids: &[SharedString],
	room_id: &impl Fn(&SharedString) -> ElementId,
	slots: &mut [Slot<T>],
	window: &mut Window,
	cx: &mut App,
) -> bool {
	let reorder = window.use_keyed_state(ElementId::Name(format!("{state}:reorder").into()), cx, |_, _| Reorder::default());
	if let Some((was_keys, now_keys)) = keys {
		let (in_was, in_now): (HashSet<&SharedString>, HashSet<&SharedString>) = (was_keys.iter().collect(), now_keys.iter().collect());
		// Rows that come or go take their rooms; only the rows in both lists pass one another.
		if !was_keys.iter().filter(|key| in_now.contains(key)).eq(now_keys.iter().filter(|key| in_was.contains(key))) {
			// Where each row stood in the old order and stands in the new, by the room the rows before it take now.
			let take: HashMap<&SharedString, f32> = ids
				.iter()
				.zip(slots.iter())
				.filter(|(id, _)| in_was.contains(id))
				.map(|(id, slot)| (id, f32::from(Presence::pitch(&room_id(id), window, cx)) * slot.room.room))
				.collect();
			let (was_top, now_top) = (tops(was_keys.iter(), &take), tops(ids.iter(), &take));
			let now = Moment::now(cx);
			reorder.update(cx, |reorder, _| {
				let offsets = ids.iter().map(|id| {
					let passed = was_top.get(id).zip(now_top.get(id)).map_or(0., |(was, now)| was - now);
					(id.clone(), passed + reorder.shown.get(id).copied().unwrap_or(0.))
				});
				reorder.offsets = offsets.collect();
				reorder.began = Some(now);
			});
		}
	}
	let Some(began) = reorder.read(cx).began else {
		return false;
	};
	let share = 1. - began.at(TURN, Duration::ZERO, Travel::Tone, window, cx);
	if share <= 0. {
		reorder.update(cx, |reorder, _| {
			reorder.began = None;
			reorder.offsets.clear();
			reorder.shown.clear();
		});
		return false;
	}
	let shifts: Vec<f32> = ids.iter().map(|id| reorder.read(cx).offsets.get(id).copied().unwrap_or(0.)).collect();
	let furthest = shifts.iter().fold(0_f32, |most, shift| most.max(shift.abs()));
	let reduced = cx.reduce_motion();
	for (slot, shift) in slots.iter_mut().zip(&shifts) {
		// Reduce Motion: no travel; the row that went furthest fades in at its new place.
		slot.room = if reduced { slot.room.moved(px(0.), if shift.abs() + 0.5 >= furthest && furthest > 0.5 { 1. - share } else { 1. }) } else { slot.room.moved(px(shift * share), 1.) };
	}
	let shown = if reduced { HashMap::new() } else { ids.iter().cloned().zip(shifts.iter().map(|shift| shift * share)).collect() };
	reorder.update(cx, |reorder, _| reorder.shown = shown);
	true
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use gpui_kit::component::v_flex;
	use gpui_kit::prelude::*;
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::{Look, quiet};

	/// A row as last drawn: its id, words, whether it is shown, its shift and its blend.
	type Seen = (String, String, bool, f32, f32);

	/// A list of (id, words) that draws each row in its room as `listed` gives them.
	struct List {
		rows: Vec<(&'static str, &'static str)>,
		passing: bool,
		seen: Vec<Seen>,
	}

	fn room_id(key: &SharedString) -> ElementId {
		ElementId::Name(format!("room:test:{key}").into())
	}

	impl Render for List {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let now: Vec<(&(&'static str, &'static str), bool)> = self.rows.iter().map(|row| (row, true)).collect();
			let slots = listed(("test", &SharedString::new_static("list"), true, self.passing), &now, |row| SharedString::from(row.0), room_id, &Cell::new(false), window, cx);
			self.seen = slots.iter().map(|slot| (slot.row.0.to_owned(), slot.row.1.to_owned(), slot.shown, f32::from(slot.room.shift), slot.room.blend)).collect();
			let rows: Vec<_> = slots.iter().filter_map(|slot| slot.room.row(&room_id(&SharedString::from(slot.row.0)), px(2.), div().h(px(30.)).into_any_element(), window, cx)).collect();
			v_flex().w_full().children(rows)
		}
	}

	fn draw(cx: &mut gpui_kit::VisualTestContext) {
		cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
		});
	}

	fn list(cx: &mut TestAppContext, reduce_motion: bool) -> (gpui_kit::Entity<List>, &mut gpui_kit::VisualTestContext) {
		cx.update(|cx| {
			cx.set_global(Look { tokens: quiet::tokens(), moves: quiet::moves(), backdrop: crate::look::ground::Backdrop::fog_start(), leaving: None });
			cx.set_reduce_motion(reduce_motion);
		});
		let (view, cx) = cx.add_window_view(|_, _| List { rows: vec![("a", "first"), ("b", "second"), ("c", "third")], passing: false, seen: Vec::new() });
		for _ in 0..4 {
			draw(cx);
		}
		(view, cx)
	}

	/// The rows as the frame after `change` and each of `frames` more of the window's draw them.
	fn frames_after(view: &gpui_kit::Entity<List>, cx: &mut gpui_kit::VisualTestContext, frames: usize, change: impl FnOnce(&mut Vec<(&'static str, &'static str)>)) -> Vec<Vec<Seen>> {
		view.update(cx, |list, _| change(&mut list.rows));
		draw(cx);
		let mut film = vec![view.read_with(cx, |list, _| list.seen.clone())];
		for _ in 0..frames {
			cx.executor().advance_clock(Duration::from_micros(8_333));
			if cx.update(|window, cx| window.simulate_next_frame(cx)) > 0 {
				cx.update(|window, cx| {
					window.draw(cx).clear(cx);
				});
			}
			film.push(view.read_with(cx, |list, _| list.seen.clone()));
		}
		film
	}

	/// A row whose words changed while it stayed, and then leaves, fades as it last stood.
	#[gpui_kit::test]
	fn a_row_that_leaves_shows_the_words_it_last_had(cx: &mut TestAppContext) {
		let (view, cx) = list(cx, false);
		view.update(cx, |list, _| list.rows[0].1 = "renamed");
		draw(cx);
		draw(cx);
		let film = frames_after(&view, cx, 80, |rows| {
			rows.remove(0);
		});
		let leaving = film[0].iter().find(|row| row.0 == "a").expect("the row that left was not kept while it faded");
		assert_eq!((leaving.1.as_str(), leaving.2), ("renamed", false), "a leaving row shows other words than its last");
	}

	/// A row that moves up the list glides from the place it stood, and the rows it passes make
	/// room as it goes: no frame moves a row by more than a third of its way.
	#[gpui_kit::test]
	fn a_row_that_changes_place_glides_to_its_new_place_and_the_rows_it_passes_make_room(cx: &mut TestAppContext) {
		let (view, cx) = list(cx, false);
		let film = frames_after(&view, cx, 80, |rows| rows.rotate_right(1));
		let shift = |frame: usize, id: &str| film[frame].iter().find(|row| row.0 == id).map(|row| row.3).unwrap_or_default();
		// Each row is 30 points high with a 2 point gap; the third goes to the top, the others down one.
		assert!((shift(0, "c") - 64.).abs() < 1., "the moved row did not start where it stood: {}", shift(0, "c"));
		assert!((shift(0, "a") + 32.).abs() < 1. && (shift(0, "b") + 32.).abs() < 1., "the rows it passed did not start where they stood");
		let steps = film.windows(2).map(|pair| (0..3).map(|at| (pair[0][at].3 - pair[1][at].3).abs()).fold(0., f32::max)).fold(0., f32::max);
		assert!(steps < 64. / 3., "a row moved {steps:.1} points in one frame");
		assert!(["a", "b", "c"].iter().all(|id| shift(film.len() - 1, id) == 0.), "a row did not come to its place");
	}

	/// Under Reduce Motion, nothing travels and the row that changed place fades in.
	#[gpui_kit::test]
	fn under_reduce_motion_a_row_that_changes_place_fades_in_there(cx: &mut TestAppContext) {
		let (view, cx) = list(cx, true);
		let film = frames_after(&view, cx, 80, |rows| rows.rotate_right(1));
		assert!(film.iter().all(|frame| frame.iter().all(|row| row.3 == 0.)), "a row travelled under Reduce Motion");
		let blend = |frame: usize| film[frame].iter().find(|row| row.0 == "c").map(|row| row.4).unwrap_or(1.);
		assert!(blend(0) < 0.9, "the moved row did not start fading in: {}", blend(0));
		assert!(film.windows(2).all(|pair| pair[1].iter().find(|row| row.0 == "c").map(|row| row.4) >= pair[0].iter().find(|row| row.0 == "c").map(|row| row.4)), "the moved row faded out again");
		assert_eq!(blend(film.len() - 1), 1., "the moved row did not come whole");
	}

	/// Where each row stands on a frame, counted from the top: its place in the list and its shift.
	fn standing(frame: &[Seen], id: &str) -> f32 {
		let at = frame.iter().position(|row| row.0 == id).unwrap_or_default();
		at as f32 * 32. + frame[at].3
	}

	/// A list that is `passing` glides a row that changes place even as another row comes; one that
	/// is not moves it at once.
	#[gpui_kit::test]
	fn a_passing_list_glides_a_row_that_changes_place_as_another_comes(cx: &mut TestAppContext) {
		for passing in [true, false] {
			let (view, cx) = list(cx, false);
			view.update(cx, |list, _| list.passing = passing);
			let film = frames_after(&view, cx, 80, |rows| {
				rows.rotate_right(1);
				rows.push(("d", "fourth"));
			});
			let start = film[0].iter().find(|row| row.0 == "c").map(|row| row.3).unwrap_or_default();
			assert_eq!(start > 40., passing, "the moved row's shift was {start} with passing {passing}");
		}
	}

	/// A change of order while the rows are still gliding carries on from where they are drawn:
	/// no row jumps on the frame of the second change, and the rows keep moving on every frame
	/// until they are in their places.
	#[gpui_kit::test]
	fn a_change_of_order_on_the_way_carries_on_from_where_the_rows_are(cx: &mut TestAppContext) {
		let (view, cx) = list(cx, false);
		let first = frames_after(&view, cx, 6, |rows| rows.rotate_right(1));
		let second = frames_after(&view, cx, 3, |rows| rows.rotate_right(1));
		let before_second = first.last().expect("a frame");
		for id in ["a", "b", "c"] {
			let step = (standing(&second[0], id) - standing(before_second, id)).abs();
			assert!(step < 16., "row {id} jumped {step:.1} points when the order changed on the way");
		}
		for at in 0..3 {
			let moved = ["a", "b", "c"].iter().map(|id| (standing(&second[at + 1], id) - standing(&second[at], id)).abs()).fold(0., f32::max);
			assert!(moved > 0.01, "no row moved on frame {} after the second change", at + 1);
		}
		// A third change 3 frames later also carries on with no jump and no stall until landing.
		let third = frames_after(&view, cx, 80, |rows| rows.rotate_left(1));
		let before_third = second.last().expect("a frame");
		for id in ["a", "b", "c"] {
			let step = (standing(&third[0], id) - standing(before_third, id)).abs();
			assert!(step < 16., "row {id} jumped {step:.1} points on the third change");
		}
		let landed = third.iter().position(|frame| frame.iter().all(|row| row.3.abs() < 0.5)).expect("the rows never came to their places");
		assert!(landed > 10, "the rows were in their places after {landed} frames");
		for at in 0..landed {
			let moved = ["a", "b", "c"].iter().map(|id| (standing(&third[at + 1], id) - standing(&third[at], id)).abs()).fold(0., f32::max);
			assert!(moved > 0.01, "no row moved on frame {} of {landed} while they glided to their places", at + 1);
		}
		// At rest, no further frames are requested.
		let asked = cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx)
		});
		assert_eq!(asked, 0, "the list still asks for frames after landing");
	}
}
