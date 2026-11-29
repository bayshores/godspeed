//! Quiet's new learner's Home: one row under the box, "Spaces" with today's line and "Add a space"
//! as the page's one bright key.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, px};

use crate::kit::keys;
use crate::kit::not_built;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// The new learner's row: "Spaces", today's line, and "Add a space".
pub(super) fn new_learner_row(width: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add = keys::main("home", "add-space", "Add a space", cx).tip(not_built::tip("Add a space"));
	let words = h_flex()
		.flex_1()
		.min_w_0()
		.gap(px(12.))
		.child(Words::new("Spaces", Role::Body, tokens.text.two).named("home", "spaces"))
		.child(Words::new("None yet. A space holds one subject's files, deadlines and lessons.", Role::Body, tokens.text.two).named("home", "spaces-none").cut());
	h_flex().id(reg("home:spaces")).w(width).gap(px(16.)).child(words).child(add).test_support().into_any_element()
}
