//! Learner turn dispatch and answer submission for `LessonPage`: submitting answers (choice,
//! code, written, review, "I don't know"), sending learner messages and steers, stopping,
//! continuing, retrying, and macOS headless fixture helpers.

use std::rc::Rc;

use gpui_kit::{Context, SharedString};
use gs_base::tasks;
use gs_base::text::trim_message;
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_core::messages::input_events::{About, ChatInput};
use gs_core::session::question_core::question_answer_input;
use gs_core::session::turn_cause::TurnCause;
use gs_services::turns::chat_handler::REVIEW_NOT_OPEN;
use gs_services::turns::learner_sent::{OnTheirWay, SentFrom};
use gs_services::turns::{TurnStartOutcome, abort_turn, clear_turn_failure};

use super::lesson::{Answer, AnsweredBlock, Asking, Block, LessonPage, Waits};
use super::lesson_input::learner_message_input;
use super::lesson_next::NextKey;
use super::lesson_review::NO_LONGER_OPEN;
use super::lesson_sent::{self, Held, SentPicks};
use super::lesson_state::{Failed, TryAgain};
use crate::derive::lesson_box::BoxAction;
use super::live_stream::attachments_of;
use crate::derive::learner_files::{LearnerFile, draft_files};
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_dont_know_answer, build_written_answer};
use crate::records::lesson_start::FirstLine;
use crate::records::send::{NOT_SENT, NotSent, send_tracked, steer};
use crate::sound::Sound;
use crate::view_state::QuestionDraft;
use crate::writing::TypedMath;
use crate::writing::attachments::DraftAttachment;

/// Local optimistic UI state rolled back if the send fails before write-ahead.
#[derive(Default)]
pub(super) struct TurnRollback {
	pub(super) text: Option<String>,
	pub(super) written_text: Option<String>,
	/// The answer as it stood in the chat's draft, for a refusal that comes after the learner left.
	pub(super) question_draft: Option<(SharedString, QuestionDraft)>,
	pub(super) drafts: Vec<DraftAttachment>,
	pub(super) picks: Option<SentPicks>,
	pub(super) pushed_plate: bool,
	pub(super) dismissed_waits: Option<Waits>,
	pub(super) pushed_skipped: Option<SharedString>,
	/// What Try again does when nothing goes back in the writing box.
	pub(super) again: TryAgain,
	/// True when this dispatch submitted an answer on `self.waits` so rollback clears `sent` and `judged`.
	pub(super) clear_sent: bool,
}

fn verdict_cue(verdict: Verdict) -> Option<Sound> {
	match verdict {
		Verdict::Right => Some(Sound::Right),
		Verdict::Wrong => Some(Sound::Wrong),
		Verdict::Partial | Verdict::DidntKnow | Verdict::Skipped => None,
	}
}

impl LessonPage {
	/// Seeds already-graded answers on first load, and plays Right/Wrong once for any newly graded
	/// answer that arrives on a subsequent reload (such as teacher-graded written or code answers).
	pub(super) fn sync_played_verdicts(&mut self, first_load: bool, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		let graded: Vec<(String, Verdict)> = self
			.blocks
			.iter()
			.filter_map(|block| match block {
				Block::Answered(answered) => answered.verdict.map(|v| (answered.tool_call_id.to_string(), v)),
				_ => None,
			})
			.collect();
		if graded.is_empty() {
			return;
		}
		cx.defer(move |cx| {
			frame.update(cx, |frame, _| {
				for (id, verdict) in graded {
					if first_load {
						frame.mark_verdict_seen(id);
					} else if let Some(cue) = verdict_cue(verdict) {
						frame.play_verdict_once(id, cue);
					}
				}
			});
		});
	}

	/// Plays the Right or Wrong cue once per graded question key so reloads never replay cues.
	pub(super) fn play_verdict_sound(&mut self, key: SharedString, verdict: Verdict, cx: &mut Context<Self>) {
		let Some(cue) = verdict_cue(verdict) else { return };
		if let Some(frame) = self.frame.upgrade() {
			let key = key.to_string();
			cx.defer(move |cx| {
				frame.update(cx, |frame, _| frame.play_verdict_once(key, cue));
			});
		}
	}

