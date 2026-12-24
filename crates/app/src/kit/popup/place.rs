//! Where a pop-up goes: hanging from the lower edge of the bar that holds its key, or floating off
//! its key on the side that has room for it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui_kit::base::{ElementExt as _, Popup};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, App, Bounds, ElementId, Global, Pixels, SharedString, TestSupportExt as _, Window, WindowId, div, px};

use super::{HostSpec, Trigger, least};
use crate::kit::reg;
use crate::look::ActiveLook as _;

const OFFSET: Pixels = px(4.);

/// Where the Kit keeps a pop-up from the window's edge. It mirrors the window margin of gpui-base's
/// pop-up, which is private there, so the app cannot read it.
pub(crate) const POPUP_EDGE: Pixels = px(8.);

/// A bar a pop-up can hang from. Its name is also the name of its region (`reg:<name>`), which the
/// layout check's rule 13 reads.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Bar {
	/// The top bar on one line.
	Top,
	/// Each line of the top bar on two lines.
	TopUpper,
	TopLower,
	/// The menu row under the top bar.
	MenuRow,
}

impl Bar {
	/// Every bar, for the layout check.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) const ALL: [Bar; 4] = [Bar::Top, Bar::TopUpper, Bar::TopLower, Bar::MenuRow];

	pub(crate) fn name(self) -> &'static str {
		match self {
			Bar::Top => "top-bar",
			Bar::TopUpper => "top-bar:upper",
			Bar::TopLower => "top-bar:lower",
			Bar::MenuRow => "menu-row",
		}
	}
}

/// Where a bar was last drawn, down the window: its top and its lower edge.
type Span = Cell<Option<(Pixels, Pixels)>>;
type BarSpan = Rc<Span>;

/// Each bar a pop-up can hang from, per window. The span itself is the bar's element state, so it
/// goes when the bar stops being drawn or its window closes, and a gone bar is never read.
#[derive(Default)]
struct Bars(HashMap<(WindowId, Bar), Weak<Span>>);

impl Global for Bars {}

/// The span of `bar`, for the pop-ups that hang from a key in it. Call it while drawing the bar
/// and set it from the bar's prepaint.
pub(crate) fn bar_span(bar: Bar, window: &mut Window, cx: &mut App) -> BarSpan {
	let span = window.use_keyed_state(ElementId::Name(format!("bar-span:{}", bar.name()).into()), cx, |_, _| Rc::new(Cell::new(None))).read(cx).clone();
	let id = window.window_handle().window_id();
	let bars = &mut cx.default_global::<Bars>().0;
	bars.retain(|_, span| span.strong_count() > 0);
	bars.insert((id, bar), Rc::downgrade(&span));
	span
}

/// The lower edge of the bar that holds a key drawn at `key`, when one does. A line of a two-line
/// bar sits inside the whole bar, so the smallest bar around the key is the one that holds it, as
/// in rule 13.
pub(crate) fn bar_edge(key: Bounds<Pixels>, window: &Window, cx: &App) -> Option<Pixels> {
	let id = window.window_handle().window_id();
	let middle = key.center().y;
	cx.try_global::<Bars>()?
		.0
		.iter()
		.filter(|((window_id, _), _)| *window_id == id)
		.filter_map(|(_, span)| span.upgrade()?.get())
		.filter(|(top, bottom)| *top <= middle && middle <= *bottom)
		.min_by(|a, b| f32::from(a.1 - a.0).total_cmp(&f32::from(b.1 - b.0)))
		.map(|(_, bottom)| bottom)
}

/// What a pop-up saw last frame: its key and the window's size then, and in the `opening`th opening
/// its own size once drawn and the side it was given once that could be picked.
#[derive(Default, Clone, Copy)]
struct Seen {
	key: Option<Bounds<Pixels>>,
	view: Option<gpui_kit::Size<Pixels>>,
	size: Option<gpui_kit::Size<Pixels>>,
	side: Option<Anchor>,
	opening: u64,
}

