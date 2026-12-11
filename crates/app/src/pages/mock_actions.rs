//! Interactive actions on `MockPage`: saving answers, stepping/submitting questions, switching
//! code languages, running local examples, starting/pausing/resuming/ending/removing mocks, and
//! opening a graded question in a review lesson.

use gpui_kit::{Context, Window};
use gs_base::clock;
use gs_core::mocks::mock::{MockLanguage, MockState};
use gs_services::mocks::mocks::MockAction;

use super::mock::MockPage;
use crate::bridge;
use crate::derive::mock::{next_open, starter_code};
use crate::frame::keep_later;
use crate::kit::dialog::Open;
use crate::view_state::MOCK_LANGUAGE_KEY;
use gs_json::Json;
use crate::records::deadlines_page::delete_mock_now;
use crate::records::mock::{RunOutcomeRecord, change_mock_now, run_mock_examples_now};

impl MockPage {
	pub(super) fn save_current_answer(&mut self, set_submitted: Option<bool>, cx: &mut Context<Self>) {
		if !self.is_running() {
			return;
		}
		let Some((question_id, answer)) = self.snapshot_current_for_save(set_submitted, cx) else { return };
		let Some(app) = self.app.clone() else { return };
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		let saved_id = question_id.clone();
		let key_id = question_id.clone();
		let action = MockAction::Answer { question_id, answer };
		let task = bridge::read(cx, "save mock answer", move || change_mock_now(&app, &space_id, &mock_id, action), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			this.saves.remove(&saved_id);
			match result {
				Ok(Ok(())) => {
					this.unsaved.remove(&saved_id);
					this.action_error = None;
				}
				Ok(Err(why)) | Err(why) => this.action_error = Some(format!("Your answer wasn't saved: {why}").into()),
			}
			cx.notify();
		});
		self.saves.insert(key_id, task);
	}

	/// Moves to question index `index`, auto-saving the previous open question first.
	pub(crate) fn select_question(&mut self, index: usize, cx: &mut Context<Self>) {
		let total = self.view.ready().map_or(0, |v| v.mock.questions.len());
		if index >= total || index == self.at {
			return;
		}
		self.save_current_answer(None, cx);
		self.at = index;
		self.opened_at_ms = clock::now_ms();
		self.confirm_start_over = false;
		self.queue_current_inputs();
		cx.notify();
	}

	/// Skips to the next unsubmitted question, or wraps to the next question when already submitted.
	pub(crate) fn skip_question(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else { return };
		let total = view.mock.questions.len();
		if total <= 1 {
			return;
		}
		let submitted: Vec<bool> = view.mock.questions.iter().map(|q| self.works.get(&q.id).is_some_and(|w| w.submitted)).collect();
		let next = next_open(&submitted, self.at).unwrap_or((self.at + 1) % total);
		self.select_question(next, cx);
	}

	/// Marks the open question submitted, saves it, and advances to the next open question or opens
	/// the End mock confirmation dialog when all questions are submitted.
	pub(crate) fn submit_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else { return };
		if view.mock.state != MockState::Running {
			return;
		}
		let total = view.mock.questions.len();
		let mut submitted: Vec<bool> = view.mock.questions.iter().map(|q| self.works.get(&q.id).is_some_and(|w| w.submitted)).collect();
		if let Some(slot) = submitted.get_mut(self.at) {
			*slot = true;
		}
		self.save_current_answer(Some(true), cx);
		match next_open(&submitted, self.at) {
			Some(next) if next < total => {
				self.at = next;
				self.opened_at_ms = clock::now_ms();
				self.confirm_start_over = false;
				self.queue_current_inputs();
			}
			_ => self.open_end_confirm(window, cx),
		}
		cx.notify();
	}

	/// Switches the active code language for the open code question without losing the other buffer.
	pub(crate) fn pick_language(&mut self, language: MockLanguage, cx: &mut Context<Self>) {
		self.sync_open_widget_into_work(cx);
		let Some(id) = self.current_question().map(|q| q.id.clone()) else { return };
		self.preferred_lang = language;
		keep_later(&self.frame, MOCK_LANGUAGE_KEY.to_owned(), Some(Json::from(language.as_str())), cx);
		if let Some(work) = self.works.get_mut(&id) {
			if work.language == language {
				return;
			}
			work.language = language;
			self.dirty = true;
			self.confirm_start_over = false;
			self.pending_code_load = Some((language, work.code_for(language).to_owned()));
			cx.notify();
		}
	}

	pub(crate) fn set_confirm_start_over(&mut self, open: bool, cx: &mut Context<Self>) {
		self.confirm_start_over = open;
		cx.notify();
	}

	/// Resets the current code language buffer back to the question's starter code.
	pub(crate) fn start_over_code(&mut self, cx: &mut Context<Self>) {
		let Some(q) = self.current_question().cloned() else { return };
		let Some(fn_spec) = q.code_fn() else { return };
		if let Some(work) = self.works.get_mut(&q.id) {
			let lang = work.language;
			let starter = starter_code(fn_spec, lang);
			work.set_code(lang, starter.clone());
			self.dirty = true;
			self.confirm_start_over = false;
			self.pending_code_load = Some((lang, starter));
			cx.notify();
		}
	}

	/// Runs the current code question's examples locally on Node or Python.
	pub(crate) fn run_examples(&mut self, cx: &mut Context<Self>) {
		if self.running_examples {
			return;
		}
		self.sync_open_widget_into_work(cx);
		let Some(q) = self.current_question().cloned() else { return };
		let Some(work) = self.works.get(&q.id).cloned() else { return };
		let language = work.language;
		let code = work.code_for(language).to_owned();
		let Some(app) = self.app.clone() else { return };
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id, qid) = (expected_space.to_string(), expected_mock.to_string(), q.id.clone());
		self.running_examples = true;
		cx.notify();
		self._run = bridge::run(cx, "run mock examples", run_mock_examples_now(app, space_id, mock_id, qid.clone(), code, language), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			this.running_examples = false;
			let outcome = match result {
				Ok(Ok(outcome)) => outcome,
				Ok(Err(why)) | Err(why) => RunOutcomeRecord { examples: Vec::new(), error: Some(why), printed: None },
			};
			this.run_outcomes.insert((qid, language.as_str()), outcome);
			cx.notify();
		});
	}

	/// Starts a `Ready` mock.
	pub(crate) fn start_mock(&mut self, cx: &mut Context<Self>) {
		self.dispatch_mock_action(MockAction::Start, "The mock didn't start", cx);
	}

	/// Retries writing or grading a failed mock.
	pub(crate) fn retry_mock(&mut self, cx: &mut Context<Self>) {
		self.dispatch_mock_action(MockAction::Retry, "Couldn't start again", cx);
	}

	/// Pauses a running timed mock (saving the open answer first) or resumes a paused mock.
	pub(crate) fn toggle_pause(&mut self, cx: &mut Context<Self>) {
		if self.action_busy {
			return;
		}
		let Some(state) = self.view.ready().map(|v| v.mock.state) else { return };
		self.confirm_end = None;
		if state == MockState::Paused {
			self.dispatch_mock_action(MockAction::Resume, "The mock didn't resume", cx);
			return;
		}
		if state != MockState::Running {
			return;
		}
		let pending = self.snapshot_all_pending_saves(cx);
		let Some(app) = self.app.clone() else { return };
		self.saves.clear();
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		self.action_busy = true;
		self.action_error = None;
		cx.notify();
		self._action = bridge::read(
			cx,
			"pause mock",
			move || {
				for (question_id, answer) in pending {
					change_mock_now(&app, &space_id, &mock_id, MockAction::Answer { question_id, answer })?;
				}
				change_mock_now(&app, &space_id, &mock_id, MockAction::Pause)
			},
			move |this, result, cx| {
				if this.space_id != expected_space || this.mock_id != expected_mock {
					return;
				}
				this.action_busy = false;
				match result {
					Ok(Ok(())) => {
						this.unsaved.clear();
						this.reload(cx);
					}
					Ok(Err(why)) | Err(why) => this.action_error = Some(format!("The mock didn't pause: {why}").into()),
				}
				cx.notify();
			},
		);
	}

	/// Opens the `kit::dialog::ask_first` confirmation dialog for ending the mock.
	pub(crate) fn open_end_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.confirm_end.as_ref().is_some_and(|open| !open.closing()) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.confirm_end = Some(Open::new(back_to, window, cx));
		cx.notify();
	}

	/// Closes the End mock confirmation dialog.
	pub(crate) fn close_end_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.confirm_end {
			open.close(window, cx);
		}
		cx.notify();
	}

	/// Confirms End mock from the dialog and ends the exam.
	pub(crate) fn confirm_end_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.confirm_end {
			open.close(window, cx);
		}
		self.end_mock(cx);
	}

	/// Saves the current answer and ends the mock (`MockAction::End`).
	pub(crate) fn end_mock(&mut self, cx: &mut Context<Self>) {
		let _ = self.end_mock_inner(false, cx);
	}

	/// Dispatches `MockAction::End` after flushing pending answers; returns `true` when dispatched.
	pub(super) fn end_mock_inner(&mut self, from_expiry: bool, cx: &mut Context<Self>) -> bool {
		if self.action_busy {
			return false;
		}
		let pending = if self.is_running() { self.snapshot_all_pending_saves(cx) } else { Vec::new() };
		let Some(app) = self.app.clone() else { return false };
		self.saves.clear();
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		self.action_busy = true;
		if from_expiry {
			self.time_up_fired = true;
		}
		self.action_error = None;
		cx.notify();
		self._action = bridge::read(
			cx,
			"end mock",
			move || {
				let mut already_over = false;
				for (question_id, answer) in pending {
					let qid = question_id.clone();
					if let Err(err) = change_mock_now(&app, &space_id, &mock_id, MockAction::Answer { question_id, answer }) {
						if err.contains("Time is up.") {
							already_over = true;
							break;
						}
						eprintln!("[mock] couldn't flush answer {qid} before ending {mock_id}: {err}");
					}
				}
				if already_over {
					return Ok(());
				}
				match change_mock_now(&app, &space_id, &mock_id, MockAction::End) {
					Ok(()) => Ok(()),
					Err(why) if from_expiry && (why.contains("Time is up.") || why.contains("isn't running")) => Ok(()),
					Err(why) => Err(why),
				}
			},
			move |this, result, cx| {
				if this.space_id != expected_space || this.mock_id != expected_mock {
					return;
				}
				this.action_busy = false;
				match result {
					Ok(Ok(())) => {
						this.unsaved.clear();
						this.reload(cx);
					}
					Ok(Err(why)) | Err(why) => {
						if from_expiry {
							this.time_up_fired = false;
						}
						this.action_error = Some(format!("The mock didn't end: {why}").into());
					}
				}
				cx.notify();
			},
		);
		true
	}

	pub(crate) fn set_confirm_remove(&mut self, open: bool, cx: &mut Context<Self>) {
		self.confirm_remove = open;
		cx.notify();
	}

	/// Removes the mock and returns to its deadline (or the space's Deadlines page).
	pub(crate) fn remove_mock(&mut self, cx: &mut Context<Self>) {
		if self.action_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		let back = self.back_place();
		self.action_busy = true;
		self.action_error = None;
		cx.notify();
		self._action = bridge::read(cx, "delete mock", move || delete_mock_now(&app, &space_id, &mock_id), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			this.action_busy = false;
			match result {
				Ok(Ok(())) => {
					this.confirm_remove = false;
					if let Some(frame) = this.frame.upgrade() {
						cx.defer(move |cx| frame.update(cx, |frame, cx| frame.go(back, cx)));
					}
				}
				Ok(Err(why)) | Err(why) => this.action_error = Some(format!("The mock wasn't removed: {why}").into()),
			}
			cx.notify();
		});
	}

	fn dispatch_mock_action(&mut self, action: MockAction, prefix: &'static str, cx: &mut Context<Self>) {
		if self.action_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		self.action_busy = true;
		self.action_error = None;
		cx.notify();
		self._action = bridge::read(cx, "change mock", move || change_mock_now(&app, &space_id, &mock_id, action), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			this.action_busy = false;
			match result {
				Ok(Ok(())) => this.reload(cx),
				Ok(Err(why)) | Err(why) => this.action_error = Some(format!("{prefix}: {why}").into()),
			}
			cx.notify();
		});
	}

	/// Toggles "What you wrote" disclosure for graded question `question_id`.
	pub(crate) fn toggle_wrote(&mut self, question_id: String, cx: &mut Context<Self>) {
		if !self.wrote_open.remove(&question_id) {
			self.wrote_open.insert(question_id);
		}
		cx.notify();
	}

	/// Opens a review lesson on graded question `question_id` through `Frame::start_mock_review_lesson`.
	pub(crate) fn go_over(&mut self, question_id: String, cx: &mut Context<Self>) {
		let (space_id, mock_id) = (self.space_id.clone(), self.mock_id.to_string());
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_mock_review_lesson(space_id, mock_id, question_id, cx)));
		}
	}
}
