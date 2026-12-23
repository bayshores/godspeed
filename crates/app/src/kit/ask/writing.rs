//! Overview composer's part of the shared writing row: the model key
//! (`ctl:study:model`) and one unified send key (`ctl:study:ask`, labeled `"Study file"` when only
//! files are staged and `"Send"` otherwise).

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Window};

use super::PAGE;
use crate::kit::model_key::{ModelKeySpec, model_key};
use crate::kit::writing_row::{self, Failure, RowKey, WritingRow, send_key};
use crate::pages::ask::AskModel;

fn row_failure(model: &AskModel) -> Option<Failure> {
	model
		.send_error
		.as_ref()
		.or(model.lesson_error.as_ref())
		.map(|why| Failure { sentence: why.clone(), retry: None })
}

/// Overview writing row with `leading` at its left (Ideas and optional space picker), then the
/// model picker and the unified `Send` / `Study file` key, drawing `framed` of its own frame.
pub(crate) fn writing_row(model: &AskModel, leading: Option<AnyElement>, framed: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let failure = row_failure(model);
	let ask_model = model.ask.clone();
	let ask_effort = model.ask.clone();
	let feed = model.ask.read(cx).feed.clone();
	let picker = model_key(
		ModelKeySpec {
			page: PAGE,
			agent_models: &model.agent_models,
			current_model: model.agent_models.default_model.as_deref(),
			current_effort: model.agent_models.default_effort.as_deref(),
			setup: &model.setup.setup,
			on_pick_model: Rc::new(move |next, _, cx| ask_model.update(cx, |page, cx| page.pick_model(next, cx))),
			on_pick_effort: Rc::new(move |level, _, cx| ask_effort.update(cx, |page, cx| page.pick_effort(level, cx))),
			feed: &feed,
		},
		window,
		cx,
	);
	let mut trailing: Vec<AnyElement> = picker.into_iter().collect();
	let space_color = model.space.as_ref().map(|s| s.color_index);
	let ask_btn = model.ask.clone();
	let words = if model.study_file_only { "Study file" } else { "Send" };
	trailing.extend(send_key(
		PAGE,
		RowKey {
			thing: "ask",
			words: words.into(),
			bright: model.can_send && !model.quick_check_open,
			off: !model.can_send,
			on_press: Rc::new(move |_, cx| ask_btn.update(cx, |page, cx| page.submit_box(cx))),
		},
		model.nothing_to_send,
		space_color,
		window,
		cx,
	));
	writing_row::writing_row(
		WritingRow { page: PAGE, writing: model.writing.clone(), leading, trailing, failure, dim: !model.setup.health.askable, allow_one_row: false, framed },
		window,
		cx,
	)
}
