//! In-stream topic checkpoint card (`Block::Checkpoint`): quiet `surface.raised` card with the
//! next topic title and ONE `Continue` key (`ctl:lesson:next`), never duplicating `End plan`.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, SharedString, TestSupportExt as _, Window, div, px};

use super::check_card::card_bright_key;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_state::BrightKey;

/// Draws an in-stream checkpoint card with ONE `Continue` key.
pub(crate) fn checkpoint_card(
	page: &Entity<LessonPage>,
	(stop_of, next_title): (&SharedString, Option<&SharedString>),
	(bright, busy): (BrightKey, bool),
	space_color: Option<usize>,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let heading: SharedString = match next_title {
		Some(title) if !title.trim().is_empty() => format!("Up next: {title}").into(),
		_ => "Ready to continue".into(),
	};
	let label = div()
		.flex_1()
		.min_w_0()
		.child(Words::new(heading, Role::Section, tokens.text.one).named("lesson", "checkpoint-title").wraps());

	let continue_page = page.clone();
	let stop_id = stop_of.clone();
	let continue_btn = card_bright_key(
		"next",
		SharedString::from("Continue"),
		bright == BrightKey::Continue,
		busy,
		space_color,
		Rc::new(move |_, cx| continue_page.update(cx, |p, cx| p.send_continue(Some(stop_id.clone()), cx))),
		window,
		cx,
	);

	h_flex()
		.id(reg("lesson:checkpoint"))
		.w_full()
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap(px(12.))
		.px(px(20.))
		.py(px(16.))
		.rounded(px(10.))
		.bg(cx.look().tokens.in_sheet_card_fill())
		.child(label)
		.child(continue_btn)
		.test_support()
		.into_any_element()
}
