//! What the frame keeps in `view-state.json`: text size, Follow, pane widths, folds, unsent
//! drafts and the views the learner picked.

use gpui_kit::{App, Context, WeakEntity};
use gs_json::Json;

use super::Frame;
use crate::view_state::{DEFAULT_TEXT_SIZE, LessonDraft, ViewState, progress_fold_key, step_text_size};

impl Frame {
	/// The saved view state; a page reads its kept views here when the frame is free.
	pub(crate) fn view_state(&self) -> &ViewState {
		self.view_state.state()
	}

	/// Steps the saved text-size zoom factor up (`dir > 0`) or down (`dir < 0`).
	pub(crate) fn step_text_size(&mut self, dir: i32, cx: &mut Context<Self>) {
		let next = step_text_size(self.view_state.state().text_size, dir);
		self.set_text_size(next, cx);
	}

	/// Resets both the saved text-size zoom factor and any page magnifier back to 100%.
	pub(crate) fn reset_text_size(&mut self, cx: &mut Context<Self>) {
		self.set_text_size(DEFAULT_TEXT_SIZE, cx);
		self.reset_magnifier(cx);
	}

	/// Switches Activity's Follow on or off and saves it to the view-state file.
	pub(crate) fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
		self.view_state.set_follow(on);
		self.on_follow_toggle(on);
		cx.notify();
	}

	/// Persists a resizable pane's dragged width in `view_state`.
	pub(crate) fn set_pane_width(&mut self, key: impl Into<String>, width: f32, cx: &mut Context<Self>) {
		self.view_state.set_pane_width(key, width);
		self.changes.lesson += 1;
		self.changes.files += 1;
		cx.notify();
	}

	/// Toggles one day group's fold on `space`'s Progress page and saves it to the view-state file.
	pub(crate) fn toggle_progress_fold(&mut self, space: &str, group: &str, cx: &mut Context<Self>) {
		let key = progress_fold_key(space, group);
		let was_open = self.models.progress_group_open(group).or_else(|| self.view_state.state().fold(&key)).unwrap_or(true);
		self.view_state.set_fold(key, !was_open);
		self.changes.progress += 1;
		cx.notify();
	}

	/// Reads the saved unsent draft for lesson `chat_id`, if any.
	pub(crate) fn lesson_draft(&self, chat_id: &str) -> Option<LessonDraft> {
		self.view_state.state().drafts.get(chat_id).cloned()
	}

	/// Saves or prunes the unsent draft for lesson `chat_id` in `view-state.json`.
	pub(crate) fn save_lesson_draft(&mut self, chat_id: String, draft: LessonDraft) {
		self.view_state.set_draft(chat_id, draft);
	}

	/// Keeps, or with None forgets, a view the learner picked, in `view-state.json`.
	pub(crate) fn keep(&mut self, key: String, value: Option<Json>) {
		self.view_state.set_kept(key, value);
	}

	/// Drops saved unsent drafts for deleted lessons (or lessons of a deleted space).
	pub(crate) fn drop_lesson_drafts(&mut self, chat_ids: &[String], _cx: &mut Context<Self>) {
		for id in chat_ids {
			self.view_state.set_draft(id.clone(), LessonDraft::default());
		}
	}
}

/// Keeps a view a page picked, once the frame is free: a page's change can run inside the frame's own.
pub(crate) fn keep_later(frame: &WeakEntity<Frame>, key: String, value: Option<Json>, cx: &mut App) {
	let frame = frame.clone();
	cx.defer(move |cx| {
		// No frame means the window has closed, and nothing is left to keep.
		frame.update(cx, |frame, _| frame.keep(key, value)).unwrap_or_default();
	});
}