	/// Submits the current waiting question's answer (choices, code, review, or card-owned written
	/// text). Never reads from or clears the foot chat composer (`self.writing`).
	pub(crate) fn submit_answer(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &self.waits else { return };
		if asking.sent.is_some() || self.unsorted() {
			return;
		}
		// Cmd+Enter in the card comes here past its locked Answer key. A From earlier question is
		// no part of the teacher's turn, so it may be answered meanwhile.
		if self.sending || (self.busy() && !asking.question.is_review()) {
			return;
		}
		let written_text = trim_message(&self.written_text(cx)).to_owned();
		let call_id = asking.question.tool_call_id.clone();
		let opener_call_id = asking.question.opener_call_id.clone();
		let review_of = asking.question.review_of().cloned();
		let review_raw = asking.question.review_raw().cloned();

		if asking.question.is_code() {
			let code = self.code_editor.read(cx).code(cx);
			if code.trim().is_empty() {
				return;
			}
			let payload = build_code_answer(&asking.question, &code, false, "");
			if let Waits::Asking(asking) = &mut self.waits {
				asking.sent = Some((Answer::Code(SharedString::from(code.trim_end().to_owned())), Verdict::Right));
			}
			let question_draft = self.clear_question_draft(&call_id, cx);
			let input = question_answer_input(&call_id, None, payload);
			let rollback = TurnRollback { question_draft, clear_sent: true, ..Default::default() };
			self.dispatch_turn_input(input, rollback, TurnCause::Answer, cx);
			return;
		}

		if asking.question.is_choice() {
			let picked = asking.picked_all.clone();
			let other = (asking.question.allow_other() && !written_text.is_empty()).then_some(written_text.as_str());
			if picked.is_empty() && other.is_none() {
				return;
			}
			let (payload, maybe_verdict) = build_choice_answer(&asking.question, &picked, false, asking.sure, "", other);
			let verdict = maybe_verdict.unwrap_or(Verdict::Right);
			if other.is_some() {
				self.set_written_text(String::new());
			}
			let answer = match picked.as_slice() {
				[only] => Answer::Picked(*only),
				many if !many.is_empty() => Answer::PickedMany(many.to_vec()),
				_ => Answer::Typed(TypedMath::new(SharedString::from(written_text.clone()))),
			};
			let own_words = other.map(|words| TypedMath::new(SharedString::from(words.to_owned())));
			if let Waits::Asking(asking) = &mut self.waits {
				asking.sent = Some((answer, verdict));
				asking.own_words = own_words;
				if maybe_verdict.is_some() {
					asking.judged = Some(Moment::now(cx));
				}
			}
			let question_draft = self.clear_question_draft(&call_id, cx);
			if let Some(of) = review_of {
				self.send_review_answer(of, payload, verdict, review_raw, cx);
				return;
			}
			if let Some(verdict) = maybe_verdict {
				self.play_verdict_sound(call_id.clone(), verdict, cx);
			}
			let input = question_answer_input(&call_id, opener_call_id.as_deref(), payload);
			let rollback = TurnRollback { written_text: other.map(str::to_owned), question_draft, clear_sent: true, ..Default::default() };
			self.dispatch_turn_input(input, rollback, TurnCause::Answer, cx);
			return;
		}

		if written_text.is_empty() {
			return;
		}
		let payload = build_written_answer(&asking.question, &written_text, false);
		self.set_written_text(String::new());
		let typed = TypedMath::new(SharedString::from(written_text.clone()));
		if let Waits::Asking(asking) = &mut self.waits {
			asking.sent = Some((Answer::Typed(typed), Verdict::Wrong));
		}
		let question_draft = self.clear_question_draft(&call_id, cx);
		let input = question_answer_input(&call_id, None, payload);
		let rollback = TurnRollback { written_text: Some(written_text), question_draft, clear_sent: true, ..Default::default() };
		self.dispatch_turn_input(input, rollback, TurnCause::Answer, cx);
	}

