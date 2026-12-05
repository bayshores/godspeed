//! New learner's Home card: a calm starting sheet with clear primary `"Study"` (opens Study
//! without needing a space first) and `"Add a space"` (opens the Add a space dialog) actions.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, go_to};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::Place;

/// The zero-space learner's starting sheet with `"Study"` and `"Add a space"`.
pub(super) fn new_learner_row(frame: &Entity<Frame>, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let add_frame = frame.clone();
	let study = keys::main("home", "study", "Study", cx).on_click(go_to(frame, Place::Study(None), window));
	let add = keys::plain("home", "add-space", "Add a space", cx).on_click(move |_, window, cx| add_frame.update(cx, |frame, cx| frame.open_add_space(window, cx)));
	let actions = h_flex().flex_none().items_center().gap(px(8.)).child(add).child(study);
	let head = h_flex()
		.w_full()
		.min_h(px(48.))
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(16.))
		.gap_y(px(8.))
		.child(Words::new("Start studying", Role::Display, tokens.text.one).named("home", "spaces"))
		.child(actions);
	let empty = Words::new("Study anything right away, or add a space to keep a subject's files, deadlines and progress together.", Role::Section, tokens.text.two)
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
