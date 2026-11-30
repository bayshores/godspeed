//! One-line text field with an optional error line, plus the shared Quiet field well (`well`) used
//! by text, date, and time fields. Quiet draws no outline around a field: focus is shown by
//! stepping its fill up with `moves.focus` and by the blinking caret. Leaving a field on Esc is
//! owned by `Frame::dismiss` (or an enclosing dialog) so focus stays inside the frame.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, SharedString, TestSupportExt as _, Window, div};

use super::ctl;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// Chrome configuration for Quiet's shared field well.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by text, date, and time fields and layout_check::screens_fields"))]
pub(crate) struct WellSpec<'a> {
	pub(crate) page: &'a str,
	pub(crate) thing: &'a str,
	pub(crate) focused: bool,
	pub(crate) full_width: bool,
	pub(crate) error: Option<SharedString>,
}

/// Quiet's shared field well: `tokens.field` height, padding, corner radius, `moves.focus` fill
/// glide, and optional error line `error_gap` below.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "used by text, date, and time fields and layout_check::screens_fields"))]
pub(crate) fn well(spec: WellSpec<'_>, inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl(spec.page, spec.thing);
	let move_focus = cx.look().moves.focus;
	let look = &cx.look().tokens.field;
	let (fill_rest, fill_focused, height, side, radius, error_color, error_gap) = (look.fill, look.focused, look.height, look.side, look.radius, look.error, look.error_gap);
	let fill = window.with_element_namespace(id.clone(), |window| motion::to("fill", if spec.focused { fill_focused } else { fill_rest }, move_focus, Travel::Tone, window, cx));
	let box_el = div()
		.id(id)
		.when(spec.full_width, |el| el.w_full())
		.h(height)
		.px(side)
		.flex()
		.items_center()
		.rounded(radius)
		.bg(fill)
		.child(inner)
		.test_support();
	let error_line = spec.error.map(|text| Words::new(text, Role::Ui, error_color).named(spec.page, &format!("{}-error", spec.thing)));
	v_flex().when(spec.full_width, |el| el.w_full()).gap(error_gap).child(box_el).children(error_line).into_any_element()
}

/// A Quiet one-line field bound to `state`, with an optional error line below it.
#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "called by the pages that draw one-line fields, and by layout_check::screens_fields"))]
pub(crate) fn field(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let tokens = &cx.look().tokens;
	let input = Input::new(state).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.body.size).line_height(tokens.type_.body.line).text_color(tokens.text.one);
	well(WellSpec { page, thing, focused, full_width: true, error }, div().flex_1().min_w_0().child(input), window, cx)
}
