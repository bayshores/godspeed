//! "Move lesson to another space", for the lesson page and
//! for Progress alike: the lesson's title, one radio row per space with "current" beside the space it
//! is in, the note on what moving does to the graph, and Cancel and Move.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, FocusHandle, MouseButton, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::choice::{OnPickIndex, arrow_picks};
use super::ctl;
use super::dialog::{self, CANCEL, Card, Open};
use super::keys;
use super::focus;
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, Words};
use crate::derive::space_dialog::ALL_CLOSED;
use crate::look::ActiveLook as _;
use crate::records::spaces::Space;

const NAME: &str = "move-lesson";
const LESSON_NOTE: &str = "Its facts leave the current space's graph (facts another lesson or file also taught stay) and are rebuilt in the new space's graph. Rebuilding is done by your agent.";
const TALK_NOTE: &str = "This chat moves to the new space's session list. Your Knowledge Graph is not changed.";
/// In place of the rows while there is no open space to move to.
const NO_SPACES: &str = "There is no space yet. Make one with + in the top bar.";
/// After `ALL_CLOSED` while every space is closed.
const REOPEN_ONE: &str = "Reopen one with + in the top bar.";

/// What the dialog shows. `spaces` is every space, closed ones too: a closed space is offered only
/// while the session is in it. `from` is None for an unsorted chat, and `target` None until a space
/// is picked.
pub(crate) struct MoveLesson<'a> {
	pub(crate) open: &'a Open,
	pub(crate) title: SharedString,
	pub(crate) is_lesson: bool,
	pub(crate) spaces: &'a [Space],
	pub(crate) from: Option<SharedString>,
	pub(crate) target: Option<SharedString>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Picks a space for the lesson.
type OnPickSpace = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// What the dialog's rows and keys do, run by the page that owns the move.
pub(crate) struct MoveActions {
	pub(crate) pick: OnPickSpace,
	pub(crate) cancel: OnAction,
	pub(crate) confirm: OnAction,
}

pub(crate) fn move_lesson_dialog(view: MoveLesson<'_>, acts: MoveActions, window: &mut Window, cx: &mut App) -> AnyElement {
	let MoveLesson { open, title, is_lesson, spaces, from, target, busy, error } = view;
	let MoveActions { pick, cancel, confirm } = acts;
	let options: Vec<(SharedString, SharedString)> =
		spaces.iter().filter(|space| !space.closed || from.as_ref() == Some(&space.id)).map(|space| (space.id.clone(), space.name.clone())).collect();
	// The rows' one Tab stop is the picked row, or the first when none is; the arrows move the pick.
	let picked_at = options.iter().position(|(id, _)| Some(id) == target.as_ref()).unwrap_or(0);
	let handles: Vec<FocusHandle> = (0..options.len()).map(|at| focus::handle(&ctl(NAME, &format!("space-{at}")), window, cx).tab_stop(at == picked_at)).collect();
	let (ids, arrow_pick): (Vec<SharedString>, OnPickSpace) = (options.iter().map(|(id, _)| id.clone()).collect(), pick.clone());
	let on_index: OnPickIndex = Rc::new(move |at, window, cx| {
		if let Some(id) = ids.get(at) {
			arrow_pick(id.clone(), window, cx);
		}
	});
	let arrows = arrow_picks(handles.clone(), picked_at, (&["up", "left"], &["down", "right"]), on_index);
	let rows: Vec<AnyElement> = options
		.into_iter()
		.enumerate()
		.map(|(at, (id, name))| space_row(at, (target.as_ref() == Some(&id), from.as_ref() == Some(&id)), name, busy, (id, pick.clone(), handles[at].clone()), window, cx))
		.collect();
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let no_spaces = rows.is_empty().then(|| {
		let (line, name): (SharedString, _) = if spaces.is_empty() { (NO_SPACES.into(), "no-spaces") } else { (format!("{ALL_CLOSED} {REOPEN_ONE}").into(), "all-closed") };
		Words::new(line, Role::Ui, bar.muted).named(NAME, name).wraps()
	});

	let on_cancel = cancel.clone();
	let mut cancel_key = keys::plain(NAME, "cancel", CANCEL, cx).disabled(busy);
	if !busy {
		cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
	}
	let unchanged = target.is_none() || target == from;
	let mut move_key = keys::main(NAME, "confirm", "Move", cx).disabled(busy || unchanged);
	if !(busy || unchanged) {
		move_key = move_key.on_click(move |_, window, cx| confirm(window, cx));
	}
	let error = error.map(|why| Words::new(why, Role::Ui, cx.look().tokens.error_ink()).named(NAME, "error").wraps());
	let body = v_flex()
		.w_full()
		.gap(px(14.))
		.child(Words::new(title, Role::Body, bar.ink).named(NAME, "title").cut())
		.child(
			v_flex()
				.id(ElementId::Name(format!("{NAME}:spaces").into()))
				.role(A11yRole::RadioGroup)
				.aria_label("Space")
				.w_full()
				.children(rows)
				.children(no_spaces)
				.when(!busy, |group| group.on_key_down(arrows))
				.test_support(),
		)
		.child(Words::new(if is_lesson { LESSON_NOTE } else { TALK_NOTE }, Role::Ui, bar.muted).named(NAME, "note").wraps())
		.children(error)
		.child(h_flex().w_full().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(move_key))
		.into_any_element();
	let heading = if is_lesson { "Move lesson to another space" } else { "Move chat to another space" };
	let card = Card { name: NAME, title: heading.into(), width: dialog::width(tokens.dialog.width, window, cx), body, has_cancel: true };
	dialog::draw_with(open, card, !busy, move |window, cx| cancel(window, cx), window, cx)
}

