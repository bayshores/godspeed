//! How the rows of the teacher's sheet come and go. A row that comes opens its room first and then
//! rises in as the chat's blocks do; a row that goes fades out where it stands first and then its
//! room glides shut, so its words are never cut by a room that is still opening or closing. The
//! sheet's model no longer has a row that goes, so it is drawn again from the model of the last
//! frame it was in.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, Window, div, px};

use crate::derive::row_order::with_leaving;
use crate::look::ActiveLook as _;
use crate::motion::glide::glide_in;
use crate::motion::moment::Moment;
use crate::motion::{FADE_OUT, Travel, inert, to};
use crate::pages::activity::TeacherSheetModel;

use super::rise_in::rise_in_room;

/// What lies between two rows, inside the first so that it goes with it.
const ROW_GAP: f32 = 4.;

/// What builds the rows of one model, each under its stable key.
pub(super) type Listing<'a> = &'a dyn Fn(&TeacherSheetModel, &mut Window, &mut App) -> Vec<(SharedString, AnyElement)>;
/// The rows of the models of leaving rows, each model with the rows built from it so far.
type Built = Vec<(Rc<TeacherSheetModel>, Vec<(SharedString, AnyElement)>)>;

/// What the sheet keeps from frame to frame.
#[derive(Default)]
struct Kept {
	/// The keys drawn last frame in their order, rows still leaving included; none before the
	/// sheet's first frame, whose rows are there at once.
	drawn: Option<Vec<SharedString>>,
	/// The model of the last frame.
	model: Option<Rc<TeacherSheetModel>>,
	/// For each row that is leaving, the model of the last frame it was in.
	left: HashMap<SharedString, Rc<TeacherSheetModel>>,
}

/// The rows of `model` as `list` builds them, and the rows that are leaving, each in its room.
pub(super) fn rows(list: Listing, model: &Rc<TeacherSheetModel>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
	let mut now = list(model, window, cx);
	let keys: Vec<SharedString> = now.iter().map(|(key, _)| key.clone()).collect();
	let kept = window.use_keyed_state(ElementId::Name("teacher:rows".into()), cx, |_, _| Kept::default());
	let (before, last, mut left) = kept.update(cx, |kept, _| (kept.drawn.take(), kept.model.replace(model.clone()), std::mem::take(&mut kept.left)));
	let order = with_leaving(before.as_deref().unwrap_or_default(), &keys);
	for (key, here) in &order {
		if *here {
			left.remove(key);
		} else if let Some(last) = last.as_ref().filter(|_| !left.contains_key(key)) {
			left.insert(key.clone(), last.clone());
		}
	}
	let mut built = Built::new();
	let (mut out, mut drawn) = (Vec::new(), Vec::new());
	for (key, here) in order {
		let row = if here {
			now.iter().position(|(each, _)| *each == key).map(|at| now.remove(at).1)
		} else {
			left.get(&key).and_then(|snapshot| leaving_row(&key, snapshot, &mut built, list, window, cx))
		};
		let arrives = here && before.as_ref().is_some_and(|before| !before.contains(&key));
		match row.and_then(|row| in_room(&key, (here, arrives), row, window, cx)) {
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
fn leaving_row(
	key: &SharedString,
	snapshot: &Rc<TeacherSheetModel>,
	built: &mut Built,
	list: Listing,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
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

/// `row` in its room, named `key`: while it `here` is in the list it rises in after its room has
/// opened when it `arrives`; once it is not, it fades out in its place and then its room glides
/// shut, and `None` comes back once the room is shut.
fn in_room(key: &SharedString, (here, arrives): (bool, bool), row: AnyElement, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (rise, glide) = {
		let moves = &cx.look().moves;
		(moves.rise.enter, moves.glide)
	};
	let id = ElementId::Name(format!("teacher-row-motion:{key}").into());
	let (fade, shut, arrived) = window.with_element_namespace(id, |window| {
		let fade = to("shown", f32::from(here), if here { rise } else { FADE_OUT }, Travel::Tone, window, cx);
		let shut = window.use_keyed_state("shut", cx, |_, _| None::<Moment>);
		let arrived = window.use_keyed_state("arrived", cx, move |_, cx| arrives.then(|| Moment::now(cx)));
		(fade, shut, *arrived.read(cx))
	});
	let began = shut.update(cx, |shut, cx| {
		match (here, *shut) {
			(true, _) => *shut = None,
			(false, None) if fade <= 0.001 => *shut = Some(Moment::now(cx)),
			_ => {}
		}
		*shut
	});
	if began.is_some_and(|began| began.at(glide, Duration::ZERO, Travel::Place, window, cx) >= 1.) {
		return None;
	}
	let content = if began.is_some() {
		div().into_any_element()
	} else if here {
		let part = div().w_full().pb(px(ROW_GAP)).child(row);
		let rising = match arrived {
			Some(opened) => rise_in_room(part, opened, window, cx).into_any_element(),
			None => part.into_any_element(),
		};
		div().w_full().when(fade < 1., |held| held.opacity(fade)).child(rising).into_any_element()
	} else {
		inert(div().w_full().pb(px(ROW_GAP)).opacity(fade).child(row)).into_any_element()
	};
	Some(glide_in(&format!("teacher-row:{key}"), arrives, content, window, cx))
}
