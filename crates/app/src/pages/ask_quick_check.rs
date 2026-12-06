//! Inline spaced-repetition Quick check for the Study hub: loads up to 3 due review questions for
//! the selected space via `gs_services::turns::review::due_reviews_for`, grades answers locally
//! with `build_choice_answer`, and persists results via `answer_quick_review`.

use gpui_kit::{Context, SharedString, Task};
use gs_services::turns::review::{ReviewReply, answer_quick_review, due_reviews_for};

use super::ask::AskPage;
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::records::lesson::{PendingQuestion, QuestionKind};
use crate::records::lesson_questions::{build_choice_answer, review_pending_question};

/// One graded outcome shown inline before moving to the next due question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickCheckResult {
	pub(crate) verdict: Verdict,
	pub(crate) explanation: Option<SharedString>,
}

/// Inline Quick check state owned by `AskPage`.
pub(crate) struct AskQuickCheck {
	pub(crate) loaded_space: Option<SharedString>,
	pub(crate) open: bool,
	pub(crate) items: Vec<PendingQuestion>,
	pub(crate) index: usize,
	pub(crate) picked: Vec<usize>,
	pub(crate) result: Option<QuickCheckResult>,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) _load: Task<()>,
	pub(crate) _save: Task<()>,
}

impl Default for AskQuickCheck {
	fn default() -> Self {
		Self {
			loaded_space: None,
			open: false,
			items: Vec::new(),
			index: 0,
			picked: Vec::new(),
			result: None,
			busy: false,
			error: None,
			_load: Task::ready(()),
			_save: Task::ready(()),
		}
	}
}

impl AskQuickCheck {
	pub(crate) fn current(&self) -> Option<&PendingQuestion> {
		self.items.get(self.index)
	}

	pub(crate) fn remaining(&self) -> usize {
		self.items.len().saturating_sub(self.index)
	}
}

impl AskPage {
	/// Reloads due review questions for `space` (`None` = No space), resetting any open card when
	/// switching spaces.
	pub(crate) fn reload_quick_check(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		let switched = self.quick_check.loaded_space != space;
		if switched {
			self.quick_check.loaded_space = space.clone();
			self.quick_check.items.clear();
			self.quick_check.index = 0;
			self.quick_check.picked.clear();
			self.quick_check.result = None;
			self.quick_check.error = None;
			self.quick_check.busy = false;
			if self.app.is_some() {
				self.quick_check.open = false;
			}
		}
		let Some(app) = self.app.clone() else { return };
		let scope = space.as_ref().map(ToString::to_string);
		self.quick_check._load = bridge::read(
			cx,
			"study-quick-check-due",
			move || due_reviews_for(&app, scope.as_deref()),
			move |page, result, cx| {
				if page.quick_check.loaded_space != space {
					return;
				}
				match result {
					Ok(Ok(raw_items)) => {
						// Do not clobber an active in-progress quick check session while grading.
						if !page.quick_check.open {
							page.quick_check.items = raw_items.iter().filter_map(review_pending_question).collect();
							page.quick_check.index = 0;
							page.quick_check.picked.clear();
							page.quick_check.result = None;
						}
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[study] couldn't load due quick check items: {why}");
					}
				}
			},
		);
	}

	/// Opens the inline Quick check card on the first due question.
	pub(crate) fn open_quick_check(&mut self, cx: &mut Context<Self>) {
		if self.quick_check.items.is_empty() {
			return;
		}
		self.quick_check.open = true;
		self.quick_check.index = 0;
		self.quick_check.picked.clear();
		self.quick_check.result = None;
		self.quick_check.error = None;
		cx.notify();
	}

	/// Opens Quick check directly when jumping from a space's Progress page.
	pub(crate) fn open_quick_check_for_space(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.scope_to_space(Some(space.clone()), false, cx);
		self.quick_check.open = true;
		self.quick_check.index = 0;
		self.quick_check.picked.clear();
		self.quick_check.result = None;
		self.quick_check.error = None;
		if let Some(app) = self.app.clone() {
			let scope = space.to_string();
			let expected = Some(space);
			self.quick_check.loaded_space = expected.clone();
			self.quick_check._load = bridge::read(
				cx,
				"study-quick-check-open",
				move || due_reviews_for(&app, Some(&scope)),
				move |page, result, cx| {
					if page.quick_check.loaded_space != expected {
						return;
					}
					match result {
						Ok(Ok(raw_items)) => {
							page.quick_check.items = raw_items.iter().filter_map(review_pending_question).collect();
							if page.quick_check.items.is_empty() {
								page.quick_check.open = false;
							}
							cx.notify();
						}
						Ok(Err(why)) | Err(why) => {
							eprintln!("[study] couldn't load due quick check items: {why}");
							page.quick_check.open = false;
							cx.notify();
						}
					}
				},
			);
		}
		cx.notify();
	}