/// One pick of the radio group: the drawn box, the space's name and,
/// for the space the lesson is in, "current" at the right. The row has no fill of its own; from the
/// keyboard the box wears a ring in the ink and drops its cut corners.
fn space_row(at: usize, (picked, current): (bool, bool), name: SharedString, busy: bool, (id, pick, keys): (SharedString, OnPickSpace, FocusHandle), window: &mut Window, cx: &mut App) -> AnyElement {
	let bar = cx.look().tokens.bar;
	let thing = format!("space-{at}");
	let control = ctl(NAME, &thing);
	let keyboard = !busy && keys.is_focused(window) && window.last_input_was_keyboard();
	let ring = focus::ring_off(bar.ink, px(2.), keyboard, &control, window, cx);
	let face = match (keyboard, picked) {
		(false, true) => pixel::notched_backdrop(bar.ink, None),
		(false, false) => pixel::notched_backdrop(bar.fill, Some(bar.ink)),
		(true, true) => div().absolute().inset_0().bg(bar.ink).into_any_element(),
		(true, false) => div().absolute().inset_0().bg(bar.fill).border_2().border_color(bar.ink).into_any_element(),
	};
	let check_box = div()
		.relative()
		.size(px(20.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(face)
		.children(picked.then(|| PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(bar.fill)))
		.children(ring);
	let note = current.then(|| Words::new("current", Role::Ui, bar.muted).named(NAME, &format!("{thing}-current")));
	let row = h_flex()
		.id(control)
		.role(A11yRole::RadioButton)
		.aria_toggled(if picked { Toggled::True } else { Toggled::False })
		.w_full()
		.py(px(6.))
		.gap(px(10.))
		.child(check_box)
		.child(div().flex_1().min_w_0().flex().child(Words::new(name, Role::Ui, bar.ink).named(NAME, &thing).cut()))
		.children(note);
	if busy {
		return row.test_support().into_any_element();
	}
	row.cursor_pointer()
		.on_click(move |_, window, cx| pick(id.clone(), window, cx))
		.test_support()
		.track_focus(&keys)
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.into_any_element()
}
