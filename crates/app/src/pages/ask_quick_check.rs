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

/// One graded outcome, shown inline under the question it grades.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickCheckResult {
	pub(crate) verdict: Verdict,
	pub(crate) explanation: Option<SharedString>,
}

/// A question the learner answered: it stays in the card with its picks and verdict until the card closes.
#[derive(Clone)]
pub(crate) struct QuickAnswered {
	/// The place of the question in the check, which Skip leaves out of `answered`.
	pub(crate) index: usize,
	pub(crate) question: PendingQuestion,
	pub(crate) picked: Vec<usize>,
	pub(crate) result: QuickCheckResult,
}

/// Inline Quick check state owned by `AskPage`.
pub(crate) struct AskQuickCheck {
	pub(crate) loaded_space: Option<SharedString>,
	pub(crate) open: bool,
	pub(crate) pending_open: bool,
	pub(crate) items: Vec<PendingQuestion>,
	pub(crate) index: usize,
	pub(crate) picked: Vec<usize>,
	pub(crate) answered: Vec<QuickAnswered>,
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
			pending_open: false,
			items: Vec::new(),
			index: 0,
			picked: Vec::new(),
			answered: Vec::new(),
			busy: false,
			error: None,
			_load: Task::ready(()),
			_save: Task::ready(()),
		}
	}
}

impl AskQuickCheck {
	/// The card is drawn: open, with questions. It stays drawn after the last answer, with its verdict.
	pub(crate) fn shown(&self) -> bool {
		self.open && !self.items.is_empty()
	}

	pub(crate) fn current(&self) -> Option<&PendingQuestion> {
		self.items.get(self.index)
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
			self.quick_check.answered.clear();
			self.quick_check.error = None;
			self.quick_check.busy = false;
			// The box's hint says whether this space holds anything yet.
			self.sync_writing_box(cx);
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
				let open_after = std::mem::take(&mut page.quick_check.pending_open);
				match result {
					Ok(Ok(raw_items)) => {
						// Do not clobber an active in-progress quick check session while grading.
						if open_after || !page.quick_check.open {
							page.quick_check.items = raw_items.iter().filter_map(review_pending_question).collect();
							page.quick_check.index = 0;
							page.quick_check.picked.clear();
							page.quick_check.answered.clear();
							page.quick_check.error = None;
							if open_after {
								page.quick_check.open = !page.quick_check.items.is_empty();
							}
						}
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[study] couldn't load due quick check items: {why}");
						if open_after {
							page.quick_check.open = false;
							cx.notify();
						}
					}
				}
			},
		);
	}

	/// Opens Quick check directly when jumping from a space page.
	pub(crate) fn open_quick_check_for_space(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.quick_check.pending_open = self.app.is_some();
		self.quick_check.open = self.app.is_none();
		self.quick_check.index = 0;
		self.quick_check.picked.clear();
		self.quick_check.answered.clear();
		self.quick_check.error = None;
		self.reload_quick_check(Some(space), cx);
	}

	pub(crate) fn close_quick_check(&mut self, cx: &mut Context<Self>) {
		self.quick_check.open = false;
		self.quick_check.pending_open = false;
		self.quick_check.picked.clear();
		self.quick_check.answered.clear();
		self.quick_check.error = None;
		let space = self.quick_check.loaded_space.clone();
		self.reload_quick_check(space, cx);
		cx.notify();
	}

	/// Picks choice `at`; for single-select questions, grades immediately on click.
	pub(crate) fn pick_quick_choice(&mut self, at: usize, cx: &mut Context<Self>) {
		if self.quick_check.busy {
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

	/// Submits picked multi-select choices or `"I don't know"`, keeps the graded question with its
	/// verdict in the card, and brings up the next one at once.
	pub(crate) fn submit_quick_answer(&mut self, dont_know: bool, cx: &mut Context<Self>) {
		if self.quick_check.busy {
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
		let result = QuickCheckResult { verdict: verdict.unwrap_or(Verdict::Wrong), explanation };
		self.quick_check.answered.push(QuickAnswered { index: self.quick_check.index, question: question.clone(), picked: std::mem::take(&mut self.quick_check.picked), result });
		self.quick_check.index += 1;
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

	/// Skips to the next due question, or closes when it was the last one.
	pub(crate) fn advance_quick_check(&mut self, cx: &mut Context<Self>) {
		if self.quick_check.busy {
			return;
		}
		self.quick_check.picked.clear();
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
		self.quick_check.answered.clear();
		self.quick_check.error = None;
		cx.notify();
	}
}
