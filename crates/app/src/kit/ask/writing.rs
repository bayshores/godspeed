//! Ask's part of the shared writing row: its Stop and Send keys, the upward model picker, and its
//! failure sentence with the key that tries again or reloads.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Window};

use super::PAGE;
use crate::derive::talk::TalkRetry;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::writing_row::{self, Failure, RowKey, WritingRow, row_key};
use crate::pages::ask::AskModel;

/// Ask's writing row with `leading` at its left (the space picker on a new chat, Ideas in an open
/// one), then the model picker, Stop while the teacher works, and Send.
pub(crate) fn writing_row(model: &AskModel, leading: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let failure = model.failure.as_ref().map(|line| {
		let retry = line.retry.map(|kind| {
			let reload_only = kind == TalkRetry::Read;
			let ask = model.ask.clone();
			RowKey {
				thing: "retry",
				words: if reload_only { "Reload" } else { "Try again" }.into(),
				bright: !model.can_send,
				off: false,
				on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.retry_turn(reload_only, cx))),
			}
		});
		Failure { sentence: line.sentence.clone(), retry }
	});
	let ask_model = model.ask.clone();
	let ask_effort = model.ask.clone();
	let picker = model_key(
		ModelKeySpec {
			page: PAGE,
			models: &model.models,
			current_model: model.current_model_id.as_deref(),
			current_effort: model.current_effort.as_deref(),
			on_pick_model: Rc::new(move |next, _, cx| ask_model.update(cx, |page, cx| page.pick_model(next, cx))),
			on_pick_effort: Rc::new(move |level, _, cx| ask_effort.update(cx, |page, cx| page.pick_effort(level, cx))),
		},
		window,
		cx,
	);
	let mut trailing: Vec<AnyElement> = picker.into_iter().collect();
	if model.running {
		let ask = model.ask.clone();
		trailing.push(row_key(PAGE, RowKey { thing: "stop", words: "Stop".into(), bright: false, off: false, on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.stop_turn(cx))) }, window, cx));
	}
	let ask = model.ask.clone();
	trailing.push(row_key(PAGE, RowKey { thing: "send", words: "Send".into(), bright: model.can_send, off: !model.can_send, on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.submit_box(cx))) }, window, cx));
	writing_row::writing_row(
		WritingRow { page: PAGE, writing: model.writing.clone(), leading, trailing, failure, dim: !model.health.askable, allow_one_row: true },
		window,
		cx,
	)
}
