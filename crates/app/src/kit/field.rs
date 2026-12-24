//! The boxes the learner types in: the one-line field with an optional error line, whose well the
//! text, date and time fields share, and the box for several lines. All lie on one glass
//! (`typing_glass`): a dark well at rest, which darkens as its rim comes up when it takes the
//! keyboard, keeping its size.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Size, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Context, Div, ElementId, Entity, Focusable as _, Hsla, MouseButton, Pixels, SharedString, Stateful, Subscription, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::ctl;
use super::error_line::{bar_field_error, field_error};
use super::{glass, pixel, popup};
use super::words::Role;
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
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

/// Shared field box: 40 px tall on the typing boxes' glass, with an optional error line below.
pub(crate) fn well(spec: WellSpec<'_>, inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let height = cx.look().tokens.field.height;
	well_with(spec, (height, false), inner, window, cx)
}

/// The glass under every box the learner types in, with corners of `radius`: the dark well, which
/// darkens as its rim comes up while the box `id` holds the keyboard.
pub(crate) fn typing_glass(id: ElementId, focused: bool, radius: Pixels, window: &mut Window, cx: &mut App) -> Glass {
	let (mv, rest, focus) = {
		let look = cx.look();
		(look.moves.focus, look.tokens.glass.well, look.tokens.glass.well_focus)
	};
	let held = window.with_element_namespace(id, |window| motion::to("ring", if focused { 1. } else { 0. }, mv, Travel::Tone, window, cx).clamp(0., 1.));
	let rim = focus.rim.filter(|_| held > 0.01).map(|rim| rim.faded(held));
	Glass { fill: mix(rest.fill, focus.fill, held), rim, radius, ..focus }
}

/// The box `id`, called `label`, for words over several lines on the typing boxes' glass, its corners of `radius` and
/// its words starting `side` in from its edge, in the interface's body type unless `style` changes it.
pub(crate) fn area_box(id: ElementId, label: impl Into<SharedString>, state: &Entity<TextareaState>, (radius, side): (Pixels, Pixels), style: impl FnOnce(Textarea) -> Textarea, window: &mut Window, cx: &mut App) -> Stateful<Div> {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let ground = typing_glass(id.clone(), focused, radius, window, cx);
	let tokens = &cx.look().tokens;
	let body = tokens.type_.body;
	let area = Textarea::new(state).aria_label(label).appearance(false).font_family(tokens.fonts.ui).text_size(body.size).line_height(body.line).text_color(tokens.text.one);
	// gpui's text area always pads its words itself, so the box adds only the rest.
	let inset = div().id(id).relative().w_full().px(side - Size::Medium.input_px()).py(side - Size::Medium.input_py());
	focused_by_press(inset, state).child(glass::backdrop(ground)).child(style(area))
}

/// Gives `state` the keyboard for a press anywhere on `el`: its text area is only as tall as its
/// lines, so the room around it would take no press.
pub(crate) fn focused_by_press(el: Stateful<Div>, state: &Entity<TextareaState>) -> Stateful<Div> {
	let state = state.clone();
	el.cursor_text().on_mouse_down(MouseButton::Left, move |_, window, cx| {
		if !window.default_prevented() {
			state.update(cx, |state, cx| state.focus(window, cx));
			window.prevent_default();
		}
	})
}

/// Runs `left` when the learner leaves the one-line field `state` for something else in the window.
/// Going to another app is not leaving it: the field keeps its words, and has the keyboard again
/// when the window comes back.
pub(crate) fn on_left<T: 'static>(state: &Entity<InputState>, window: &mut Window, cx: &mut Context<T>, left: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static) -> Subscription {
	let left = Rc::new(left);
	// The window went to the back while the field had the keyboard.
	let away = Rc::new(Cell::new(false));
	let (on_blur, went_away) = (left.clone(), away.clone());
	let blurred = cx.subscribe_in(state, window, move |this, _, event: &InputEvent, window, cx| {
		if !matches!(event, InputEvent::Blur) {
			return;
		}
		if window.is_window_active() {
			on_blur(this, window, cx);
		} else {
			went_away.set(true);
		}
	});
	let field = state.downgrade();
	let returned = cx.observe_window_activation(window, move |_, window, cx| {
		if !window.is_window_active() || !away.take() {
			return;
		}
		// The press that brings the window back can move the keyboard before a frame is drawn, and
		// the field then sends no blur of its own.
		let (field, left) = (field.clone(), left.clone());
		cx.on_next_frame(window, move |this, window, cx| {
			if field.upgrade().is_some_and(|field| !field.read(cx).focus_handle(cx).is_focused(window)) {
				left(this, window, cx);
			}
		});
	});
	Subscription::join(blurred, returned)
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

fn well_with(spec: WellSpec<'_>, (height, floating_error): (Pixels, bool), inner: impl IntoElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let id = ctl(spec.page, spec.thing);
	let (radius, side, error_color, error_gap) = {
		let tokens = &cx.look().tokens;
		(tokens.field.radius, tokens.field.side, tokens.error_ink(), tokens.field.error_gap)
	};
	let shown = typing_glass(id.clone(), spec.focused, radius, window, cx);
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

/// A one-line field on a sheet. A screen reader calls it `label`.
pub(crate) fn field(page: &str, thing: &str, label: impl Into<SharedString>, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing, label.into()), state, error, FieldPlace::Sheet, 1., window, cx)
}

/// A 40-point inline rename field in the wide chat sheet header, keeping a floating error pill so
/// validation errors never shift the chat below it.
pub(crate) fn in_sheet_header(page: &str, thing: &str, label: impl Into<SharedString>, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing, label.into()), state, error, FieldPlace::SheetHeader, 1., window, cx)
}

/// As `field`, fading its inner input text to `inner_opacity` while its rounded well grows open.
pub(crate) fn field_faded(page: &str, thing: &str, label: impl Into<SharedString>, state: &Entity<InputState>, inner_opacity: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing, label.into()), state, None, FieldPlace::Sheet, inner_opacity, window, cx)
}

/// A one-line field inside the top bar (follows the capped `1.0×..=1.25×` bar text scale).
pub(crate) fn in_bar(page: &str, thing: &str, label: impl Into<SharedString>, state: &Entity<InputState>, error: Option<SharedString>, window: &mut Window, cx: &mut App) -> AnyElement {
	field_with((page, thing, label.into()), state, error, FieldPlace::Bar, 1., window, cx)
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

fn field_with((page, thing, label): (&str, &str, SharedString), state: &Entity<InputState>, error: Option<SharedString>, place: FieldPlace, inner_opacity: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let focused = state.read(cx).focus_handle(cx).is_focused(window);
	let tokens = &cx.look().tokens;
	let (height, floating_error, fixed_scale) = match place {
		FieldPlace::Sheet => (tokens.field.height, false, false),
		FieldPlace::SheetHeader => (tokens.field.height, true, false),
		FieldPlace::Bar => (bar_field_height(tokens.size.bar_h), true, true),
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
	let inner = div().flex_1().min_w_0().when(inner_opacity < 1., |el| el.overflow_hidden().opacity(inner_opacity)).child(input.aria_label(label));
	well_with(WellSpec { page, thing, focused, full_width: true, error }, (height, floating_error), inner, window, cx)
}
