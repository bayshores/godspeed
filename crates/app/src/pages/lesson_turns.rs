//! Learner turn dispatch and answer submission for `LessonPage`: submitting answers (choice,
//! code, written, review, "I don't know"), sending learner messages and steers, stopping,
//! continuing, retrying, and macOS headless fixture helpers.

use std::rc::Rc;

use gpui_kit::{Context, SharedString};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_core::messages::input_events::ChatInput;
use gs_core::session::question_core::question_answer_input;
use gs_core::session::turn_cause::TurnCause;
use gs_services::turns::lesson_events::{KeepGoing, keep_going};
use gs_services::turns::clear_turn_failure;
use gs_services::turns::learner_sent::SentFrom;

use super::lesson::{Answer, AnsweredBlock, Asking, Block, LessonPage, Waits};
use super::lesson_input::learner_message_input;
use super::lesson_next::NextKey;
use crate::derive::lesson_box::BoxAction;
use super::live_stream::{abort_chat_turn, attachments_of};
use crate::bridge;
use crate::derive::learner_files::draft_files;
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_dont_know_answer, build_written_answer};
use crate::records::lesson_sheets::next_problem;
use crate::records::lesson_start::FirstLine;
use crate::records::send::{NOT_SENT, send_input, steer};
use crate::sound::Sound;
use crate::writing::TypedMath;
use crate::writing::attachments::DraftAttachment;

/// The page's error line, with the pick from Ideas whose send failed before the record kept it,
/// which Try again sends. The pick lives inside its line, so whatever clears the line clears it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
	pub(crate) line: SharedString,
	pub(crate) pick: Option<(IdeaPick, IdeaOn)>,
}

impl Failed {
	pub(crate) fn line(line: impl Into<SharedString>) -> Failed {
		Failed { line: line.into(), pick: None }
	}
}

