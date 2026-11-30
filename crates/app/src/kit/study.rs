//! Home's study field: the field where a new lesson's topic is typed, the space the lesson goes in
//! (with two or more open spaces), and "Study", which opens it. The look puts them in its box.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Window, div, px};

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::menu;
use super::words::{Role, Words};
use super::ctl;
use crate::look::ActiveLook as _;
use crate::pages::home::{HomeModel, HomePage};

/// The field, in the look's field type.
pub(crate) fn study_field(model: &HomeModel, cx: &App) -> Textarea {
	let tokens = &cx.look().tokens;
	Textarea::new(&model.field).appearance(false).font_family(tokens.fonts.ui).text_size(tokens.type_.field.size).line_height(tokens.type_.field.line).text_color(tokens.text.one)
}

/// "Study" with its return mark, as a key of `kind`.
pub(crate) fn study_key(model: &HomeModel, kind: KeyKind, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let (words, mark) = if kind == KeyKind::Main { (tokens.text.on_main, tokens.text.main_mark) } else { (tokens.text.one, tokens.text.three) };
	let page = model.page.clone();
	let busy = model.lesson_busy.is_some();
	let mut key = Key::new(ctl("home", "study"), kind)
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.gap(px(6.))
		.child(Words::new("Study", Role::Key, words).named("home", "study"))
		.child(Icon::new(IconName::CornerDownLeft).size(px(14.)).text_color(mark));
	if busy {
		key = key.opacity(0.5);
	} else {
		key = key.on_click(move |_, window, cx| page.update(cx, |page, cx| page.study(window, cx)));
	}
	key
}

/// The space the lesson goes in, with a menu of the open spaces; none with fewer than two.
pub(crate) fn space_chip(model: &HomeModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let chosen = model.chip.as_ref()?;
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl("home", "space"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.min_w_0()
		.px(px(8.))
		.gap(px(8.))
		.child(square(chosen.color_index, cx))
		.child(Words::new(chosen.name.clone(), Role::Body, tokens.text.two).named("home", "space").cut())
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three));
	let page = model.page.clone();
	Some(div().min_w_0().child(menu::spaces("box-space", trigger, &model.open, move |space, _, cx| page.update(cx, |page: &mut HomePage, cx| page.choose(space, cx)), window, cx)).into_any_element())
}