	pub(super) fn send_dont_know(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &self.waits else { return };
		if asking.sent.is_some() {
			return;
		}
		let call_id = asking.question.tool_call_id.clone();
		let opener_call_id = asking.question.opener_call_id.clone();
		let review_of = asking.question.review_of().cloned();
		let review_raw = asking.question.review_raw().cloned();
		let (payload, maybe_verdict) = build_dont_know_answer(&asking.question);
		let written_text = Some(self.written_text(cx));
		self.set_written_text(String::new());
		if let Waits::Asking(asking) = &mut self.waits {
			asking.sent = Some((Answer::DontKnow, Verdict::DidntKnow));
			if maybe_verdict.is_some() {
				asking.judged = Some(Moment::now(cx));
			}
		}
		let question_draft = self.clear_question_draft(&call_id, cx);
		if let Some(of) = review_of {
			self.send_review_answer(of, payload, Verdict::DidntKnow, review_raw, cx);
			return;
		}
		let input = question_answer_input(&call_id, opener_call_id.as_deref(), payload);
		let rollback = TurnRollback { written_text, question_draft, clear_sent: true, ..Default::default() };
		self.dispatch_turn_input(input, rollback, TurnCause::Answer, cx);
	}

	pub(super) fn send_learner_text(&mut self, words: SharedString, cause: TurnCause, cx: &mut Context<Self>) {
		self.send_learner_message(words, Vec::new(), None, cause, cx);
	}

	/// Pushes an optimistic `Block::Answered(Skipped)` when a check is skipped or typed past so
	/// `glide("check:{tool_call_id}")` stays continuously mounted across IPC and folds smoothly.
	pub(super) fn push_optimistic_skipped(&mut self, asking: &Asking, cx: &mut Context<Self>) -> bool {
		let call_id = &asking.question.tool_call_id;
		if self.blocks.iter().any(|b| matches!(b, Block::Answered(done) if &done.tool_call_id == call_id)) {
			return false;
		}
		let options: Vec<SharedString> = asking.question.choices().iter().map(|c| c.label.clone()).collect();
		let skipped = AnsweredBlock {
			tool_call_id: call_id.clone(),
			question: asking.question.question.clone(),
			details: asking.question.details().cloned(),
			options,
			answer_text: None,
			typed_answer: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			typed_right: None,
			thinking: None,
			files: Vec::new(),
			more: None,
		};
		self.push_block(Block::Answered(skipped), cx);
		true
	}

	/// The learner's own words go at the column's end at once, rising in as they press.
	fn push_plate(&mut self, words: SharedString, files: Vec<LearnerFile>, cx: &mut Context<Self>) {
		let at = self.blocks.len();
		self.push_block(Block::Plate(words, files), cx);
		self.moves.arrivals.came(at..at + 1, Moment::now(cx));
	}

	pub(super) fn send_learner_message(&mut self, words: SharedString, drafts: Vec<DraftAttachment>, picks: Option<SentPicks>, cause: TurnCause, cx: &mut Context<Self>) {
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let input = learner_message_input(&self.waits, self.plan_running, words.to_string(), attachments);
		let passed = self.pass_check(&input, cx);
		let pushed_plate = !words.is_empty() || !files.is_empty();
		if pushed_plate {
			self.push_plate(words.clone(), files, cx);
		}
		let rollback = TurnRollback { text: (!words.is_empty()).then(|| words.to_string()), drafts, picks, pushed_plate, ..passed };
		self.dispatch_turn_input(input, rollback, cause, cx);
	}

	/// Sends a pick from Ideas, which the learner's side of the chat never shows. Under a question
	/// the learner must answer first, the server sends it beside that question, as typed words go,
	/// unless the pick asks a question itself: then it skips the waiting one.
	pub(crate) fn send_idea(&mut self, pick: IdeaPick, on: IdeaOn, cx: &mut Context<Self>) {
		// Ideas is inactive while the teacher works, so only a press that raced it lands here.
		if self.busy() || self.sending {
			self.failure = Some(Failed { line: NOT_SENT.into(), again: TryAgain::Pick(pick, on) });
			cx.notify();
			return;
		}
		let input = ChatInput::Idea { pick, on: on.clone() };
		let rollback = TurnRollback { again: TryAgain::Pick(pick, on), ..self.pass_check(&input, cx) };
		self.dispatch_turn_input(input, rollback, TurnCause::Message, cx);
	}