/// Local optimistic UI state rolled back if `send_input` fails before write-ahead.
#[derive(Default)]
pub(super) struct TurnRollback {
	pub(super) text: Option<String>,
	pub(super) written_text: Option<String>,
	pub(super) drafts: Vec<DraftAttachment>,
	pub(super) pushed_plate: bool,
	pub(super) dismissed_waits: Option<Waits>,
	pub(super) pushed_skipped: Option<SharedString>,
	/// A pick from Ideas, kept for Try again.
	pub(super) pick: Option<(IdeaPick, IdeaOn)>,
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
		let written_text = self.written_text(cx).trim().to_owned();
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
			self.clear_question_draft(&call_id, cx);
			let input = question_answer_input(&call_id, None, payload);
			self.dispatch_turn_input(input, TurnRollback::default(), TurnCause::Answer, cx);
			return;
		}

		if asking.question.is_choice() {
			let picked = asking.picked_all.clone();
			let allow_other = asking.question.allow_other();
			if picked.is_empty() && !(allow_other && !written_text.is_empty()) {
				return;
			}
			let other = (picked.is_empty() && allow_other).then_some(written_text.as_str());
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
			if let Waits::Asking(asking) = &mut self.waits {
				asking.sent = Some((answer, verdict));
			}
			self.clear_question_draft(&call_id, cx);
			if let Some(of) = review_of {
				self.send_review_answer(of, payload, verdict, review_raw, cx);
				return;
			}
			if let Some(verdict) = maybe_verdict {
				self.play_verdict_sound(call_id.clone(), verdict, cx);
			}
			let input = question_answer_input(&call_id, opener_call_id.as_deref(), payload);
			let rollback = TurnRollback { written_text: other.map(str::to_owned), ..Default::default() };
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
		self.clear_question_draft(&call_id, cx);
		let input = question_answer_input(&call_id, None, payload);
		let rollback = TurnRollback { written_text: Some(written_text), ..Default::default() };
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
		let payload = build_dont_know_answer(&asking.question).0;
		self.set_written_text(String::new());
		if let Waits::Asking(asking) = &mut self.waits {
			asking.sent = Some((Answer::DontKnow, Verdict::DidntKnow));
		}
		self.clear_question_draft(&call_id, cx);
		if let Some(of) = review_of {
			self.send_review_answer(of, payload, Verdict::DidntKnow, review_raw, cx);
			return;
		}
		let input = question_answer_input(&call_id, opener_call_id.as_deref(), payload);
		self.dispatch_turn_input(input, TurnRollback::default(), TurnCause::Answer, cx);
	}

	pub(super) fn send_learner_text(&mut self, words: SharedString, cause: TurnCause, cx: &mut Context<Self>) {
		self.send_learner_message(words, Vec::new(), cause, cx);
	}

	/// Pushes an optimistic `Block::Answered(Skipped)` when a check is skipped or typed past so
	/// `glide("check:{tool_call_id}")` stays continuously mounted across IPC and folds smoothly.
	pub(super) fn push_optimistic_skipped(&mut self, asking: &Asking) -> bool {
		let call_id = &asking.question.tool_call_id;
		if self.blocks.iter().any(|b| matches!(b, Block::Answered(done) if &done.tool_call_id == call_id)) {
			return false;
		}
		let options: Vec<SharedString> = asking.question.choices().iter().map(|c| c.label.clone()).collect();
		Rc::make_mut(&mut self.blocks).push(Block::Answered(AnsweredBlock {
			tool_call_id: call_id.clone(),
			question: asking.question.question.clone(),
			options,
			answer_text: None,
			typed_answer: None,
			dont_know: false,
			verdict: Some(Verdict::Skipped),
			right_text: None,
			typed_right: None,
			thinking: None,
		}));
		true
	}

	pub(super) fn send_learner_message(&mut self, words: SharedString, drafts: Vec<DraftAttachment>, cause: TurnCause, cx: &mut Context<Self>) {
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let input = learner_message_input(&self.waits, self.plan_running, words.to_string(), attachments);
		let (dismissed_waits, pushed_skipped) = self.pass_check(false, cx);
		let pushed_plate = !words.is_empty() || !files.is_empty();
		if pushed_plate {
			Rc::make_mut(&mut self.blocks).push(Block::Plate(words.clone(), files));
		}
		let rollback = TurnRollback { text: (!words.is_empty()).then(|| words.to_string()), drafts, pushed_plate, dismissed_waits, pushed_skipped, ..TurnRollback::default() };
		self.dispatch_turn_input(input, rollback, cause, cx);
	}

	/// Sends a pick from Ideas, which the learner's side of the chat never shows. Under a question
	/// the learner must answer first, the server sends it beside that question, as typed words go,
	/// unless the pick asks a question itself: then it skips the waiting one.
	pub(crate) fn send_idea(&mut self, pick: IdeaPick, on: IdeaOn, cx: &mut Context<Self>) {
		// Ideas is inactive while the teacher works, so only a press that raced it lands here.
		if self.busy() || self.sending {
			self.failure = Some(Failed::line(NOT_SENT));
			cx.notify();
			return;
		}
		let (dismissed_waits, pushed_skipped) = self.pass_check(pick.asks_question(), cx);
		let rollback = TurnRollback { dismissed_waits, pushed_skipped, pick: Some((pick, on.clone())), ..TurnRollback::default() };
		self.dispatch_turn_input(ChatInput::Idea { pick, on }, rollback, TurnCause::Message, cx);
	}

	/// Sets aside a waiting check the learner went past without answering, as the server does when
	/// the learner's line arrives; gives back what puts it back if the send fails. Whether a line
	/// may pass the record's question is the record's word (`must_answer_first`); `skips_any` is
	/// for an input that skips even that one (a problem opened, a pick that asks).
	pub(super) fn pass_check(&mut self, skips_any: bool, cx: &mut Context<Self>) -> (Option<Waits>, Option<SharedString>) {
		if !self.plan_running {
			self.dismiss_idle_review(cx);
		}
		let Waits::Asking(asking) = &self.waits else { return (None, None) };
		// A next-topic opener and a From earlier card are the app's, not the record's question.
		if (self.must_answer_first && !skips_any) || asking.sent.is_some() || asking.question.opener_call_id.is_some() || asking.question.is_review() {
			return (None, None);
		}
		let call_id = asking.question.tool_call_id.clone();
		self.set_written_text(String::new());
		let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
		let pushed_skipped = matches!(&prev, Waits::Asking(prev_asking) if self.push_optimistic_skipped(prev_asking)).then(|| call_id.clone());
		self.note_released_task(Some(call_id), None, cx);
		self.waits_changed = Some(Moment::now(cx));
		self.rested_at_end.set(false);
		self.sync_writing_box(cx);
		(Some(prev), pushed_skipped)
	}

	pub(super) fn send_steer(&mut self, words: SharedString, cx: &mut Context<Self>) {
		self.homework.dismiss_notes_on_send();
		let Some(app) = self.app.clone() else {
			// Fixed-snapshot test mode: record steer step locally.
			self.steps.push(SharedString::from("Read your note"));
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		let chat = chat_id.to_string();
		let fallback = words.clone();
		let _task = bridge::read(
			cx,
			"lesson-steer",
			move || steer(&app, &chat, &words, SentFrom::Window),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(true) => {
						page.steps.push(SharedString::from("Read your note"));
						page.tell_frame_work(cx);
						cx.notify();
					}
					Ok(false) => {
						// The live turn settled before the steer landed: send as a normal message.
						page.send_learner_message(fallback, Vec::new(), TurnCause::Message, cx);
					}
					Err(why) => {
						eprintln!("[lesson] steer failed: {why}");
						page.failure = Some(Failed::line(NOT_SENT));
						cx.notify();
					}
				}
			},
		);
		_task.detach();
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
		abort_chat_turn(app, &chat_id, "lesson-stop", "lesson", cx);
	}

	fn stop_local(&mut self, cx: &mut Context<Self>) {
		self.clear_turn_work();
		self.sending = false;
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.judged.is_none()
		{
			asking.sent = None;
		}
		if self.blocks.is_empty() && matches!(self.waits, Waits::Nothing(None)) {
			self.waits = Waits::Nothing(Some(NextKey::StartAgain));
			self.waits_changed = Some(Moment::now(cx));
		}
		self.tell_frame_work(cx);
		cx.notify();
	}

	pub(crate) fn send_continue(&mut self, stop_of: Option<SharedString>, cx: &mut Context<Self>) {
		// Going on drops what failed, and a pick kept for Try again with it.
		self.failure = None;
		self.homework.dismiss_notes_on_send();
		let Some(app) = self.app.clone() else {
			self.begin_local_work(TurnCause::Next, cx);
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		if let Some(stop_id) = stop_of {
			self.sending = true;
			let (chat, stop) = (chat_id.to_string(), stop_id.to_string());
			let app_next = app.clone();
			self._send = bridge::read(
				cx,
				"lesson-keep-going",
				move || keep_going(&app_next, &chat, &stop),
				move |page, result, cx| {
					page.sending = false;
					match result {
						Ok(Ok(KeepGoing::Kept { opener: true, .. })) | Ok(Ok(KeepGoing::Kept { running: true, .. })) => {
							page.reload_chat(chat_id, cx);
						}
						Ok(Ok(KeepGoing::Kept { opener: false, running: false })) => page.send_go_ahead(cx),
						Ok(Ok(KeepGoing::UnknownLesson)) => {
							page.failure = Some(Failed::line("Couldn't find this lesson."));
							cx.notify();
						}
						Ok(Ok(KeepGoing::NoStop)) => {
							page.failure = Some(Failed::line("Nothing is waiting to continue."));
							page.reload_chat(chat_id, cx);
							cx.notify();
						}
						Ok(Ok(KeepGoing::InNoSpace(why))) => {
							page.failure = Some(Failed::line(why));
							cx.notify();
						}
						Ok(Err(why)) | Err(why) => {
							page.failure = Some(Failed::line(why));
							cx.notify();
						}
					}
				},
			);
			return;
		}
		self.send_go_ahead(cx);
	}

	/// The go-ahead does what its key says: in a lesson with a problem list it opens the next
	/// problem ("Start problem 3"), never a warm-up in its place; otherwise it asks for the next step.
	fn send_go_ahead(&mut self, cx: &mut Context<Self>) {
		match next_problem(&self.homework.problem_list).map(|problem| problem.number.to_string()) {
			Some(number) => self.dispatch_turn_input(ChatInput::Open { number }, TurnRollback::default(), TurnCause::OpenProblem, cx),
			None => self.dispatch_turn_input(ChatInput::Next, TurnRollback::default(), TurnCause::Next, cx),
		}
	}

	/// Sends the opening prompt (and any draft attachments added on a space page) owed by a newly
	/// created session so Turn 1 starts immediately, showing the learner's opening plate at once.
	pub(super) fn start_initial_turn(&mut self, first: FirstLine, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		let prompt = match first {
			FirstLine::Typed(prompt) => prompt,
			FirstLine::Idea(pick, on) => {
				let rollback = TurnRollback { pick: Some((pick, on.clone())), ..TurnRollback::default() };
				return self.dispatch_turn_input(ChatInput::Idea { pick, on }, rollback, TurnCause::First, cx);
			}
		};
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let trimmed = prompt.trim();
		let pushed_plate = !trimmed.is_empty() || !files.is_empty();
		if pushed_plate {
			Rc::make_mut(&mut self.blocks).push(Block::Plate(SharedString::from(trimmed.to_owned()), files));
		}
		let rollback = TurnRollback { text: (!trimmed.is_empty()).then(|| trimmed.to_owned()), drafts, pushed_plate, ..TurnRollback::default() };
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments, about: None }, rollback, TurnCause::First, cx);
	}

	pub(super) fn send_retry(&mut self, cx: &mut Context<Self>) {
		let kept = self.failure.take().and_then(|failed| failed.pick);
		if let Some(app) = self.app.clone()
			&& let Some(chat_id) = self.chat_id.clone()
		{
			clear_turn_failure(&app, &chat_id);
		}
		// A pick that never reached the record goes again.
		if let Some((pick, on)) = kept {
			return self.send_idea(pick, on, cx);
		}
		let has_draft = {
			let writing = self.writing.read(cx);
			writing.has_text(cx) || writing.has_files()
		};
		// A first line the record never kept is back in the box; once the record holds the
		// learner's first line or pick, Try again runs that again instead.
		if self.unstarted && has_draft {
			self.press(BoxAction::Send, cx);
			return;
		}
		self.dispatch_turn_input(ChatInput::Continue, TurnRollback::default(), TurnCause::Retry, cx);
	}

	pub(super) fn dispatch_turn_input(&mut self, input: ChatInput, rollback: TurnRollback, cause: TurnCause, cx: &mut Context<Self>) {
		self.homework.dismiss_notes_on_send();
		let Some(app) = self.app.clone() else {
			self.begin_local_work(cause, cx);
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.sending = true;
		self.failure = None;
		self.begin_local_work(cause, cx);
		let id = chat_id.to_string();
		self._send = bridge::run(
			cx,
			"lesson-send",
			async move { send_input(&app, &id, input, SentFrom::Window).await.map_err(|not_sent| not_sent.sentence) },
			move |page, result, cx| {
				page.sending = false;
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(Ok(())) => {
						page.attach_live_stream(chat_id, cx);
					}
					Ok(Err(why)) | Err(why) => {
						page.clear_turn_work();
						if rollback.pushed_plate && matches!(page.blocks.last(), Some(Block::Plate(..))) {
							Rc::make_mut(&mut page.blocks).pop();
						}
						if let Some(call_id) = rollback.pushed_skipped {
							Rc::make_mut(&mut page.blocks).retain(|b| !matches!(b, Block::Answered(a) if a.tool_call_id == call_id));
						}
						if let Some(waits) = rollback.dismissed_waits {
							page.waits = waits;
							page.waits_changed = Some(Moment::now(cx));
						}
						if let Some(text) = rollback.text
							&& page.writing.read(cx).text(cx).trim().is_empty()
						{
							page.writing.update(cx, |box_, cx| box_.set_text(text, cx));
						}
						if let Some(written) = rollback.written_text
							&& page.written_text(cx).trim().is_empty()
						{
							page.set_written_text(written);
						}
						if !rollback.drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(rollback.drafts, cx));
						}
						if let Waits::Asking(asking) = &mut page.waits
							&& asking.judged.is_none()
						{
							asking.sent = None;
						}
						page.failure = Some(Failed { line: SharedString::from(why), pick: rollback.pick });
						page.sync_writing_box(cx);
						page.tell_frame_work(cx);
						cx.notify();
					}
				}
			},
		);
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
						options,
						answer_text,
						typed_answer,
						dont_know,
						verdict: Some(verdict),
						right_text,
						typed_right: asking.typed_right.clone(),
						thinking: None,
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
				self.rested_at_end.set(false);
			}
			self.sync_writing_box(cx);
			cx.notify();
		}

		/// Test-only helper for fixed-snapshot layout checks: pushes a streamed chunk into the reading column.
		pub(crate) fn push_fixture_text(&mut self, text: &str, cx: &mut Context<Self>) {
			self.push_stream_text(text, cx);
		}

		/// Test-only helper for fixed-snapshot layout checks: sets an error banner.
		pub(crate) fn set_fixture_failure(&mut self, failed: Option<Failed>, cx: &mut Context<Self>) {
			self.failure = failed;
			cx.notify();
		}
	}
}
