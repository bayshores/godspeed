//! The page of a place the trial leaves out. The head names the place, and under it the page says
//! "Not part of this trial." on its own, where the look puts a sparse page's one group.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, TestSupportExt as _, container_query};

use super::reg;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;

pub(crate) fn page() -> AnyElement {
	container_query(|size, _, cx| {
		let tokens = &cx.look().tokens;
		let name = format!("page:not-in-trial:{}", Width::of(size.width).name());
		v_flex()
			.id(reg(&name))
			.size_full()
			.items_center()
			.pt(size.height * tokens.space.sparse_top)
			.child(Words::new("Not part of this trial.", Role::Body, tokens.text.two).named("page", "not-in-trial"))
			.test_support()
			.into_any_element()
	})
	.into_any_element()
}
