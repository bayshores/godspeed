//! How the rows of the teacher's sheet, and the steps in its tiles, come and go, each in its room
//! (`Room`): a part that comes opens its room first and then fades in; one that goes fades out where
//! it stands first and then its room glides shut, so its words are never cut by a room that is
//! still moving. The sheet's model no longer has a row that goes, so it is drawn again from the
//! model of the last frame it was in.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{AnyElement, App, ElementId, SharedString, Window};

use super::arrivals::{drawn_last_frame, in_room};
use crate::derive::leaving_rows::with_leaving;
use crate::pages::activity::TeacherSheetModel;

/// What lies between two rows of the list.
pub(super) const ROW_GAP: f32 = 4.;
/// What lies between two lines of a tile.
const LINE_GAP: f32 = 2.;

/// What builds the rows of one model, each under its stable key.
pub(super) type Listing<'a> = &'a dyn Fn(&TeacherSheetModel, &mut Window, &mut App) -> Vec<(SharedString, AnyElement)>;
/// The models of leaving rows, each with the rows built from it so far.
type Built = Vec<(Rc<TeacherSheetModel>, Vec<(SharedString, AnyElement)>)>;

/// What the list kept from the last frame.
#[derive(Default)]
struct Kept {
	drawn: Option<Vec<SharedString>>,
	model: Option<Rc<TeacherSheetModel>>,
	left: HashMap<SharedString, Rc<TeacherSheetModel>>,
}

/// The rows of `model` as `list` builds them, and the rows that are leaving, each in its room.
pub(super) fn rows(list: Listing, model: &Rc<TeacherSheetModel>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut now = list(model, window, cx);
	let keys: Vec<SharedString> = now.iter().map(|(key, _)| key.clone()).collect();
	let kept = window.use_keyed_state(ElementId::Name("teacher:rows".into()), cx, |_, _| Kept::default());
	let (before, last, mut left) = kept.update(cx, |kept, _| (kept.drawn.take(), kept.model.replace(model.clone()), std::mem::take(&mut kept.left)));
	let order = with_leaving(before.as_deref().unwrap_or_default(), &keys, |one, other| one == other);
	let mut leaving: Option<Rc<TeacherSheetModel>> = None;
	for (key, here) in &order {
		if *here {
			left.remove(key);
		} else if let (Some(last), false) = (&last, left.contains_key(key)) {
			let snapshot = leaving.get_or_insert_with(|| Rc::new(TeacherSheetModel { leaving: true, ..(**last).clone() }));
			left.insert(key.clone(), snapshot.clone());
		}
	}
	let mut built = Built::new();
	let (mut out, mut drawn) = (Vec::new(), Vec::new());
	for (key, here) in order {
		let row = if here { now.iter().position(|(each, _)| *each == key).map(|at| now.remove(at).1) } else { left.get(&key).and_then(|snapshot| leaving_row(&key, snapshot, &mut built, list, window, cx)) };
		let arrives = here && before.as_ref().is_some_and(|before| !before.contains(&key));
		let id = ElementId::Name(format!("room:teacher:{key}").into());
		match row.and_then(|row| in_room(&id, (here, arrives), (ROW_GAP, row), window, cx)) {
			Some(row) => {
				out.push(row);
				drawn.push(key);
			}
			None => {
				left.remove(&key);
			}
		}
	}
	kept.update(cx, |kept, _| {
		kept.drawn = Some(drawn);
		kept.left = left;
	});
	out
}

/// The row `key` as the model `snapshot` has it, built with the rest of that model's rows once.
fn leaving_row(key: &SharedString, snapshot: &Rc<TeacherSheetModel>, built: &mut Built, list: Listing, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let at = match built.iter().position(|(model, _)| Rc::ptr_eq(model, snapshot)) {
		Some(at) => at,
		None => {
			built.push((snapshot.clone(), list(snapshot, window, cx)));
			built.len() - 1
		}
	};
	let rows = &mut built[at].1;
	rows.iter().position(|(each, _)| each == key).map(|at| rows.swap_remove(at).1)
}

/// The lines of the tile `tile`, each under its id in a room of its own: a line that comes while the
/// tile shows opens its room and then fades in, and the lines there when the tile first drew stand
/// still. A tile that is `leaving` draws its lines as they are.
pub(super) fn lines_in_rooms(tile: &str, lines: Vec<(SharedString, AnyElement)>, leaving: bool, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	if leaving {
		return lines.into_iter().map(|(_, line)| line).collect();
	}
	let before = drawn_last_frame(&format!("teacher:{tile}"), lines.iter().map(|(id, _)| id.clone()).collect(), window, cx);
	lines
		.into_iter()
		.filter_map(|(id, line)| {
			let arrives = before.as_ref().is_some_and(|before| !before.contains(&id));
			in_room(&ElementId::Name(format!("room:teacher:{tile}:{id}").into()), (true, arrives), (LINE_GAP, line), window, cx)
		})
		.collect()
}
