//! Study hub's part of the shared writing row:
//! - On New Session (`chat_id.is_none()`): upward model/effort picker (`ctl:study:model`), plain
//!   `Ask` key (`ctl:study:ask`, starts quick talk chat), and primary bright `Study` key
//!   (`ctl:study:start`, starts interactive Lesson immediately).
//! - On an open quick chat (`chat_id.is_some()`): upward model/effort picker, Stop while running,
//!   and `Send` (`ctl:study:send`).

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Window};

use super::PAGE;
use crate::derive::talk::TalkRetry;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::writing_row::{self, Failure, RowKey, WritingRow, space_row_key};
use crate::pages::ask::AskModel;

fn row_failure(model: &AskModel) -> Option<Failure> {
	model
		.failure
		.as_ref()
		.map(|line| {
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
		})
		.or_else(|| model.lesson_error.as_ref().map(|why| Failure { sentence: why.clone(), retry: None }))
}

/// Study's writing row with `leading` at its left (the space picker on New Session, Ideas in an
/// open quick chat), then the model picker and the appropriate action keys.
pub(crate) fn writing_row(model: &AskModel, leading: Option<AnyElement>, window: &mut Window, cx: &mut App) -> AnyElement {
	let failure = row_failure(model);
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
	let space_color = model.space.as_ref().map(|s| s.color_index);
	if model.chat_id.is_none() {
		let ask_btn = model.ask.clone();
		trailing.push(space_row_key(
			PAGE,
			RowKey {
				thing: "ask",
				words: "Ask".into(),
				bright: false,
				off: !model.can_ask,
				on_press: Rc::new(move |_, cx| ask_btn.update(cx, |page, cx| page.submit_box(cx))),
			},
			None,
			window,
			cx,
		));
		let study_btn = model.ask.clone();
		trailing.push(space_row_key(
			PAGE,
			RowKey {
				thing: "start",
				words: "Study".into(),
				bright: model.can_study,
				off: !model.can_study,
				on_press: Rc::new(move |_, cx| study_btn.update(cx, |page, cx| page.start_lesson_from_box(cx))),
			},
			space_color,
			window,
			cx,
		));
	} else {
		if model.running {
			let ask = model.ask.clone();
			trailing.push(space_row_key(
				PAGE,
				RowKey {
					thing: "stop",
					words: "Stop".into(),
					bright: false,
					off: false,
					on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.stop_turn(cx))),
				},
				None,
				window,
				cx,
			));
		}
		let ask = model.ask.clone();
		trailing.push(space_row_key(
			PAGE,
			RowKey {
				thing: "send",
				words: "Send".into(),
				bright: model.can_send,
				off: !model.can_send,
				on_press: Rc::new(move |_, cx| ask.update(cx, |page, cx| page.submit_box(cx))),
			},
			space_color,
			window,
			cx,
		));
	}
	writing_row::writing_row(
		WritingRow { page: PAGE, writing: model.writing.clone(), leading, trailing, failure, dim: !model.health.askable, allow_one_row: model.chat_id.is_some() },
		window,
		cx,
	)
}
