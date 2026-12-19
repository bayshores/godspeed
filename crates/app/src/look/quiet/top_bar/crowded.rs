//! Which look the bar takes on this page (`derive/bar_look.rs`): the wide look only while it shows
//! every tab, with every name at its least, in the room its row has. A chat in no space has its
//! crumb before the tabs, and the crumb grows into the wide look, so the choice counts the crumb as
//! drawn on the frame before with the room its title has still to grow.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Window};

use super::super::lesson_head::TITLE_ROOM;
use super::lines::{Beside, Lines};
use crate::derive::bar_look;
use crate::kit::bar_tile::GAP;

/// What the look keeps between frames.
#[derive(Default)]
struct Kept {
	/// Whether the bar was in its wide look.
	wide: Cell<Option<bool>>,
	/// The crumb before the tabs as drawn: its width, and how far its room had traveled to the wide
	/// look's.
	crumb: Cell<Option<(f32, f32)>>,
}

fn kept(window: &mut Window, cx: &mut App) -> Rc<Kept> {
	window.use_keyed_state(ElementId::Name("top-bar:look".into()), cx, |_, _| Rc::new(Kept::default())).read(cx).clone()
}

/// How much wider a chat's crumb before the tabs can still grow as it travels to the wide look.
pub(super) fn crumb_to_come(toward: f32) -> f32 {
	(TITLE_ROOM.1 - TITLE_ROOM.0) * (1. - toward)
}

/// Whether the bar takes its wide look in `width` points, where its tabs take `every_tab` points
/// with every name at its least, and `loose` when a chat's crumb stands before them.
pub(super) fn wide(every_tab: f32, loose: bool, (lines, beside): (&Lines, &Beside), width: f32, window: &mut Window, cx: &mut App) -> bool {
	let kept = kept(window, cx);
	// Moving to two lines, the tabs keep their look, so they drop and reach left whole as they were,
	// and take the look the new line has room for once they are there.
	if let Some(was) = kept.wide.get().filter(|_| lines.two() && !lines.settled()) {
		return was;
	}
	// The most the crumb takes in the wide look; the rename field grows less than the title.
	let crumb = if loose { kept.crumb.get().map(|(drawn, toward)| drawn + crumb_to_come(toward) + GAP) } else { Some(0.) };
	let room = lines.nav_room(beside, width).zip(crumb).map(|(room, crumb)| room - crumb);
	let wide = bar_look::wide(kept.wide.get(), width, every_tab, room);
	kept.wide.set(Some(wide));
	wide
}

/// The width of the crumb before the tabs as drawn on the frame before.
pub(super) fn drawn_crumb(window: &mut Window, cx: &mut App) -> Option<f32> {
	kept(window, cx).crumb.get().map(|(drawn, _)| drawn)
}

/// The crumb before the tabs, kept as drawn for the next frame's choice, with `toward` how far its
/// room has traveled to the wide look's.
pub(super) fn measured_crumb(crumb: Div, toward: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let kept = kept(window, cx);
	crumb.on_prepaint(move |bounds, _, _| kept.crumb.set(Some((f32::from(bounds.size.width), toward)))).into_any_element()
}
