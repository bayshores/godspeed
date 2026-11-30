//! Live `gs_services` lesson streaming and turn actions for `LessonPage`: event subscriptions,
//! `TurnHandle::subscribe` delta pushing into `TeacherText`, `handle_chat_input`, stop, steer,
//! tool approvals, keep-going and retry.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::messages::input_events::{About, ChatInput, TurnInput};
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::TurnCause;
use gs_services::jobs::steer_live_chat;
use gs_services::turns::chat_handler::handle_chat_input;
use gs_services::turns::lesson_events::{KeepGoing, keep_going};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::{abort_turn, answer_approval, attach_turn, clear_turn_failure, running_turn};

#[cfg(all(test, target_os = "macos"))]
use super::lesson::AnsweredBlock;
use super::lesson::{Answer, Block, LessonPage, NextKey, Waits, Work};
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::lesson::{StreamEvent, parse_sse_line, read_lesson, read_work};
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_written_answer};
use crate::writing::TypedMath;
use crate::writing::attachments::DraftAttachment;

impl LessonPage {
	/// Subscribes to server events for `chat_id` so live work, turn start/settle and record
	/// updates stay synchronized without polling.
	pub(super) fn watch_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let kinds: &'static [EventKind] = &[EventKind::TurnStarted, EventKind::TurnSettled, EventKind::LessonWork, EventKind::RecordChanged, EventKind::JobsChanged, EventKind::VaultNotesChanged];
		self._events = bridge::on_event(&app.events, kinds, cx, move |page, event, cx| {
			if page.chat_id.as_ref() != Some(&chat_id) {
				return;
			}
			let event_chat = event.payload["chatId"].as_str();
			if event_chat.is_some() && event_chat != Some(chat_id.as_ref()) {
				return;
			}
			match event.kind {
				EventKind::TurnStarted => {
					page.failure = None;
					page.attach_live_stream(chat_id.clone(), cx);
					page.reload_work(chat_id.clone(), cx);
					page.refresh_review(chat_id.clone(), cx);
				}
				EventKind::LessonWork | EventKind::JobsChanged => {
					page.reload_work(chat_id.clone(), cx);
				}
				EventKind::TurnSettled => {
					page.finish_stream_passage(cx);
					page.stream_chat = None;
					page._stream = Task::ready(());
					page.sending = false;
					page.reload_chat(chat_id.clone(), cx);
				}
				EventKind::RecordChanged | EventKind::VaultNotesChanged => {
					page.reload_chat(chat_id.clone(), cx);
				}
				_ => {}
			}
		});
	}

	/// Reloads persisted record, live work and failure for `chat_id` on a background thread.
	pub(super) fn reload_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._load = bridge::read(
			cx,
			"lesson-read",
			move || read_lesson(&app, &id),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match read {
					Ok(load) => {
						let running = load.running;
						page.apply_load(load, cx);
						if running {
							page.attach_live_stream(chat_id, cx);
						}
					}
					Err(why) => {
						eprintln!("[lesson] could not read {chat_id}: {why}");
						page.failure = Some(SharedString::from("Couldn't load this lesson."));
						cx.notify();
					}
				}
			},
		);
	}

	fn reload_work(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		let _task = bridge::read(
			cx,
			"lesson-work",
			move || (read_work(&app, &id), is_turn_running(&app, &id)),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if let Ok((work, running)) = read {
					page.apply_work(work, running, cx);
					cx.notify();
				}
			},
		);
		// Let the short work read complete without canceling the main record load.
		_task.detach();
	}

	/// Attaches to the chat's active `TurnHandle` and pushes streamed assistant text deltas into
	/// `TeacherText::push`.
	pub(super) fn attach_live_stream(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.stream_chat.as_ref() == Some(&chat_id) {
			return;
		}
		self.stream_chat = Some(chat_id.clone());
		let id = chat_id.to_string();
		let app_for_attach = app.clone();
		self._stream = cx.spawn(async move |page, cx| {
			let handle = match running_turn(&app_for_attach, &id) {
				Some(handle) => Some(handle),
				None => gs_base::tasks::spawn("lesson-attach", async move { attach_turn(&app_for_attach, &id).await }).await.ok().flatten(),
			};
			let Some(handle) = handle else {
				let _ = page.update(cx, |page, _| {
					if page.stream_chat.as_ref() == Some(&chat_id) {
						page.stream_chat = None;
					}
				});
				return;
			};
			let mut rx = handle.subscribe();
			while let Some(frame) = rx.recv().await {
				let Some(event) = parse_sse_line(&frame) else { continue };
				let keep_going = page
					.update(cx, |page, cx| {
						if page.chat_id.as_ref() != Some(&chat_id) {
							return false;
						}
						page.handle_stream_event(event, cx)
					})
					.unwrap_or(false);
				if !keep_going {
					break;
				}
			}
			let _ = page.update(cx, |page, cx| {
				if page.stream_chat.as_ref() == Some(&chat_id) {
					page.finish_stream_passage(cx);
					page.stream_chat = None;
				}
			});
		});
	}

	fn handle_stream_event(&mut self, event: StreamEvent, cx: &mut Context<Self>) -> bool {
		match event {
			StreamEvent::MessageUpdate(full) => {
				if !full.is_empty() {
					self.push_stream_text(&full, cx);
				}
				true
			}
			StreamEvent::MessageEnd(full) => {
				if !full.is_empty() {
					self.push_stream_text(&full, cx);
				}
				self.finish_stream_passage(cx);
				true
			}
			StreamEvent::Error(why) => {
				self.failure = Some(SharedString::from(why));
				self.finish_stream_passage(cx);
				cx.notify();
				false
			}
			StreamEvent::Done => {
				self.finish_stream_passage(cx);
				false
			}
		}
	}

	/// Appends the newly arrived suffix of `full` to the active streaming `TeacherText`.
	fn push_stream_text(&mut self, full: &str, cx: &mut Context<Self>) {
		if let Some(work) = &mut self.work
			&& work.writing.is_none()
		{
			work.writing = Some(Moment::now(cx));
		}
		if let Some((passage, prev)) = &mut self.stream_passage {
			if let Some(delta) = full.strip_prefix(prev.as_str()) {
				if !delta.is_empty() {
					passage.update(cx, |text, cx| text.push(delta, cx));
					prev.push_str(delta);
				}
				self.follow_end();
				cx.notify();
				return;
			}
			// Prefix diverged: replace with a fresh passage.
			let fresh = self.new_passage(full, cx);
			if let Some(Block::Passage { text, .. }) = self.blocks.last_mut() {
				*text = fresh.clone();
			} else {
				self.blocks.push(Block::Passage { label: None, text: fresh.clone() });
			}
			self.stream_passage = Some((fresh, full.to_owned()));
			self.follow_end();
			cx.notify();
			return;
		}
		let passage = self.new_passage(full, cx);
		self.blocks.push(Block::Passage { label: None, text: passage.clone() });
		self.stream_passage = Some((passage, full.to_owned()));
		self.follow_end();
		cx.notify();
	}

	fn finish_stream_passage(&mut self, cx: &mut Context<Self>) {
		if let Some((passage, _)) = self.stream_passage.take() {
			passage.update(cx, TeacherText::finish);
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
			self.dispatch_turn_input(input, Vec::new(), TurnCause::Answer, cx);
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
			let attachments = attachments_of(&drafts);
			let input = match opener_call_id {
				Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(payload) },
				None => ChatInput::Answer { tool_call_id: call_id.to_string(), answer: payload, attachments },
			};
			self.dispatch_turn_input(input, drafts, TurnCause::Answer, cx);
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
		self.dispatch_turn_input(input, drafts, TurnCause::Answer, cx);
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
			build_written_answer(&asking.question, Self::dont_know_words(), true)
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
		self.dispatch_turn_input(input, Vec::new(), TurnCause::Answer, cx);
	}

	pub(super) fn send_learner_text(&mut self, words: SharedString, cause: TurnCause, cx: &mut Context<Self>) {
		self.send_learner_message(words, Vec::new(), cause, cx);
	}

	pub(super) fn send_learner_message(&mut self, words: SharedString, drafts: Vec<DraftAttachment>, cause: TurnCause, cx: &mut Context<Self>) {
		if !words.is_empty() {
			self.blocks.push(Block::Plate(words.clone()));
		} else if !drafts.is_empty() {
			let names = drafts.iter().map(|d| d.attachment.name.as_str()).collect::<Vec<_>>().join(", ");
			self.blocks.push(Block::Plate(SharedString::from(names)));
		}
		let attachments = attachments_of(&drafts);
		let input = learner_message_input(&self.waits, words.to_string(), attachments);
		self.dispatch_turn_input(input, drafts, cause, cx);
	}

	pub(super) fn send_steer(&mut self, words: SharedString, cx: &mut Context<Self>) {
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
		let _task = bridge::read(
			cx,
			"lesson-steer",
			move || steer_live_chat(&app, &chat, message),
			|page, result, cx| match result {
				Ok(true) => {
					page.steps.push(SharedString::from("Read your note"));
					page.tell_frame_work(cx);
					cx.notify();
				}
				Ok(false) => {}
				Err(why) => eprintln!("[lesson] steer failed: {why}"),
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
		let chat = chat_id.to_string();
		self.work = None;
		self.sending = false;
		self.tell_frame_work(cx);
		cx.notify();
		let _task = bridge::read(
			cx,
			"lesson-stop",
			move || abort_turn(&app, &chat),
			|_, result, _| {
				if let Err(why) = result {
					eprintln!("[lesson] abort_turn failed: {why}");
				}
			},
		);
		_task.detach();
	}

	fn stop_local(&mut self, cx: &mut Context<Self>) {
		self.work = None;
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

	pub(super) fn send_approval(&mut self, approval_id: SharedString, allow: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			if let Some(work) = &mut self.work {
				work.approvals.retain(|item| item.id != approval_id);
			}
			let step = if allow { SharedString::from("Allowed the request") } else { SharedString::from("Didn't run the request") };
			self.steps.push(step);
			self.tell_frame_work(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		if let Some(work) = &mut self.work {
			work.approvals.retain(|item| item.id != approval_id);
		}
		cx.notify();
		let (chat, id) = (chat_id.to_string(), approval_id.to_string());
		let _task = bridge::read(
			cx,
			"lesson-approval",
			move || answer_approval(&app, &chat, &id, allow, None, None),
			|_, result, _| {
				if let Err(why) = result {
					eprintln!("[lesson] answer_approval failed: {why}");
				}
			},
		);
		_task.detach();
	}

	pub(super) fn send_continue(&mut self, stop_of: Option<SharedString>, cx: &mut Context<Self>) {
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
						Ok(Ok(_)) => {
							page.dispatch_turn_input(ChatInput::Continue, Vec::new(), TurnCause::Next, cx);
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
		self.dispatch_turn_input(ChatInput::Continue, Vec::new(), TurnCause::Next, cx);
	}

	/// Sends the opening prompt owed by a newly created lesson so Turn 1 starts immediately.
	pub(super) fn start_initial_turn(&mut self, prompt: String, cx: &mut Context<Self>) {
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments: None, about: None }, Vec::new(), TurnCause::First, cx);
	}

	pub(super) fn send_retry(&mut self, cx: &mut Context<Self>) {
		self.failure = None;
		if let Some(app) = self.app.clone()
			&& let Some(chat_id) = self.chat_id.clone()
		{
			clear_turn_failure(&app, &chat_id);
		}
		self.dispatch_turn_input(ChatInput::Continue, Vec::new(), TurnCause::Retry, cx);
	}

	fn dispatch_turn_input(&mut self, input: ChatInput, drafts: Vec<DraftAttachment>, cause: TurnCause, cx: &mut Context<Self>) {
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
			async move { send_chat_input(&app, &id, input).await },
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
						page.work = None;
						if !drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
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

	fn begin_local_work(&mut self, cause: TurnCause, cx: &mut Context<Self>) {
		self.following = true;
		self.steps.clear();
		let number = (cause == TurnCause::First).then_some(1);
		self.work = Some(Work { cause, number, opened: Moment::now(cx), writing: None, approvals: Vec::new(), reading: None });
		self.follow_end();
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
		cx.notify();
	}

	/// Test-only helper for fixed-snapshot layout checks: records a verdict on the waiting
	/// question, moves it to the reading column, and optionally lights a completed plan step.
	#[cfg(all(test, target_os = "macos"))]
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
				self.blocks.push(Block::Answered(AnsweredBlock {
					tool_call_id: asking.question.tool_call_id.clone(),
					question: asking.question.question.clone(),
					answer_text,
					typed_answer,
					dont_know,
					verdict: Some(verdict),
					right_text,
					typed_right: asking.typed_right.clone(),
				}));
			}
			asking.judged = Some(Moment::now(cx));
		}
		if let Some(step) = light_step {
			self.done = (step + 1).max(self.done);
			self.lit = Some((step, Moment::now(cx)));
		}
		self.tell_frame_work(cx);
		cx.notify();
	}

	/// Test-only helper for fixed-snapshot layout checks: sets the lesson's work state directly.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_work(&mut self, work: Option<Work>, steps: Vec<SharedString>, cx: &mut Context<Self>) {
		self.following = work.is_some();
		self.work = work;
		self.steps = steps;
		self.follow_end();
		self.tell_frame_work(cx);
		cx.notify();
	}

	/// Test-only helper for fixed-snapshot layout checks: replaces `waits` directly.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_waits(&mut self, waits: Waits, cx: &mut Context<Self>) {
		self.waits = waits;
		self.waits_changed = Some(Moment::now(cx));
		cx.notify();
	}

	/// Test-only helper for fixed-snapshot layout checks: pushes a streamed chunk into the reading column.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn push_fixture_text(&mut self, text: &str, cx: &mut Context<Self>) {
		self.push_stream_text(text, cx);
	}

	/// Test-only helper for fixed-snapshot layout checks: sets an error banner.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture_failure(&mut self, message: Option<SharedString>, cx: &mut Context<Self>) {
		self.failure = message;
		cx.notify();
	}
}

/// Routes an Ask-teacher message according to what currently waits in Your turn:
/// - open From earlier review -> `ChatInput::Text` with `About::Review { of, picked }`
/// - open next-topic opener -> `ChatInput::Text` with `About::Opener(topic_done_call_id)`
/// - pending teacher question tool call -> `ChatInput::Side`
/// - nothing waiting -> plain `ChatInput::Text` (`about: None`)
fn learner_message_input(waits: &Waits, text: String, attachments: Option<Vec<gs_core::messages::attachments::ChatAttachment>>) -> ChatInput {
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

fn attachments_of(drafts: &[DraftAttachment]) -> Option<Vec<gs_core::messages::attachments::ChatAttachment>> {
	(!drafts.is_empty()).then(|| drafts.iter().map(|d| d.attachment.clone()).collect())
}

async fn send_chat_input(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput) -> Result<(), String> {
	let reply = handle_chat_input(app, chat_id, TurnInput::Chat(input)).await;
	if reply.ok() { Ok(()) } else { Err(reply.text().to_owned()) }
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::pages::lesson::Asking;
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
}
