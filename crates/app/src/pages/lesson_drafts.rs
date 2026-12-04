//! Per-lesson draft persistence (`view_state::LessonDraft`) for `LessonPage`.

use gpui_kit::Context;

use super::lesson::{Asking, LessonPage, Waits};
use crate::view_state::{LessonDraft, QuestionDraft};

/// Builds a `LessonDraft` from the current composer text, active question picks/confidence, and
/// non-starter code buffer, merging over any previously saved drafts for other questions in this
/// lesson.
pub(crate) fn merge_draft(
	existing: Option<&LessonDraft>,
	composer: String,
	asking: Option<&Asking>,
	code_draft: Option<String>,
) -> LessonDraft {
	let mut questions = existing.map(|d| d.questions.clone()).unwrap_or_default();
	if let Some(asking) = asking
		&& asking.sent.is_none()
		&& !asking.question.is_review()
	{
		let call_id = asking.question.tool_call_id.to_string();
		let q_draft = QuestionDraft {
			selected: asking.picked_all.clone(),
			confidence_index: asking.sure.map(|level| level.saturating_sub(1)),
			code: if asking.question.is_code() { code_draft } else { None },
		};
		if q_draft.is_empty() {
			questions.remove(&call_id);
		} else {
			questions.insert(call_id, q_draft);
		}
	}
	LessonDraft { composer, questions }
}

/// Applies a saved `QuestionDraft` onto an active `Asking` (clamping indices to valid options).
pub(crate) fn apply_question_draft(asking: &mut Asking, draft: &QuestionDraft) {
	let len = asking.question.choices().len();
	let mut valid: Vec<usize> = draft.selected.iter().copied().filter(|&i| i < len).collect();
	valid.sort_unstable();
	valid.dedup();
	if !asking.question.is_multi() && valid.len() > 1 {
		valid.truncate(1);
	}
	asking.picked_all = valid;
	asking.picked = asking.picked_all.first().copied();
	if asking.question.show_confidence() {
		asking.sure = draft.confidence_index.map(|idx| (idx + 1).clamp(1, 5));
	}
}

impl LessonPage {
	/// Applies any saved draft handed down by `Frame` when opening a lesson and restores composer
	/// text immediately.
	pub(super) fn apply_saved_draft(&mut self, saved: Option<LessonDraft>, cx: &mut Context<Self>) {
		self.saved_draft = saved.clone();
		if let Some(draft) = saved
			&& !draft.composer.is_empty()
		{
			self.writing.update(cx, |box_, cx| box_.set_text(draft.composer, cx));
		}
	}

	/// Restores saved question picks, confidence, or code for `asking` when a draft exists.
	pub(super) fn restore_asking_draft(&self, asking: &mut Asking, cx: &mut Context<Self>) {
		let call_id = asking.question.tool_call_id.as_ref();
		let draft = self.saved_draft.as_ref().and_then(|d| d.questions.get(call_id));
		if let Some(draft) = draft {
			apply_question_draft(asking, draft);
		}
		if let Some(spec) = asking.question.code_spec() {
			let initial = draft.and_then(|d| d.code.clone()).unwrap_or_else(|| spec.starter.to_string());
			let call = asking.question.tool_call_id.clone();
			let lang = spec.language.clone();
			let starter = spec.starter.clone();
			self.code_editor.update(cx, |ed, cx| ed.load(call, lang, starter, initial, cx));
		}
	}

	/// Persists the current composer text, question selection/confidence, and modified code to
	/// `view-state.json` via `Frame`.
	pub(crate) fn persist_draft(&mut self, cx: &mut Context<Self>) {
		let Some(chat_id) = self.chat_id.clone() else { return };
		let composer = self.writing.read(cx).text(cx).to_string();
		let code_draft = self.code_editor.read(cx).draft_code(cx);
		let asking = match &self.waits {
			Waits::Asking(asking) => Some(asking.as_ref()),
			Waits::Nothing(_) => None,
		};
		let draft = merge_draft(self.saved_draft.as_ref(), composer, asking, code_draft);
		self.saved_draft = (!draft.is_empty()).then(|| draft.clone());
		if let Some(frame) = self.frame.upgrade() {
			let id = chat_id.to_string();
			cx.defer(move |cx| {
				frame.update(cx, |frame, _| frame.save_lesson_draft(id, draft));
			});
		}
	}

	/// Drops the saved question draft for `call_id` once answered and saves the updated draft.
	pub(super) fn clear_question_draft(&mut self, call_id: &str, cx: &mut Context<Self>) {
		if let Some(draft) = &mut self.saved_draft {
			draft.questions.remove(call_id);
		}
		self.persist_draft(cx);
	}
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;

	use gs_json::json;

	use super::*;
	use crate::records::lesson_questions::build_pending_question;

	#[test]
	fn merge_draft_persists_picks_confidence_and_modified_code_and_prunes_empty() {
		let q = build_pending_question(
			"call_m1",
			None,
			"quiz",
			&json!({
				"question": "Pick two",
				"multiSelect": true,
				"options": [{ "label": "A", "value": "a" }, { "label": "B", "value": "b" }, { "label": "C", "value": "c" }],
				"correctAnswer": ["a", "b"]
			}),
		);
		let mut asking = Asking::new(q);
		asking.picked_all = vec![0, 2];
		asking.picked = Some(0);
		asking.sure = Some(4);

		let saved = merge_draft(None, "my reasoning".to_owned(), Some(&asking), None);
		assert_eq!(saved.composer, "my reasoning");
		assert_eq!(saved.questions.get("call_m1"), Some(&QuestionDraft { selected: vec![0, 2], confidence_index: Some(3), code: None }));

		let mut restored = Asking::new(asking.question.clone());
		apply_question_draft(&mut restored, saved.questions.get("call_m1").unwrap());
		assert_eq!(restored.picked_all, vec![0, 2]);
		assert_eq!(restored.picked, Some(0));
		assert_eq!(restored.sure, Some(4));

		let cleared = merge_draft(Some(&saved), String::new(), Some(&Asking::new(asking.question)), None);
		assert!(cleared.is_empty());
		assert_eq!(cleared.questions, BTreeMap::new());
	}
}
