//! The keys Home offers when deadlines are missing: "Add a deadline", and
//! the line for a learner with no deadline in any space, with "Add a deadline" and "Ask Quigley",
//! which asks while the page stays and Activity opens to watch.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use super::keys::{Key, KeyKind};
use super::menu;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::go_to;
use crate::look::ActiveLook as _;
use crate::pages::home::HomeModel;
use crate::pages::{Place, SpacePage};

/// What "Ask Quigley" on the no-deadline line asks the teacher.
const ASK_FOR_DEADLINES: &str = "Find the deadlines in my files and add them.";

/// `key` leading to a space's deadlines: with one open space its Deadlines page; with several, a
/// menu of them first.
pub(crate) fn to_deadlines(model: &HomeModel, key: Key, window: &mut Window, cx: &mut App) -> AnyElement {
	let deadlines = |id| Place::Space { id, page: SpacePage::Deadlines };
	match model.open.as_slice() {
		[only] => key.on_click(go_to(&model.frame, deadlines(only.id.clone()), window)).into_any_element(),
		open => {
			let frame = model.frame.clone();
			menu::spaces("add-deadline", key, open, move |id, _, cx| frame.update(cx, |frame, cx| frame.go(deadlines(id), cx)), window, cx)
		}
	}
}

/// "Add a deadline", a flat key with its plus.
pub(crate) fn add_deadline(model: &HomeModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key = Key::new(ctl("home", "add-deadline"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Add a deadline", Role::Key, tokens.text.two).named("home", "add-deadline"));
	to_deadlines(model, key, window, cx)
}

/// The line that no open space has a deadline, with "Add a deadline" and "Ask Quigley".
pub(crate) fn no_deadlines(model: &HomeModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let frame = model.frame.clone();
	let ask = Key::new(ctl("home", "ask"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.child(Words::new(format!("Ask {}", model.teacher), Role::Key, tokens.text.two).named("home", "ask"))
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.stay_and_watch(ASK_FOR_DEADLINES.into(), cx)));
	h_flex()
		.id(reg("home:no-deadlines"))
		.w_full()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(model.no_deadlines.clone(), Role::Body, tokens.text.two).named("home", "no-deadlines").cut()))
		.child(add_deadline(model, window, cx))
		.child(ask)
		.test_support()
		.into_any_element()
}