	/// Sets aside a waiting check the learner went past without answering, as the server does when
	/// the learner's `input` arrives; gives back what puts it back if the send fails. Whether the
	/// input may pass the record's question is the record's word (`must_answer_first`) and core's
	/// (`ChatInput::skips_any_question`). An input that asks about the question on screen never does.
	pub(super) fn pass_check(&mut self, input: &ChatInput, cx: &mut Context<Self>) -> TurnRollback {
		if matches!(input, ChatInput::Side { .. } | ChatInput::Text { about: Some(About::Review { .. }), .. }) {
			return TurnRollback::default();
		}
		if !self.plan_running {
			self.dismiss_idle_review(cx);
		}
		let Waits::Asking(asking) = &self.waits else { return TurnRollback::default() };
		// A next-topic opener and a From earlier card are the app's, not the record's question.
		if (self.must_answer_first && !input.skips_any_question()) || asking.sent.is_some() || asking.question.opener_call_id.is_some() || asking.question.is_review() {
			return TurnRollback::default();
		}
		let call_id = asking.question.tool_call_id.clone();
		let written_text = Some(self.written_text(cx));
		self.set_written_text(String::new());
		let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
		let pushed_skipped = matches!(&prev, Waits::Asking(prev_asking) if self.push_optimistic_skipped(prev_asking, cx)).then(|| call_id.clone());
		self.note_released_task(Some(call_id), None, cx);
		self.waits_changed = Some(Moment::now(cx));
		self.let_go_of_view();
		self.sync_writing_box(cx);
		TurnRollback { written_text, dismissed_waits: Some(prev), pushed_skipped, ..TurnRollback::default() }
	}

