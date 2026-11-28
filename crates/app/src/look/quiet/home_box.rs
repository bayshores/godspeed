//! Quiet's wordmark and Home box: the one raised object on Home, where a new lesson's topic is
//! typed. Its field grows to six lines; under it the space chip, with two or more open spaces, and
//! "Study" at the right. While the field has the keys, and for a moment after "Study" is pressed
//! with nothing typed, the box steps up a tone.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Focusable as _, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::space_menu::space_menu;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::pages::home::{HomeForm, HomeModel, HomePage};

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
	let tokens = &cx.look().tokens;
	let field = Textarea::new(&model.field).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.field.size).line_height(tokens.type_.field.line).text_color(tokens.text.one);
	let page = model.page.clone();
	// A new learner's one bright key is "Add a space", so "Study" is an ordinary key on the box.
	let kind = if model.form == HomeForm::NewLearner { KeyKind::OnRaised } else { KeyKind::Main };
	let (words, mark) = if kind == KeyKind::Main { (tokens.text.on_main, tokens.text.main_mark) } else { (tokens.text.one, tokens.text.three) };
	let study = Key::new(ctl("home", "study"), kind)
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.gap(px(6.))
		.child(Words::new("Study", Role::Key, words).named("home", "study"))
		.child(Icon::new(IconName::CornerDownLeft).size(px(14.)).text_color(mark))
		.on_click(move |_, window, cx| page.update(cx, |page, cx| page.study(window, cx)));
	let row = h_flex().h(px(KEY_ROW)).flex_none().gap(px(8.)).children(chip(model, cx)).child(div().flex_1()).child(study);
	v_flex()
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
		.test_support()
		.into_any_element()
}

/// The space the lesson goes in, with a menu of the open spaces; none with fewer than two.
fn chip(model: &HomeModel, cx: &App) -> Option<AnyElement> {
	let chosen = model.chip.as_ref()?;
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl("home", "space"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.min_w_0()
		.px(px(8.))
		.gap(px(8.))
		.child(square(chosen.colour, cx))
		.child(Words::new(chosen.name.clone(), Role::Body, tokens.text.two).named("home", "space").cut())
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three));
	let page = model.page.clone();
	Some(div().min_w_0().child(space_menu("box-space", trigger, &model.open, move |space, _, cx| page.update(cx, |page: &mut HomePage, cx| page.choose(space, cx)))).into_any_element())
}
