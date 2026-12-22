//! A folded check card opens when Find goes to a place its one line cuts off, so every place Find
//! counts shows. It opens once for that place: the learner may fold it again.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{App, ElementId, Entity, Pixels, Window};

use crate::kit::words::{Role, width_of};
use crate::pages::lesson::{AnsweredBlock, LessonPage};
use crate::pages::lesson_homework::OpenPart;

/// The widths a folded card's question line and answer line were last drawn at.
pub(super) type Rooms = Rc<Cell<[Option<Pixels>; 2]>>;

/// Opens the card of `block` (`part`) when Find has just gone to a place in its words (`going`,
/// in the question 0 or the answer 1) that its folded line cuts off. Gives the card's rooms, for
/// its lines to keep their widths in as they are drawn.
pub(super) fn unfold_for_find(page: &Entity<LessonPage>, block: &AnsweredBlock, going: Option<(usize, Range<usize>)>, part: &OpenPart, window: &mut Window, cx: &mut App) -> Rooms {
	let rooms = window.use_keyed_state(ElementId::Name(format!("answered-rooms:{}", block.tool_call_id).into()), cx, |_, _| Rooms::default()).read(cx).clone();
	let open = page.read(cx).homework.open_parts.contains(part);
	if cuts_off(page, block, (open, going), rooms.get(), window, cx) {
		// The card is drawn open in this same draw, so no other is asked for.
		page.update(cx, |page, _| page.homework.open_parts.insert(part.clone()));
	}
	rooms
}

/// Whether the folded line cuts off the place Find has just gone to, as the lines were last drawn.
/// A folded card not drawn yet is measured on the next frame. Once it is decided Find stops asking.
fn cuts_off(page: &Entity<LessonPage>, block: &AnsweredBlock, (open, going): (bool, Option<(usize, Range<usize>)>), rooms: [Option<Pixels>; 2], window: &mut Window, cx: &App) -> bool {
	let Some((which, range)) = going else { return false };
	// The question's line is drawn on every folded card, so once it is measured the card has been.
	if !open && rooms[0].is_none() {
		window.request_animation_frame();
		return false;
	}
	if let Some(find) = &page.read(cx).find {
		*find.unfold.borrow_mut() = None;
	}
	// These words are what the line draws: Find has places only in plain words (`shown_words`),
	// and a folded line draws plain words as they are (`tool_text`).
	let text = if which == 0 { Some(block.question.clone()) } else { block.answer_words() };
	let (Some(text), Some(room)) = (text.filter(|_| !open), rooms.get(which).copied().flatten()) else { return false };
	let width = |text: &str| width_of(text, Role::Ui, window, cx);
	width(&text) > room && width(&text[..range.end]) + width("…") > room
}
