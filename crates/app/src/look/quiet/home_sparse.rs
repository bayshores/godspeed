//! Quiet's sparse Homes. A new learner sees one row under the box, "Spaces" with today's line and
//! "Add a space" as the page's one bright key. A learner with spaces and no deadline sees, in the
//! week's place, one line that says so with "Add a deadline" and "Ask Quigley", and the spaces
//! take the band's whole width.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, Window, div, px};

use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::reg;
use crate::kit::space_menu::space_menu;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::pages::home::HomeModel;
use crate::pages::{Place, SpacePage};

/// What "Ask Quigley" on the no-deadline line asks the teacher.
const ASK_FOR_DEADLINES: &str = "Find the deadlines in my files and add them.";

/// The new learner's row: "Spaces", today's line, and "Add a space".
pub(super) fn new_learner_row(model: &HomeModel, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add = keys::main("home", "add-space", "Add a space", cx).on_click(go_to(&model.frame, Place::Outside("New space"), window));
	let words = h_flex()
		.flex_1()
		.min_w_0()
		.gap(px(12.))
		.child(Words::new("Spaces", Role::Body, tokens.text.two).named("home", "spaces"))
		.child(Words::new("None yet. A space holds one subject's files, deadlines and lessons.", Role::Body, tokens.text.two).named("home", "spaces-none").cut());
	h_flex().id(reg("home:spaces")).w(width).gap(px(16.)).child(words).child(add).test_support().into_any_element()
}

/// "Add a deadline": with one open space its Deadlines page; with several, a menu of them first.
pub(super) fn add_deadline(model: &HomeModel, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let key = Key::new(ctl("home", "add-deadline"), KeyKind::Flat)
		.h(tokens.size.bar_key)
		.px(px(10.))
		.gap(px(6.))
		.child(Icon::new(IconName::Plus).size(px(14.)).text_color(tokens.text.two))
		.child(Words::new("Add a deadline", Role::Key, tokens.text.two).named("home", "add-deadline"));
	let deadlines = |id| Place::Space { id, page: SpacePage::Deadlines };
	match model.open.as_slice() {
		[only] => key.on_click(go_to(&model.frame, deadlines(only.id.clone()), window)).into_any_element(),
		open => {
			let frame = model.frame.clone();
			space_menu("add-deadline", key, open, move |id, _, cx| frame.update(cx, |frame, cx| frame.go(deadlines(id), cx)))
		}
	}
}

/// The week's place with no deadline in any open space: the line, "Add a deadline", and "Ask
/// Quigley", which asks while the page stays and Activity opens to watch.
pub(super) fn no_deadlines(model: &HomeModel, window: &Window, cx: &App) -> AnyElement {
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
