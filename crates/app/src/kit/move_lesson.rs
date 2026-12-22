//! "Move lesson to another space", or "Move chat to another space" for a chat that gives the graph
//! no facts: its title, one radio row per space with "current" beside the space it is in, the note
//! on what moving does to the graph, and Cancel and Move.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FocusHandle, Role as A11yRole, ScrollHandle, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::choice::{OnPickIndex, arrow_picks};
use super::dialog::{self, CANCEL, Card, Open};
use super::keys::{self, Key, KeyKind};
use super::focus;
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::scroll_edges::under_panel_fades;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::space_dialog::ALL_CLOSED;
use crate::look::ActiveLook as _;
use crate::motion::scroll::{self, Glide};
use crate::records::spaces::Space;

const NAME: &str = "move-lesson";
const LESSON_NOTE: &str = "Its facts leave the current space's graph (facts another lesson or file also taught stay) and are rebuilt in the new space's graph. Rebuilding is done by your agent.";
const TALK_NOTE: &str = "This chat moves to the new space's session list. Your Knowledge Graph is not changed.";
/// In place of the rows while there is no open space to move to.
const NO_SPACES: &str = "There is no space yet. Make one with + in the top bar.";
/// After `ALL_CLOSED` while every space is closed.
const REOPEN_ONE: &str = "Reopen one from the Menu.";

/// What the dialog shows. `spaces` is every space, closed ones too: a closed space is offered only
/// while the session is in it. `from` is None for an unsorted chat, and `target` None until a space
/// is picked.
pub(crate) struct MoveLesson<'a> {
	pub(crate) open: &'a Open,
	pub(crate) title: SharedString,
	/// The chat gives its space's graph facts, which move with it.
	pub(crate) gives_facts: bool,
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
	let MoveLesson { open, title, gives_facts, spaces, from, target, busy, error } = view;
	let MoveActions { pick, cancel, confirm } = acts;
	let options: Vec<(SharedString, SharedString)> =
		spaces.iter().filter(|space| !space.closed || from.as_ref() == Some(&space.id)).map(|space| (space.id.clone(), space.name.clone())).collect();
	// The rows' one Tab stop is the picked row, or the first when none is; the arrows move the pick.
	let picked_at = options.iter().position(|(id, _)| Some(id) == target.as_ref()).unwrap_or(0);
	let handles: Vec<FocusHandle> = (0..options.len()).map(|at| focus::handle(&ctl(NAME, &format!("space-{at}")), window, cx).tab_stop(at == picked_at)).collect();
	let (ids, arrow_pick): (Vec<SharedString>, OnPickSpace) = (options.iter().map(|(id, _)| id.clone()).collect(), pick.clone());
	let (list, glide) = window
		.use_keyed_state("move-lesson:list", cx, |_, _| {
			let list = ScrollHandle::new();
			// A long list opens on the picked row, under the row before it, which the edge may fade.
			if picked_at > 1 {
				scroll::place_at_item(&list, picked_at - 1);
			}
			(list, Glide::default())
		})
		.read(cx)
		.clone();
	glide.drive(&list, window, cx);
	let moved = list.clone();
	let on_index: OnPickIndex = Rc::new(move |at, window, cx| {
		if let Some(id) = ids.get(at) {
			arrow_pick(id.clone(), window, cx);
		}
		// The row the arrows went to comes into sight, clear of the fade at the edge.
		if let Some(row) = moved.bounds_for_item(at) {
			let (view, fade) = (moved.bounds(), px(pixel::DITHER_BAND));
			let (top, bottom) = (row.top() - view.top() - fade, row.bottom() - view.top() + fade);
			if let Some(to) = scroll::in_sight((top, bottom), glide.resting(&moved), view.size.height) {
				glide.to(to);
			}
		}
	});
	let arrows = arrow_picks(handles.clone(), picked_at, (&["up", "left"], &["down", "right"]), on_index);
	let rows: Vec<AnyElement> = options
		.into_iter()
		.enumerate()
		.map(|(at, (id, name))| space_row(at, (target.as_ref() == Some(&id), from.as_ref() == Some(&id)), name, busy, (id, pick.clone(), handles[at].clone()), cx))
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
	// The rows shrink to scroll once the card meets the window's foot, so Cancel and Move stay in
	// reach. The box cuts off what passes its edges, so it reaches out to leave room there for a
	// row's light and ring.
	let ring = tokens.ring.outside;
	let group = v_flex()
		.id(reg("scroll:move-lesson"))
		.role(A11yRole::RadioGroup)
		.aria_label("Space")
		.px(px(12.))
		.py(ring)
		.flex_shrink_1()
		.min_h_0()
		.overflow_y_scroll()
		.track_scroll(&list)
		.children(rows)
		.children(no_spaces)
		.when(!busy, |group| group.on_key_down(arrows))
		.test_support();
	let body = v_flex()
		.w_full()
		.max_h(dialog::body_room(window, cx))
		.gap(px(14.))
		.child(div().w_full().flex_none().child(Words::new(title, Role::Body, bar.ink).named(NAME, "title").cut()))
		.child(under_panel_fades(group, &list).flex_initial().mx(px(-12.)).my(-ring))
		.child(Words::new(if gives_facts { LESSON_NOTE } else { TALK_NOTE }, Role::Ui, bar.muted).named(NAME, "note").wraps())
		.children(error)
		.child(h_flex().w_full().flex_none().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(move_key))
		.into_any_element();
	let heading = if gives_facts { "Move lesson to another space" } else { "Move chat to another space" };
	let card = Card { name: NAME, title: heading.into(), width: dialog::width(tokens.dialog.width, window, cx), body, has_cancel: true };
	dialog::draw_with(open, card, !busy, move |window, cx| cancel(window, cx), window, cx)
}

/// One pick of the radio group: a key row with the drawn box, the space's name and, for the space
/// the lesson is in, "current" at the right.
fn space_row(at: usize, (picked, current): (bool, bool), name: SharedString, busy: bool, (id, pick, keys): (SharedString, OnPickSpace, FocusHandle), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let thing = format!("space-{at}");
	let face = if picked { pixel::notched_backdrop(bar.ink, None) } else { pixel::notched_backdrop(bar.fill, Some(bar.ink)) };
	let check_box = div()
		.relative()
		.size(px(20.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.child(face)
		.children(picked.then(|| PixelIcon::new(PixelGlyph::Check).size(px(10.)).color(tokens.text.on_space)));
	let note = current.then(|| Words::new("current", Role::Ui, bar.muted).named(NAME, &format!("{thing}-current")));
	Key::new(ctl(NAME, &thing), KeyKind::Row)
		.role(A11yRole::RadioButton)
		.aria_toggled(if picked { Toggled::True } else { Toggled::False })
		.with_focus(keys)
		.px(px(10.))
		.mx(px(-10.))
		.gap(px(10.))
		.disabled(busy)
		.child(check_box)
		.child(div().flex_1().min_w_0().flex().child(Words::new(name, Role::Ui, bar.ink).named(NAME, &thing).cut()))
		.children(note)
		.on_click(move |_, window, cx| pick(id.clone(), window, cx))
		.into_any_element()
}