	pub(super) fn send_steer(&mut self, words: SharedString, picks: Option<SentPicks>, cx: &mut Context<Self>) {
		self.failure = None;
		self.homework.dismiss_notes_on_send();
		let Some(app) = self.app.clone() else {
			// Fixed-snapshot test mode: record steer step locally.
			self.steps.push(SharedString::from("Read your note"));
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		let held = Held { words: Some(words.to_string()), picks, ..Held::default() };
		let (chat, way) = (chat_id.clone(), OnTheirWay::default());
		let steered = way.clone();
		let answer = tasks::spawn_blocking("lesson-steer", move || {
			let taken = steered.save(|| if steer(&app, &chat, &words, SentFrom::Window) { Ok(()) } else { Err("no reply runs to take the words".to_owned()) });
			taken.map_err(|why| NotSent { sentence: NOT_SENT.to_owned(), outcome: TurnStartOutcome::Refused(why) })
		});
		lesson_sent::track(
			(chat_id.clone(), held, way),
			answer,
			move |page, result, held, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					// The learner has left the chat, so its words wait there for them.
					if let Err(why) = &result {
						eprintln!("[lesson] steer failed: {why}");
					}
					if !matches!(result, Ok(Ok(()))) {
						page.keep_unsent(&chat_id, held, NOT_SENT.to_owned(), cx);
					}
					return;
				}
				let words = held.words.unwrap_or_default();
				match result {
					Ok(Ok(())) => {
						page.steps.push(SharedString::from("Read your note"));
						page.tell_frame_work(cx);
						cx.notify();
					}
					Ok(Err(_)) => {
						// The live turn settled before the steer landed: send as a normal message.
						page.send_learner_message(words.into(), Vec::new(), held.picks, TurnCause::Message, cx);
					}
					Err(why) => {
						eprintln!("[lesson] steer failed: {why}");
						page.put_send_back(words, held.picks, cx);
						page.persist_draft(cx);
						page.failure = Some(Failed { line: NOT_SENT.into(), again: TryAgain::SendBox });
						page.sync_writing_box(cx);
						cx.notify();
					}
				}
			},
			cx,
		);
	}

	pub(super) fn send_stop(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.stop_local(cx);
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.clear_turn_work();
		self.sending = false;
		self.tell_frame_work(cx);
		cx.notify();
		// Told at once, so what is sent next comes after the stop.
		abort_turn(&app, &chat_id);
	}

	fn stop_local(&mut self, cx: &mut Context<Self>) {
		self.clear_turn_work();
		self.sending = false;
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.review_row.is_none()
		{
			asking.sent = None;
			asking.judged = None;
		}
		if !self.blocks.iter().any(Block::shows) && matches!(self.waits, Waits::Nothing(None)) {
			self.waits = Waits::Nothing(Some(NextKey::StartAgain));
			self.waits_changed = Some(Moment::now(cx));
		}
		self.tell_frame_work(cx);
		cx.notify();
	}

	/// The go-ahead after a problem given up asks for the next step.
	pub(crate) fn send_go_ahead(&mut self, cx: &mut Context<Self>) {
		// Going on drops what failed, and a pick kept for Try again with it.
		self.failure = None;
		self.homework.dismiss_notes_on_send();
		if self.app.is_none() {
			self.begin_local_work(TurnCause::Next, cx);
			return;
		}
		self.dispatch_turn_input(ChatInput::Next, TurnRollback::default(), TurnCause::Next, cx);
	}

	/// Sends the opening prompt (and any draft attachments added on a space page) owed by a newly
	/// created session so Turn 1 starts immediately, showing the learner's opening plate at once.
	pub(super) fn start_initial_turn(&mut self, first: FirstLine, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		let prompt = match first {
			FirstLine::Typed(prompt) => prompt,
			FirstLine::Idea(pick, on) => {
				let rollback = TurnRollback { again: TryAgain::Pick(pick, on.clone()), ..TurnRollback::default() };
				return self.dispatch_turn_input(ChatInput::Idea { pick, on }, rollback, TurnCause::First, cx);
			}
		};
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let trimmed = trim_message(&prompt);
		let pushed_plate = !trimmed.is_empty() || !files.is_empty();
		if pushed_plate {
			self.push_plate(SharedString::from(trimmed.to_owned()), files, cx);
		}
		let rollback = TurnRollback { text: (!trimmed.is_empty()).then(|| trimmed.to_owned()), drafts, pushed_plate, ..TurnRollback::default() };
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments, about: None }, rollback, TurnCause::First, cx);
	}

	pub(super) fn send_retry(&mut self, cx: &mut Context<Self>) {
		match self.failure.take().map(|failed| failed.again) {
			Some(TryAgain::Reply) => self.ask_again(cx),
			// The box as it now stands: emptied since, it sends nothing and only the line goes.
			Some(TryAgain::SendBox) => self.press(BoxAction::Send, cx),
			Some(TryAgain::Pick(pick, on)) => self.send_idea(pick, on, cx),
			Some(TryAgain::Nothing) | None => {}
		}
		cx.notify();
	}

	/// Asks for the reply to what the record holds, never sending anything again.
	pub(super) fn ask_again(&mut self, cx: &mut Context<Self>) {
		if let Some(app) = self.app.clone()
			&& let Some(chat_id) = self.chat_id.clone()
		{
			clear_turn_failure(&app, &chat_id);
		}
		let rollback = TurnRollback { again: TryAgain::Reply, ..TurnRollback::default() };
		self.dispatch_turn_input(ChatInput::Continue, rollback, TurnCause::Retry, cx);
	}

	pub(super) fn dispatch_turn_input(&mut self, input: ChatInput, mut rollback: TurnRollback, cause: TurnCause, cx: &mut Context<Self>) {
		self.homework.dismiss_notes_on_send();
		// What was sent goes below every passage.
		self.hurry_covered_passages(true, cx);
		let Some(app) = self.app.clone() else {
			self.begin_local_work(cause, cx);
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.sending = true;
		self.failure = None;
		self.begin_local_work(cause, cx);
		let id = chat_id.to_string();
		self.sends = self.sends.wrapping_add(1);
		let send = self.sends;
		let held = Held { words: rollback.text.take(), answer: rollback.question_draft.take(), picks: rollback.picks.take(), files: std::mem::take(&mut rollback.drafts) };
		let review = match &input {
			ChatInput::Text { about: Some(About::Review { of, .. }), .. } => Some(of.clone()),
			_ => None,
		};
		let way = OnTheirWay::default();
		let sent = way.clone();
		let answer = tasks::spawn("lesson-send", async move { send_tracked(&app, &id, input, SentFrom::Window, sent).await });
		lesson_sent::track(
			(chat_id.clone(), held, way),
			answer,
			move |page, result, held, cx| {
				let moved_on = page.sends != send;
				let result = match result {
					// The chat holds what was sent, so nothing goes back in the box: its failure line
					// asks for the reply again.
					Ok(Err(not_sent)) if not_sent.saved() => {
						if !moved_on {
							page.sending = false;
							page.clear_turn_work();
							page.reload_chat(chat_id, cx);
						}
						return;
					}
					// The card left open is of a question done meanwhile, so every send beside it would be refused.
					Ok(Err(not_sent)) if !moved_on && not_sent.outcome == TurnStartOutcome::Refused(REVIEW_NOT_OPEN.to_owned()) => {
						Err(review.map_or(not_sent.sentence, |of| {
							page.close_review(&of, cx);
							NO_LONGER_OPEN.to_owned()
						}))
					}
					Ok(sent) => sent.map_err(|not_sent| not_sent.sentence),
					Err(why) => Err(why),
				};
				if moved_on {
					if let Err(why) = result {
						page.keep_unsent(&chat_id, held, why, cx);
					}
					return;
				}
				page.sending = false;
				match result {
					Ok(()) => page.attach_live_stream(chat_id, cx),
					Err(why) => page.undo_send(rollback, held, why, cx),
				}
			},
			cx,
		);
	}

	/// Takes a refused send off the page and puts what it `held` back where the learner had it, with
	/// the line `why` over the box.
	fn undo_send(&mut self, rollback: TurnRollback, held: Held, why: String, cx: &mut Context<Self>) {
		self.clear_turn_work();
		// A read of the record meanwhile may have dropped the plate, and an older one stays.
		let words = held.words.as_deref().unwrap_or_default();
		if rollback.pushed_plate && matches!(self.blocks.last(), Some(Block::Plate(shown, _)) if shown.as_ref() == words) {
			Rc::make_mut(&mut self.blocks).pop();
		}
		if let Some(call_id) = rollback.pushed_skipped {
			Rc::make_mut(&mut self.blocks).retain(|b| !matches!(b, Block::Answered(a) if a.tool_call_id == call_id));
		}
		self.moves.arrivals.trim(self.blocks.len());
		self.refresh_find(cx);
		if let Some(waits) = rollback.dismissed_waits {
			self.waits = waits;
			self.waits_changed = Some(Moment::now(cx));
		}
		let mut again = rollback.again;
		if let Some(words) = held.words {
			self.put_send_back(words, held.picks, cx);
			again = TryAgain::SendBox;
		}
		if let Some(written) = rollback.written_text
			&& self.written_text(cx).trim().is_empty()
		{
			self.set_written_text(written);
		}
		if !held.files.is_empty() {
			self.writing.update(cx, |box_, cx| box_.restore_drafts(held.files, cx));
			again = TryAgain::SendBox;
		}
		if rollback.clear_sent
			&& let Waits::Asking(asking) = &mut self.waits
			&& asking.review_row.is_none()
		{
			asking.sent = None;
			asking.judged = None;
		}
		self.failure = Some(Failed { line: why.into(), again });
		self.sync_writing_box(cx);
		// Words put back by the app tell of no change, and the saved draft was emptied.
		self.persist_draft(cx);
		self.tell_frame_work(cx);
		cx.notify();
	}
}

