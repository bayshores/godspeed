//! What the frame keeps in `view-state.json`: text size, Follow, pane widths, unsent drafts,
//! the views the learner picked and the edits left unsaved as the window closed.

use std::time::Duration;

use gpui_kit::{App, Context, SharedString, WeakEntity};
use gs_json::Json;

use super::Frame;
use crate::derive::plan_window::PlanCardSize;
use crate::derive::spaces::new_files;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;
use crate::view_state::{
	DEFAULT_TEXT_SIZE, INSTRUCTIONS_EDIT_KEY, LessonDraft, QuestionDraft, RightTab, ViewState, deadline_edit_key, dock_key, files_collapsed_key, files_new_dismissed_key,
	files_seen_key, files_view_key, sidebar_open_key, space_edit_key, step_text_size,
};

/// The longest that typed words wait to be saved, and so the most a crash can lose.
const DRAFT_SAVE_PAUSE: Duration = Duration::from_millis(400);

impl Frame {
	/// The saved view state.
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

	/// Switches Follow, in the teacher's sheet, on or off and saves it to the view-state file.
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

	/// The remembered compact state and preferred row count of the right-column Plan card.
	pub(super) fn plan_card_size(&self) -> PlanCardSize {
		self.view_state.state().plan_card_size()
	}

	/// Persists the right-column Plan card's compact state and preferred row count in `view_state`.
	pub(crate) fn set_plan_card_size(&mut self, size: PlanCardSize, cx: &mut Context<Self>) {
		self.view_state.set_plan_card_size(size);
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

	/// Keeps the draft being typed in lesson `chat_id`, and saves it a moment later: each save waits
	/// for the disk, which would hold up every letter. A save that already waits takes the newer
	/// words with it and is never put off, so steady typing is saved too.
	pub(crate) fn save_typed_draft(&mut self, chat_id: String, draft: LessonDraft, cx: &mut Context<Self>) {
		if !self.view_state.set_typed_draft(chat_id, draft) || self.draft_save.is_some() {
			return;
		}
		self.draft_save = Some(cx.spawn(async move |frame, cx| {
			cx.background_executor().timer(DRAFT_SAVE_PAUSE).await;
			// The frame is gone only once its window has closed, which already flushed on close.
			let _ = frame.update(cx, |frame, _| {
				frame.draft_save = None;
				frame.view_state.flush();
			});
		}));
	}

	/// Puts what was sent to lesson `chat_id` and never reached it back in its saved draft.
	pub(crate) fn put_back_draft(&mut self, chat_id: &str, words: Option<String>, answer: Option<(SharedString, QuestionDraft)>) {
		self.view_state.put_back(chat_id, words, answer);
	}

	/// Keeps, or with None forgets, a view the learner picked, in `view-state.json`.
	pub(crate) fn keep(&mut self, key: String, value: Option<Json>) {
		self.view_state.set_kept(key, value);
	}

	/// Keeps what is changed and unsaved in the editors that have a Save key, for their next opening.
	pub(super) fn keep_unsaved_edits(&mut self, cx: &App) {
		let space = self.space_dialog.as_ref().and_then(|dialog| dialog.read(cx).unsaved_edit(cx));
		let deadline = self.deadline_detail.read(cx).dialog.as_ref().map(|dialog| dialog.read(cx).unsaved_edit());
		for (key, edit) in space.into_iter().chain(deadline) {
			self.view_state.set_kept(key, edit);
		}
		let parts = self.settings.read(cx).teaching.read(cx).unsaved_parts(cx);
		self.view_state.set_kept(INSTRUCTIONS_EDIT_KEY.to_owned(), parts);
	}

	/// Gives the full instructions editor the texts it held unsaved as the window last closed.
	pub(super) fn restore_instructions(&self, cx: &mut Context<Self>) {
		let Some(parts) = self.view_state.state().kept(INSTRUCTIONS_EDIT_KEY).and_then(Json::as_obj) else { return };
		let drafts = parts.iter().filter_map(|(path, text)| Some((path.clone(), text.as_str()?.to_owned()))).collect();
		self.settings.read(cx).teaching.clone().update(cx, |teaching, _| teaching.part_drafts = drafts);
	}

	/// The newest file a scan found in `space_id` that the learner saw on its Files page.
	pub(crate) fn files_seen(view: &ViewState, space_id: &str) -> Option<String> {
		view.kept(&files_seen_key(space_id)).and_then(Json::as_str).map(str::to_owned)
	}

	/// How many files are new in `space`, as its tab counts them.
	pub(super) fn new_file_count(&self, space: &Space) -> usize {
		new_files(&space.found, Frame::files_seen(self.view_state.state(), &space.id).as_deref(), self.now).len()
	}

	/// While a space's landing page (`SpacePage::Progress`) shows, its found files count as seen,
	/// so its tab stops calling them new.
	pub(super) fn see_files(&mut self, spaces: &[Space]) {
		let Place::Space { id, page: SpacePage::Progress } = self.place.shown() else { return };
		let Some(newest) = spaces.iter().find(|space| &space.id == id).and_then(|space| space.found.iter().max()) else { return };
		if Frame::files_seen(self.view_state.state(), id).is_none_or(|seen| newest.as_str() > seen.as_str()) {
			self.view_state.set_kept(files_seen_key(id), Some(Json::from(newest)));
		}
	}

	/// Drops the saved unsent drafts, waiting files, choices on waiting cards and docked panels of
	/// deleted lessons (or lessons of a deleted space).
	pub(crate) fn drop_lesson_drafts(&mut self, chat_ids: &[String], cx: &mut Context<Self>) {
		self.lesson.update(cx, |lesson, _| {
			lesson.drop_files(chat_ids);
			lesson.approvals.drop_chats(chat_ids);
		});
		for id in chat_ids {
			self.view_state.set_draft(id.clone(), LessonDraft::default());
			self.view_state.set_kept(dock_key(id), None);
		}
	}

	/// Drops the views kept for a deleted space: its Files view, folded groups, sidebar open state,
	/// right-column tab/file, the newest file seen, and the unsaved edits of the space and its deadlines.
	pub(crate) fn drop_space_views(&mut self, space_id: &str) {
		let deadlines = deadline_edit_key(space_id, "");
		let edits: Vec<String> = self.view_state.state().kept.keys().filter(|key| key.starts_with(&deadlines)).cloned().collect();
		let views = [
			files_view_key(space_id),
			files_collapsed_key(space_id),
			files_seen_key(space_id),
			files_new_dismissed_key(space_id),
			sidebar_open_key(space_id),
			space_edit_key(space_id),
		];
		for key in views.into_iter().chain(edits) {
			self.view_state.set_kept(key, None);
		}
		self.view_state.set_open_right_file(space_id, None);
		self.view_state.set_right_tab(space_id, RightTab::Deadlines);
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
