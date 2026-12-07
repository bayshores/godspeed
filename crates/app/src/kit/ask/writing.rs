//! Overview composer's part of the shared writing row: upward model/effort picker
//! (`ctl:study:model`), plain `Ask` key (`ctl:study:ask`, creates a plain chat and opens it),
//! and primary bright `Study` key (`ctl:study:start`, starts an interactive lesson).

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Window};

use super::PAGE;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::writing_row::{self, Failure, RowKey, WritingRow, space_row_key};
use crate::pages::ask::AskModel;

fn row_failure(model: &AskModel) -> Option<Failure> {
	model
		.send_error
		.as_ref()
		.or(model.lesson_error.as_ref())
		.map(|why| Failure { sentence: why.clone(), retry: None })
}

/// Overview writing row with `leading` at its left (Ideas and optional space picker), then the
/// model picker, `Ask`, and `Study`.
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
	writing_row::writing_row(
		WritingRow { page: PAGE, writing: model.writing.clone(), leading, trailing, failure, dim: !model.health.askable, allow_one_row: false },
		window,
		cx,
	)
}