/// The Kit's pop-up around a key, as `placed` sets it up.
pub(super) struct Placed {
	pub(super) popup: Popup,
	/// The anchor it was placed by, flipped or not.
	pub(super) anchor: Anchor,
	/// Whether a floating one's side and room are known in this opening: from the spec's `need`
	/// on its first frame, else from its own size once the Kit has measured it.
	pub(super) sized: bool,
	/// The most height it may take: a hanging one under its bar, a floating one on its side of the
	/// key once sized.
	pub(super) room: Option<Pixels>,
	/// How wide the key was last drawn.
	pub(super) key_width: Option<Pixels>,
}

/// The Kit's pop-up around `trigger`. A hanging one is held down to the lower edge of the bar
/// holding its key, with the room from there to the window's foot. Any other floats `OFFSET` off
/// its key on `anchor`'s side, or on the other side when only that one has room for it, so it never
/// covers its key or a bar above it. Its side is picked once per opening, for the spec's `need` when
/// given, else for its first drawn size, and kept until it closes: only its height changes while it
/// is open, down to its head and two rows (`least`). When even those no longer fit on its side and
/// the other has more room, it turns to the other side; with room for them on neither side, it
/// keeps the roomier side and the Kit holds it inside the window, where it may cover its key.
pub(super) fn placed<T: Trigger>(spec: &HostSpec, open_gen: u64, trigger: T, window: &mut Window, cx: &mut App) -> Placed {
	let (id, anchor, hang): (&str, _, _) = (&spec.id, spec.anchor, spec.hang);
	// The key as last drawn: the key itself while closed, so the first open frame is close, then the
	// box the Kit anchors to, which can round half a point apart from it.
	let seen = window.use_keyed_state(ElementId::Name(format!("popup-seen:{id}").into()), cx, |_, _| Rc::new(Cell::new(Seen::default()))).read(cx).clone();
	// Each opening measures its own size first: the side is locked for the whole opening, so a size
	// left from the last one (a menu whose rows changed since) could lock the wrong side.
	let this = Some(seen.get()).filter(|seen| seen.opening == open_gen);
	let size = this.and_then(|this| this.size);
	let (anchor, offset, room) = if hang {
		let under = seen.get().key.and_then(|key| bar_edge(key, window, cx).map(|edge| (key.bottom(), edge.max(key.bottom()))));
		(anchor, under.map_or(px(0.), |(foot, edge)| edge - foot), under.map(|(_, edge)| window.viewport_size().height - edge - POPUP_EDGE))
	} else {
		let rooms = seen.get().key.map(|key| rooms(key, window, cx));
		let need = spec.need.or(size.map(|size| size.height));
		let anchor = match (this.and_then(|this| this.side), need.zip(rooms)) {
			(Some(side), None) => side,
			// The key was seen in a window of another size, so its rooms are not yet known: the turn
			// waits for the next frame.
			(Some(side), Some(_)) if seen.get().view != Some(window.viewport_size()) => {
				window.request_animation_frame();
				side
			}
			(Some(side), Some((need, rooms))) => {
				let side_now = fitted(side, need.min(least(cx) + cx.look().tokens.menu.padding * 2.), rooms);
				if side_now != side {
					seen.set(Seen { side: Some(side_now), ..seen.get() });
				}
				side_now
			}
			(None, Some((need, rooms))) => {
				let side = fitted(anchor, need, rooms);
				seen.set(Seen { size, side: Some(side), opening: open_gen, ..seen.get() });
				side
			}
			(None, None) => anchor,
		};
		let room = need.and(rooms).and_then(|rooms| sides(anchor, rooms)).map(|(here, _, _)| here);
		(anchor, OFFSET, room)
	};
	let key_width = seen.get().key.map(|key| key.size.width);
	// The layout check finds a pop-up's key by this region.
	let key = div()
		.id(reg(&format!("pop-key:{id}")))
		.when(hang, |key| key.flex().flex_none())
		.when(!hang, |key| key.max_w_full().min_w_0())
		.child(trigger)
		.on_prepaint({
			let seen = seen.clone();
			move |key, window, _| seen.set(Seen { key: Some(key), view: Some(window.viewport_size()), ..seen.get() })
		});
	let popup = Popup::new(SharedString::from(format!("popup:{id}")), key.test_support().into_any_element())
		.anchor(anchor)
		.offset(offset)
		.on_position(move |at, key| {
			let side = Some(seen.get()).filter(|seen| seen.opening == open_gen).and_then(|seen| seen.side);
			seen.set(Seen { key: Some(key), size: Some(at.bounds.size), side, opening: open_gen, ..seen.get() });
		});
	Placed { popup, anchor, sized: size.is_some() || room.is_some(), room, key_width }
}

