//! Where a pop-up goes: hanging from the lower edge of the bar that holds its key, or floating off
//! its key on the side that has room for it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gpui_kit::base::{ElementExt as _, Popup};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, App, Bounds, ElementId, Global, Pixels, SharedString, TestSupportExt as _, Window, WindowId, div, px};

use super::Trigger;
use crate::kit::reg;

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

/// What a pop-up saw last frame: its key, and its own size once it was drawn.
#[derive(Default, Clone, Copy)]
struct Seen {
	key: Option<Bounds<Pixels>>,
	size: Option<gpui_kit::Size<Pixels>>,
}

/// The Kit's pop-up around a key, as `placed` sets it up.
pub(super) struct Placed {
	pub(super) popup: Popup,
	/// The anchor it was placed by, flipped or not.
	pub(super) anchor: Anchor,
	/// Whether its own size is known, which a floating one needs to pick its side.
	pub(super) sized: bool,
}

/// The Kit's pop-up around `trigger`. A hanging one is held down to the lower edge of the bar
/// holding its key. Any other floats `OFFSET` off its key on `anchor`'s side, or on the other side
/// when only that one has room for it, so it never covers its key.
pub(super) fn placed<T: Trigger>(id: &str, anchor: Anchor, hang: bool, trigger: T, window: &mut Window, cx: &mut App) -> Placed {
	// The key as last drawn: the key itself while closed, so the first open frame is close, then the
	// box the Kit anchors to, which can round half a point apart from it.
	let seen = window.use_keyed_state(ElementId::Name(format!("popup-seen:{id}").into()), cx, |_, _| Rc::new(Cell::new(Seen::default()))).read(cx).clone();
	let (anchor, offset) = if hang {
		let to_bar = seen.get().key.and_then(|key| bar_edge(key, window, cx).map(|edge| (edge - key.bottom()).max(px(0.))));
		(anchor, to_bar.unwrap_or(px(0.)))
	} else {
		(fitted(anchor, seen.get(), window.viewport_size().height), OFFSET)
	};
	let sized = seen.get().size.is_some();
	// The layout check finds a pop-up's key by this region.
	let key = div()
		.id(reg(&format!("pop-key:{id}")))
		.when(hang, |key| key.flex().flex_none())
		.when(!hang, |key| key.max_w_full().min_w_0())
		.child(trigger)
		.on_prepaint({
			let seen = seen.clone();
			move |key, _, _| seen.set(Seen { key: Some(key), ..seen.get() })
		});
	let popup = Popup::new(SharedString::from(format!("popup:{id}")), key.test_support().into_any_element())
		.anchor(anchor)
		.offset(offset)
		.on_position(move |at, key| seen.set(Seen { key: Some(key), size: Some(at.bounds.size) }));
	Placed { popup, anchor, sized }
}

/// `anchor`, or its mirror above or below the key when the pop-up of the size last drawn has no
/// room on `anchor`'s side and the other side has more.
fn fitted(anchor: Anchor, seen: Seen, window_h: Pixels) -> Anchor {
	let (Some(key), Some(size)) = (seen.key, seen.size) else { return anchor };
	let below = window_h - POPUP_EDGE - key.bottom() - OFFSET;
	let above = key.top() - POPUP_EDGE - OFFSET;
	let (mirror, here, there) = match anchor {
		Anchor::TopLeft => (Anchor::BottomLeft, below, above),
		Anchor::TopCenter => (Anchor::BottomCenter, below, above),
		Anchor::TopRight => (Anchor::BottomRight, below, above),
		Anchor::BottomLeft => (Anchor::TopLeft, above, below),
		Anchor::BottomCenter => (Anchor::TopCenter, above, below),
		Anchor::BottomRight => (Anchor::TopRight, above, below),
		Anchor::LeftCenter | Anchor::RightCenter => return anchor,
	};
	if size.height > here && there > here { mirror } else { anchor }
}
