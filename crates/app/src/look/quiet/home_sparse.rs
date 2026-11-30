//! `v0.6.83` new learner's Home card: a `.lh-sheet` `"Your spaces"` card with `"Add a space"` as
//! the page's one bright main key in `.lh-card-head` and the quiet description under it.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, div, px};

use crate::kit::keys;
use crate::kit::not_built;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

/// The new learner's `"Your spaces"` sheet card with `"Add a space"`.
pub(super) fn new_learner_row(width: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add = keys::main("home", "add-space", "Add a space", cx).tip(not_built::tip("Add a space"));
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.items_center()
		.justify_between()
		.gap(px(16.))
		.child(Words::new("Your spaces", Role::Display, tokens.text.one).named("home", "spaces"))
		.child(add);
	let empty = Words::new("None yet. A space holds one subject's files, deadlines and lessons.", Role::Section, tokens.text.two)
		.named("home", "spaces-none")
		.wraps();
	let card = sheet(None, cx)
		.id(reg("home:spaces"))
		.w(width)
		.flex()
		.flex_col()
		.pt(px(20.))
		.px(px(24.))
		.pb(px(24.))
		.gap(px(12.))
		.child(head)
		.child(div().w_full().child(empty))
		.test_support();
	v_flex().w(width).child(card).into_any_element()
}
