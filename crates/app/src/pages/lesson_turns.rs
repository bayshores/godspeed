//! Learner turn dispatch and answer submission for `LessonPage`: submitting answers (choice,
//! code, written, review, "I don't know"), sending learner messages and steers, stopping,
//! continuing, retrying, and macOS headless fixture helpers.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{Context, SharedString};
use gs_base::ids;
use gs_core::messages::input_events::ChatInput;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::{DONT_KNOW, TurnCause};
use gs_services::jobs::steer_live_chat;
use gs_services::turns::lesson_events::{KeepGoing, keep_going};
use gs_services::turns::turn_runs::clear_turn_failure;

#[cfg(all(test, target_os = "macos"))]
use super::lesson::AnsweredBlock;
use super::lesson::{Answer, Block, LessonPage, Waits, Work};
use super::lesson_input::learner_message_input;
use super::lesson_next::NextKey;
use super::lesson_state::BoxAction;
use super::live_stream::{abort_chat_turn, attachments_of};
use crate::bridge;
use crate::derive::learner_files::draft_files;
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::records::lesson::LiveWork;
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_written_answer};
use crate::records::lesson_sheets::next_problem;
use crate::records::send::{NOT_SENT, send_input};
use crate::sound::Sound;
use crate::writing::TypedMath;
use crate::writing::attachments::DraftAttachment;

/// Local optimistic UI state rolled back if `send_input` fails before write-ahead.
#[derive(Default)]
pub(super) struct TurnRollback {
	pub(super) text: Option<String>,
	pub(super) drafts: Vec<DraftAttachment>,
	pub(super) pushed_plate: bool,
	pub(super) dismissed_waits: Option<Waits>,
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

	/// Submits the current waiting question's answer (choices, code, review, or written text/files).
	pub(super) fn submit_answer(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &self.waits else { return };
		if asking.sent.is_some() {
			return;
		}
		let box_text = self.writing.read(cx).text(cx).trim().to_owned();
		let call_id = asking.question.tool_call_id.clone();
		let opener_call_id = asking.question.opener_call_id.clone();
		let review_of = asking.question.review_of().cloned();
		let review_raw = asking.question.review_raw().cloned();

		if asking.question.is_code() {
			let code = self.code_editor.read(cx).code(cx);
			if code.trim().is_empty() {
				return;
			}
			let payload = build_code_answer(&asking.question, &code, false, &box_text);
			if !box_text.is_empty() {
				self.writing.update(cx, |box_, cx| box_.clear(cx));
			}
			if let Waits::Asking(asking) = &mut self.waits {
				asking.thinking_sent = (!box_text.is_empty()).then(|| SharedString::from(box_text.clone()));
				asking.sent = Some((Answer::Code(SharedString::from(code.trim_end().to_owned())), Verdict::Right));
			}
			self.clear_question_draft(&call_id, cx);
			let input = ChatInput::Answer { tool_call_id: call_id.to_string(), answer: payload, attachments: None };
			self.dispatch_turn_input(input, TurnRollback::default(), TurnCause::Answer, cx);
			return;
		}

		if asking.question.is_choice() {
			let picked = asking.picked_all.clone();
			let allow_other = asking.question.allow_other();
			if picked.is_empty() && !(allow_other && !box_text.is_empty()) {
				return;
			}
			let other = (picked.is_empty() && allow_other).then_some(box_text.as_str());
			let (payload, maybe_verdict) = build_choice_answer(&asking.question, &picked, false, asking.sure, &box_text, other);
			let verdict = maybe_verdict.unwrap_or(Verdict::Right);
			let drafts = if asking.question.takes_files() {
				self.writing.update(cx, |box_, cx| box_.take_drafts(cx))
			} else {
				Vec::new()
			};
			if !box_text.is_empty() {
				self.writing.update(cx, |box_, cx| box_.clear(cx));
			}
			let answer = match picked.as_slice() {
				[only] => Answer::Picked(*only),
				many if !many.is_empty() => Answer::PickedMany(many.to_vec()),
				_ => Answer::Typed(TypedMath::new(SharedString::from(box_text.clone()))),
			};
			if let Waits::Asking(asking) = &mut self.waits {
				asking.thinking_sent = (!box_text.is_empty() && other.is_none()).then(|| SharedString::from(box_text.clone()));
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
			let attachments = attachments_of(&drafts);
			let input = match opener_call_id {
				Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(payload) },
				None => ChatInput::Answer { tool_call_id: call_id.to_string(), answer: payload, attachments },
			};
			self.dispatch_turn_input(input, TurnRollback { drafts, ..Default::default() }, TurnCause::Answer, cx);
			return;
		}

		let takes_files = asking.question.takes_files();
		let has_files = takes_files && self.writing.read(cx).has_files();
		if box_text.is_empty() && !has_files {
			return;
		}
		let drafts = if takes_files {
			self.writing.update(cx, |box_, cx| box_.take_drafts(cx))
		} else {
			Vec::new()
		};
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		let payload = build_written_answer(&asking.question, &box_text, false);
		let typed = TypedMath::new(SharedString::from(box_text));
		if let Waits::Asking(asking) = &mut self.waits {
			asking.sent = Some((Answer::Typed(typed), Verdict::Wrong));
		}
		self.clear_question_draft(&call_id, cx);
		let attachments = attachments_of(&drafts);
		let input = ChatInput::Answer { tool_call_id: call_id.to_string(), answer: payload, attachments };
		self.dispatch_turn_input(input, TurnRollback { drafts, ..Default::default() }, TurnCause::Answer, cx);
	}

