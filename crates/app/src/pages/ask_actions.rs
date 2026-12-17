//! Overview composer actions: space scoping and starting a unified chat (`Send` / `Study file` /
//! Enter / Cmd+Enter / a pick from Ideas).

use gpui_kit::{Context, SharedString};
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_services::turns::lessons::create_chat;

use super::ask::AskPage;
use crate::bridge;
use crate::records::lesson_start::FirstLine;
use crate::records::send::NOT_SENT;
use crate::writing::attachments::DraftAttachment;

impl AskPage {
	/// Creates a unified chat from the overview composer (`Send` / `Study file` key, Enter, or
	/// Cmd+Enter), clears the composer, opens the chat on `LessonPage`, and starts Turn 1 with the
	/// typed text, attachments, and any open file context.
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
			if let Some((file_id, _)) = &self.inline_file {
				let space = self.new_chat_space_id(cx).map(SharedString::from);
				let fid = file_id.to_string();
				if let Some(frame) = self.frame.upgrade() {
					cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_files_lesson(space, vec![fid], None, cx)));
				}
			}
			return;
		}
		let (title_seed, prompt) = if typed.is_empty() && !drafts.is_empty() {
			let seed = drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "New chat".to_owned());
			let prompt = self.inline_file.as_ref().map(|(_, file_name)| format!("Help me study {file_name}")).unwrap_or_default();
			(seed, prompt)
		} else if let Some((_, ref file_name)) = self.inline_file {
			let combined = format!("{typed} (about {file_name})");
			(combined.clone(), combined)
		} else {
			(typed.clone(), typed)
		};
		self.create_and_open_chat(title_seed, FirstLine::Typed(prompt), drafts, true, cx);
	}

	/// Starts a chat named `title` that opens with a pick from Ideas, and opens it on `LessonPage`;
	/// the words in the box stay. Send's gate holds it: while the teacher is not connected, the
	/// connect step shows over the box.
	pub(crate) fn send_idea(&mut self, pick: IdeaPick, on: IdeaOn, title: SharedString, cx: &mut Context<Self>) {
		if !self.health.askable {
			return;
		}
		// Ideas is inactive while a chat starts, so only a press that raced it lands here.
		if self.sending || self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			self.send_error = Some(NOT_SENT.into());
			cx.notify();
			return;
		}
		self.create_and_open_chat(title.to_string(), FirstLine::Idea(pick, on), Vec::new(), false, cx);
	}

	fn create_and_open_chat(&mut self, title_seed: String, first: FirstLine, drafts: Vec<DraftAttachment>, clear_box: bool, cx: &mut Context<Self>) {
		let space = self.new_chat_space_id(cx);
		let space_shared = space.clone().map(SharedString::from);
		let sent_from = self.quick_check.loaded_space.clone();
		self.send_error = None;

		let Some(app) = self.app.clone() else {
			if clear_box {
				self.writing.update(cx, |box_, cx| box_.clear(cx));
				self.persist_draft(cx);
			}
			if let Some(frame) = self.frame.upgrade() {
				cx.defer(move |cx| {
					frame.update(cx, |frame, cx| frame.open_started_chat(space_shared, "chat_local".to_owned(), Some(first), drafts, cx));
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
				let made = match result.and_then(|r| r) {
					Ok(Ok(chat)) => Ok(chat),
					// The space was closed or deleted meanwhile: the learner reads why.
					Ok(Err(refused)) => Err((refused.error.to_owned(), SharedString::from(refused.error))),
					Err(why) => Err((why, NOT_SENT.into())),
				};
				match made {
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
								frame.update(cx, |frame, cx| frame.open_started_chat(space_shared, chat_id, Some(first), drafts, cx));
							});
						}
					}
					Err((why, shown)) => {
						eprintln!("[ask] couldn't create chat: {why}");
						if !drafts.is_empty() {
							page.writing.update(cx, |box_, cx| box_.restore_drafts(drafts, cx));
						}
						// A box that moved to another space meanwhile is not told about this one.
						if page.quick_check.loaded_space == sent_from {
							page.send_error = Some(shown);
						}
					}
				}
				cx.notify();
			},
		);
	}
}
