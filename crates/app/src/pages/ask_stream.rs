//! Live `gs_services` talk streaming, turn dispatch, chat creation, model persistence, and
//! approvals for `AskPage`.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::contracts::chat::ChatKind;
use gs_core::messages::input_events::ChatInput;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::TurnCause;
use gs_services::jobs::steer_live_chat;
use gs_services::talk::create_talk_chat;
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::{answer_approval, clear_turn_failure};

use super::ask::{AskPage, AskThreadItem};
use super::live_stream::{LiveTurnHooks, LiveTurnStream, PassageStep, abort_chat_turn, attachments_of, finish_passage, push_passage_delta};
use crate::bridge;
use crate::derive::ideas::Starter;
use crate::derive::learner_files::{LearnerFile, draft_files};
use crate::derive::talk::{FailLine, NOT_SENT, SKIP_LINE, talk_error};
use crate::records::Read;
use crate::records::ask::{AskDesk, OpenChatLoad, SessionSummary, read_all_sessions, read_ask_work, read_talk_chat};
use crate::records::lesson::StreamEvent;
use crate::records::send::send_input;
use crate::writing::attachments::DraftAttachment;

struct TurnRollback {
	text: Option<String>,
	drafts: Vec<DraftAttachment>,
	optimistic: bool,
}

