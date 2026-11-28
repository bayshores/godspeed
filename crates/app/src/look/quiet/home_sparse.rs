//! Quiet's new learner's Home: one row under the box, "Spaces" with today's line and "Add a space"
//! as the page's one bright key.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, Window, px};

use crate::frame::go_to;
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::Place;
use crate::pages::home::HomeModel;

/// The new learner's row: "Spaces", today's line, and "Add a space".
pub(super) fn new_learner_row(model: &HomeModel, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add = keys::main("home", "add-space", "Add a space", cx).on_click(go_to(&model.frame, Place::Outside("New space".into()), window));
	let words = h_flex()
		.flex_1()
		.min_w_0()
		.gap(px(12.))
		.child(Words::new("Spaces", Role::Body, tokens.text.two).named("home", "spaces"))
		.child(Words::new("None yet. A space holds one subject's files, deadlines and lessons.", Role::Body, tokens.text.two).named("home", "spaces-none").cut());
	h_flex().id(reg("home:spaces")).w(width).gap(px(16.)).child(words).child(add).test_support().into_any_element()
}
