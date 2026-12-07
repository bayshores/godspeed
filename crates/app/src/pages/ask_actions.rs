//! Overview composer actions: space scoping, starting a plain chat (`Ask` / Enter / starter idea),
//! and starting an interactive lesson (`Study`).

use gpui_kit::{Context, SharedString};
use gs_services::turns::lessons::create_chat;

use super::ask::AskPage;
use crate::bridge;
use crate::records::send::NOT_SENT;
use crate::writing::attachments::DraftAttachment;

/// Action state owned by `AskPage`.
#[derive(Default)]
pub(crate) struct AskActions {
	pub(crate) pending_lesson_drafts: Vec<DraftAttachment>,
}

impl AskPage {
	/// Pre-selects a space in the composer.
	pub(crate) fn scope_to_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.space = Some(space);
		cx.notify();
	}

	/// Creates a plain chat from the overview composer (`Ask` key or Enter), clears the composer,
	/// opens the chat on `LessonPage`, and starts Turn 1 with the typed text and attachments.
	pub(crate) fn submit_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			return;
		}
		let typed = self.writing.read(cx).text(cx).trim().to_owned();
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		if typed.is_empty() && drafts.is_empty() {
			return;
		}
		let (title_seed, prompt) = if typed.is_empty() {
			let seed = drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "New chat".to_owned());
			(seed, String::new())
		} else if let Some((_, ref file_name)) = self.inline_file {
			let combined = format!("{typed} (about {file_name})");
			(combined.clone(), combined)
		} else {
			(typed.clone(), typed)
		};
		self.create_and_open_chat(title_seed, prompt, drafts, true, cx);
	}

	/// Creates a plain chat from a starter idea or suggestion chip and opens it on `LessonPage`.
	pub(crate) fn send_line(&mut self, line: SharedString, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			return;
		}
		let text = line.trim().to_owned();
		if text.is_empty() {
			return;
		}
		self.create_and_open_chat(text.clone(), text, Vec::new(), false, cx);
	}

	fn create_and_open_chat(&mut self, title_seed: String, prompt: String, drafts: Vec<DraftAttachment>, clear_box: bool, cx: &mut Context<Self>) {
		let space = self.new_chat_space_id(cx);
		let space_shared = space.clone().map(SharedString::from);
		self.send_error = None;

		let Some(app) = self.app.clone() else {
			if clear_box {
				self.writing.update(cx, |box_, cx| box_.clear(cx));
				self.persist_draft(cx);
			}
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| {
					frame.update(cx, |frame, cx| frame.open_started_chat(space_shared, "chat_local".to_owned(), Some(prompt), drafts, cx));
				});
			}
			cx.notify();
			return;
		};

		self.sending = true;
		cx.notify();
		self._send = bridge::read(
			cx,
			"create-chat",
			move || create_chat(&app, &title_seed, space.as_deref()),
			move |page, result, cx| {
				page.sending = false;
				match result.and_then(|r| r) {
					Ok(chat) => {
						let chat_id = chat["id"].str_or_empty().to_owned();
						if chat_id.is_empty() {
							if !drafts.is_empty() {
								page.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
							}
							page.send_error = Some(NOT_SENT.into());
							cx.notify();
							return;
						}
						if clear_box {
							page.writing.update(cx, |box_, cx| box_.clear(cx));
							page.persist_draft(cx);
						}
						if let Some(frame) = page.frame.upgrade() {
							cx.defer(move |cx| {
								frame.update(cx, |frame, cx| frame.open_started_chat(space_shared, chat_id, Some(prompt), drafts, cx));
							});
						}
					}
					Err(why) => {
						eprintln!("[ask] couldn't create chat: {why}");
						if !drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
						}
						page.send_error = Some(NOT_SENT.into());
					}
				}
				cx.notify();
			},
		);
	}

	/// Starts an interactive `Study` Lesson immediately from the composer (with typed text,
	/// attachments, inline file, and selected space).
	pub(crate) fn start_lesson_from_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			return;
		}
		let typed = self.writing.read(cx).text(cx).trim().to_owned();
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		let space = self.new_chat_space_id(cx).map(SharedString::from);
		if typed.is_empty() && drafts.is_empty() {
			if let Some((file_id, _)) = self.inline_file.clone()
				&& let Some(frame) = self.frame.upgrade()
			{
				cx.defer(move |cx| {
					frame.update(cx, |frame, cx| frame.start_files_lesson(space, vec![file_id.to_string()], None, cx));
				});
				cx.notify();
			}
			return;
		}
		let title = if typed.is_empty() {
			drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "Study session".to_owned())
		} else if let Some((_, ref file_name)) = self.inline_file {
			format!("{typed} (about {file_name})")
		} else {
			typed
		};
		let lesson_drafts = drafts.clone();
		self.actions.pending_lesson_drafts = drafts;
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.study_topic_with(space, title, Vec::new(), lesson_drafts, cx));
			});
		}
		cx.notify();
	}

	/// Clears the composer once a started Lesson opens.
	pub(crate) fn clear_after_lesson_start(&mut self, cx: &mut Context<Self>) {
		self.actions.pending_lesson_drafts.clear();
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.persist_draft(cx);
		cx.notify();
	}

	/// Restores waiting attachments if starting a Lesson from the composer fails or is busy.
	pub(crate) fn restore_pending_lesson_drafts(&mut self, cx: &mut Context<Self>) {
		if !self.actions.pending_lesson_drafts.is_empty() {
			let drafts = std::mem::take(&mut self.actions.pending_lesson_drafts);
			self.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
			cx.notify();
		}
	}
}
