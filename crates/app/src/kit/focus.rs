//! The keys of the kit's controls. Each control is a stop of the Tab order, in the order the page
//! draws it, and Enter or Space presses it. A press of the pointer leaves the keys where they
//! were, as a click on a key does in today's app. Quiet's ring shows round a control only while it
//! has the keys from the keyboard, so after Tab and never after a click, and fades in and out with
//! the look's focus move.

use gpui_kit::{AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Styled, TestSupportExt as _, Window, div, px};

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

/// Quiet's keyboard focus ring around `corner`, fading in while `shown` is true.
pub(crate) fn ring(shown: bool, id: &ElementId, corner: Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let share = ring_share(shown, id, window, cx);
	let ring = cx.look().tokens.ring;
	(share > 0.).then(|| {
		div().absolute().top(-ring.outside).left(-ring.outside).right(-ring.outside).bottom(-ring.outside).rounded(corner + ring.outside).border(ring.width).border_color(ring.color.opacity(share)).into_any_element()
	})
}

/// A rounded ring in `color`, `gap` off the part, matching small check and mark controls.
pub(crate) fn ring_off(color: Hsla, gap: Pixels, shown: bool, id: &ElementId, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let share = ring_share(shown, id, window, cx);
	let tokens = &cx.look().tokens;
	let out = gap + tokens.ring.width;
	(share > 0.).then(|| {
		div()
			.absolute()
			.top(-out)
			.left(-out)
			.right(-out)
			.bottom(-out)
			.rounded(tokens.radius.mark_key + out)
			.border(tokens.ring.width)
			.border_color(color.opacity(share))
			.into_any_element()
	})
}

/// How far a ring has faded in, under the part `id`.
fn ring_share(shown: bool, id: &ElementId, window: &mut Window, cx: &mut App) -> f32 {
	window.with_element_namespace(id.clone(), |window| motion::to("ring", if shown { 1. } else { 0. }, cx.look().moves.focus, Travel::Tone, window, cx))
}

/// Quiet's keyboard focus ring inset inside a `0 px`-corner bar key's own bounds, optionally
/// tinted to `ring_color` so lit space tabs keep high contrast (`#0c0c0c` on colored tabs).
fn ring_inset(shown: bool, id: &ElementId, ring_color: Option<Hsla>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let share = ring_share(shown, id, window, cx);
	let ring = cx.look().tokens.ring;
	let color = ring_color.unwrap_or(ring.color);
	(share > 0.).then(|| div().absolute().inset_0().border(ring.width).border_color(color.opacity(share)).into_any_element())
}

fn attach_focus<E: InteractiveElement + ParentElement + Styled>(control: E, keys: &FocusHandle, drawn: Option<AnyElement>) -> E {
	control.relative().track_focus(keys).on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default()).children(drawn)
}

/// The control `control`, named `id`, taking the keys with `keys`, and showing Quiet's ring round
/// its `corner` while it has them from the keyboard.
pub(crate) fn take_with<E: InteractiveElement + ParentElement + Styled>(control: E, id: &ElementId, keys: &FocusHandle, corner: Pixels, window: &mut Window, cx: &mut App) -> E {
	let drawn = ring(keys.is_focused(window) && window.last_input_was_keyboard(), id, corner, window, cx);
	attach_focus(control, keys, drawn)
}

/// As `take_with`, drawing an inset 2 px keyboard focus ring inside the control's own bounds and
/// attaching a zero-size `inset-ring:<id>` marker for `tab_order` ring-bound checks.
pub(crate) fn take_inset_with<E: InteractiveElement + ParentElement + Styled>(
	control: E,
	id: &ElementId,
	keys: &FocusHandle,
	ring_color: Option<Hsla>,
	window: &mut Window,
	cx: &mut App,
) -> E {
	let drawn = ring_inset(keys.is_focused(window) && window.last_input_was_keyboard(), id, ring_color, window, cx);
	let marker = match id {
		ElementId::Name(name) => Some(div().id(ElementId::Name(format!("inset-ring:{name}").into())).absolute().top_0().left_0().size(px(0.)).test_support()),
		_ => None,
	};
	attach_focus(control, keys, drawn).children(marker)
}

/// The control `control`, named `id`, taking the keys, with the ring round its `corner` while it
/// has them from the keyboard.
pub(crate) fn take<E: InteractiveElement + ParentElement + Styled>(control: E, id: &ElementId, corner: Pixels, window: &mut Window, cx: &mut App) -> E {
	let keys = handle(id, window, cx);
	take_with(control, id, &keys, corner, window, cx)
}