impl AskPage {
	/// Subscribes to talk chat, turn, work, and agent-health events for the lifetime of `AskPage`.
	pub(super) fn watch_events(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let kinds: &'static [EventKind] = &[
			EventKind::ChatsChanged,
			EventKind::TurnStarted,
			EventKind::TurnSettled,
			EventKind::LessonWork,
			EventKind::JobsChanged,
			EventKind::RecordChanged,
			EventKind::AgentHealth,
		];
		self._events = bridge::on_event(&app.events, kinds, cx, |page, event, cx| {
			let rail_open = page.actions.lesson_sidebar.open;
			if !page.active && !rail_open {
				return;
			}
			let event_chat = event.payload["chatId"].as_str();
			let matches_active = page.active && page.chat_id.as_ref().is_some_and(|id| event_chat.is_none() || event_chat == Some(id.as_ref()));
			let is_known_talk = event_chat.is_none_or(|cid| page.chats.ready().is_some_and(|list| list.iter().any(|c| c.id.as_ref() == cid)));
			match event.kind {
				EventKind::ChatsChanged => page.reload_chats(cx),
				EventKind::TurnStarted => {
					if matches_active || is_known_talk {
						page.reload_chats(cx);
					}
					if matches_active && let Some(id) = page.chat_id.clone() {
						page.failure = None;
						page.running = true;
						page.sync_writing_box(cx);
						page.attach_live_stream(id.clone(), cx);
						page.reload_work(id, cx);
					}
				}
				EventKind::LessonWork | EventKind::JobsChanged => {
					if matches_active || is_known_talk {
						page.reload_chats(cx);
					}
					if matches_active && let Some(id) = page.chat_id.clone() {
						page.reload_work(id, cx);
					}
				}
				EventKind::TurnSettled => {
					if matches_active || is_known_talk {
						page.reload_chats(cx);
					}
					if matches_active && let Some(id) = page.chat_id.clone() {
						page.close_stream(cx);
						page.stream_chat = None;
						page._stream = Task::ready(());
						page.running = false;
						page.sending = false;
						page.sync_writing_box(cx);
						page.reload_chat(id, cx);
					}
				}
				EventKind::RecordChanged => {
					if matches_active && !page.running && !page.sending && let Some(id) = page.chat_id.clone() {
						page.reload_chat(id, cx);
					} else if page.active && page.chat_id.is_none() {
						let space = page.quick_check.loaded_space.clone();
						page.reload_quick_check(space, cx);
					}
				}
				EventKind::AgentHealth => {
					page.reload_chats(cx);
					if page.active && !page.running && !page.sending && let Some(id) = page.chat_id.clone() {
						page.reload_chat(id, cx);
					}
				}
				_ => {}
			}
		});
	}

	pub(super) fn reload_chats(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._chats_load = bridge::read(
			cx,
			"study-sessions",
			move || read_all_sessions(&app),
			|page, result, cx| {
				match result {
					Ok(list) => page.chats = Read::Ready(list),
					Err(why) => {
						eprintln!("[study] could not list sessions: {why}");
						page.chats = Read::Failed(why);
					}
				}
				cx.notify();
			},
		);
	}

	pub(super) fn reload_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._chat_load = bridge::read(
			cx,
			"ask-chat",
			move || read_talk_chat(&app, &id),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(Ok(OpenChatLoad::IsLesson)) => page.navigate_to_lesson(chat_id, cx),
					Ok(Ok(OpenChatLoad::Talk(load))) => {
						let running = load.running;
						page.apply_load(*load, cx);
						if running {
							page.attach_live_stream(chat_id, cx);
						}
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[ask] could not read {chat_id}: {why}");
						page.failure = Some(FailLine::said("Couldn't load this chat."));
						cx.notify();
					}
				}
			},
		);
	}

	pub(super) fn reload_work(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"ask-work",
			move || (read_ask_work(&app, &id), is_turn_running(&app, &id)),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if let Ok((desk, running)) = result {
					page.sync_approvals(&desk);
					page.desk = Some(desk);
					page.running = running;
					page.sync_writing_box(cx);
					cx.notify();
				}
			},
		);
		task.detach();
	}

	/// Sends what is currently typed (and attached) in the Ask writing box.
	pub(crate) fn submit_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.chat_id.is_none() && !self.facts.picks.is_empty() {
			return;
		}
		let text = self.writing.read(cx).text(cx).trim().to_owned();
		if self.running && self.chat_id.is_some() {
			// Mid-turn steers carry text only; keep any waiting files untouched instead of sending a new turn.
			if text.is_empty() || self.writing.read(cx).has_files() {
				return;
			}
			self.writing.update(cx, |box_, cx| box_.set_text(String::new(), cx));
			self.persist_draft(cx);
			self.send_steer(SharedString::from(text), cx);
			return;
		}
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		if text.is_empty() && drafts.is_empty() {
			return;
		}
		let text = if self.chat_id.is_none()
			&& let Some((_, file_name)) = &self.inline_file
			&& !text.is_empty()
		{
			format!("About {file_name}: {text}")
		} else {
			text
		};
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.persist_draft(cx);
		self.send_message(text, drafts, cx);
	}

	/// Sends a canned line (a starter chip, an idea row, or `Skip, start the lesson`).
	pub(crate) fn send_line(&mut self, line: SharedString, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending {
			return;
		}
		if self.running && self.chat_id.is_some() {
			self.send_steer(line, cx);
			return;
		}
		self.send_message(line.to_string(), Vec::new(), cx);
	}

	/// Starts a chat from a "Try asking" tile, in the space the tile names ("All spaces" is No space).
	pub(crate) fn send_starter(&mut self, starter: Starter, cx: &mut Context<Self>) {
		self.space = Some(starter.space);
		self.send_line(starter.line, cx);
	}

	/// Sends `Skip, start the lesson` under the teacher's date question.
	pub(crate) fn skip_date_question(&mut self, cx: &mut Context<Self>) {
		self.send_line(SharedString::from(SKIP_LINE), cx);
	}

	fn send_message(&mut self, text: String, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.apply_local_send(text, drafts, cx);
			return;
		};
		let attachments = attachments_of(&drafts);
		let sent_files = draft_files(attachments.as_deref().unwrap_or_default());

		if let Some(chat_id) = self.chat_id.clone() {
			self.push_optimistic_user(text.clone(), sent_files);
			let rollback = TurnRollback { text: Some(text.clone()), drafts, optimistic: true };
			self.dispatch_turn(app, chat_id, ChatInput::Text { text, attachments, about: None }, rollback, cx);
			return;
		}

		// New chat: create the talk chat on the sticky default in agent-folder.json, then navigate and start Turn 1.
		let title_seed = if text.is_empty() {
			drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "New chat".to_owned())
		} else {
			text.clone()
		};
		let space = self.new_chat_space_id(cx);
		let created_space = space.clone().map(SharedString::from);
		let fallback_title = title_seed.clone();
		self.sending = true;
		self.failure = None;
		cx.notify();

		self._send = bridge::read(
			cx,
			"ask-create-chat",
			move || create_talk_chat(&app, &title_seed, space.as_deref()),
			move |page, result, cx| {
				page.sending = false;
				match result {
					Ok(Ok(created)) => {
						let new_id = SharedString::from(created["id"].str_or_empty().to_owned());
						if new_id.is_empty() {
							page.failure = Some(FailLine::said(NOT_SENT));
							page.restore_composer(Some(text), drafts, cx);
							cx.notify();
							return;
						}
						// What the menu showed for the new chat, until its record is read.
						let defaults = page.feed.read(cx).data().models.clone();
						(page.chat_model, page.chat_effort) = (defaults.default_model, defaults.default_effort);
						let title = created["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(&fallback_title);
						page.active_title = Some(SharedString::from(title.to_owned()));
						page.active_space_id = created["spaceId"].as_str().filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned())).or(created_space);
						page.chat_id = Some(new_id.clone());
						page.navigate_to_chat(new_id.clone(), cx);
						page.push_optimistic_user(text.clone(), sent_files);
						if let Some(app) = page.app.clone() {
							let rollback = TurnRollback { text: Some(text.clone()), drafts, optimistic: true };
							page.dispatch_turn(app, new_id, ChatInput::Text { text, attachments, about: None }, rollback, cx);
						}
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[ask] could not create talk chat: {why}");
						page.restore_composer(Some(text), drafts, cx);
						page.failure = Some(FailLine::said(NOT_SENT));
						cx.notify();
					}
				}
			},
		);
	}

	fn restore_composer(&mut self, text: Option<String>, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		if let Some(text) = text
			&& !text.is_empty()
			&& !self.writing.read(cx).has_text(cx)
		{
			self.writing.update(cx, |box_, cx| box_.set_text(text, cx));
		}
		if !drafts.is_empty() {
			self.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
		}
	}

	fn apply_local_send(&mut self, text: String, drafts: Vec<DraftAttachment>, cx: &mut Context<Self>) {
		let sent_files = draft_files(&drafts.iter().map(|d| d.attachment.clone()).collect::<Vec<_>>());
		if self.chat_id.is_none() {
			let new_id = SharedString::from("talk_local");
			let title = if text.is_empty() { SharedString::from("New chat") } else { SharedString::from(text.clone()) };
			let defaults = self.feed.read(cx).data().models.clone();
			let agent = (!self.health.agent.is_empty()).then(|| self.health.agent.clone());
			let model = defaults.default_model.clone();
			let space_id = self.new_chat_space_id(cx).map(SharedString::from);
			(self.chat_model, self.chat_effort) = (defaults.default_model, defaults.default_effort);
			self.active_title = Some(title.clone());
			self.active_space_id = space_id.clone();
			if let Read::Ready(list) = &mut self.chats {
				list.insert(0, SessionSummary { id: new_id.clone(), title, kind: ChatKind::Talk, updated_at: gs_base::clock::now_ms(), agent, model, space_id, running: false, asking: false });
			}
			self.chat_id = Some(new_id.clone());
			self.navigate_to_chat(new_id, cx);
		}
		self.asks_date = false;
		self.push_optimistic_user(text, sent_files);
		self.follow_end();
		cx.notify();
	}

	fn push_optimistic_user(&mut self, text: String, files: Vec<LearnerFile>) {
		self.thread.push(AskThreadItem::You { text: SharedString::from(text), files });
	}

	fn dispatch_turn(
		&mut self,
		app: Arc<gs_services::App>,
		chat_id: SharedString,
		input: ChatInput,
		rollback: TurnRollback,
		cx: &mut Context<Self>,
	) {
		self.sending = true;
		self.running = true;
		self.asks_date = false;
		self.failure = None;
		self.following = true;
		let jobs = self.desk.as_ref().map(|d| d.jobs.clone()).unwrap_or_default();
		self.desk = Some(AskDesk { live: true, cause: Some(TurnCause::Talk), steps: Vec::new(), approvals: Vec::new(), jobs });
		self.sync_writing_box(cx);
		self.follow_end();
		cx.notify();

		let id = chat_id.to_string();
		self._send = bridge::run(
			cx,
			"ask-send",
			async move {
				send_input(&app, &id, input).await
			},
			move |page, result, cx| {
				page.sending = false;
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match result {
					Ok(Ok(())) => page.attach_live_stream(chat_id, cx),
					Ok(Err(why)) | Err(why) => {
						page.running = false;
						page.desk = None;
						if rollback.optimistic && matches!(page.thread.last(), Some(AskThreadItem::You { .. })) {
							page.thread.pop();
						}
						page.sync_writing_box(cx);
						page.restore_composer(rollback.text, rollback.drafts, cx);
						page.failure = Some(FailLine::said(why));
						cx.notify();
					}
				}
			},
		);
	}

	fn send_steer(&mut self, words: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let steer = new_user_steer(&words, &format!("steer_{}", ids::uuid()));
		let id = chat_id.to_string();
		let restore = words.to_string();
		let task = bridge::read(
			cx,
			"ask-steer",
			move || steer_live_chat(&app, &id, steer),
			move |page, result, cx| match result {
				Ok(true) => {}
				Ok(false) => {
					eprintln!("[ask] steer was not delivered to {chat_id}");
					if page.chat_id.as_ref() == Some(&chat_id) {
						page.restore_composer(Some(restore), Vec::new(), cx);
						page.failure = Some(FailLine::said("Couldn't send that note. Try again."));
						cx.notify();
					}
				}
				Err(why) => {
					eprintln!("[ask] steer failed: {why}");
					if page.chat_id.as_ref() == Some(&chat_id) {
						page.restore_composer(Some(restore), Vec::new(), cx);
						page.failure = Some(FailLine::said("Couldn't send that note. Try again."));
						cx.notify();
					}
				}
			},
		);
		task.detach();
	}

	pub(crate) fn stop_turn(&mut self, cx: &mut Context<Self>) {
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.running = false;
		self.sending = false;
		self.desk = None;
		self.sync_writing_box(cx);
		cx.notify();
		let Some(app) = self.app.clone() else { return };
		abort_chat_turn(app, &chat_id, "ask-stop", "ask", cx);
	}

	pub(crate) fn retry_turn(&mut self, reload_only: bool, cx: &mut Context<Self>) {
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.failure = None;
		let Some(app) = self.app.clone() else {
			cx.notify();
			return;
		};
		clear_turn_failure(&app, &chat_id);
		if reload_only {
			self.reload_chat(chat_id, cx);
			return;
		}
		let rollback = TurnRollback { text: None, drafts: Vec::new(), optimistic: false };
		self.dispatch_turn(app, chat_id, ChatInput::Continue, rollback, cx);
	}

	pub(crate) fn send_approval(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>, cx: &mut Context<Self>) {
		if let Some(desk) = &mut self.desk {
			desk.approvals.retain(|item| item.id != approval_id);
		}
		cx.notify();
		let (Some(app), Some(chat_id)) = (self.app.clone(), self.chat_id.clone()) else { return };
		let (chat, id) = (chat_id.to_string(), approval_id.to_string());
		let task = bridge::read(
			cx,
			"ask-approval",
			move || answer_approval(&app, &chat, &id, allow, message, selected_ids),
			move |page, result, cx| match result {
				Ok(true) => {}
				Ok(false) => {
					eprintln!("[ask] answer_approval was not accepted for {chat_id}");
					if page.chat_id.as_ref() == Some(&chat_id) {
						page.failure = Some(FailLine::said("Couldn't send that answer. Try again."));
						page.reload_work(chat_id, cx);
						cx.notify();
					}
				}
				Err(why) => {
					eprintln!("[ask] answer_approval failed: {why}");
					if page.chat_id.as_ref() == Some(&chat_id) {
						page.failure = Some(FailLine::said("Couldn't send that answer. Try again."));
						page.reload_work(chat_id, cx);
						cx.notify();
					}
				}
			},
		);
		task.detach();
	}

	pub(super) fn reload_chat_picks(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		bridge::read(cx, "ask-picks", move || crate::records::agent_models::read_chat_picks(&app, &id), move |page, read, cx| {
			if page.chat_id.as_ref() != Some(&chat_id) {
				return;
			}
			match read {
				Ok(Some((model, effort))) if page.chat_model != model || page.chat_effort != effort => {
					page.chat_model = model;
					page.chat_effort = effort;
					cx.notify();
				}
				Ok(_) => {}
				Err(why) => eprintln!("[study] could not read picks for {chat_id}: {why}"),
			}
		})
		.detach();
	}

	pub(super) fn save_chat_effort(&mut self, chat_id: SharedString, level: Option<SharedString>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.clone();
		bridge::set_chat_effort(cx, app, chat_id, level, move |page, result, cx| {
			if let Err(why) = result {
				eprintln!("[ask] set-chat-effort failed: {why}");
				page.feed.update(cx, |feed, cx| feed.sync_agent_models(cx));
				if page.chat_id.as_ref() == Some(&id) {
					page.failure = Some(FailLine::said("Couldn't change the effort. Try again."));
					page.reload_chat_picks(id, cx);
					cx.notify();
				}
			}
		})
		.detach();
	}

	pub(super) fn save_chat_model(&mut self, chat_id: SharedString, model: Option<SharedString>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.clone();
		bridge::set_chat_model(cx, app, chat_id, model, move |page, result, cx| {
			if let Err(why) = result {
				eprintln!("[ask] set-chat-model failed: {why}");
				page.feed.update(cx, |feed, cx| feed.sync_agent_models(cx));
				if page.chat_id.as_ref() == Some(&id) {
					page.failure = Some(FailLine::said("Couldn't change the model. Try again."));
					page.reload_chat_picks(id, cx);
					cx.notify();
				}
			}
		})
		.detach();
	}

	/// Attaches to the live `TurnHandle` for `chat_id` and streams assistant text into `TeacherText`.
	pub(super) fn attach_live_stream(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.stream_chat.as_ref() == Some(&chat_id) {
			return;
		}
		self.stream_chat = Some(chat_id.clone());
		self._stream = LiveTurnStream::attach(
			app,
			chat_id,
			"ask-attach",
			LiveTurnHooks::<Self> {
				is_current: |page, id| page.chat_id.as_ref() == Some(id),
				on_event: AskPage::handle_stream_event,
				on_missing: |page, id| {
					if page.stream_chat.as_ref() == Some(id) {
						page.stream_chat = None;
					}
				},
				on_done: |page, id, cx| {
					if page.stream_chat.as_ref() == Some(id) {
						page.close_stream(cx);
						page.stream_chat = None;
					}
				},
			},
			cx,
		);
	}

	fn handle_stream_event(&mut self, event: StreamEvent, cx: &mut Context<Self>) -> bool {
		match event {
			StreamEvent::MessageUpdate(full) => {
				self.push_stream_text(&full, cx);
				true
			}
			StreamEvent::MessageEnd(full) => {
				self.push_stream_text(&full, cx);
				self.close_stream(cx);
				true
			}
			StreamEvent::Error(why) => {
				self.failure = Some(talk_error(&why));
				self.close_stream(cx);
				cx.notify();
				false
			}
			StreamEvent::Done => {
				self.close_stream(cx);
				false
			}
		}
	}

	fn push_stream_text(&mut self, full: &str, cx: &mut Context<Self>) {
		if full.is_empty() {
			return;
		}
		let mut stream_passage = self.stream_passage.take();
		let step = push_passage_delta(&mut stream_passage, full, |text, cx| self.new_passage(text, cx), cx);
		self.stream_passage = stream_passage;
		match step {
			PassageStep::Unchanged | PassageStep::Appended => {}
			PassageStep::Replaced(fresh) => {
				if let Some(AskThreadItem::Teacher { text }) = self.thread.last_mut() {
					*text = fresh;
				} else {
					self.thread.push(AskThreadItem::Teacher { text: fresh });
				}
			}
			PassageStep::Created(passage) => {
				self.thread.push(AskThreadItem::Teacher { text: passage });
			}
		}
		self.follow_end();
		cx.notify();
	}

	pub(super) fn close_stream(&mut self, cx: &mut Context<Self>) {
		finish_passage(&mut self.stream_passage, cx);
	}
}
