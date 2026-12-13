//! The page of an address that leads nowhere.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, TestSupportExt as _, Window, container_query};

use super::keys;
use super::reg;
use crate::frame::{Frame, act};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;

/// The key that takes the learner off a page that leads nowhere.
pub(crate) const LEAVE: &str = "Leave this page";

/// The page of an address that leads nowhere, under a head that says so: the one key goes to the
/// start place.
pub(crate) fn gone(frame: &Entity<Frame>) -> AnyElement {
	let frame = frame.clone();
	container_query(move |size, window: &mut Window, cx| {
		let tokens = &cx.look().tokens;
		let name = format!("page:gone:{}", Width::of(size.width).name());
		let key = keys::main("page", "leave", LEAVE, cx).on_click(act(&frame, window, Frame::go_start));
		v_flex().id(reg(&name)).size_full().items_center().pt(size.height * tokens.space.sparse_top).child(key).test_support().into_any_element()
	})
	.into_any_element()
}
