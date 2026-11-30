//! `v0.6.83` Home header pieces: left-aligned Literata Light `"godspeed"` page title (`64 px` wide,
//! `44 px` narrow) and the crisp single-row `.lh-well` study box (`What do you want to study?`,
//! optional space picker, and `Study` key).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Focusable as _, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::keys::KeyKind;
use crate::kit::study::{space_chip, study_field, study_key};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::pages::home::HomeModel;

/// `"godspeed"` page title in Literata Light (`64 px` wide, `44 px` narrow).
pub(super) fn wordmark(narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let role = if narrow { tokens.type_.page_title_narrow } else { tokens.type_.page_title };
	div()
		.id(ElementId::Name("txt:home:wordmark".into()))
		.flex_none()
		.font_family(tokens.fonts.display)
		.text_size(role.size)
		.line_height(role.line)
		.font_weight(role.weight)
		.text_color(tokens.text.one)
		.whitespace_nowrap()
		.child("godspeed")
		.test_support()
		.into_any_element()
}

/// Crisp `.lh-well` study box on Home: single horizontal row on medium/wide pages with the space
/// picker and `Study` key inline; stacks its controls neatly if narrow.
pub(super) fn study_box(model: &HomeModel, width: Pixels, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (nudge, focus) = (cx.look().moves.nudge, cx.look().moves.focus);
	let focused = model.field.read(cx).focus_handle(cx).is_focused(window);
	let nudging = model.nudged.is_some_and(|nudged| nudged.at(Move { length: nudge, curve: Curve::Linear }, std::time::Duration::ZERO, Travel::Tone, window, cx) < 1.);
	let (rest_border, focus_border, rest_fill, nudge_fill) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.border, tokens.field.focus_border, tokens.surface.page_well, tokens.surface.raised_hover)
	};
	let border = motion::to("home:box-border", if focused || nudging { focus_border } else { rest_border }, focus, Travel::Tone, window, cx);
	let fill = motion::to("home:box-fill", if nudging { nudge_fill } else { rest_fill }, focus, Travel::Tone, window, cx);
	let field = study_field(model, cx);
	let chip = space_chip(model, window, cx);
	// NextCard or "Add a space" owns Home's bright main key, so Study in the header bar stays a
	// plain plate key matching `v0.6.83`'s `StudyLine`.
	let study_btn = study_key(model, KeyKind::Plain, cx);
	let tokens = &cx.look().tokens;
	let field_wrap = div().id(ctl("home", "field")).flex_1().min_w_0().min_h(tokens.type_.field.line).child(field).test_support();
	let error = model.lesson_error.clone().map(|why| {
		div()
			.w(width)
			.pt(px(8.))
			.child(Words::new(why, Role::Ui, tokens.status.wrong).named("home", "lesson-error").wraps())
	});
	let box_el = if narrow {
		let controls = h_flex().w_full().items_center().gap(px(8.)).children(chip).child(div().flex_1()).child(study_btn);
		v_flex()
			.id(reg("home:box"))
			.w(width)
			.flex_none()
			.pt(px(12.))
			.px(px(14.))
			.pb(px(10.))
			.gap(px(8.))
			.rounded(tokens.radius.field)
			.border_2()
			.border_color(border)
			.bg(fill)
			.child(field_wrap)
			.child(controls)
			.test_support()
			.into_any_element()
	} else {
		h_flex()
			.id(reg("home:box"))
			.w(width)
			.flex_none()
			.items_center()
			.gap(px(8.))
			.py(px(6.))
			.pl(px(16.))
			.pr(px(6.))
			.rounded(tokens.radius.field)
			.border_2()
			.border_color(border)
			.bg(fill)
			.child(field_wrap)
			.children(chip)
			.child(study_btn)
			.test_support()
			.into_any_element()
	};
	match error {
		Some(err) => v_flex().w(width).flex_none().child(box_el).child(err).into_any_element(),
		None => box_el,
	}
}
