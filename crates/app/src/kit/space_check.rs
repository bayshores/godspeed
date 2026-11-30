//! Quiet corner card for background upkeep checks (`EventKind::SpaceChecked`): shows what the
//! teacher changed in a space, links to Progress or Deadlines, and offers Undo and Close.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, div, px};

use super::keys::{Key, KeyKind};
use super::pixel::{self, SHEET_STEP};
use super::pixel_icon::{PixelGlyph, PixelIcon};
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

/// Renders `v0.6.83` SpaceCheck corner pop-up (`292 px` wide, `.lh-popup` bar-dark surface).
pub(crate) fn space_check_card(view: SpaceCheckView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let rim = (bar.rim != bar.fill).then_some(bar.rim);
	let on_close = view.on_close.clone();
	let close_btn = Key::new(ctl("space-notice", "close"), KeyKind::Bar)
		.size(px(24.))
		.justify_center()
		.tip("Close")
		.child(PixelIcon::new(PixelGlyph::Close).color(bar.muted))
		.on_click(move |_, window, cx| on_close(window, cx));

	if let SpaceCheckMode::Undone { title, left } = view.mode {
		let head = h_flex()
			.w_full()
			.items_center()
			.justify_between()
			.gap(px(8.))
			.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, bar.ink).named("space-notice", "title").wraps()))
			.child(close_btn);
		let body = left.map(|words| Words::new(words, Role::Ui, bar.muted).named("space-notice", "left").wraps());
		return v_flex()
			.id(reg("space-notice"))
			.relative()
			.w(px(292.))
			.p(px(14.))
			.gap(px(8.))
			.rounded(tokens.radius.menu)
			.occlude()
			.child(pixel::stepped_popup_backdrop(bar.fill, rim, [SHEET_STEP; 4]))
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
		.child(div().flex_1().min_w_0().child(Words::new(title, Role::Key, bar.ink).named("space-notice", "title").wraps()))
		.child(close_btn);

	let (shown, more) = card_lines(&view.check.lines);
	let line_els = shown.iter().enumerate().map(|(at, line)| Words::new(line.clone(), Role::Ui, bar.muted).named("space-notice", &format!("line-{at}")).wraps());
	let more_el = (more > 0).then(|| Words::new(format!("and {more} more"), Role::Ui, bar.muted).named("space-notice", "more"));
	let said_el = view.check.said.as_ref().map(|said| Words::new(said.clone(), Role::Ui, bar.muted).named("space-notice", "said").clamped(2));
	let on_open = view.on_open.clone();
	let open_body = Key::new(ctl("space-notice", "open"), KeyKind::Bar)
		.w_full()
		.p(px(4.))
		.items_start()
		.child(v_flex().w_full().gap(px(4.)).children(line_els).children(more_el).children(said_el))
		.on_click(move |_, window, cx| on_open(window, cx));

	let busy = matches!(view.mode, SpaceCheckMode::Busy);
	let err = match &view.mode {
		SpaceCheckMode::Error(msg) => Some(Words::new(msg.clone(), Role::Ui, bar.wrong).named("space-notice", "error").wraps()),
		_ => None,
	};
	let on_undo = view.on_undo.clone();
	let mut undo_btn = Key::new(ctl("space-notice", "undo"), KeyKind::Bar)
		.h(tokens.size.small_key)
		.px(px(10.))
		.fill(bar.card)
		.border_1()
		.border_color(bar.edge)
		.child(Words::new("Undo", Role::Key, bar.ink).named("space-notice", "undo"));
	if busy {
		undo_btn = undo_btn.opacity(0.5);
	} else {
		undo_btn = undo_btn.on_click(move |_, window, cx| on_undo(window, cx));
	}

	v_flex()
		.id(reg("space-notice"))
		.relative()
		.w(px(292.))
		.p(px(14.))
		.gap(px(8.))
		.occlude()
		.child(pixel::stepped_popup_backdrop(bar.fill, rim, [SHEET_STEP; 4]))
		.child(head)
		.child(open_body)
		.children(err)
		.child(h_flex().w_full().justify_end().child(undo_btn))
		.test_support()
		.into_any_element()
}
