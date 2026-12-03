//! Live `gs_services` lesson streaming and turn actions for `LessonPage`: event subscriptions,
//! `TurnHandle::subscribe` delta pushing into `TeacherText`, `send_input`, stop, steer,
//! tool approvals, keep-going and retry.


use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::messages::input_events::ChatInput;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::TurnCause;
use gs_services::jobs::steer_live_chat;
use gs_services::turns::lesson_events::{KeepGoing, keep_going};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::{abort_turn, attach_turn, clear_turn_failure, running_turn};

#[cfg(all(test, target_os = "macos"))]
use super::lesson::AnsweredBlock;
use super::lesson::{Answer, Block, LessonPage, Waits, Work};
use super::lesson_next::NextKey;
use super::lesson_drafts::learner_message_input;
use crate::bridge;
use crate::derive::learner_files::draft_files;
use crate::derive::lesson::Verdict;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::lesson::{StreamEvent, parse_sse_line, read_lesson, read_work, saved_title};
use crate::records::lesson_sheets::next_problem;
use crate::records::lesson_questions::{build_choice_answer, build_code_answer, build_written_answer};
use crate::writing::TypedMath;
use crate::writing::attachments::DraftAttachment;
use crate::records::send::send_input;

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

	/// Reads only the saved title of a lesson whose first turn starts before its record is read,
	/// so the tab names the lesson at once instead of "Lesson".
	pub(super) fn read_title(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._load = bridge::read(
			cx,
			"lesson-title",
			move || app.stores.chats.get_chat(&id),
			move |page, chat, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match chat {
					Ok(Some(chat)) => {
						if let Some(title) = saved_title(&chat) {
							page.title = SharedString::from(title.to_owned());
							page.refresh_frame(cx);
							cx.notify();
						}
					}
					Ok(None) => eprintln!("[lesson] no saved lesson {chat_id} to read its title from"),
					Err(why) => eprintln!("[lesson] could not read the title of {chat_id}: {why}"),
				}
			},
		);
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

	pub(super) fn reload_work(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._work = bridge::read(
			cx,
			"lesson-work",
			move || (read_work(&app, &id), is_turn_running(&app, &id)),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match read {
					Ok((work, running)) => {
						page.apply_work(work, running, cx);
						cx.notify();
					}
					Err(why) => eprintln!("[lesson] could not read work for {chat_id}: {why}"),
				}
			},
		);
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
				cx.notify();
				return;
			}
			// Prefix diverged: replace with a fresh passage.
			let fresh = self.new_streaming_passage(full, cx);
			if let Some(Block::Passage { text, .. }) = self.blocks.last_mut() {
				*text = fresh.clone();
			} else {
				self.blocks.push(Block::Passage { label: None, text: fresh.clone() });
			}
			self.stream_passage = Some((fresh, full.to_owned()));
			cx.notify();
			return;
		}
		let passage = self.new_streaming_passage(full, cx);
		self.blocks.push(Block::Passage { label: None, text: passage.clone() });
		self.stream_passage = Some((passage, full.to_owned()));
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
		let attachments = attachments_of(&drafts);
		let files = draft_files(attachments.as_deref().unwrap_or_default());
		if !words.is_empty() || !files.is_empty() {
			self.blocks.push(Block::Plate(words.clone(), files));
		}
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
						page.failure = Some(SharedString::from(crate::derive::talk::NOT_SENT));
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
		let listed = self.has_problem_list().then(|| next_problem(&self.homework.problem_list)).flatten();
		match listed.map(|problem| problem.number.to_string()) {
			Some(number) => self.dispatch_turn_input(ChatInput::Open { number }, Vec::new(), TurnCause::OpenProblem, cx),
			None => self.dispatch_turn_input(ChatInput::Next, Vec::new(), TurnCause::Next, cx),
		}
	}

	/// Sends the opening prompt (and any attachments added on the Study page) owed by a newly
	/// created lesson so Turn 1 starts immediately.
	pub(super) fn start_initial_turn(&mut self, prompt: String, attachments: Option<Vec<gs_core::messages::attachments::ChatAttachment>>, cx: &mut Context<Self>) {
		let attachments = attachments.filter(|files| !files.is_empty());
		self.dispatch_turn_input(ChatInput::Text { text: prompt, attachments, about: None }, Vec::new(), TurnCause::First, cx);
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

	pub(super) fn dispatch_turn_input(&mut self, input: ChatInput, drafts: Vec<DraftAttachment>, cause: TurnCause, cx: &mut Context<Self>) {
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
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
		cx.notify();
	}
}

fn attachments_of(drafts: &[DraftAttachment]) -> Option<Vec<gs_core::messages::attachments::ChatAttachment>> {
	(!drafts.is_empty()).then(|| drafts.iter().map(|d| d.attachment.clone()).collect())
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
					self.blocks.push(Block::Answered(AnsweredBlock {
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