	pub(crate) fn close_quick_check(&mut self, cx: &mut Context<Self>) {
		self.quick_check.open = false;
		self.quick_check.picked.clear();
		self.quick_check.result = None;
		self.quick_check.error = None;
		let space = self.quick_check.loaded_space.clone();
		self.reload_quick_check(space, cx);
		cx.notify();
	}

	/// Picks choice `at`; for single-select questions, grades immediately on click.
	pub(crate) fn pick_quick_choice(&mut self, at: usize, cx: &mut Context<Self>) {
		if self.quick_check.busy || self.quick_check.result.is_some() {
			return;
		}
		let Some(question) = self.quick_check.current().cloned() else { return };
		if question.is_multi() {
			if let Some(pos) = self.quick_check.picked.iter().position(|&idx| idx == at) {
				self.quick_check.picked.remove(pos);
			} else {
				self.quick_check.picked.push(at);
			}
			cx.notify();
		} else {
			self.quick_check.picked = vec![at];
			self.submit_quick_answer(false, cx);
		}
	}

	/// Submits picked multi-select choices or `"I don't know"`.
	pub(crate) fn submit_quick_answer(&mut self, dont_know: bool, cx: &mut Context<Self>) {
		if self.quick_check.busy || self.quick_check.result.is_some() {
			return;
		}
		let Some(question) = self.quick_check.current().cloned() else { return };
		if !dont_know && self.quick_check.picked.is_empty() {
			return;
		}
		let (payload, verdict) = build_choice_answer(&question, &self.quick_check.picked, dont_know, None, "", None);
		let explanation = match &question.kind {
			QuestionKind::MultiChoice(spec) => spec.explanation.clone(),
			_ => None,
		};
		self.quick_check.result = Some(QuickCheckResult { verdict: verdict.unwrap_or(Verdict::Wrong), explanation });
		self.quick_check.error = None;

		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		let Some(of) = question.review_of().cloned() else {
			cx.notify();
			return;
		};
		let scope = self.quick_check.loaded_space.as_ref().map(ToString::to_string);
		self.quick_check.busy = true;
		cx.notify();
		self.quick_check._save = bridge::read(
			cx,
			"study-quick-check-answer",
			move || answer_quick_review(&app, scope.as_deref(), &of, &payload),
			|page, res, cx| {
				page.quick_check.busy = false;
				match res {
					Ok(Ok(ReviewReply::Done)) => {}
					Ok(Ok(ReviewReply::NotOpen | ReviewReply::UnknownLesson | ReviewReply::NotAnAnswer | ReviewReply::Next(_))) => {
						page.quick_check.error = Some("Couldn't save that answer.".into());
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[study] quick check save failed: {why}");
						page.quick_check.error = Some("Couldn't save that answer.".into());
					}
				}
				cx.notify();
			},
		);
	}

	/// Advances to the next due question, or closes once all due items are done.
	pub(crate) fn advance_quick_check(&mut self, cx: &mut Context<Self>) {
		if self.quick_check.busy {
			return;
		}
		self.quick_check.picked.clear();
		self.quick_check.result = None;
		self.quick_check.error = None;
		if self.quick_check.index + 1 < self.quick_check.items.len() {
			self.quick_check.index += 1;
			cx.notify();
		} else {
			self.close_quick_check(cx);
		}
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_quick_check_fixture(&mut self, items: Vec<PendingQuestion>, open: bool, cx: &mut Context<Self>) {
		self.quick_check.items = items;
		self.quick_check.open = open;
		self.quick_check.index = 0;
		self.quick_check.picked.clear();
		self.quick_check.result = None;
		self.quick_check.error = None;
		cx.notify();
	}
}
