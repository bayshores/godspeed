//! The keys Home offers when deadlines are missing: "Add a deadline" in the card head, and the
//! empty-state row when no open space has a deadline yet, with "Add a deadline" and "Ask <teacher>".

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use super::keys::{self, Key};
use super::menu;
use super::words::{Role, Words};
use super::reg;
use crate::frame::go_to;
use crate::look::ActiveLook as _;
use crate::pages::home::HomeModel;
use crate::pages::{Place, SpacePage};

/// What "Ask <teacher>" on the no-deadline line asks the teacher.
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

/// "Add" with a pixel plus, a word key in the Deadlines card head (`AddDeadline`).
pub(crate) fn add_deadline(model: &HomeModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let key = keys::quiet_plus("home", "add-deadline", "Add", cx).tip("Add a deadline");
	to_deadlines(model, key, window, cx)
}

/// The empty deadlines body with "Add a deadline" and "Ask <teacher>".
pub(crate) fn no_deadlines(model: &HomeModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let frame = model.frame.clone();
	let ask = keys::plain("home", "ask", format!("Ask {}", model.teacher), cx)
		.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_teacher(ASK_FOR_DEADLINES.into(), cx)));
	h_flex()
		.id(reg("home:no-deadlines"))
		.w_full()
		.flex_wrap()
		.items_center()
		.gap(px(12.))
		.child(div().flex_1().min_w(px(220.)).child(Words::new(model.no_deadlines.clone(), Role::Section, tokens.text.two).named("home", "no-deadlines").wraps()))
		.child(div().flex_none().child(ask))
		.test_support()
		.into_any_element()
}
