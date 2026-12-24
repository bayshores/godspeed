//! Interactive actions on `MockPage`: saving answers, stepping between questions, switching
//! code languages, running local examples, starting/pausing/resuming/ending/removing mocks, and
//! opening a graded question in a review lesson.

use gpui_kit::{Context, SharedString, Window, px};
use gs_core::mocks::mock::{MockLanguage, MockState};
use gs_json::Json;
use gs_services::mocks::mocks::{MockAction, NOT_RUNNING, TIME_IS_UP};

use super::Place;
use super::mock::MockPage;
use super::space_files::tell;
use crate::bridge;
use crate::derive::mock::{next_question, starter_code};
use crate::frame::{Frame, keep_later};
use crate::kit::dialog::Open;
use crate::motion::scroll;
use crate::view_state::MOCK_LANGUAGE_KEY;
use crate::records::deadlines_page::delete_mock_now;
use crate::records::mock::{RunOutcomeRecord, change_mock_now, run_mock_examples_now};

/// Whether the service refused because the mock has ended, so it takes no more answers.
fn has_ended(why: &str) -> bool {
	matches!(why, TIME_IS_UP | NOT_RUNNING)
}

impl MockPage {
	pub(super) fn save_current_answer(&mut self, cx: &mut Context<Self>) {
		if !self.is_running() {
			return;
		}
		let Some((question_id, answer)) = self.snapshot_current_for_save(cx) else { return };
		self.send_answer(question_id, answer, cx);
	}

	/// Sends every answer again whose save was refused. One still on its way is left alone, and a
	/// pause or an end under way has sent them all already.
	pub(super) fn save_refused_answers(&mut self, cx: &mut Context<Self>) {
		if self.action_busy || !self.is_running() {
			return;
		}
		for (question_id, answer) in self.unsaved_answers() {
			if !self.saves.contains_key(&question_id) {
				self.send_answer(question_id, answer, cx);
			}
		}
	}

	fn send_answer(&mut self, question_id: String, answer: Json, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(view) = self.view.ready() else { return };
		let number = view.mock.questions.iter().take_while(|q| q.id != question_id).count() + 1;
		let named = format!("question {number} of Mock {}", view.mock.n);
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		let saved_id = question_id.clone();
		let key_id = question_id.clone();
		let action = MockAction::Answer { question_id, answer };
		let task = bridge::read(cx, "save mock answer", move || change_mock_now(&app, &space_id, &mock_id, action), move |this, result, cx| {
			let saved = result.and_then(|saved| saved);
			if this.space_id != expected_space || this.mock_id != expected_mock {
				if let Err(why) = saved {
					eprintln!("[mock] couldn't save the answer to {named} after another mock opened: {why}");
					tell(&this.frame, format!("Your answer to {named} wasn't saved.").into(), true, cx);
				}
				return;
			}
			this.saves.remove(&saved_id);
			match saved {
				Ok(()) => {
					this.unsaved.remove(&saved_id);
					// Another answer may still be refused, and the line is about that one.
					if this.unsaved.is_empty() {
						this.action_error = None;
					}
				}
				Err(why) => {
					// The page may not have heard that the mock ended, as from another page.
					if has_ended(&why) {
						this.reload(cx);
					}
					this.action_error = Some(format!("Your answer wasn't saved: {why}").into());
				}
			}
			cx.notify();
		});
		self.saves.insert(key_id, task);
	}

	/// Saves every answer not saved yet, before the app quits or its window closes. It waits for
	/// the writes, because the app may be gone before another thread finishes them.
	pub(crate) fn save_before_closing(&mut self, cx: &mut Context<Self>) {
		if !self.is_running() {
			return;
		}
		// From another page only a save still under way or refused is left.
		if !self.active && self.unsaved.is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		for (question_id, answer) in self.snapshot_all_pending_saves(cx) {
			let action = MockAction::Answer { question_id: question_id.clone(), answer };
			match change_mock_now(&app, &self.space_id, &self.mock_id, action) {
				Ok(()) => {
					self.unsaved.remove(&question_id);
				}
				Err(why) => eprintln!("[mock] couldn't save answer {question_id} of {} before closing: {why}", self.mock_id),
			}
		}
	}

