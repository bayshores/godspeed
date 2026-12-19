//! The rows of a list that come and go in their rooms (`Room`). A row new to a list that was
//! already drawn comes from nothing: its room opens and then it fades in. A row that has left the
//! list stays where it stood, not shown, until it has faded and its room has closed. Rows are told
//! apart by their id across the whole list, so a row that moves inside it is drawn once.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{App, ElementId, SharedString, Window};

use super::room::Room;
use crate::derive::leaving_rows::with_leaving;

/// The room named `id`. One that `arrives` is asked for once with nothing shown first, so it comes
/// from nothing rather than appearing at rest.
pub(crate) fn enter(id: &ElementId, shown: bool, arrives: bool, window: &mut Window, cx: &mut App) -> Room {
	if arrives {
		Room::of(id, false, window, cx);
	}
	Room::of(id, shown, window, cx)
}

/// The ids drawn on the frame before under `state`, or `None` on the first frame (or once the state
/// lapsed, so a page shown again stands at rest), and `ids` kept for the next. An id that is not
/// among them has just come.
pub(crate) fn drawn_last_frame(state: &str, ids: Vec<SharedString>, window: &mut Window, cx: &mut App) -> Option<Vec<SharedString>> {
	let kept = window.use_keyed_state(ElementId::Name(format!("{state}:drawn").into()), cx, |_, _| None::<Vec<SharedString>>);
	kept.update(cx, |kept, _| kept.replace(ids))
}

/// One row of a list as `listed` draws it.
pub(crate) struct Slot<T> {
	pub(crate) row: T,
	/// Whether the row is in the list now and its group is open: not leaving.
	pub(crate) shown: bool,
	pub(crate) room: Room,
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
/// space) is not the one drawn last frame. `moving` is set while a row comes or goes.
pub(crate) fn listed<T: Clone + 'static>(
	(state, scope, live): (&str, &SharedString, bool),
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

	let mut slots = Vec::new();
	let mut kept: Vec<(&T, SharedString, bool)> = Vec::new();
	let mut next = 0;
	for (id, here) in with_leaving(&was_keys, &now_keys, |one, other| one == other) {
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
		let room = enter(&room_id(&id), wanted, arrives, window, cx);
		moving.set(moving.get() || room.moving());
		if here || room.drawn() {
			kept.push((row, id, room.drawn()));
		}
		if room.drawn() {
			slots.push(Slot { row: row.clone(), shown: wanted, room, share: room.room });
		}
	}
	if live {
		let unchanged = kept.len() == was_rows.len() && kept.iter().zip(was_rows).all(|((_, id, drawn), (row, was_drawn))| drawn == was_drawn && *id == key(row));
		if !unchanged || was.is_none() {
			let rows = Rc::new(kept.into_iter().map(|(row, _, drawn)| (row.clone(), drawn)).collect());
			last.update(cx, |last, _| *last = (scope.clone(), rows));
		}
	}
	slots
}
