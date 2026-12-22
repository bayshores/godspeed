//! The page of an address that leads nowhere.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, TestSupportExt as _, Window, container_query, px};

use super::keys;
use super::reg;
use super::words::{Role, Words};
use crate::frame::{Frame, act};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;

/// The key that takes the learner off a page that leads nowhere.
pub(crate) const LEAVE: &str = "Leave this page";

/// The page of an address that leads nowhere: it says so, over the one key, which goes to the start
/// place.
pub(crate) fn gone(frame: &Entity<Frame>) -> AnyElement {
	let frame = frame.clone();
	container_query(move |size, window: &mut Window, cx| {
		let tokens = &cx.look().tokens;
		let name = format!("page:gone:{}", Width::of(size.width).name());
		let says = Words::new("This page doesn't exist.", Role::Body, tokens.text.two).named("page", "gone");
		let key = keys::main("page", "leave", LEAVE, cx).on_click(act(&frame, window, Frame::go_start));
		v_flex().id(reg(&name)).size_full().items_center().gap(px(12.)).pt(size.height * tokens.space.sparse_top).child(says).child(key).test_support().into_any_element()
	})
	.into_any_element()
}