	/// Moves to question index `index`, auto-saving the previous open question first.
	pub(crate) fn select_question(&mut self, index: usize, cx: &mut Context<Self>) {
		let total = self.view.ready().map_or(0, |v| v.mock.questions.len());
		if index >= total || index == self.at {
			return;
		}
		self.save_current_answer(cx);
		self.at = index;
		self.count_from_now();
		self.confirm_start_over = false;
		self.queue_current_inputs();
		scroll::place(&self.page_scroll, px(0.));
		cx.notify();
	}

	/// Saves the open answer and moves to the next question with nothing written, or to the one
	/// after it when every question has something.
	pub(crate) fn next_question(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else { return };
		if view.mock.questions.len() <= 1 {
			return;
		}
		let answered: Vec<bool> = view.mock.questions.iter().map(|q| self.is_answered(q, cx)).collect();
		self.select_question(next_question(&answered, self.at), cx);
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
			let key = (q.id, lang.as_str());
			self.run_outcomes.remove(&key);
			self.started_over.insert(key);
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
		self.started_over.remove(&(q.id, language.as_str()));
		cx.notify();
		self._run = bridge::run(cx, "run mock examples", run_mock_examples_now(app, space_id, mock_id, qid.clone(), code.clone(), language), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			this.running_examples = false;
			let outcome = match result {
				Ok(Ok(outcome)) => outcome,
				Ok(Err(why)) | Err(why) => RunOutcomeRecord { examples: Vec::new(), error: Some(why), printed: None },
			};
			let key = (qid, language.as_str());
			if !this.started_over.contains(&key) {
				this.run_outcomes.insert(key, (code, outcome));
			}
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
					Ok(Err(why)) | Err(why) => this.say_not_changed("The mock didn't pause", &why, cx),
				}
				cx.notify();
			},
		);
	}

	/// Says why a pause or an end was refused. The autosave starts its wait again, because the
	/// answers it saves take the line away, and the learner needs time to read it.
	fn say_not_changed(&mut self, what: &str, why: &str, cx: &mut Context<Self>) {
		self.action_error = Some(format!("{what}: {why}").into());
		self._autosave = self.spawn_autosave_loop(cx);
	}

	/// Ends the mock at once when every question has something written. With a question still
	/// empty it asks first, because grading cannot be undone.
	pub(crate) fn end_or_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.all_answered(cx) {
			self.end_mock(cx);
		} else {
			self.open_end_confirm(window, cx);
		}
	}

	/// Opens the `kit::dialog::ask_first` confirmation dialog for ending the mock.
	fn open_end_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
	/// An answer that can't be saved stops the end, because an ended mock takes no more answers.
	/// When the time ran out, the clock tries again until the service itself ends the mock, a few
	/// seconds after its time.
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
		} else {
			self.action_error = None;
		}
		cx.notify();
		self._action = bridge::read(
			cx,
			"end mock",
			move || {
				// Every answer gets its try, also after one is refused.
				let mut saved = Ok(());
				for (question_id, answer) in pending {
					match change_mock_now(&app, &space_id, &mock_id, MockAction::Answer { question_id, answer }) {
						Err(why) if has_ended(&why) => return Ok(()),
						done => saved = saved.and(done),
					}
				}
				saved?;
				match change_mock_now(&app, &space_id, &mock_id, MockAction::End) {
					Err(why) if has_ended(&why) => Ok(()),
					done => done,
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
							this._timer = this.spawn_clock_loop(cx);
						}
						this.say_not_changed("The mock didn't end", &why, cx);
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

	/// Removes the mock and returns to its deadline, or else opens its space where it lands.
	pub(crate) fn remove_mock(&mut self, cx: &mut Context<Self>) {
		if self.action_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		let (space_id, mock_id) = (expected_space.to_string(), expected_mock.to_string());
		let deadline = self.view.ready().and_then(|view| view.deadline_id.clone());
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
						cx.defer(move |cx| frame.update(cx, |frame, cx| leave_removed(frame, deadline, expected_space, &expected_mock, cx)));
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

/// Takes the window from a removed mock to its deadline, or else to its space.
fn leave_removed(frame: &mut Frame, deadline: Option<SharedString>, space: SharedString, mock: &SharedString, cx: &mut Context<Frame>) {
	match deadline {
		Some(id) => {
			frame.go(Place::Deadline(id), cx);
			frame.forget_removed(|id| *mock == *id, cx);
		}
		None => frame.open_space_after_removing(Some(space), Some(mock.as_ref()), cx),
	}
}
