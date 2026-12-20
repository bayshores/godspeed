//! One-line text field with an optional error line, plus the shared `.lh-well` field box used by
//! text, date, and time fields. A field is a dark glass well at rest; as it takes the keyboard it
//! darkens and its rim comes up, keeping its size.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Entity, Focusable as _, Hsla, Pixels, SharedString, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::ctl;
use super::error_line::{bar_field_error, field_error};
use super::{glass, pixel, popup};
use super::words::Role;
use crate::look::ActiveLook as _;
use crate::look::glass::{Glass, Rim};
use crate::look::tint::mix;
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
	let (fill, height) = {
		let f = &cx.look().tokens.field;
		(f.fill, f.height)
	};
	well_with(spec, fill, (height, false), inner, window, cx)
}

fn bar_field_height(bar_h: Pixels) -> Pixels {
	(bar_h - px(12.)).clamp(px(34.), px(40.))
}

fn bar_error_pill(
	spec: &WellSpec<'_>,
	anchor: &Rc<Cell<Option<Bounds<Pixels>>>>,
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let (wrong_ink, popup_fill, bar_h) = {
		let t = &cx.look().tokens;
		(t.error_ink(), t.menu.fill, t.size.bar_h)
	};
	let (err_el, offset, opacity) = bar_field_error(spec.page, spec.thing, spec.error.clone(), wrong_ink, window, cx)?;
	let pill_w = window
		.use_keyed_state(ElementId::Name(format!("bar-err-w:{}:{}", spec.page, spec.thing).into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>)))
		.read(cx)
		.clone();
	let bounds = anchor.get();
	let viewport = window.viewport_size();
	let edge_pad = px(8.);
	let max_w = (viewport.width - edge_pad * 2.).min(px(320.)).max(px(120.));
	let top = bounds
		.map(|b| popup::bar_edge(b, window, cx).map_or(b.bottom(), |edge| edge.max(b.bottom())))
		.unwrap_or(bar_h)
		+ px(6.);
	let known_w = pill_w.get().unwrap_or(max_w).min(max_w);
	let left = bounds
		.map(|b| b.left())
		.unwrap_or(edge_pad)
		.clamp(edge_pad, (viewport.width - edge_pad - known_w).max(edge_pad));
	let track_w = pill_w;
	let pill = div()
		.id(ElementId::Name(format!("bar-field-error:{}:{}", spec.page, spec.thing).into()))
		.relative()
		.max_w(max_w)
		.px(px(10.))
		.py(px(6.))
		.top(offset)
		.opacity(opacity)
		.child(pixel::popup_backdrop(popup_fill, cx))
		.child(err_el)
		.on_prepaint(move |painted, window, _| {
			let next = Some(painted.size.width);
			if track_w.replace(next) != next {
				motion::redraw_next_frame(window);
			}
		})
		.test_support();
	Some(deferred(anchored().position(point(left, top)).child(pill)).with_priority(105).into_any_element())
}

fn well_with(spec: WellSpec<'_>, rest_fill: gpui_kit::Hsla, (height, floating_error): (Pixels, bool), inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl(spec.page, spec.thing);
	let (move_focus, focus, radius, side, error_color, error_gap) = {
		let look = cx.look();
		let f = &look.tokens.field;
		(look.moves.focus, look.tokens.glass.well_focus, f.radius, f.side, look.tokens.error_ink(), f.error_gap)
	};
	let ring_alpha = window.with_element_namespace(id.clone(), |window| {
		motion::to("ring", if spec.focused { 1. } else { 0. }, move_focus, Travel::Tone, window, cx).clamp(0., 1.)
	});
	// The well darkens and its rim comes up as it takes the keyboard.
	let rim = focus.rim.filter(|_| ring_alpha > 0.01).map(|rim| Rim { top: rim.top.opacity(ring_alpha), bottom: rim.bottom.opacity(ring_alpha) });
	let shown = Glass { fill: mix(rest_fill, focus.fill, ring_alpha), rim, radius, ..focus };
	let box_el = div()
		.id(id)
		.relative()
		.when(spec.full_width, |el| el.w_full())
		.h(height)
		.px(side)
		.flex()
		.items_center()
		.child(glass::backdrop(shown))
		.child(inner)
		.test_support();
	if floating_error {
		let anchor = window
			.use_keyed_state(ElementId::Name(format!("bar-field-bounds:{}:{}", spec.page, spec.thing).into()), cx, |_, _| Rc::new(Cell::new(None::<Bounds<Pixels>>)))
			.read(cx)
			.clone();
		let floating = bar_error_pill(&spec, &anchor, window, cx);
		let showing_error = floating.is_some();
		let track = anchor;
		let box_el = box_el.on_prepaint(move |bounds, window, _| {
			let prev = track.replace(Some(bounds));
			if prev.is_none() || (showing_error && prev != Some(bounds)) {
				motion::redraw_next_frame(window);
			}
		});
		return div().when(spec.full_width, |el| el.w_full()).flex().items_center().child(box_el).children(floating).into_any_element();
	}
	let error_line = field_error(spec.page, spec.thing, spec.error, error_color, window, cx);
	v_flex().when(spec.full_width, |el| el.w_full()).gap(error_gap).child(box_el).children(error_line).into_any_element()
}

#[derive(Clone, Copy)]
enum FieldPlace {
	Sheet,
	SheetHeader,
	Bar,
}

/// A one-line field nested inside a `.lh-sheet`, stepping down to `tokens.surface.well`.
pub(crate) fn field(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing), state, error, FieldPlace::Sheet, 1., window, cx)
}

/// A 40-point inline rename field in the wide chat sheet header, keeping a floating error pill so
/// validation errors never shift the chat below it.
pub(crate) fn in_sheet_header(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing), state, error, FieldPlace::SheetHeader, 1., window, cx)
}

/// As `field`, fading its inner input text to `inner_opacity` while its rounded well grows open.
pub(crate) fn field_faded(page: &str, thing: &str, state: &Entity<InputState>, inner_opacity: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing), state, None, FieldPlace::Sheet, inner_opacity, window, cx)
}

/// A one-line field inside the top bar (follows the capped `1.0×..=1.25×` bar text scale).
pub(crate) fn in_bar(page: &str, thing: &str, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing), state, error, FieldPlace::Bar, 1., window, cx)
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

fn field_with((page, thing): (&str, &str), state: &Entity<InputState>, error: Option<SharedString>, place: FieldPlace, inner_opacity: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let tokens = &cx.look().tokens;
	let (fill, height, floating_error, fixed_scale) = match place {
		FieldPlace::Sheet => (tokens.field.fill, tokens.field.height, false, false),
		FieldPlace::SheetHeader => (tokens.field.fill, tokens.field.height, true, false),
		FieldPlace::Bar => (tokens.surface.page_well, bar_field_height(tokens.size.bar_h), true, true),
	};
	let input = if fixed_scale {
		bar_input(state, Role::Body, tokens.text.one, height, px(4.), cx).px(px(0.))
	} else {
		Input::new(state)
			.appearance(false)
			.font_family(tokens.fonts.ui)
			.text_size(tokens.type_.body.size)
			.line_height(tokens.type_.body.line)
			.text_color(tokens.text.one)
			.px(px(0.))
	};
	let inner = div().flex_1().min_w_0().when(inner_opacity < 1., |el| el.overflow_hidden().opacity(inner_opacity)).child(input);
	well_with(WellSpec { page, thing, focused, full_width: true, error }, fill, (height, floating_error), inner, window, cx)
}
