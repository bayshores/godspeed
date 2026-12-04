//! Live `gs_services` talk streaming, turn dispatch, chat creation, model persistence, and
//! approvals for `AskPage`.

use std::sync::Arc;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_base::ids;
use gs_core::messages::attachments::ChatAttachment;
use gs_core::messages::input_events::ChatInput;
use gs_core::messages::native_messages::new_user_steer;
use gs_core::session::turn_cause::TurnCause;
use gs_services::jobs::steer_live_chat;
use gs_services::talk::{create_talk_chat, set_talk_effort, set_talk_model};
use gs_services::turns::turn_liveness::is_turn_running;
use gs_services::turns::turn_runs::{abort_turn, answer_approval, attach_turn, clear_turn_failure, running_turn};

use super::ask::{AskPage, AskThreadItem};
use crate::derive::ideas::Starter;
use crate::bridge;
use crate::derive::talk::{FailLine, NOT_SENT, SKIP_LINE, talk_error};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::ask::{AskDesk, TalkChatSummary, read_agent_health, read_ask_models, read_ask_work, read_talk_chat, read_talk_chats};
use crate::records::lesson::{StreamEvent, parse_sse_line};
use crate::derive::learner_files::{LearnerFile, draft_files};
use crate::writing::attachments::DraftAttachment;
use crate::records::send::send_input;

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
			EventKind::RecordChanged,
			EventKind::AgentHealth,
			EventKind::AgentUpdate,
		];
		self._events = bridge::on_event(&app.events, kinds, cx, |page, event, cx| {
			if !page.active {
				return;
			}
			let event_chat = event.payload["chatId"].as_str();
			let matches_active = page.chat_id.as_ref().is_some_and(|id| event_chat.is_none() || event_chat == Some(id.as_ref()));
			let is_known_talk = event_chat.is_none_or(|cid| page.chats.ready().is_some_and(|list| list.iter().any(|c| c.id.as_ref() == cid)));
			match event.kind {
				EventKind::ChatsChanged => page.reload_chats(cx),
				EventKind::AgentHealth | EventKind::AgentUpdate => page.reload_health_and_models(cx),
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
				EventKind::LessonWork => {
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
			"ask-chats",
			move || read_talk_chats(&app),
			|page, result, cx| {
				match result {
					Ok(list) => page.chats = Read::Ready(list),
					Err(why) => {
						eprintln!("[ask] could not list talk chats: {why}");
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
					Ok(Ok(load)) => {
						let running = load.running;
						page.apply_load(load, cx);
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

	fn reload_work(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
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

	pub(super) fn reload_health_and_models(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let app_health = app.clone();
		let notes_task = bridge::read(
			cx,
			"ask-health",
			move || {
				let health = read_agent_health(&app_health);
				let settings = app_health.stores.settings.read_settings().ok().flatten();
				let has_notes = settings.as_ref().and_then(|s| s["vault"]["path"].as_str()).is_some_and(|p| !p.trim().is_empty());
				(health, has_notes)
			},
			|page, result, cx| {
				if let Ok((health, has_notes)) = result {
					page.health = health;
					page.notes_folder = has_notes;
					cx.notify();
				}
			},
		);
		notes_task.detach();

		self._models_load = bridge::run(
			cx,
			"ask-models",
			async move { read_ask_models(&app).await },
			|page, result, cx| {
				if let Ok(read) = result {
					page.models = read.models;
					page.default_model = read.saved_model;
					page.saved_effort = read.saved_effort;
					cx.notify();
				}
			},
		);
	}

	/// Sends what is currently typed (and attached) in the Ask writing box.
	pub(crate) fn submit_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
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
		let attachments: Option<Vec<ChatAttachment>> = (!drafts.is_empty()).then(|| drafts.iter().map(|d| d.attachment.clone()).collect());
		let sent_files = draft_files(attachments.as_deref().unwrap_or_default());

		if let Some(chat_id) = self.chat_id.clone() {
			self.push_optimistic_user(text.clone(), sent_files);
			let rollback = TurnRollback { text: Some(text.clone()), drafts, optimistic: true };
			self.dispatch_turn(app, chat_id, ChatInput::Text { text, attachments, about: None }, rollback, cx);
			return;
		}

		// New chat: create the talk chat first on the chosen model and effort, then navigate and start Turn 1.
		let title_seed = if text.is_empty() {
			drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "New chat".to_owned())
		} else {
			text.clone()
		};
		let next = self.next_chat().cloned().unwrap_or_default();
		let model = next.model.as_deref().map(str::to_owned);
		let effort = next.effort.map(|level| level.map(String::from));
		let space = self.new_chat_space_id(cx);
		self.sending = true;
		self.failure = None;
		cx.notify();

		self._send = bridge::read(
			cx,
			"ask-create-chat",
			move || create_talk_chat(&app, &title_seed, model.as_deref(), effort.as_ref().map(Option::as_deref), space.as_deref()),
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
						(page.chat_model, page.chat_effort) = (page.active_model_id(), page.active_effort());
						page.chat_id = Some(new_id.clone());
						page.spend_next_chat(cx);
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
			let (agent, model) = (self.health.agent.clone(), self.next_model());
			if let Read::Ready(list) = &mut self.chats {
				list.insert(0, TalkChatSummary { id: new_id.clone(), title, updated_at: gs_base::clock::now_ms(), agent, model, space_id: None, running: false, asking: false });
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
		self.desk = Some(AskDesk { live: true, cause: Some(TurnCause::Talk), steps: Vec::new(), approvals: Vec::new() });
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
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"ask-stop",
			move || abort_turn(&app, &id),
			|_, result, _| {
				if let Err(why) = result {
					eprintln!("[ask] abort_turn failed: {why}");
				}
			},
		);
		task.detach();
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

	pub(super) fn save_chat_effort(&mut self, chat_id: SharedString, level: Option<SharedString>, cx: &mut Context<Self>) {
		let level = level.map(String::from);
		self.save_chat_pick("ask-set-effort", "Couldn't change the effort. Try again.", move |app| set_talk_effort(app, &chat_id, level.as_deref()), cx);
	}

	pub(super) fn save_chat_model(&mut self, chat_id: SharedString, model: SharedString, cx: &mut Context<Self>) {
		self.save_chat_pick("ask-set-model", "Couldn't change the model. Try again.", move |app| set_talk_model(app, &chat_id, &model), cx);
	}

	/// Saves one of the open chat's own picks; a refusal shows `failed` on the page.
	fn save_chat_pick(&mut self, label: &'static str, failed: &'static str, save: impl FnOnce(&gs_services::App) -> Result<(), String> + Send + 'static, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let task = bridge::read(cx, label, move || save(&app), move |page, result, cx| {
			if let Ok(Err(why)) | Err(why) = result {
				eprintln!("[ask] {label} failed: {why}");
				page.failure = Some(FailLine::said(failed));
				cx.notify();
			}
		});
		task.detach();
	}

	/// Attaches to the live `TurnHandle` for `chat_id` and streams assistant text into `TeacherText`.
	pub(super) fn attach_live_stream(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.stream_chat.as_ref() == Some(&chat_id) {
			return;
		}
		self.stream_chat = Some(chat_id.clone());
		let id = chat_id.to_string();
		self._stream = cx.spawn(async move |page, cx| {
			let handle = match running_turn(&app, &id) {
				Some(handle) => Some(handle),
				None => gs_base::tasks::spawn("ask-attach", async move { attach_turn(&app, &id).await }).await.ok().flatten(),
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
						match event {
							StreamEvent::MessageUpdate(full) => {
								page.push_stream_text(&full, cx);
								true
							}
							StreamEvent::MessageEnd(full) => {
								page.push_stream_text(&full, cx);
								page.close_stream(cx);
								true
							}
							StreamEvent::Error(why) => {
								page.failure = Some(talk_error(&why));
								page.close_stream(cx);
								cx.notify();
								false
							}
							StreamEvent::Done => {
								page.close_stream(cx);
								false
							}
						}
					})
					.unwrap_or(false);
				if !keep_going {
					break;
				}
			}
			let _ = page.update(cx, |page, cx| {
				if page.stream_chat.as_ref() == Some(&chat_id) {
					page.close_stream(cx);
					page.stream_chat = None;
				}
			});
		});
	}

	fn push_stream_text(&mut self, full: &str, cx: &mut Context<Self>) {
		if full.is_empty() {
			return;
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
			let fresh = self.new_passage(full, cx);
			if let Some(AskThreadItem::Teacher { text }) = self.thread.last_mut() {
				*text = fresh.clone();
			} else {
				self.thread.push(AskThreadItem::Teacher { text: fresh.clone() });
			}
			self.stream_passage = Some((fresh, full.to_owned()));
			self.follow_end();
			cx.notify();
			return;
		}
		let passage = self.new_passage(full, cx);
		self.thread.push(AskThreadItem::Teacher { text: passage.clone() });
		self.stream_passage = Some((passage, full.to_owned()));
		self.follow_end();
		cx.notify();
	}

	pub(super) fn close_stream(&mut self, cx: &mut Context<Self>) {
		let Some((passage, _)) = self.stream_passage.take() else { return };
		passage.update(cx, TeacherText::finish);
	}
}
