//! How the rows of the teacher's sheet, and the lines in its tiles, come and go, each in its room
//! (`Presence`): a part that comes opens its room first and then fades in; one that goes fades out where
//! it stands first and then its room glides shut, so its words are never cut by a room that is
//! still moving. A row that goes is no longer in the sheet's model, so it is drawn again from the
//! model of the last frame it was in; a line that goes from a tile, from the builder it had.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;

use gpui_kit::{AnyElement, App, ElementId, SharedString, Window, px};

use super::changing::Named;
use super::teacher_sheet::NAME;
use crate::motion::rows::listed;
use crate::pages::activity::TeacherSheetModel;

/// What lies between two rows of the list.
pub(super) const ROW_GAP: f32 = 4.;
/// What lies between two lines of a tile.
pub(super) const LINE_GAP: f32 = 2.;

/// What builds the rows of one model, named in `page`: all of them, or only the one `only` names.
pub(super) type Listing<'a> = &'a dyn Fn(&TeacherSheetModel, &Named, Option<&SharedString>, &mut Window, &mut App) -> Vec<(SharedString, AnyElement)>;

/// The rows a listing builds. A row is built only when it is wanted, so a row that leaves is built
/// alone and not with every other row of the model it left.
pub(super) struct Rows<'a> {
	only: Option<&'a SharedString>,
	built: Vec<(SharedString, AnyElement)>,
}

impl<'a> Rows<'a> {
	pub(super) fn new(only: Option<&'a SharedString>) -> Rows<'a> {
		Rows { only, built: Vec::new() }
	}

	/// The row `key`, built by `build` if it is wanted.
	pub(super) fn add(&mut self, key: impl Into<SharedString>, build: impl FnOnce() -> AnyElement) {
		let key = key.into();
		if self.only.is_none_or(|only| *only == key) {
			self.built.push((key, build()));
		}
	}

	pub(super) fn into_rows(self) -> Vec<(SharedString, AnyElement)> {
		self.built
	}
}

/// What the list keeps from the last frame: its model, and the model each leaving row is drawn from.
#[derive(Default)]
struct Kept {
	model: Option<Rc<TeacherSheetModel>>,
	left: HashMap<SharedString, Rc<TeacherSheetModel>>,
}

/// What a row that leaves is named in: apart from the live rows and from every other row that
/// leaves with it.
pub(crate) fn leaving_page(key: &str) -> String {
	format!("teacher-leaving-{}", key_hash(key))
}

/// A short name for a row's key that holds no character a name may not.
pub(crate) fn key_hash(key: &str) -> String {
	let mut hash = DefaultHasher::new();
	key.hash(&mut hash);
	format!("{:x}", hash.finish())
}

fn room_id(key: &SharedString) -> ElementId {
	ElementId::Name(format!("room:teacher:{key}").into())
}

/// The rows of `model` as `list` builds them, and the rows that are leaving, each in its room.
pub(super) fn rows(list: Listing, model: &Rc<TeacherSheetModel>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut now = list(model, &Named { live: true, page: NAME.to_owned() }, None, window, cx);
	let keys: Vec<SharedString> = now.iter().map(|(key, _)| key.clone()).collect();
	let wanted: Vec<(&SharedString, bool)> = keys.iter().map(|key| (key, true)).collect();
	let slots = listed(("teacher:rows", &SharedString::new_static("sheet"), true, false), &wanted, SharedString::clone, room_id, &Cell::new(false), window, cx);
	let kept = window.use_keyed_state("teacher:snapshots", cx, |_, _| Kept::default());
	let (last, mut left) = kept.update(cx, |kept, _| (kept.model.replace(model.clone()), std::mem::take(&mut kept.left)));
	let mut out = Vec::new();
	for slot in slots {
		let key = slot.row;
		let part = if slot.shown {
			now.iter().position(|(each, _)| *each == key).map(|at| now.remove(at).1)
		} else {
			let snapshot = left.remove(&key).or_else(|| last.clone());
			snapshot.and_then(|snapshot| {
				let part = list(&snapshot, &Named { live: false, page: leaving_page(&key) }, Some(&key), window, cx).pop().map(|(_, part)| part);
				kept.update(cx, |kept, _| kept.left.insert(key.clone(), snapshot));
				part
			})
		};
		out.extend(part.and_then(|part| slot.room.following().row(&room_id(&key), px(ROW_GAP), part, window, cx)));
	}
	out
}

/// What builds one line of a tile in the page it is named in.
pub(super) type Builder = Rc<dyn Fn(&Named, &App) -> AnyElement>;

/// The lines of the tile `tile`, each under its id in a room of its own, `gap` apart: a line that
/// comes while the tile shows opens its room and then fades in, one that goes fades out where it
/// stands and then its room shuts, and the lines there when the tile first drew stand still. A tile
/// that is itself leaving carries on from the rooms its lines had.
pub(super) fn lines_in_rooms(tile: &str, gap: f32, lines: Vec<(SharedString, Builder)>, page: &Named, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let wanted: Vec<(&(SharedString, Builder), bool)> = lines.iter().map(|line| (line, true)).collect();
	let room_of = |id: &SharedString| ElementId::Name(format!("room:teacher:{tile}:{id}").into());
	let slots = listed((&format!("teacher:{tile}"), &SharedString::from(tile.to_owned()), true, false), &wanted, |line| line.0.clone(), room_of, &Cell::new(false), window, cx);
	let ghost = Named { live: false, page: page.page.clone() };
	let mut out = Vec::new();
	for slot in slots {
		let (id, build) = slot.row;
		let part = build(if slot.shown { page } else { &ghost }, cx);
		out.extend(slot.room.row(&room_of(&id), px(gap), part, window, cx));
	}
	out
}

#[cfg(test)]
mod tests {
	use gpui_kit::prelude::*;
	use gpui_kit::div;

	use super::*;

	/// A listing builds only the row it is asked for, so a row that leaves is not built with all the
	/// others of the model it left.
	#[test]
	fn a_listing_builds_only_the_row_it_is_asked_for() {
		let (mut built, only) = (Vec::new(), SharedString::from("b"));
		let mut rows = Rows::new(Some(&only));
		for key in ["a", "b", "c"] {
			rows.add(key, || {
				built.push(key);
				div().into_any_element()
			});
		}
		assert_eq!(built, ["b"]);
		assert_eq!(rows.into_rows().len(), 1);
		let mut rows = Rows::new(None);
		rows.add("a", || div().into_any_element());
		rows.add("b", || div().into_any_element());
		assert_eq!(rows.into_rows().len(), 2);
	}

	/// Two rows that leave together are never named in one page.
	#[test]
	fn rows_that_leave_are_named_apart() {
		assert_ne!(leaving_page("unsent:spc_a:one"), leaving_page("unsent:spc_a:two"));
		assert_eq!(leaving_page("due"), leaving_page("due"));
	}
}
