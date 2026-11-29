//! What stands in for a part of the app that is not built yet: a place's page, at rest from its
//! first frame, where the head names the place and the page says "Not built yet." on its own,
//! where the look puts a sparse page's one group; the tip of a key whose menu or dialog is not
//! built yet, and the same tip said for a moment at the window's top when a keyboard key asks for
//! it. A gone address has its own page here too, as today's app words it.

use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AnyView, App, Entity, SharedString, TestSupportExt as _, Window, container_query, deferred, div};

use super::keys;
use super::reg;
use super::words::{Role, Words};
use crate::frame::{Frame, go_to};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::motion::Travel;
use crate::motion::moment::Moment;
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

/// How long a said tip stays before it leaves.
pub(crate) const SAID_FOR: Duration = Duration::from_millis(1600);

/// A key's tip said at the window's top, for a keyboard key whose action is not built yet: the
/// tooltip a pointer over its key would show, coming in and leaving with the look's pop-up moves.
pub(crate) struct Said {
	line: AnyView,
	shown: Moment,
	leaving: Option<Moment>,
}

impl Said {
	/// The tip of the action `name`.
	pub(crate) fn new(name: &str, cx: &mut App) -> Said {
		Said { line: cx.new(|_| Tooltip::new(tip(name))).into(), shown: Moment::now(cx), leaving: None }
	}

	pub(crate) fn leave(&mut self, cx: &App) {
		self.leaving.get_or_insert_with(|| Moment::now(cx));
	}

	/// Whether its leave has ended.
	pub(crate) fn gone(&self, window: &mut Window, cx: &App) -> bool {
		self.leaving.is_some_and(|leaving| leaving.at(cx.look().moves.pop.leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.)
	}

	/// The tip under the head at the window's top, over every page.
	pub(crate) fn draw(&self, window: &mut Window, cx: &App) -> AnyElement {
		let pop = cx.look().moves.pop;
		let came = self.shown.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx);
		let near = self.shown.at(pop.enter, Duration::ZERO, Travel::Place, window, cx);
		let left = self.leaving.map_or(0., |leaving| leaving.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx));
		let tokens = &cx.look().tokens;
		let top = tokens.space.inset.at(Width::of(window.viewport_size().width)) + tokens.size.head;
		let line = div().id(reg("said")).flex_none().opacity(came * (1. - left)).child(self.line.clone()).test_support();
		deferred(div().absolute().top(top - pop.travel * (1. - near)).left_0().right_0().flex().justify_center().child(line)).with_priority(1).into_any_element()
	}
}
