//! "Move lesson to another space", as Tauri's `MoveLessonDialog` draws it, for the lesson page and
//! for Progress alike: the lesson's title, one radio row per space with "current" beside the space it
//! is in, the note on what moving does to the graph, and Cancel and Move.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Window, div, px};

use super::ctl;
use super::dialog::{self, CANCEL, Card, Open};
use super::keys::{Key, KeyKind};
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::records::spaces::Space;

const NAME: &str = "move-lesson";
const NOTE: &str = "Its facts leave the current space's graph (facts another lesson or file also taught stay) and are rebuilt in the new space's graph. Rebuilding is done by your agent.";

/// What the dialog shows. `spaces` is every space, closed ones too: a closed space is offered only
/// while the lesson is in it. `None` is "No space".
pub(crate) struct MoveLesson<'a> {
	pub(crate) open: &'a Open,
	pub(crate) title: SharedString,
	pub(crate) spaces: &'a [Space],
	pub(crate) from: Option<SharedString>,
	pub(crate) target: Option<SharedString>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Picks a space for the lesson, `None` being "No space".
type OnPickSpace = Rc<dyn Fn(Option<SharedString>, &mut Window, &mut App)>;

/// What the dialog's rows and keys do, run by the page that owns the move.
pub(crate) struct MoveActions {
	pub(crate) pick: OnPickSpace,
	pub(crate) cancel: OnAction,
	pub(crate) confirm: OnAction,
}

pub(crate) fn move_lesson_dialog(view: MoveLesson<'_>, acts: MoveActions, window: &mut Window, cx: &mut App) -> AnyElement {
	let MoveLesson { open, title, spaces, from, target, busy, error } = view;
	let MoveActions { pick, cancel, confirm } = acts;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let options = spaces.iter().filter(|space| !space.closed || from.as_ref() == Some(&space.id)).map(|space| (Some(space.id.clone()), space.name.clone())).chain([(None, SharedString::from("No space"))]);
	let rows: Vec<Key> = options.enumerate().map(|(at, (id, name))| space_row(at, (target == id, from == id), name, busy, (id, pick.clone()), cx)).collect();

	let on_cancel = cancel.clone();
	let mut cancel_key = dialog::plain_key(NAME, "cancel", CANCEL, cx).disabled(busy);
	if !busy {
		cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
	}
	let unchanged = target == from;
	let mut move_key = dialog::main_key(NAME, "confirm", "Move", cx).disabled(busy || unchanged);
	if !(busy || unchanged) {
		move_key = move_key.on_click(move |_, window, cx| confirm(window, cx));
	}
	let error = error.map(|why| Words::new(why, Role::Ui, bar.wrong).named(NAME, "error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new(title, Role::Body, bar.ink).named(NAME, "title").cut())
		.child(v_flex().w_full().children(rows))
		.child(Words::new(NOTE, Role::Ui, bar.muted).named(NAME, "note").wraps())
		.children(error)
		.child(h_flex().w_full().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(move_key))
		.into_any_element();
	let card = Card { name: NAME, title: "Move lesson to another space".into(), width: dialog::width(tokens.dialog.width, window, cx), body };
	dialog::draw_with(open, card, !busy, move |window, cx| cancel(window, cx), window, cx)
}

/// One pick of the radio group, as Tauri's `CheckRow` draws it: the drawn box, the space's name and,
/// for the space the lesson is in, "current" at the right.
fn space_row(at: usize, (picked, current): (bool, bool), name: SharedString, busy: bool, (id, pick): (Option<SharedString>, OnPickSpace), cx: &App) -> Key {
	let bar = cx.look().tokens.bar;
	let thing = format!("space-{at}");
	let backdrop = if picked { pixel::notched_backdrop(bar.ink, None) } else { pixel::notched_backdrop(bar.fill, Some(bar.ink)) };
	let check_box = div()
		.relative()
		.size(px(20.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(backdrop)
		.children(picked.then(|| PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar.fill)));
	let note = current.then(|| Words::new("current", Role::Ui, bar.muted).named(NAME, &format!("{thing}-current")));
	let mut row = Key::new(ctl(NAME, &thing), KeyKind::Bar)
		.w_full()
		.py(px(6.))
		.px(px(8.))
		.gap(px(10.))
		.disabled(busy)
		.child(check_box)
		.child(div().flex_1().min_w_0().flex().child(Words::new(name, Role::Ui, bar.ink).named(NAME, &thing).cut()))
		.children(note);
	if !busy {
		row = row.on_click(move |_, window, cx| pick(id.clone(), window, cx));
	}
	row
}
