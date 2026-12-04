//! Per-lesson draft persistence (`view_state::LessonDraft`) and From earlier review loading,
//! answering, and skipping (`gs_services::turns::review`) for `LessonPage`.

use gpui_kit::{App, Context, SharedString, Window};
use gs_core::messages::attachments::ChatAttachment;
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::turn_cause::{HINT_LINE, SIMPLER_LINE, TurnCause};
use gs_json::Json;
use gs_services::turns::review::{ReviewReply, answer_review, next_review, skip_review};

use super::Place;
use super::lesson::{Asking, LessonPage, Waits};
use super::lesson_next::NextKey;
use super::lesson_state::{BoxAction, BoxTurn, BoxView, lesson_box};
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::derive::lesson_layout::problem_message;
use crate::kit::lesson::choices::{ChoiceKeyEffect, ChoiceKeyInput, ChoiceKeyState, step_choice_keys};
use crate::kit::lesson::review::from_earlier_row;
use crate::motion::moment::Moment;
use crate::records::lesson_panels::build_skip_input;
use crate::records::lesson_questions::review_pending_question;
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

	/// Checks `gs_services::turns::review::next_review` for an open From earlier question when no
	/// teacher question is pending. Never opens the wide book by itself.
	pub(super) fn refresh_review(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if matches!(&self.waits, Waits::Asking(asking) if !asking.question.is_review()) {
			return;
		}
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"lesson-review-next",
			move || next_review(&app, &id),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if matches!(&page.waits, Waits::Asking(asking) if !asking.question.is_review()) {
					return;
				}
				match result {
					Ok(Ok(ReviewReply::Next(Some(raw)))) => {
						if let Some(question) = review_pending_question(&raw) {
							let already = matches!(&page.waits, Waits::Asking(a) if a.question.tool_call_id == question.tool_call_id);
							if !already {
								let mut asking = Asking::new(question);
								asking.opened = Some(Moment::now(cx));
								page.waits = Waits::Asking(Box::new(asking));
								page.waits_changed = Some(Moment::now(cx));
								page.sync_writing_box(cx);
								cx.notify();
							}
						}
					}
					Ok(Ok(_)) => {}
					Ok(Err(why)) | Err(why) => eprintln!("[lesson] could not load review question for {chat_id}: {why}"),
				}
			},
		);
		task.detach();
	}

	/// Hydrates a settled From earlier card from the persisted `review` marker so server-computed
	/// `kept` sentences and source marks appear as soon as `RecordChanged` reloads the lesson.
	pub(super) fn hydrate_review_marker(&mut self, reviews: &[Json]) {
		let Waits::Asking(asking) = &mut self.waits else { return };
		let Some(of) = asking.question.review_of() else { return };
		let want = (of["chatId"].as_str(), of["toolCallId"].as_str());
		if let Some(found) = reviews.iter().rev().find(|d| (d["of"]["chatId"].as_str(), d["of"]["toolCallId"].as_str()) == want) {
			asking.review_row = Some(Box::new(from_earlier_row(found)));
		}
	}

	/// Saves a From earlier review answer via `gs_services::turns::review::answer_review` without
	/// waking the teacher agent, and displays its `FromEarlierRow` card.
	pub(super) fn send_review_answer(&mut self, of: Json, payload: Json, _verdict: Verdict, review_raw: Option<Json>, cx: &mut Context<Self>) {
		let mut details = review_raw.unwrap_or_else(|| Json::Obj(Default::default()));
		if let Some(obj) = details.as_obj_mut() {
			obj.insert("answer", payload.clone());
		}
		let row = from_earlier_row(&details);
		if let Waits::Asking(asking) = &mut self.waits {
			asking.review_row = Some(Box::new(row));
			asking.judged = Some(Moment::now(cx));
		}
		self.sync_writing_box(cx);
		cx.notify();

		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"lesson-review-answer",
			move || answer_review(&app, &id, &of, &payload),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(Ok(ReviewReply::Done)) => {}
					Ok(Ok(ReviewReply::NotOpen | ReviewReply::UnknownLesson)) => {
						page.waits = Waits::Nothing(None);
						page.waits_changed = Some(Moment::now(cx));
						page.failure = Some(SharedString::from("That question from earlier is no longer open."));
						page.sync_writing_box(cx);
						cx.notify();
					}
					Ok(Ok(ReviewReply::NotAnAnswer)) => {
						if let Waits::Asking(asking) = &mut page.waits {
							asking.sent = None;
							asking.review_row = None;
							asking.judged = None;
						}
						page.failure = Some(SharedString::from("Your review answer wasn't accepted. Try again."));
						page.sync_writing_box(cx);
						cx.notify();
					}
					Ok(Ok(ReviewReply::Next(_))) => {}
					Err(why) | Ok(Err(why)) => {
						eprintln!("[lesson] answer_review failed: {why}");
						page.failure = Some(SharedString::from("Couldn't save your review answer."));
						cx.notify();
					}
				}
			},
		);
		task.detach();
	}

	/// Skips the open From earlier question via `gs_services::turns::review::skip_review`.
	pub(crate) fn skip_review(&mut self, cx: &mut Context<Self>) {
		let of = match &self.waits {
			Waits::Asking(asking) => asking.question.review_of().cloned(),
			Waits::Nothing(_) => None,
		};
		let Some(of) = of else { return };
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.sync_writing_box(cx);
		cx.notify();

		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let id = chat_id.to_string();
		let next_id = chat_id.clone();
		let task = bridge::read(
			cx,
			"lesson-review-skip",
			move || skip_review(&app, &id, &of),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if let Err(why) | Ok(Err(why)) = result {
					eprintln!("[lesson] skip_review failed: {why}");
					return;
				}
				page.refresh_review(next_id, cx);
			},
		);
		task.detach();
	}

	/// Toggles the "Why?" explanation fold on a settled From earlier review card.
	pub(crate) fn toggle_review_why(&mut self, cx: &mut Context<Self>) {
		if let Waits::Asking(asking) = &mut self.waits {
			asking.why_open = !asking.why_open;
			cx.notify();
		}
	}

	/// Toggles visibility of every "Your thinking" row in the lesson via `⌘T`.
	pub(crate) fn toggle_thinking(&mut self, cx: &mut Context<Self>) {
		self.show_thinking = !self.show_thinking;
		self.homework.thinking_all = Some(self.show_thinking);
		self.homework.thinking_rows.clear();
		cx.notify();
	}

	/// Picks or toggles choice `at` on the waiting question and persists the lesson draft.
	pub(crate) fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
		let allow_while_busy = matches!(&self.waits, Waits::Asking(a) if a.question.is_review());
		if self.busy() && !allow_while_busy {
			return;
		}
		let mut changed = false;
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.sent.is_none()
			&& at < asking.question.choices().len()
		{
			if asking.question.is_multi() {
				if let Some(pos) = asking.picked_all.iter().position(|&idx| idx == at) {
					asking.picked_all.remove(pos);
				} else {
					asking.picked_all.push(at);
					asking.picked_all.sort_unstable();
				}
			} else if asking.picked_all.as_slice() == [at] {
				asking.picked_all.clear();
			} else {
				asking.picked_all = vec![at];
			}
			asking.picked = asking.picked_all.first().copied();
			changed = true;
		}
		if changed {
			self.sync_writing_box(cx);
			self.persist_draft(cx);
			cx.notify();
		}
	}

	/// Sets confidence rating 1-5 on the waiting question and persists the lesson draft.
	pub(crate) fn rate(&mut self, level: usize, cx: &mut Context<Self>) {
		let allow_while_busy = matches!(&self.waits, Waits::Asking(a) if a.question.is_review());
		if self.busy() && !allow_while_busy {
			return;
		}
		let mut changed = false;
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.sent.is_none()
		{
			asking.sure = Some(level.clamp(1, 5));
			changed = true;
		}
		if changed {
			self.persist_draft(cx);
			cx.notify();
		}
	}

	/// Handles keyboard choice-list walking (`1`-`9`, Up/Down, Space, Enter, Tab, Left/Right).
	/// The open problem's choices take the same keys when no question waits; Enter sends the picks.
	pub(crate) fn handle_choice_key(&mut self, input: ChoiceKeyInput, in_rows: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
		let problem_choices = self.homework.has_pinned_problem(&self.waits).then(|| self.homework.open_problem.as_ref().and_then(|p| p.choices.as_ref()).map(|c| c.labels.len())).flatten();
		let (count, walked, show_conf, has_pick, sure, can_submit, problem) = match (&self.waits, problem_choices) {
			(Waits::Asking(asking), _) if asking.sent.is_none() && !asking.question.is_code() && asking.review_row.is_none() => {
				let count = asking.question.choices().len();
				let allow_busy = asking.question.is_review();
				let can_submit = !asking.picked_all.is_empty() && (!self.busy() || allow_busy) && !self.sending;
				(count, asking.walked, asking.question.show_confidence(), !asking.picked_all.is_empty(), asking.sure, can_submit, false)
			}
			(Waits::Nothing(_), Some(count)) => {
				let has_pick = !self.homework.problem_picked.is_empty();
				(count, self.homework.problem_walked, false, has_pick, None, has_pick && !self.busy() && !self.sending, true)
			}
			_ => return false,
		};
		if count == 0 {
			return false;
		}
		// Keep sequential Tab traversal untouched until the learner has walked a choice row.
		if matches!(input, ChoiceKeyInput::Tab) && walked.is_none() {
			return false;
		}
		let mut state = ChoiceKeyState { walked };
		let effect = step_choice_keys(&mut state, input, count, in_rows || walked.is_some(), false, false, can_submit, show_conf, has_pick, sure);
		if problem {
			self.homework.problem_walked = state.walked;
		} else if let Waits::Asking(asking) = &mut self.waits {
			asking.walked = state.walked;
		}
		match effect {
			ChoiceKeyEffect::None => false,
			ChoiceKeyEffect::Walk(_) => {
				cx.notify();
				true
			}
			ChoiceKeyEffect::Toggle(idx) if problem => {
				self.pick_problem_choice(idx, cx);
				true
			}
			ChoiceKeyEffect::Toggle(idx) => {
				self.pick(idx, cx);
				true
			}
			ChoiceKeyEffect::Rate(level) => {
				self.rate(level, cx);
				true
			}
			ChoiceKeyEffect::Submit if problem => {
				self.press(BoxAction::Send, cx);
				true
			}
			ChoiceKeyEffect::Submit => {
				self.submit_answer(cx);
				true
			}
			ChoiceKeyEffect::LeaveRows => {
				self.homework.problem_walked = None;
				if let Waits::Asking(asking) = &mut self.waits {
					asking.walked = None;
				}
				self.writing.update(cx, |box_, cx| box_.focus(window, cx));
				cx.notify();
				true
			}
		}
	}

	/// Computes the writing box's placeholder, keys, Enter action, and Attach state for this turn.
	pub(crate) fn box_view(&self, teacher: &str, cx: &App) -> BoxView {
		let turn = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => {
				if asking.question.is_code() {
					BoxTurn::Choice { picked: self.code_editor.read(cx).has_code(cx), own_answer: false, review: false }
				} else if asking.question.is_choice() {
					BoxTurn::Choice { picked: !asking.picked_all.is_empty(), own_answer: asking.question.allow_other(), review: asking.question.is_review() }
				} else {
					BoxTurn::Written { takes_files: asking.question.takes_files() }
				}
			}
			Waits::Asking(_) => BoxTurn::Ask { next: false, problem: false },
			Waits::Nothing(next) => BoxTurn::Ask { next: next.is_some(), problem: self.homework.has_pinned_problem(&self.waits) },
		};
		let writing = self.writing.read(cx);
		let has_problem_picks = self.homework.has_pinned_problem(&self.waits) && !self.homework.problem_picked.is_empty();
		let typed = writing.has_text(cx) || has_problem_picks;
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		lesson_box(teacher, self.busy() || self.sending || loading_files, self.has_approval(), typed, has_files, turn)
	}

	pub(super) fn enter(&mut self, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		if let Some(action) = self.box_view(&teacher, cx).enter {
			self.press(action, cx);
		}
	}

	/// Presses a key of the writing box: Submit sends the waiting question's answer; Send sends
	/// a question, side question, picked homework problem choices, or mid-turn steer; Next moves
	/// the lesson on.
	pub(crate) fn press(&mut self, action: BoxAction, cx: &mut Context<Self>) {
		if self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		match action {
			BoxAction::Submit => self.submit_answer(cx),
			BoxAction::Next => self.press_next(cx),
			BoxAction::Send => {
				let raw = self.writing.read(cx).text(cx);
				let use_picks = self.homework.has_pinned_problem(&self.waits) && !self.homework.problem_picked.is_empty();
				let words: SharedString = if use_picks {
					problem_message(&self.homework.problem_picked, &raw).into()
				} else {
					raw.trim().to_owned().into()
				};
				let has_files = self.writing.read(cx).has_files();
				if words.is_empty() && !has_files {
					return;
				}
				if self.busy() {
					if words.is_empty() || has_files {
						return;
					}
					self.writing.update(cx, |box_, cx| box_.clear(cx));
					if use_picks {
						self.homework.problem_picked.clear();
					}
					self.persist_draft(cx);
					self.send_steer(words, cx);
				} else {
					let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
					self.writing.update(cx, |box_, cx| box_.clear(cx));
					if use_picks {
						self.homework.problem_picked.clear();
					}
					self.persist_draft(cx);
					self.send_learner_message(words, drafts, TurnCause::Message, cx);
				}
			}
		}
	}

	pub(crate) fn dont_know(&mut self, cx: &mut Context<Self>) {
		let allow_while_busy = matches!(&self.waits, Waits::Asking(a) if a.question.is_review());
		if (self.busy() && !allow_while_busy) || self.sending {
			return;
		}
		self.send_dont_know(cx);
	}

	pub(crate) fn say(&mut self, words: SharedString, cx: &mut Context<Self>) {
		if self.busy() || self.sending {
			return;
		}
		let cause = if words.as_ref() == HINT_LINE {
			TurnCause::Hint
		} else if words.as_ref() == SIMPLER_LINE {
			TurnCause::Simpler
		} else {
			TurnCause::Message
		};
		self.send_learner_text(words, cause, cx);
	}

	pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
		if !self.busy() {
			return;
		}
		self.send_stop(cx);
	}

	/// Enter away from a text field: presses the writing row's next key ("Continue", "Done for
	/// today", "Start again") when one shows and no problem is open. False when there was none.
	pub(crate) fn enter_away(&mut self, cx: &mut Context<Self>) -> bool {
		let shown = matches!(self.waits, Waits::Nothing(Some(_))) && self.homework.open_problem.is_none() && !self.busy() && !self.sending;
		if shown {
			self.press_next(cx);
		}
		shown
	}

	pub(crate) fn press_next(&mut self, cx: &mut Context<Self>) {
		if self.busy() || self.sending {
			return;
		}
		let next = match &self.waits {
			Waits::Nothing(Some(next)) => next.clone(),
			_ => return,
		};
		match next {
			NextKey::DoneForToday => {
				if let Some(frame) = self.frame.upgrade() {
					let deadline_id = self.deadline_id.clone();
					cx.defer(move |cx| {
						frame.update(cx, |frame, cx| match deadline_id {
							Some(id) => frame.light_home_deadline(id, cx),
							None => frame.go(Place::Home, cx),
						});
					});
				}
			}
			NextKey::Start => self.start_initial_turn(self.title.to_string(), None, cx),
			NextKey::StartAgain => self.send_retry(cx),
			NextKey::Continue { stop_of, .. } => self.send_continue(stop_of, cx),
		}
	}

	pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
		if self.busy() || self.sending {
			return;
		}
		self.send_retry(cx);
	}

	/// Skips the waiting question without recording a graded miss (`dismissed: true`,
	/// `OpenerAnswer { answer: None }`, or `skip_review`), stopping any in-flight reply first.
	pub(super) fn send_skip_question(&mut self, cx: &mut Context<Self>) {
		if matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none() && asking.question.is_review()) {
			self.skip_review(cx);
			return;
		}
		let input = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => build_skip_input(&asking.question),
			_ => return,
		};
		if self.busy() {
			self.send_stop(cx);
		}
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.dispatch_turn_input(input, Vec::new(), TurnCause::Answer, cx);
	}
}