/// The room a pop-up floating off a key has above and below it.
#[derive(Clone, Copy)]
struct Rooms {
	above: Pixels,
	below: Pixels,
}

/// The room around `key`: down to the window's edge, and up to the lowest bar above the key, so the
/// bars and the window buttons in the top one stay in sight.
fn rooms(key: Bounds<Pixels>, window: &Window, cx: &App) -> Rooms {
	let id = window.window_handle().window_id();
	let ceiling = cx
		.try_global::<Bars>()
		.into_iter()
		.flat_map(|bars| bars.0.iter())
		.filter(|((window_id, _), _)| *window_id == id)
		.filter_map(|(_, span)| span.upgrade()?.get())
		.map(|(_, bottom)| bottom)
		.filter(|bottom| *bottom <= key.top())
		.fold(px(0.), |lowest, bottom| lowest.max(bottom));
	Rooms { above: key.top() - ceiling - POPUP_EDGE - OFFSET, below: window.viewport_size().height - POPUP_EDGE - key.bottom() - OFFSET }
}

/// The room on `anchor`'s side of the key, the anchor of the other side, and the room there.
fn sides(anchor: Anchor, Rooms { above, below }: Rooms) -> Option<(Pixels, Anchor, Pixels)> {
	Some(match anchor {
		Anchor::TopLeft => (below, Anchor::BottomLeft, above),
		Anchor::TopCenter => (below, Anchor::BottomCenter, above),
		Anchor::TopRight => (below, Anchor::BottomRight, above),
		Anchor::BottomLeft => (above, Anchor::TopLeft, below),
		Anchor::BottomCenter => (above, Anchor::TopCenter, below),
		Anchor::BottomRight => (above, Anchor::TopRight, below),
		Anchor::LeftCenter | Anchor::RightCenter => return None,
	})
}

/// `anchor`, or its mirror above or below the key when a pop-up `need` high has no room on
/// `anchor`'s side and the other side has more.
fn fitted(anchor: Anchor, need: Pixels, rooms: Rooms) -> Anchor {
	let Some((here, mirror, there)) = sides(anchor, rooms) else { return anchor };
	if need > here && there > here { mirror } else { anchor }
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Anchor, px};

	use super::{Rooms, fitted};

	#[test]
	fn a_pop_up_turns_only_when_it_has_no_room_on_its_side_and_more_on_the_other() {
		let rooms = |above: f32, below: f32| Rooms { above: px(above), below: px(below) };
		// The floor of a menu: its head and two 40-point rows in 8 points of padding.
		let floor = px(136.);
		assert_eq!(fitted(Anchor::TopLeft, floor, rooms(400., 140.)), Anchor::TopLeft, "its floor fits below, so it keeps its side");
		assert_eq!(fitted(Anchor::TopLeft, floor, rooms(400., 100.)), Anchor::BottomLeft, "its floor no longer fits below and above has more room");
		assert_eq!(fitted(Anchor::BottomLeft, floor, rooms(100., 400.)), Anchor::TopLeft, "the same, from above");
		assert_eq!(fitted(Anchor::TopLeft, floor, rooms(90., 120.)), Anchor::TopLeft, "with room on neither side, it keeps the roomier one");
		assert_eq!(fitted(Anchor::TopLeft, floor, rooms(120., 90.)), Anchor::BottomLeft, "with room on neither side, it takes the roomier one");
	}
}
