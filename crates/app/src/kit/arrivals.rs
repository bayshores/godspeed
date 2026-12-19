//! A part that comes while its page shows opens its room first and then fades in (`Room`); one
//! that was there when the page first drew stands at rest.

use gpui_kit::{AnyElement, App, ElementId, SharedString, Window, px};

use crate::motion::room::Room;

/// The ids drawn on the frame before under `state`, or `None` on the first frame, and `ids` kept
/// for the next. An id that is not among them has just come.
pub(crate) fn drawn_last_frame(state: &str, ids: Vec<SharedString>, window: &mut Window, cx: &mut App) -> Option<Vec<SharedString>> {
	let kept = window.use_keyed_state(ElementId::Name(format!("{state}:drawn").into()), cx, |_, _| None::<Vec<SharedString>>);
	kept.update(cx, |kept, _| kept.replace(ids))
}

/// `part` in its room named `id`, `gap` under what is above it. A part that `arrives` comes from
/// nothing; one that is no longer `shown` fades out where it stands and then its room shuts. None
/// once a part that left has gone.
pub(crate) fn in_room(id: &ElementId, (shown, arrives): (bool, bool), (gap, part): (f32, AnyElement), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if arrives {
		Room::of(id, false, window, cx);
	}
	Room::of(id, shown, window, cx).row(id, px(gap), part, window, cx)
}