#[cfg(all(test, target_os = "macos"))]
mod mac_fixtures {
	use super::*;
	use crate::pages::lesson::Work;
	use crate::records::lesson_questions::right_answer_text;

	impl LessonPage {
		/// Test-only helper for fixed-snapshot layout checks: records a verdict on the waiting
		/// question, moves it to the reading column, and optionally lights a completed plan step.
		pub(crate) fn apply_fixture_verdict(&mut self, verdict: Verdict, light_step: Option<usize>, cx: &mut Context<Self>) {
			self.work = None;
			if let Waits::Asking(asking) = &mut self.waits {
				if let Some((answer, saved)) = &mut asking.sent {
					*saved = verdict;
					let (answer_text, typed_answer, dont_know) = match answer {
						Answer::Picked(at) => (asking.question.choices().get(*at).map(|c| c.label.clone()), None, false),
						Answer::PickedMany(many) => {
							let labels: Vec<&str> = many.iter().filter_map(|at| asking.question.choices().get(*at).map(|c| c.label.as_ref())).collect();
							((!labels.is_empty()).then(|| SharedString::from(labels.join(", "))), None, false)
						}
						Answer::Typed(typed) => (None, Some(typed.clone()), false),
						Answer::Code(code) => (Some(code.clone()), None, false),
						Answer::DontKnow => (None, None, true),
					};
					let right_text = right_answer_text(asking.question.choices(), asking.question.right_indices());
					let options: Vec<SharedString> = asking.question.choices().iter().map(|c| c.label.clone()).collect();
					Rc::make_mut(&mut self.blocks).push(Block::Answered(AnsweredBlock {
						tool_call_id: asking.question.tool_call_id.clone(),
						question: asking.question.question.clone(),
						details: asking.question.details().cloned(),
						options,
						answer_text,
						typed_answer,
						dont_know,
						verdict: Some(verdict),
						right_text,
						typed_right: asking.typed_right.clone().map(Box::new),
						thinking: None,
						files: Vec::new(),
						more: None,
					}));
				}
				asking.judged = Some(Moment::now(cx));
			}
			if let Some(step) = light_step {
				self.done = (step + 1).max(self.done);
				// Marked done at once, as the next read of the record will have it.
				if let Some(visited) = self.plan_visited.get_mut(step) {
					*visited = true;
				}
				self.current = self.current.filter(|at| *at != step);
				self.lit = Some((step, Moment::now(cx)));
			}
			self.tell_frame_work(cx);
			cx.notify();
		}

