//! Missing-deadline corner pop-up card (`gap-notice`): sits in its dedicated Frame slot directly
//! above `NoticeStack` so auto-dismissing notices never crowd or dismiss it. Uses `tokens.bar.*`
//! dark pop-up tones for high contrast on both dark Graphite and light Paper.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, px};
use gs_core::spaces::space_gaps::Gap;

use super::dialog;
use super::pixel;
use super::words::{Role, Words};
use super::reg;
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

/// Draws the corner pop-up card for `model` inside `max_w`.
pub(crate) fn gap_card(model: GapCardModel, max_w: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let width = max_w.min(px(CORNER_WIDTH));
	let head = Words::new(model.gap.title.clone(), Role::Section, bar.ink).named("gap-notice", "title").wraps();
	let line = Words::new(model.gap.line.clone(), Role::Ui, tokens.floating_popup_muted()).named("gap-notice", "line").wraps();
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, tokens.floating_popup_wrong()).named("gap-notice", "error").wraps());
	let busy = model.busy;
	let main_key = if model.gap.close {
		let (frame, gap_key, space_id, space_name, color) =
			(model.frame.clone(), SharedString::from(model.gap.key.clone()), SharedString::from(model.gap.space_id.clone()), model.space_name.clone(), model.space_color);
		let mut key = dialog::plain_key("gap-notice", "close-space", "Close space", cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.close_space_from_gap(gap_key.clone(), space_id.clone(), space_name.clone(), color, cx)));
		}
		key
	} else {
		let (frame, key_id, space_id, space_name) =
			(model.frame.clone(), SharedString::from(model.gap.key.clone()), SharedString::from(model.gap.space_id.clone()), model.space_name.clone());
		let label = format!("Ask {}", model.teacher);
		let mut key = dialog::plain_key("gap-notice", "update", label, cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_gap_update(key_id.clone(), space_id.clone(), space_name.clone(), cx)));
		}
		key
	};
	let answer_key = {
		let (frame, space_id, key_id) = (model.frame.clone(), SharedString::from(model.gap.space_id.clone()), SharedString::from(model.gap.key.clone()));
		let mut key = dialog::plain_key("gap-notice", "answer", model.gap.answer.clone(), cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.answer_gap(space_id.clone(), key_id.clone(), cx)));
		}
		key
	};
	let actions = h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(main_key).child(answer_key);
	v_flex()
		.id(reg("gap-notice"))
		.relative()
		.w(width)
		.pl(px(18.))
		.pr(px(16.))
		.py(px(14.))
		.gap(px(8.))
		.occlude()
		.child(pixel::floating_popup_backdrop(tokens.floating_popup_fill()))
		.child(head)
		.child(line)
		.children(error)
		.child(actions)
		.test_support()
		.into_any_element()
}