	pub(super) fn send_dont_know(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &self.waits else { return };
		if asking.sent.is_some() {
			return;
		}
		let box_text = self.writing.read(cx).text(cx).trim().to_owned();
		let call_id = asking.question.tool_call_id.clone();
		let opener_call_id = asking.question.opener_call_id.clone();
		let review_of = asking.question.review_of().cloned();
		let review_raw = asking.question.review_raw().cloned();
		let payload = if asking.question.is_code() {
			build_code_answer(&asking.question, "", true, &box_text)
		} else if asking.question.is_choice() {
			build_choice_answer(&asking.question, &[], true, None, &box_text, None).0
		} else {
			build_written_answer(&asking.question, DONT_KNOW, true)
		};
		if !box_text.is_empty() {
			self.writing.update(cx, |box_, cx| box_.clear(cx));
		}
		if let Waits::Asking(asking) = &mut self.waits {
			asking.thinking_sent = (!box_text.is_empty()).then(|| SharedString::from(box_text));
			asking.sent = Some((Answer::DontKnow, Verdict::DidntKnow));
		}
		self.clear_question_draft(&call_id, cx);
		if let Some(of) = review_of {
			self.send_review_answer(of, payload, Verdict::DidntKnow, review_raw, cx);
			return;
		}
		let input = match opener_call_id {
			Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(payload) },
			None => ChatInput::Answer { tool_call_id: call_id.to_string(), answer: payload, attachments: None },
		};
		self.dispatch_turn_input(input, TurnRollback::default(), TurnCause::Answer, cx);
	}

	pub(super) fn send_learner_text(&mut self, words: SharedString, cause: TurnCause, cx: &mut Context<Self>) {
		self.send_learner_message(words, Vec::new(), cause, cx);
	}

	pub(super) fn send_learner_message(&mut self, words: SharedString, drafts: Vec<DraftAttachment>, cause: TurnCause, cx: &mut Context<Self>) {
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let pushed_plate = !words.is_empty() || !files.is_empty();
		if pushed_plate {
			Rc::make_mut(&mut self.blocks).push(Block::Plate(words.clone(), files));
		}
		let input = learner_message_input(&self.waits, self.plan_running, words.to_string(), attachments);
		let mut dismissed_waits = None;
		if !self.plan_running {
			self.dismiss_idle_review(cx);
			if matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none() && asking.question.is_ignorable_check()) {
				dismissed_waits = Some(std::mem::replace(&mut self.waits, Waits::Nothing(None)));
				self.waits_changed = Some(Moment::now(cx));
				self.sync_writing_box(cx);
			}
		}
		let rollback = TurnRollback { text: (!words.is_empty()).then(|| words.to_string()), drafts, pushed_plate, dismissed_waits };
		self.dispatch_turn_input(input, rollback, cause, cx);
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
		let id = format!("steer_{}", ids::uuid());
		let message = new_user_steer(&words, &id);
		let chat = chat_id.to_string();
		let fallback = words.clone();
		let _task = bridge::read(
			cx,
			"lesson-steer",
			move || steer_live_chat(&app, &chat, message),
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
						page.failure = Some(SharedString::from(NOT_SENT));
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

	pub(super) fn send_continue(&mut self, stop_of: Option<SharedString>, cx: &mut Context<Self>) {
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
							page.failure = Some(SharedString::from("Couldn't find this lesson."));
							cx.notify();
						}
						Ok(Ok(KeepGoing::NoStop)) => {
							page.failure = Some(SharedString::from("Nothing is waiting to continue."));
							page.reload_chat(chat_id, cx);
							cx.notify();
						}
						Ok(Err(why)) | Err(why) => {
							page.failure = Some(SharedString::from(why));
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

	/// Sends the opening prompt (and any draft attachments added on Home or Space) owed by a newly
	/// created session so Turn 1 starts immediately, showing the learner's opening plate at once.
	pub(super) fn start_initial_turn(&mut self, prompt: String, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		let trimmed = prompt.trim();
		let pushed_plate = !trimmed.is_empty() || !files.is_empty();
		if pushed_plate {
			Rc::make_mut(&mut self.blocks).push(Block::Plate(SharedString::from(trimmed.to_owned()), files));
		}
		let rollback = TurnRollback { text: (!trimmed.is_empty()).then(|| trimmed.to_owned()), drafts, pushed_plate, dismissed_waits: None };
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments, about: None }, rollback, TurnCause::First, cx);
	}

	pub(super) fn send_retry(&mut self, cx: &mut Context<Self>) {
		self.failure = None;
		if let Some(app) = self.app.clone()
			&& let Some(chat_id) = self.chat_id.clone()
		{
			clear_turn_failure(&app, &chat_id);
		}
		let has_draft = {
			let writing = self.writing.read(cx);
			writing.has_text(cx) || writing.has_files()
		};
		if self.blocks.is_empty() && has_draft {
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
			async move { send_input(&app, &id, input).await },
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
						if let Some(waits) = rollback.dismissed_waits {
							page.waits = waits;
							page.waits_changed = Some(Moment::now(cx));
						}
						if let Some(text) = rollback.text
							&& page.writing.read(cx).text(cx).trim().is_empty()
						{
							page.writing.update(cx, |box_, cx| box_.set_text(text, cx));
						}
						if !rollback.drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(rollback.drafts, cx));
						}
						if let Waits::Asking(asking) = &mut page.waits
							&& asking.judged.is_none()
						{
							asking.sent = None;
						}
						page.failure = Some(SharedString::from(why));
						page.sync_writing_box(cx);
						page.tell_frame_work(cx);
						cx.notify();
					}
				}
			},
		);
	}

	pub(crate) fn apply_work(&mut self, work: LiveWork, running: bool, cx: &mut Context<Self>) {
		let turn_live = running || work.live;
		let live_job_ids: HashSet<&SharedString> = work.jobs.iter().map(|job| &job.id).collect();
		self.stopping_jobs.retain(|id| live_job_ids.contains(id));
		if !turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
			self.work = None;
			self.approvals.reset();
			if !work.steps.is_empty() {
				self.steps = work.steps.into_iter().map(|s| s.text).collect();
			}
			self.tell_frame_work(cx);
			return;
		}
		let live_ids: Vec<SharedString> = work.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		let cause = work.cause.unwrap_or_else(|| self.work.as_ref().map_or(TurnCause::Message, |w| w.cause));
		let number = if turn_live { self.work.as_ref().and_then(|w| w.number) } else { None };
		let opened = self.work.as_ref().map_or_else(|| Moment::now(cx), |w| w.opened);
		let writing = if turn_live { self.work.as_ref().and_then(|w| w.writing) } else { None };
		let reading = if turn_live { self.work.as_ref().and_then(|w| w.reading.clone()) } else { None };
		self.steps = if turn_live { work.steps.into_iter().map(|s| s.text).collect() } else { Vec::new() };
		self.work = Some(Work { turn_live, cause, number, opened, writing, approvals: work.approvals, reading, jobs: work.jobs });
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
	}

	/// Clears the main turn's live state while keeping any running background helpers or idle
	/// background approvals intact.
	fn clear_turn_work(&mut self) {
		let keep = self.work.as_mut().is_some_and(|work| {
			work.turn_live = false;
			work.number = None;
			work.writing = None;
			work.reading = None;
			!work.approvals.is_empty() || !work.jobs.is_empty()
		});
		if !keep {
			self.work = None;
		}
	}

	fn begin_local_work(&mut self, cause: TurnCause, cx: &mut Context<Self>) {
		self.following = true;
		self.steps.clear();
		let number = (cause == TurnCause::First).then_some(1);
		let (approvals, jobs) = self.work.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |w| (w.approvals.clone(), w.jobs.clone()));
		self.work = Some(Work { turn_live: true, cause, number, opened: Moment::now(cx), writing: None, approvals, reading: None, jobs });
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
		cx.notify();
	}

	/// Stops a background helper job running for this lesson from the inline status row.
	pub(crate) fn stop_background_job(&mut self, job_id: SharedString, cx: &mut Context<Self>) {
		if self.stopping_jobs.contains(&job_id) {
			return;
		}
		let Some(app) = self.app.clone() else {
			if let Some(work) = &mut self.work {
				work.jobs.retain(|job| job.id != job_id);
				if !work.turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
					self.work = None;
				}
			}
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.stopping_jobs.insert(job_id.clone());
		cx.notify();
		let id = job_id.to_string();
		crate::bridge::read(
			cx,
			"stop background job",
			move || gs_services::jobs::abort_job(&app, &id),
			move |page, result, cx| {
				page.stopping_jobs.remove(&job_id);
				if let Err(why) = result {
					eprintln!("[lesson] couldn't stop background job {job_id}: {why}");
				}
				page.reload_work(chat_id, cx);
				cx.notify();
			},
		)
		.detach();
	}
}

#[cfg(all(test, target_os = "macos"))]
mod mac_fixtures {
	use super::*;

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
					let right_text = if asking.question.is_choice() {
						let labels: Vec<&str> = asking.question.right_indices().iter().filter_map(|i| asking.question.choices().get(*i).map(|c| c.label.as_ref())).collect();
						(!labels.is_empty()).then(|| SharedString::from(labels.join(" and ")))
					} else {
						None
					};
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
						thinking: asking.thinking_sent.clone(),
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
			self.waits = waits;
			self.waits_changed = Some(Moment::now(cx));
			self.sync_writing_box(cx);
			cx.notify();
		}

		/// Test-only helper for fixed-snapshot layout checks: pushes a streamed chunk into the reading column.
		pub(crate) fn push_fixture_text(&mut self, text: &str, cx: &mut Context<Self>) {
			self.push_stream_text(text, cx);
		}

		/// Test-only helper for fixed-snapshot layout checks: sets an error banner.
		pub(crate) fn set_fixture_failure(&mut self, message: Option<SharedString>, cx: &mut Context<Self>) {
			self.failure = message;
			cx.notify();
		}
	}
}