		/// Test-only helper for fixed-snapshot layout checks: sets the lesson's work state directly.
		pub(crate) fn set_fixture_work(&mut self, work: Option<Work>, steps: Vec<SharedString>, cx: &mut Context<Self>) {
			self.following = work.is_some();
			self.work = work;
			self.steps = steps;
			self.tell_frame_work(cx);
			cx.notify();
		}

		/// Test-only helper: makes the lesson a homework lesson with `problems` and nothing waiting.
		pub(crate) fn set_fixture_problems(&mut self, problems: Vec<crate::records::lesson_sheets::ProblemListItem>, cx: &mut Context<Self>) {
			self.kind = gs_core::contracts::chat::ChatKind::Homework;
			self.homework.problem_list = problems;
			self.waits = Waits::Nothing(None);
			self.refresh_go();
			cx.notify();
		}

		/// Test-only helper for fixed-snapshot layout checks: replaces `waits` directly.
		pub(crate) fn set_fixture_waits(&mut self, waits: Waits, cx: &mut Context<Self>) {
			let asking_arrived = matches!(&waits, Waits::Asking(_));
			self.waits = waits;
			self.waits_changed = Some(Moment::now(cx));
			if asking_arrived {
				self.pending_check_scroll.set(true);
				self.let_go_of_view();
			}
			self.sync_writing_box(cx);
			cx.notify();
		}

		/// Test-only helper for fixed-snapshot layout checks: pushes a streamed chunk into the reading column.
		pub(crate) fn push_fixture_text(&mut self, text: &str, cx: &mut Context<Self>) {
			self.push_stream_text(text, cx);
		}

		/// Test-only helper for fixed-snapshot layout checks: ends the streamed passage, as a turn's end does.
		pub(crate) fn finish_fixture_text(&mut self, cx: &mut Context<Self>) {
			self.finish_stream_passage(cx);
		}

		/// Test-only helper for fixed-snapshot layout checks: sets an error banner.
		pub(crate) fn set_fixture_failure(&mut self, failed: Option<Failed>, cx: &mut Context<Self>) {
			self.failure = failed;
			cx.notify();
		}
	}
}
