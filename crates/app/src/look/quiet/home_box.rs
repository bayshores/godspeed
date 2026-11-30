//! Quiet's wordmark and Home box: the one raised object on Home, where a new lesson's topic is
//! typed. Its field grows to six lines; under it the space chip, with two or more open spaces, and
//! "Study" at the right. While the field has the keys, and for a moment after "Study" is pressed
//! with nothing typed, the box steps up a tone.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Focusable as _, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::keys::KeyKind;
use crate::kit::study::{space_chip, study_field, study_key};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::pages::home::{HomeForm, HomeModel};

/// The box's bottom row, where the chip and "Study" sit.
const KEY_ROW: f32 = 44.;

/// "godspeed", over the box.
pub(super) fn wordmark(narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div().flex().justify_center().child(Words::new("godspeed", Role::Mark { narrow }, tokens.text.one).named("home", "wordmark")).into_any_element()
}

pub(super) fn study_box(model: &HomeModel, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let (nudge, focus) = (cx.look().moves.nudge, cx.look().moves.focus);
	let tokens = &cx.look().tokens;
	let focused = model.field.read(cx).focus_handle(cx).is_focused(window);
	let nudging = model.nudged.is_some_and(|nudged| nudged.at(Move { length: nudge, curve: Curve::Linear }, std::time::Duration::ZERO, Travel::Tone, window, cx) < 1.);
	let (raised, up) = (tokens.surface.raised, tokens.surface.raised_hover);
	let fill = motion::to("home:box-fill", if focused || nudging { up } else { raised }, focus, Travel::Tone, window, cx);
	let field = study_field(model, cx);
	// A new learner's one bright key is "Add a space", so "Study" is an ordinary key on the box.
	let kind = if model.form == HomeForm::NewLearner { KeyKind::OnRaised } else { KeyKind::Main };
	let row = h_flex().h(px(KEY_ROW)).flex_none().gap(px(8.)).children(space_chip(model, window, cx)).child(div().flex_1()).child(study_key(model, kind, cx));
	let tokens = &cx.look().tokens;
	let error = model.lesson_error.clone().map(|why| {
		div()
			.w(width)
			.pt(px(8.))
			.child(Words::new(why, Role::Ui, tokens.status.wrong).named("home", "lesson-error").wraps())
	});
	let box_el = v_flex()
		.id(reg("home:box"))
		.w(width)
		.flex_none()
		.pt(px(16.))
		.px(px(16.))
		.pb(px(12.))
		.rounded(tokens.radius.field)
		.shadow(tokens.shadow.raised.clone())
		.bg(fill)
		.child(div().id(ctl("home", "field")).min_h(tokens.type_.field.line).child(field).test_support())
		.child(row)
		.test_support();
	match error {
		Some(err) => v_flex().w(width).flex_none().child(box_el).child(err).into_any_element(),
		None => box_el.into_any_element(),
	}
}
