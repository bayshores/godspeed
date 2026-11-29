//! The keys of the kit's controls. Each control is a stop of the Tab order, in the order the page
//! draws it, and Enter or Space presses it. A press of the pointer leaves the keys where they
//! were, as a click on a key does in today's app. Quiet's ring shows round a control only while it
//! has the keys from the keyboard, so after Tab and never after a click, and fades in and out with
//! the look's focus move.

use gpui_kit::{App, ElementId, FocusHandle, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Styled, Window, div};

use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// The keys of the control `id`, kept between frames.
pub(crate) fn handle(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
	window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone()
}

/// Whether the keys from the keyboard are in the control of `handle` or in one inside it, which
/// shows a row's own keys as the pointer over it does.
pub(crate) fn within(handle: &FocusHandle, window: &Window, cx: &App) -> bool {
	handle.contains_focused(window, cx) && window.last_input_was_keyboard()
}

/// The control `control`, named `id`, taking the keys, with the ring round its `corner` while it
/// has them from the keyboard.
pub(crate) fn take<E: InteractiveElement + ParentElement + Styled>(control: E, id: &ElementId, corner: Pixels, window: &mut Window, cx: &mut App) -> E {
	let keys = handle(id, window, cx);
	let shown = keys.is_focused(window) && window.last_input_was_keyboard();
	let share = window.with_element_namespace(id.clone(), |window| motion::to("ring", if shown { 1. } else { 0. }, cx.look().moves.focus, Travel::Tone, window, cx));
	let ring = cx.look().tokens.ring;
	let drawn = (share > 0.).then(|| {
		div().absolute().top(-ring.outside).left(-ring.outside).right(-ring.outside).bottom(-ring.outside).rounded(corner + ring.outside).border(ring.width).border_color(ring.color.opacity(share)).into_any_element()
	});
	control.relative().track_focus(&keys).on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default()).children(drawn)
}
