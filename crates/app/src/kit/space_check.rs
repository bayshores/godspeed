//! Quiet corner card for background upkeep checks (`EventKind::SpaceChecked`): shows what the
//! teacher changed in a space, links to Progress or Deadlines, and offers Undo and Close.

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, div, px};

use super::keys::{self, Key, KeyKind};
use super::popup::OnAction;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::derive::space_dialog::{SpaceCheckCard, card_lines};
use crate::look::ActiveLook as _;

/// Visual state of a SpaceCheck corner card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpaceCheckMode {
	Ready,
	Busy,
	Undone { title: SharedString, left: Option<SharedString> },
	Error(SharedString),
}

/// Everything the corner card needs to render one `SpaceCheckCard`.
pub(crate) struct SpaceCheckView {
	pub(crate) check: SpaceCheckCard,
	pub(crate) teacher: SharedString,
	pub(crate) space_name: SharedString,
	pub(crate) mode: SpaceCheckMode,
	pub(crate) on_open: OnAction,
	pub(crate) on_undo: OnAction,
	pub(crate) on_close: OnAction,
}

/// Renders Quiet's SpaceCheck corner card (`292px` wide, floating above `NoticeStack`).
pub(crate) fn space_check_card(view: SpaceCheckView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let on_close = view.on_close.clone();
	let close_btn = keys::icon("space-notice", "close", IconName::Close, "Close", cx)
		.size(px(24.))
		.on_click(move |_, window, cx| on_close(window, cx));

	if let SpaceCheckMode::Undone { title, left } = view.mode {
		let head = h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, tokens.text.one).named("space-notice", "title").wraps()))
			.child(close_btn);
		let body = left.map(|words| Words::new(words, Role::Ui, tokens.text.two).named("space-notice", "left").wraps());
		return v_flex()
			.id(reg("space-notice"))
			.w(px(292.))
			.p(px(14.))
			.gap(px(8.))
			.rounded(tokens.radius.raised)
			.bg(tokens.surface.raised)
			.border_1()
			.border_color(tokens.surface.border)
			.occlude()
			.child(head)
			.children(body)
			.test_support()
			.into_any_element();
	}

	let title = format!("{} updated {}", view.teacher, view.space_name);
	let head = h_flex()
		.w_full()
		.items_start()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, tokens.text.one).named("space-notice", "title").wraps()))
		.child(close_btn);

	let (shown, more) = card_lines(&view.check.lines);
	let line_els = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, tokens.text.two).named("space-notice", &format!("line-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, tokens.text.three).named("space-notice", "more"));
	let said_el = view.check.said.as_ref().map(|said| Words::new(said.clone(), Role::Ui, tokens.text.three).named("space-notice", "said").clamped(2));
	let on_open = view.on_open.clone();
	let open_body = Key::new(ctl("space-notice", "open"), KeyKind::Flat)
		.w_full()
		.p(px(4.))
		.items_start()
		.child(v_flex().w_full().gap(px(4.)).children(line_els).children(more_el).children(said_el))
		.on_click(move |_, window, cx| on_open(window, cx));

	let busy = matches!(view.mode, SpaceCheckMode::Busy);
	let err = match &view.mode {
		SpaceCheckMode::Error(msg) => Some(Words::new(msg.clone(), Role::Ui, tokens.status.wrong).named("space-notice", "error").wraps()),
		_ => None,
	};
	let on_undo = view.on_undo.clone();
	let mut undo_btn = keys::plain("space-notice", "undo", "Undo", cx);
	if busy {
		undo_btn = undo_btn.opacity(0.5);
	} else {
		undo_btn = undo_btn.on_click(move |_, window, cx| on_undo(window, cx));
	}

	v_flex()
		.id(reg("space-notice"))
		.w(px(292.))
		.p(px(14.))
		.gap(px(8.))
		.rounded(tokens.radius.raised)
		.bg(tokens.surface.raised)
		.border_1()
		.border_color(tokens.surface.border)
		.occlude()
		.child(head)
		.child(open_body)
		.children(err)
		.child(h_flex().w_full().justify_end().child(undo_btn))
		.test_support()
		.into_any_element()
}
