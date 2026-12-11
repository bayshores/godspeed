//! Choice picking, confidence rating, keyboard walking, writing-box actions, and message input
//! routing for `LessonPage`.

use std::rc::Rc;

use gpui_kit::{App, Context, SharedString, Window};
use gs_core::messages::attachments::ChatAttachment;
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::turn_cause::{HINT_LINE, SIMPLER_LINE, TurnCause};

use super::Place;
use super::lesson::{Block, LessonPage, Waits};
use super::lesson_next::NextKey;
use crate::derive::lesson_box::{BoxAction, BoxView, lesson_box};
use super::lesson_turns::TurnRollback;
use crate::bridge;
use crate::derive::lesson_layout::problem_message;
use crate::kit::lesson::choices::{ChoiceKeyEffect, ChoiceKeyInput, ChoiceKeyState, step_choice_keys};
use crate::motion::moment::Moment;
use crate::records::lesson_panels::build_skip_input;

impl LessonPage {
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

	/// Computes the foot composer's state and the single `BrightKey` across the chat view.
	pub(crate) fn box_view(&self, cx: &App) -> BoxView {
		let answer_ready = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => {
				if asking.question.is_code() {
					self.code_editor.read(cx).has_code(cx)
				} else if asking.question.is_choice() {
					!asking.picked_all.is_empty() || (asking.question.allow_other() && !self.written_text(cx).trim().is_empty())
				} else {
					!self.written_text(cx).trim().is_empty()
				}
			}
			_ => false,
		};
		let checkpoint_waiting = self.has_checkpoint() || matches!(&self.waits, Waits::Nothing(Some(_)));
		let writing = self.writing.read(cx);
		let has_problem_picks = self.homework.has_pinned_problem(&self.waits) && !self.homework.problem_picked.is_empty();
		let typed = writing.has_text(cx) || has_problem_picks;
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		lesson_box(
			self.busy() || self.sending || loading_files,
			self.has_approval(),
			typed,
			has_files,
			answer_ready,
			checkpoint_waiting,
			self.failure.is_some(),
		)
	}

	pub(super) fn enter(&mut self, cx: &mut Context<Self>) {
		if let Some(action) = self.box_view(cx).enter {
			self.press(action, cx);
		}
	}

	/// Presses a key of the foot writing row: Send always emits `ChatInput::Text` (or mid-turn
	/// steer); Next moves a non-checkpoint lesson on.
	pub(crate) fn press(&mut self, action: BoxAction, cx: &mut Context<Self>) {
		if self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		match action {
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

	/// Skips the active in-stream check directly without recording a graded miss.
	pub(crate) fn skip_question(&mut self, cx: &mut Context<Self>) {
		self.send_skip_question(cx);
	}

	/// Ends the active study plan silently without starting an agent turn.
	pub(crate) fn end_plan(&mut self, cx: &mut Context<Self>) {
		if self.busy() || self.sending || self.ending_plan || !self.plan_running {
			return;
		}
		// Going on drops what failed, and a pick kept for Try again with it, as Keep going does.
		self.failure = None;
		let Some(app) = self.app.clone() else {
			self.plan_running = false;
			self.plan_steps.clear();
			self.plan_jumps.clear();
			self.plan_visited.clear();
			self.plan_links.clear();
			self.done = 0;
			self.current = None;
			Rc::make_mut(&mut self.blocks).retain(|block| !matches!(block, Block::Checkpoint { .. }));
			if matches!(&self.waits, Waits::Asking(_) | Waits::Nothing(Some(NextKey::Continue { .. }))) {
				let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
				if let Waits::Asking(asking) = prev {
					self.push_optimistic_skipped(&asking);
				}
			}
			self.sync_writing_box(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.ending_plan = true;
		let expected = chat_id.clone();
		bridge::read(cx, "end-chat-plan", move || gs_services::turns::chats::end_chat_plan(&app, &chat_id), move |page, result, cx| {
			page.ending_plan = false;
			if page.chat_id.as_ref() != Some(&expected) {
				return;
			}
			match result.and_then(|ended| ended) {
				Ok(()) => page.reload_chat(expected, cx),
				Err(why) => {
					eprintln!("[lesson] couldn't end plan: {why}");
					page.push_notice(why, true, cx);
				}
			}
		})
		.detach();
	}

	/// Skips the waiting question without recording a graded miss (`dismissed: true`,
	/// `OpenerAnswer { answer: None }`, or `skip_review`), stopping any in-flight reply first.
	pub(super) fn send_skip_question(&mut self, cx: &mut Context<Self>) {
		if matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none() && asking.question.is_review()) {
			self.skip_review(cx);
			return;
		}
		let (call_id, input) = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => (asking.question.tool_call_id.clone(), build_skip_input(&asking.question)),
			_ => return,
		};
		if self.busy() {
			self.send_stop(cx);
		}
		self.set_written_text(String::new());
		self.clear_question_draft(&call_id, cx);
		let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
		let pushed_skipped = if let Waits::Asking(asking) = &prev {
			self.push_optimistic_skipped(asking).then(|| call_id.clone())
		} else {
			None
		};
		self.note_released_task(Some(call_id), None, cx);
		self.waits_changed = Some(Moment::now(cx));
		self.rested_at_end.set(false);
		self.dispatch_turn_input(
			input,
			TurnRollback { dismissed_waits: Some(prev), pushed_skipped, ..Default::default() },
			TurnCause::Answer,
			cx,
		);
	}
}

/// Routes a learner message according to what currently waits in Your turn. Always sends
/// `ChatInput::Text`:
/// - open next-topic opener -> `About::Opener(topic_done_call_id)`
/// - open From earlier review while a study plan runs -> `About::Review { of, picked }`
/// - anything else (including an ignorable check, a waiting plan question that the server turns
///   into a side question, or an idle plain-chat review) -> `about: None`
pub(super) fn learner_message_input(waits: &Waits, plan_running: bool, text: String, attachments: Option<Vec<ChatAttachment>>) -> ChatInput {
	if let Waits::Asking(asking) = waits
		&& asking.sent.is_none()
	{
		if let Some(opener_id) = &asking.question.opener_call_id {
			return ChatInput::Text { text, attachments, about: Some(About::Opener(opener_id.to_string())) };
		}
		if plan_running
			&& let Some(of) = asking.question.review_of()
		{
			let choices = asking.question.choices();
			let picked = asking.picked_all.iter().filter_map(|&at| choices.get(at).map(|c| c.label.to_string())).collect();
			return ChatInput::Text { text, attachments, about: Some(About::Review { of: of.clone(), picked }) };
		}
	}
	ChatInput::Text { text, attachments, about: None }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::pages::lesson::Asking;
	use crate::records::lesson_questions::{build_pending_question, review_pending_question};

	#[test]
	fn learner_message_input_always_returns_text_across_every_wait_state() {
		let quiz_args = json!({
			"question": "What is P(D|+)?",
			"options": [{ "label": "About 9%", "value": "9" }, { "label": "About 50%", "value": "50" }],
			"correctAnswer": "9"
		});
		let opener = build_pending_question("td_1", Some("td_1"), "quiz", &quiz_args);
		let opener_waits = Waits::Asking(Box::new(Asking::new(opener)));
		assert_eq!(
			learner_message_input(&opener_waits, true, "Explain priors".to_owned(), None),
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
			learner_message_input(&review_waits, true, "Why?".to_owned(), None),
			ChatInput::Text {
				text: "Why?".to_owned(),
				attachments: None,
				about: Some(About::Review { of: json!({ "chatId": "c1", "toolCallId": "q1" }), picked: vec![first_label] }),
			}
		);
		assert_eq!(
			learner_message_input(&review_waits, false, "Different topic".to_owned(), None),
			ChatInput::Text { text: "Different topic".to_owned(), attachments: None, about: None },
			"plain chat idle review sends plain text so the chat is not hijacked"
		);

		let regular = build_pending_question("q2", None, "quiz", &quiz_args);
		let question_waits = Waits::Asking(Box::new(Asking::new(regular)));
		assert_eq!(
			learner_message_input(&question_waits, true, "Hint?".to_owned(), None),
			ChatInput::Text { text: "Hint?".to_owned(), attachments: None, about: None },
			"server handles side-question routing for plan questions"
		);
		assert_eq!(
			learner_message_input(&question_waits, false, "Actually explain X".to_owned(), None),
			ChatInput::Text { text: "Actually explain X".to_owned(), attachments: None, about: None },
			"ignorable plain-chat checks send plain text"
		);

		assert_eq!(
			learner_message_input(&Waits::Nothing(None), false, "Next topic?".to_owned(), None),
			ChatInput::Text { text: "Next topic?".to_owned(), attachments: None, about: None }
		);
		let continue_waits = Waits::Nothing(Some(NextKey::Continue { stop_of: None, words: "Continue".into(), line: None }));
		assert_eq!(
			learner_message_input(&continue_waits, true, "Wait, clarify that".to_owned(), None),
			ChatInput::Text { text: "Wait, clarify that".to_owned(), attachments: None, about: None }
		);

		let written = build_pending_question("w1", None, "explain", &json!({ "question": "Why does Bayes hold?" }));
		let written_waits = Waits::Asking(Box::new(Asking::new(written)));
		assert_eq!(
			learner_message_input(&written_waits, true, "Give an intuition".to_owned(), None),
			ChatInput::Text { text: "Give an intuition".to_owned(), attachments: None, about: None },
			"written question still sends plain text"
		);
		assert_eq!(
			learner_message_input(&written_waits, false, "Switch topics".to_owned(), None),
			ChatInput::Text { text: "Switch topics".to_owned(), attachments: None, about: None }
		);

		let code = build_pending_question("c1", None, "write_code", &json!({ "question": "Implement fib.", "language": "python" }));
		let code_waits = Waits::Asking(Box::new(Asking::new(code)));
		assert_eq!(
			learner_message_input(&code_waits, true, "Can I use recursion?".to_owned(), None),
			ChatInput::Text { text: "Can I use recursion?".to_owned(), attachments: None, about: None },
			"code question still sends plain text"
		);

		let mut sent_opener = Asking::new(build_pending_question("td_2", Some("td_2"), "quiz", &quiz_args));
		sent_opener.sent = Some((crate::pages::lesson::Answer::Picked(0), crate::derive::lesson::Verdict::Right));
		let sent_waits = Waits::Asking(Box::new(sent_opener));
		assert_eq!(
			learner_message_input(&sent_waits, true, "Follow-up".to_owned(), None),
			ChatInput::Text { text: "Follow-up".to_owned(), attachments: None, about: None },
			"already-sent question drops opener/review routing and sends plain text"
		);

		assert_eq!(
			learner_message_input(&Waits::Nothing(Some(NextKey::StartAgain)), true, "Try another angle".to_owned(), None),
			ChatInput::Text { text: "Try another angle".to_owned(), attachments: None, about: None },
			"stopped/failed state sends plain text"
		);
		assert_eq!(
			learner_message_input(&Waits::Nothing(Some(NextKey::DoneForToday)), true, "One more question".to_owned(), None),
			ChatInput::Text { text: "One more question".to_owned(), attachments: None, about: None },
			"done state sends plain text"
		);

		let file = vec![ChatAttachment { name: "notes.png".to_owned(), mime_type: "image/png".to_owned(), data: "AA==".to_owned() }];
		assert_eq!(
			learner_message_input(&question_waits, false, "Look at this".to_owned(), Some(file.clone())),
			ChatInput::Text { text: "Look at this".to_owned(), attachments: Some(file), about: None },
			"attachments stay on ChatInput::Text"
		);
	}
}
