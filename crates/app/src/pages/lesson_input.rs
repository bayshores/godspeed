//! Choice picking, confidence rating, keyboard walking, writing-box actions, and message input
//! routing for `LessonPage`.


use gpui_kit::{App, Context, SharedString};
use gs_base::text::trim_message;
use gs_core::messages::attachments::ChatAttachment;
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::turn_cause::{TurnCause, help_or_message};

use super::lesson::{LessonPage, Waits};
use super::lesson_next::NextKey;
use super::lesson_state::{Failed, TryAgain};
use super::lesson_turns::TurnRollback;
use crate::derive::lesson_box::{BoxAction, BoxView, Held, lesson_box};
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

	/// The choice row the keys walked to, of the waiting question or else of the open problem.
	pub(crate) fn walked_choice(&self) -> Option<usize> {
		match &self.waits {
			Waits::Asking(asking) => asking.walked,
			Waits::Nothing(_) => self.homework.problem_walked,
		}
	}

	/// Handles keyboard choice-list walking (`1`-`9`, Up/Down, Space, Enter, Left/Right), starting
	/// from `focused_row`, the row that has the keys, or else from the row walked to.
	/// The open problem's choices take the same keys when no question waits; Enter sends the picks.
	pub(crate) fn handle_choice_key(&mut self, input: ChoiceKeyInput, focused_row: Option<usize>, cx: &mut Context<Self>) -> bool {
		if self.unsorted() {
			return false;
		}
		let problem_choices = self.homework.problem_takes_picks(&self.waits).then(|| self.homework.open_problem.as_ref().and_then(|p| p.choices.as_ref()).map(|c| c.labels.len())).flatten();
		let (count, show_conf, has_pick, sure, can_submit, problem) = match (&self.waits, problem_choices) {
			(Waits::Asking(asking), _) if asking.sent.is_none() && !asking.question.is_code() && asking.review_row.is_none() => {
				let count = asking.question.choices().len();
				let allow_busy = asking.question.is_review();
				let can_submit = !asking.picked_all.is_empty() && (!self.busy() || allow_busy) && !self.sending;
				(count, asking.question.show_confidence(), !asking.picked_all.is_empty(), asking.sure, can_submit, false)
			}
			(Waits::Nothing(_), Some(count)) => {
				let has_pick = !self.homework.problem_picked.is_empty();
				(count, false, has_pick, None, has_pick && !self.busy() && !self.sending, true)
			}
			_ => return false,
		};
		if count == 0 {
			return false;
		}
		let mut state = ChoiceKeyState { walked: focused_row.or_else(|| self.walked_choice()) };
		let effect = step_choice_keys(&mut state, input, count, can_submit, show_conf, has_pick, sure);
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
		let next_waiting = matches!(&self.waits, Waits::Nothing(Some(_)));
		let writing = self.writing.read(cx);
		let has_problem_picks = self.homework.problem_takes_picks(&self.waits) && !self.homework.problem_picked.is_empty();
		let typed = writing.has_text(cx) || has_problem_picks;
		lesson_box(
			self.busy() || self.sending,
			self.has_approval(),
			Held { typed, files: writing.has_files(), loading: writing.is_loading_files() },
			answer_ready,
			next_waiting,
			self.failure.as_ref().is_some_and(Failed::has_key),
		)
	}

	pub(super) fn enter(&mut self, cx: &mut Context<Self>) {
		if let Some(action) = self.box_view(cx).enter {
			self.press(action, cx);
		}
	}

	/// Presses a key of the foot writing row: Send always emits `ChatInput::Text` (or mid-turn
	/// steer); Next moves the lesson on.
	pub(crate) fn press(&mut self, action: BoxAction, cx: &mut Context<Self>) {
		if self.sending {
			return;
		}
		match action {
			BoxAction::Next => self.press_next(cx),
			// Nothing goes before the file being read is in the box.
			BoxAction::Send if self.writing.read(cx).is_loading_files() => {}
			BoxAction::Send => {
				let raw = self.writing.read(cx).text(cx);
				let use_picks = self.homework.problem_takes_picks(&self.waits) && !self.homework.problem_picked.is_empty();
				let words: SharedString = if use_picks {
					problem_message(&self.homework.problem_picked, &raw).into()
				} else {
					trim_message(&raw).to_owned().into()
				};
				let (steers, has_files) = (self.busy(), self.writing.read(cx).has_files());
				if (words.is_empty() && !has_files) || (steers && has_files) {
					return;
				}
				let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
				self.writing.update(cx, |box_, cx| box_.clear(cx));
				let picks = if use_picks { self.homework.take_picks(trim_message(&raw)) } else { None };
				self.persist_draft(cx);
				if steers {
					self.send_steer(words, picks, cx);
				} else {
					self.send_learner_message(words, drafts, picks, TurnCause::Message, cx);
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
		let cause = help_or_message(&words);
		self.send_learner_text(words, cause, cx);
	}

	pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
		if !self.busy() {
			return;
		}
		self.send_stop(cx);
	}

	/// Enter away from a text field: presses the writing row's next key ("Continue", "Next
	/// problem", "Start again") when one shows and no problem is open. False when there was none.
	pub(crate) fn enter_away(&mut self, cx: &mut Context<Self>) -> bool {
		let shown = matches!(self.waits, Waits::Nothing(Some(_))) && self.homework.open_problem.is_none() && !self.busy() && !self.sending;
		if shown {
			self.press_next(cx);
		}
		shown
	}

	pub(crate) fn press_next(&mut self, cx: &mut Context<Self>) {
		if self.busy() || self.sending || self.unsorted() {
			return;
		}
		let next = match &self.waits {
			Waits::Nothing(Some(next)) => next.clone(),
			_ => return,
		};
		match next {
			NextKey::StartAgain => self.ask_again(cx),
			NextKey::Go(_) => self.send_go_ahead(cx),
		}
	}

	pub(crate) fn retry(&mut self, cx: &mut Context<Self>) {
		if self.busy() || self.sending || self.retry_waits(cx) {
			return;
		}
		self.send_retry(cx);
	}

	/// True while Try again would send the box and a file is still being read into it, as Send waits.
	pub(crate) fn retry_waits(&self, cx: &App) -> bool {
		self.failure.as_ref().is_some_and(|failed| failed.again == TryAgain::SendBox) && self.writing.read(cx).is_loading_files()
	}

	/// Skips the active in-stream check directly without recording a graded miss.
	pub(crate) fn skip_question(&mut self, cx: &mut Context<Self>) {
		self.send_skip_question(cx);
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
		let written_text = Some(self.written_text(cx));
		self.set_written_text(String::new());
		let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
		let question_draft = self.clear_question_draft(&call_id, cx);
		let pushed_skipped = if let Waits::Asking(asking) = &prev {
			self.push_optimistic_skipped(asking, cx).then(|| call_id.clone())
		} else {
			None
		};
		self.note_released_task(Some(call_id), None, cx);
		self.waits_changed = Some(Moment::now(cx));
		self.let_go_of_view();
		self.dispatch_turn_input(
			input,
			TurnRollback { written_text, question_draft, dismissed_waits: Some(prev), pushed_skipped, ..Default::default() },
			TurnCause::Answer,
			cx,
		);
	}
}

/// Routes a learner message according to what currently waits in Your turn. A help line ("Give me a
/// hint", "Explain it simpler") asks about the question on screen, so it never passes that question.
/// - open next-topic opener -> `About::Opener(topic_done_call_id)`
/// - open From earlier review while a study plan runs, or under a help line -> `About::Review { of, picked }`
/// - a help line under any other open question -> `ChatInput::Side`
/// - anything else (including an ignorable check, a waiting plan question that the server turns
///   into a side question, or an idle plain-chat review) -> `ChatInput::Text` with `about: None`
pub(super) fn learner_message_input(waits: &Waits, plan_running: bool, text: String, attachments: Option<Vec<ChatAttachment>>) -> ChatInput {
	if let Waits::Asking(asking) = waits
		&& asking.sent.is_none()
	{
		if let Some(opener_id) = &asking.question.opener_call_id {
			return ChatInput::Text { text, attachments, about: Some(About::Opener(opener_id.to_string())) };
		}
		let help = help_or_message(&text) != TurnCause::Message;
		if (plan_running || help)
			&& let Some(of) = asking.question.review_of()
		{
			let choices = asking.question.choices();
			let picked = asking.picked_all.iter().filter_map(|&at| choices.get(at).map(|c| c.label.to_string())).collect();
			return ChatInput::Text { text, attachments, about: Some(About::Review { of: of.clone(), picked }) };
		}
		if help {
			return ChatInput::Side { text, attachments };
		}
	}
	ChatInput::Text { text, attachments, about: None }
}

#[cfg(test)]
mod tests {
	use gs_core::session::turn_cause::{HINT_LINE, SIMPLER_LINE};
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
		let continue_waits = Waits::Nothing(Some(NextKey::Go("Continue".into())));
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

		let file = vec![ChatAttachment { name: "notes.png".to_owned(), mime_type: "image/png".to_owned(), data: "AA==".to_owned() }];
		assert_eq!(
			learner_message_input(&question_waits, false, "Look at this".to_owned(), Some(file.clone())),
			ChatInput::Text { text: "Look at this".to_owned(), attachments: Some(file), about: None },
			"attachments stay on ChatInput::Text"
		);
	}

	#[test]
	fn a_help_line_asks_about_the_question_on_screen_and_never_passes_it() {
		let quiz_args = json!({
			"question": "What is P(D|+)?",
			"options": [{ "label": "About 9%", "value": "9" }, { "label": "About 50%", "value": "50" }],
			"correctAnswer": "9"
		});
		let waits = |question| Waits::Asking(Box::new(Asking::new(question)));
		let quiz = waits(build_pending_question("q1", None, "quiz", &quiz_args));
		let opener = waits(build_pending_question("td_1", Some("td_1"), "quiz", &quiz_args));
		let of = json!({ "chatId": "c1", "toolCallId": "q1" });
		let review = waits(review_pending_question(&json!({ "of": of.clone(), "topic": "Bayes", "quiz": quiz_args })).unwrap());
		for line in [HINT_LINE, SIMPLER_LINE] {
			for plan_running in [false, true] {
				let sent = |waits: &Waits| learner_message_input(waits, plan_running, line.to_owned(), None);
				let about = |about| ChatInput::Text { text: line.to_owned(), attachments: None, about };
				assert_eq!(sent(&quiz), ChatInput::Side { text: line.to_owned(), attachments: None });
				assert_eq!(sent(&opener), about(Some(About::Opener("td_1".to_owned()))));
				assert_eq!(sent(&review), about(Some(About::Review { of: of.clone(), picked: Vec::new() })));
				assert_eq!(sent(&Waits::Nothing(None)), about(None), "no question waits, as under an open problem");
			}
		}
	}
}
