//! Missing-deadline corner card (`gap-notice`): the teacher's question when a space looks to be
//! missing a deadline. It stands under the notices that leave by themselves, which never crowd or
//! dismiss it. Its words use `tokens.bar.*` over the pop-up's glass.

use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, SharedString, TestSupportExt as _};
use gs_core::spaces::space_gaps::Gap;

use super::corner_card::{self, Drawn};
use super::popup::OnAction;
use super::words::{Role, Words};
use crate::frame::Frame;
use crate::look::ActiveLook as _;

/// What the corner card needs to draw one missing-deadline gap.
#[derive(Clone)]
pub(crate) struct GapCardModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) gap: Gap,
	pub(crate) space_name: SharedString,
	pub(crate) space_color: usize,
	pub(crate) teacher: SharedString,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Draws the corner pop-up card for `model`, with a `×` close key in its head when `on_close` is
/// given (a card grown from its title row).
pub(crate) fn gap_card(model: GapCardModel, on_close: Option<OnAction>, cx: &App) -> Drawn {
	let tokens = &cx.look().tokens;
	let title = SharedString::from(model.gap.title.clone());
	let head = corner_card::head("gap-notice", title.clone(), on_close, cx);
	let line = Words::new(model.gap.line.clone(), Role::Ui, tokens.text.two).named("gap-notice", "line").wraps();
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named("gap-notice", "error").wraps());
	let busy = model.busy;
	let main_key = if model.gap.close {
		let (frame, gap_key, space_id, space_name, color) =
			(model.frame.clone(), SharedString::from(model.gap.key.clone()), SharedString::from(model.gap.space_id.clone()), model.space_name.clone(), model.space_color);
		let mut key = corner_card::fit_key("gap-notice", "close-space", "Close space", cx);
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
		let mut key = corner_card::fit_key("gap-notice", "update", label, cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_gap_update(key_id.clone(), space_id.clone(), space_name.clone(), cx)));
		}
		key
	};
	let answer_key = {
		let (frame, space_id, key_id) = (model.frame.clone(), SharedString::from(model.gap.space_id.clone()), SharedString::from(model.gap.key.clone()));
		let mut key = corner_card::key("gap-notice", "answer", model.gap.answer.clone(), cx);
		if busy {
			key = key.disabled(true);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.answer_gap(space_id.clone(), key_id.clone(), cx)));
		}
		key
	};
	let card = corner_card::card("gap-notice", cx).child(head).child(line).children(error).child(corner_card::keys([main_key, answer_key])).test_support();
	Drawn { title, card: card.into_any_element() }
}
