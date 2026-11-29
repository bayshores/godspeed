//! What stands in for a part of the app that is not built yet: a place's page, at rest from its
//! first frame, where the head names the place and the page says "Not built yet." on its own,
//! where the look puts a sparse page's one group; and the tip of a key whose menu or dialog is not
//! built yet. A gone address has its own page here too, as today's app words it.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, SharedString, TestSupportExt as _, Window, container_query};

use super::keys;
use super::reg;
use super::words::{Role, Words};
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::Place;

const NOT_BUILT: &str = "Not built yet.";

pub(crate) fn page() -> AnyElement {
	container_query(|size, _, cx| {
		let tokens = &cx.look().tokens;
		let name = format!("page:not-built:{}", Width::of(size.width).name());
		v_flex()
			.id(reg(&name))
			.size_full()
			.items_center()
			.pt(size.height * tokens.space.sparse_top)
			.child(Words::new(NOT_BUILT, Role::Body, tokens.text.two).named("page", "not-built"))
			.test_support()
			.into_any_element()
	})
	.into_any_element()
}

/// The page of an address that leads nowhere, under a head that says so: the one key goes Home.
pub(crate) fn gone(frame: &Entity<Frame>) -> AnyElement {
	let frame = frame.clone();
	container_query(move |size, window: &mut Window, cx| {
		let tokens = &cx.look().tokens;
		let name = format!("page:gone:{}", Width::of(size.width).name());
		let key = keys::main("page", "go-home", "Go to Home", cx).on_click(go_to(&frame, Place::Home, window));
		v_flex().id(reg(&name)).size_full().items_center().pt(size.height * tokens.space.sparse_top).child(key).test_support().into_any_element()
	})
	.into_any_element()
}

/// A key's tip while what it opens is not built yet: its name, then "Not built yet."
pub(crate) fn tip(name: &str) -> SharedString {
	format!("{name}. {NOT_BUILT}").into()
}