/// Routes an Ask-teacher message according to what currently waits in Your turn:
/// - open From earlier review -> `ChatInput::Text` with `About::Review { of, picked }`
/// - open next-topic opener -> `ChatInput::Text` with `About::Opener(topic_done_call_id)`
/// - pending teacher question tool call -> `ChatInput::Side`
/// - nothing waiting -> plain `ChatInput::Text` (`about: None`)
pub(super) fn learner_message_input(waits: &Waits, text: String, attachments: Option<Vec<ChatAttachment>>) -> ChatInput {
	if let Waits::Asking(asking) = waits
		&& asking.sent.is_none()
	{
		if let Some(of) = asking.question.review_of() {
			let choices = asking.question.choices();
			let picked = asking.picked_all.iter().filter_map(|&at| choices.get(at).map(|c| c.label.to_string())).collect();
			return ChatInput::Text { text, attachments, about: Some(About::Review { of: of.clone(), picked }) };
		}
		if let Some(opener_id) = &asking.question.opener_call_id {
			return ChatInput::Text { text, attachments, about: Some(About::Opener(opener_id.to_string())) };
		}
		return ChatInput::Side { text, attachments };
	}
	ChatInput::Text { text, attachments, about: None }
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeMap;

	use gs_json::json;

	use super::*;
	use crate::records::lesson_questions::{build_pending_question, review_pending_question};

	#[test]
	fn learner_message_input_routes_opener_review_side_and_plain_text() {
		let quiz_args = json!({
			"question": "What is P(D|+)?",
			"options": [{ "label": "About 9%", "value": "9" }, { "label": "About 50%", "value": "50" }],
			"correctAnswer": "9"
		});
		let opener = build_pending_question("td_1", Some("td_1"), "quiz", &quiz_args);
		let opener_waits = Waits::Asking(Box::new(Asking::new(opener)));
		assert_eq!(
			learner_message_input(&opener_waits, "Explain priors".to_owned(), None),
			ChatInput::Text { text: "Explain priors".to_owned(), attachments: None, about: Some(About::Opener("td_1".to_owned())) }
		);

		let review_raw = json!({
			"of": { "chatId": "c1", "toolCallId": "q1" },
			"topic": "Bayes",
			"quiz": quiz_args
		});
		let mut review_asking = Asking::new(review_pending_question(&review_raw).unwrap());
		review_asking.picked_all = vec![0];
		let first_label = review_asking.question.choices()[0].label.to_string();
		let review_waits = Waits::Asking(Box::new(review_asking));
		assert_eq!(
			learner_message_input(&review_waits, "Why?".to_owned(), None),
			ChatInput::Text {
				text: "Why?".to_owned(),
				attachments: None,
				about: Some(About::Review { of: json!({ "chatId": "c1", "toolCallId": "q1" }), picked: vec![first_label] }),
			}
		);

		let regular = build_pending_question("q2", None, "quiz", &quiz_args);
		let side_waits = Waits::Asking(Box::new(Asking::new(regular)));
		assert_eq!(
			learner_message_input(&side_waits, "Hint?".to_owned(), None),
			ChatInput::Side { text: "Hint?".to_owned(), attachments: None }
		);

		assert_eq!(
			learner_message_input(&Waits::Nothing(None), "Next topic?".to_owned(), None),
			ChatInput::Text { text: "Next topic?".to_owned(), attachments: None, about: None }
		);
	}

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
