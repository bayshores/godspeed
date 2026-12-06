//! One-line text field with an optional error line, plus the shared `.lh-well` field box used by
//! text, date, and time fields. A field is a borderless 2 px notched well at rest; while focused
//! it wears a 2 px inset ring transitioning over 110 ms, keeping identical layout metrics with zero
//! 1 px jump.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Focusable as _, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::pixel;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// Chrome configuration for Quiet's shared field well.
pub(crate) struct WellSpec<'a> {
	pub(crate) page: &'a str,
	pub(crate) thing: &'a str,
	pub(crate) focused: bool,
	pub(crate) full_width: bool,
	pub(crate) error: Option<SharedString>,
}

/// Shared `.lh-well` field box: 40 px tall, borderless 2 px notched well at rest, and a 2 px
/// inset `--ring` frame fading in over 110 ms when focused, with optional error line below.
pub(crate) fn well(spec: WellSpec<'_>, inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	well_with(spec, cx.look().tokens.field.fill, false, inner, window, cx)
}

fn well_with(spec: WellSpec<'_>, rest_fill: gpui_kit::Hsla, fixed: bool, inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl(spec.page, spec.thing);
	let move_focus = cx.look().moves.focus;
	let look = &cx.look().tokens.field;
	let (ring, height, side, error_color, error_gap) = (look.focus_border, look.height, look.side, look.error, look.error_gap);
	let ring_alpha = window.with_element_namespace(id.clone(), |window| {
		motion::to("ring", if spec.focused { 1. } else { 0. }, move_focus, Travel::Tone, window, cx).clamp(0., 1.)
	});
	let inset_border = (ring_alpha > 0.01).then_some(ring.opacity(ring_alpha));
	let box_el = div()
		.id(id)
		.relative()
		.when(spec.full_width, |el| el.w_full())
		.h(height)
		.px(side)
		.flex()
		.items_center()
		.child(pixel::notched_backdrop(rest_fill, inset_border))
		.child(inner)
		.test_support();
	let error_line = spec.error.map(|text| {
		let line = Words::new(text, Role::Ui, error_color).named(spec.page, &format!("{}-error", spec.thing));
		if fixed { line.fixed() } else { line }
	});
	v_flex().when(spec.full_width, |el| el.w_full()).gap(error_gap).child(box_el).children(error_line).into_any_element()
}

#[derive(Clone, Copy)]
enum FieldPlace {
	Sheet,
	Page,
	Bar,
}

/// A one-line field nested inside a `.lh-sheet`, stepping down to `tokens.surface.well`.
pub(crate) fn field(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with(page, thing, state, error, FieldPlace::Sheet, window, cx)
}

/// A one-line field sitting directly on the bare page, stepping up to `tokens.surface.page_well`.
pub(crate) fn on_page(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with(page, thing, state, error, FieldPlace::Page, window, cx)
}

/// A one-line field inside the top bar (follows the capped `1.0×..=1.25×` bar text scale).
pub(crate) fn in_bar(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with(page, thing, state, error, FieldPlace::Bar, window, cx)
}

/// A single-line `Input` on the top bar's gently capped `1.0×..=1.25×` scale (`Role::fixed`).
/// Sets height via Styled::h (Input's own height method only runs on multi-line inputs) so rem-based input sizing never scales it.
pub(crate) fn bar_input(state: &Entity<InputState>, role: Role, color: Hsla, height: Pixels, pad_y: Pixels, cx: &App) -> Input {
	let tokens = &cx.look().tokens;
	let type_role = role.fixed(tokens);
	Styled::h(
		Input::new(state)
			.appearance(false)
			.font_family(tokens.fonts.ui)
			.text_size(type_role.size)
			.line_height(type_role.line)
			.py(pad_y)
			.text_color(color),
		height,
	)
}

fn field_with(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, place: FieldPlace, window: &mut Window, cx: &mut App) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let tokens = &cx.look().tokens;
	let fixed = matches!(place, FieldPlace::Bar);
	let fill = match place {
		FieldPlace::Sheet => tokens.field.fill,
		FieldPlace::Page | FieldPlace::Bar => tokens.surface.page_well,
	};
	let input = if fixed {
		bar_input(state, Role::Body, tokens.text.one, tokens.field.height, px(6.), cx).px(px(0.))
	} else {
		Input::new(state)
			.appearance(false)
			.font_family(tokens.fonts.ui)
			.text_size(tokens.type_.body.size)
			.line_height(tokens.type_.body.line)
			.text_color(tokens.text.one)
			.px(px(0.))
	};
	well_with(WellSpec { page, thing, focused, full_width: true, error }, fill, fixed, div().flex_1().min_w_0().child(input), window, cx)
}
