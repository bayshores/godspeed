//! Live `gs_services` lesson streaming and turn actions for `LessonPage`: event subscriptions,
//! `TurnHandle::subscribe` delta pushing into `TeacherText`, `handle_chat_input`, stop, steer,
//! tool approvals, keep-going and retry.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::messages::input_events::{ChatInput, TurnInput};
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::TurnCause;
use gs_services::jobs::steer_live_chat;
use gs_services::turns::chat_handler::handle_chat_input;
use gs_services::turns::lesson_events::{KeepGoing, keep_going};
use gs_services::turns::turn_runs::{abort_turn, answer_approval, attach_turn, clear_turn_failure, running_turn};

#[cfg(all(test, target_os = "macos"))]
use super::lesson::AnsweredBlock;
use super::lesson::{Answer, Block, LessonPage, NextKey, Waits, Work};
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::lesson::{StreamEvent, build_quiz_answer, build_typed_answer, parse_sse_line, read_lesson, read_work};
use crate::records::lesson_panels::build_skip_input;
use crate::writing::TypedMath;

impl LessonPage {
	/// Subscribes to server events for `chat_id` so live work, turn start/settle and record
	/// updates stay synchronized without polling.
	pub(super) fn watch_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let kinds: &'static [EventKind] = &[
			EventKind::TurnStarted,
			EventKind::TurnSettled,
			EventKind::LessonWork,
			EventKind::RecordChanged,
			EventKind::JobsChanged,
			EventKind::VaultNotesChanged,
			EventKind::CheatSheetChanged,
		];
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
					page.reload_work(chat_id.clone(), true, cx);
				}
				EventKind::LessonWork | EventKind::JobsChanged => {
					let running = page.busy();
					page.reload_work(chat_id.clone(), running, cx);
				}
				EventKind::TurnSettled => {
					page.finish_stream_passage(cx);
					page.stream_chat = None;
					page._stream = Task::ready(());
					page.sending = false;
					page.reload_chat(chat_id.clone(), cx);
					page.reload_panels(chat_id.clone(), cx);
				}
				EventKind::RecordChanged | EventKind::VaultNotesChanged => {
					page.reload_chat(chat_id.clone(), cx);
					page.reload_panels(chat_id.clone(), cx);
				}
				EventKind::CheatSheetChanged => {
					page.reload_sheet_view(cx);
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

	fn reload_work(&mut self, chat_id: SharedString, running: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		let _task = bridge::read(
			cx,
			"lesson-work",
			move || read_work(&app, &id),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if let Ok(work) = read {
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

	/// Submits the current waiting question's answer (picked choice or typed text).
	pub(super) fn submit_answer(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &mut self.waits else { return };
		if asking.sent.is_some() {
			return;
		}
		if asking.question.is_choice() {
			let Some(picked) = asking.picked else { return };
			let (payload, verdict) = build_quiz_answer(&asking.question, Some(picked), false, asking.sure);
			let tool_call_id = asking.question.tool_call_id.clone();
			let opener_call_id = asking.question.opener_call_id.clone();
			let answer = Answer::Picked(picked);
			asking.sent = Some((answer, verdict));
			let input = match opener_call_id {
				Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(payload) },
				None => ChatInput::Answer { tool_call_id: tool_call_id.to_string(), answer: payload, attachments: None },
			};
			self.dispatch_turn_input(input, TurnCause::Answer, cx);
		} else {
			let raw = self.writing.read(cx).text(cx).trim().to_owned();
			if raw.is_empty() {
				return;
			}
			self.writing.update(cx, |box_, cx| box_.clear(cx));
			let payload = build_typed_answer(&asking.question, &raw, false);
			let tool_call_id = asking.question.tool_call_id.clone();
			let typed = TypedMath::new(SharedString::from(raw));
			let verdict = Verdict::Wrong;
			asking.sent = Some((Answer::Typed(typed), verdict));
			let input = ChatInput::Answer { tool_call_id: tool_call_id.to_string(), answer: payload, attachments: None };
			self.dispatch_turn_input(input, TurnCause::Answer, cx);
		}
	}

	pub(super) fn send_dont_know(&mut self, cx: &mut Context<Self>) {
		let Waits::Asking(asking) = &mut self.waits else { return };
		if asking.sent.is_some() {
			return;
		}
		let tool_call_id = asking.question.tool_call_id.clone();
		let opener_call_id = asking.question.opener_call_id.clone();
		let payload = if asking.question.is_choice() {
			build_quiz_answer(&asking.question, None, true, asking.sure).0
		} else {
			build_typed_answer(&asking.question, Self::dont_know_words(), true)
		};
		asking.sent = Some((Answer::DontKnow, Verdict::DidntKnow));
		let input = match opener_call_id {
			Some(id) => ChatInput::OpenerAnswer { topic_done_call_id: id.to_string(), answer: Some(payload) },
			None => ChatInput::Answer { tool_call_id: tool_call_id.to_string(), answer: payload, attachments: None },
		};
		self.dispatch_turn_input(input, TurnCause::Answer, cx);
	}

	/// Skips the waiting question without recording a graded miss (`dismissed: true` or
	/// `OpenerAnswer { answer: None }`), stopping any in-flight reply first.
	pub(super) fn send_skip_question(&mut self, cx: &mut Context<Self>) {
		let input = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => build_skip_input(&asking.question),
			_ => return,
		};
		if self.busy() {
			self.send_stop(cx);
		}
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.dispatch_turn_input(input, TurnCause::Answer, cx);
	}

	pub(super) fn send_learner_text(&mut self, words: SharedString, cause: TurnCause, cx: &mut Context<Self>) {
		self.blocks.push(Block::Plate(words.clone()));
		let waiting_question = matches!(&self.waits, Waits::Asking(asking) if asking.sent.is_none());
		let input = if waiting_question {
			ChatInput::Side { text: words.to_string(), attachments: None }
		} else {
			ChatInput::Text { text: words.to_string(), attachments: None, about: None }
		};
		self.dispatch_turn_input(input, cause, cx);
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
			move || answer_approval(&app, &chat, &id, allow),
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
							page.dispatch_turn_input(ChatInput::Continue, TurnCause::Next, cx);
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
		self.dispatch_turn_input(ChatInput::Continue, TurnCause::Next, cx);
	}

	/// Sends the opening prompt owed by a newly created lesson so Turn 1 starts immediately.
	pub(super) fn start_initial_turn(&mut self, prompt: String, cx: &mut Context<Self>) {
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments: None, about: None }, TurnCause::First, cx);
	}

	pub(super) fn send_retry(&mut self, cx: &mut Context<Self>) {
		self.failure = None;
		if let Some(app) = self.app.clone()
			&& let Some(chat_id) = self.chat_id.clone()
		{
			clear_turn_failure(&app, &chat_id);
		}
		self.dispatch_turn_input(ChatInput::Continue, TurnCause::Retry, cx);
	}

	fn dispatch_turn_input(&mut self, input: ChatInput, cause: TurnCause, cx: &mut Context<Self>) {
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
					Answer::Typed(typed) => (None, Some(typed.clone()), false),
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

async fn send_chat_input(app: &Arc<gs_services::App>, chat_id: &str, input: ChatInput) -> Result<(), String> {
	let reply = handle_chat_input(app, chat_id, TurnInput::Chat(input)).await;
	if reply.ok() { Ok(()) } else { Err(reply.text().to_owned()) }
}
