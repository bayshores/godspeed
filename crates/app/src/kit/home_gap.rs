//! `v0.6.83` missing-deadline corner `.lh-popup` card (`gap-notice`): sits in its dedicated Frame
//! slot directly above `NoticeStack` so auto-dismissing notices never crowd or dismiss it. Uses
//! `tokens.bar.*` dark pop-up tones for high contrast on both dark Graphite and light Paper.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, div, px};
use gs_core::spaces::space_gaps::Gap;

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;

/// What the corner card needs to draw one missing-deadline gap.
pub(crate) struct GapCardModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) gap: Gap,
	pub(crate) space_name: SharedString,
	pub(crate) space_color: usize,
	pub(crate) teacher: SharedString,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Maximum width of a floating corner card so it stays unobtrusive in the bottom-right corner.
const CORNER_WIDTH: f32 = 312.;

/// Draws the `.lh-popup` corner card for `model` inside `max_w`.
pub(crate) fn gap_card(model: GapCardModel, max_w: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let width = max_w.min(px(CORNER_WIDTH));
	let head = h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.gap(px(8.))
		.child(div().pt(px(5.)).flex_none().child(square(model.space_color, cx).size(px(10.))))
		.child(div().flex_1().min_w_0().child(Words::new(model.gap.title.clone(), Role::Section, bar.ink).named("gap-notice", "title").wraps()));
	let line = Words::new(model.gap.line.clone(), Role::Ui, bar.muted).named("gap-notice", "line").wraps();
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, bar.wrong).named("gap-notice", "error").wraps());
	let busy = model.busy;
	let main_key = if model.gap.close {
		let (frame, gap_key, space_id, space_name, color) =
			(model.frame.clone(), SharedString::from(model.gap.key.clone()), SharedString::from(model.gap.space_id.clone()), model.space_name.clone(), model.space_color);
		let mut key = Key::new(ctl("gap-notice", "close-space"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new("Close space", Role::Key, bar.fill).named("gap-notice", "close-space"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.close_space_from_gap(gap_key.clone(), space_id.clone(), space_name.clone(), color, cx)));
		}
		key
	} else {
		let (frame, key_id, space_name) = (model.frame.clone(), SharedString::from(model.gap.key.clone()), model.space_name.clone());
		let label = format!("Ask {}", model.teacher);
		let mut key = Key::new(ctl("gap-notice", "update"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new(label, Role::Key, bar.fill).named("gap-notice", "update"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_gap_update(key_id.clone(), space_name.clone(), cx)));
		}
		key
	};
	let answer_key = {
		let (frame, space_id, key_id) = (model.frame.clone(), SharedString::from(model.gap.space_id.clone()), SharedString::from(model.gap.key.clone()));
		let mut key = Key::new(ctl("gap-notice", "answer"), KeyKind::Bar)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new(model.gap.answer.clone(), Role::Key, bar.muted).named("gap-notice", "answer"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.answer_gap(space_id.clone(), key_id.clone(), cx)));
		}
		key
	};
	let actions = h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(answer_key).child(main_key);
	v_flex()
		.id(reg("gap-notice"))
		.w(width)
		.px(px(18.))
		.py(px(16.))
		.gap(px(8.))
		.bg(bar.fill)
		.border_1()
		.border_color(bar.rim)
		.rounded(tokens.card.radius)
		.occlude()
		.child(head)
		.child(line)
		.children(error)
		.child(actions)
		.test_support()
		.into_any_element()
}
