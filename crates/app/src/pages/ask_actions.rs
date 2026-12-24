//! Overview composer actions: space scoping and starting a unified chat (`Send` / `Study file` /
//! Enter / Cmd+Enter / a pick from Ideas).

use gpui_kit::{Context, SharedString};
use gs_base::text::trim_message;
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_services::turns::lessons::create_chat;

use super::ask::AskPage;
use super::lesson_sent::Held;
use crate::bridge;
use crate::records::lesson_start::FirstLine;
use crate::records::send::NOT_SENT;

impl AskPage {
	/// Creates a unified chat from the overview composer (`Send` / `Study file` key, Enter, or
	/// Cmd+Enter), clears the composer, opens the chat on `LessonPage`, and starts Turn 1 with the
	/// typed text, attachments, and any open file context.
	pub(crate) fn submit_box(&mut self, cx: &mut Context<Self>) {
		if !self.health.askable || self.sending() || self.writing.read(cx).is_loading_files() {
			return;
		}
		if self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			return;
		}
		let typed = trim_message(&self.writing.read(cx).text(cx)).to_owned();
		let drafts = self.writing.update(cx, |box_, cx| box_.take_drafts(cx));
		if typed.is_empty() && drafts.is_empty() {
			if let Some((_, file_id)) = &self.inline_file {
				let space = self.new_chat_space_id(cx).map(SharedString::from);
				let fid = file_id.to_string();
				if let Some(frame) = self.frame.upgrade() {
					cx.defer(move |cx| frame.update(cx, |frame, cx| frame.start_files_lesson(space, vec![fid], None, cx)));
				}
			}
			return;
		}
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		let words = (!typed.is_empty()).then(|| typed.clone());
		if self.inline_file.is_some() && self.inline_file_name(cx).is_none() {
			eprintln!("[ask] the open file's name is not read yet, so the message goes without it");
		}
		let (title_seed, prompt) = if typed.is_empty() && !drafts.is_empty() {
			let seed = drafts.first().map(|d| d.attachment.name.clone()).unwrap_or_else(|| "New chat".to_owned());
			let prompt = self.inline_file_name(cx).map(|file_name| format!("Help me study {file_name}")).unwrap_or_default();
			(seed, prompt)
		} else if let Some(file_name) = self.inline_file_name(cx) {
			let combined = format!("{typed} (about {file_name})");
			(combined.clone(), combined)
		} else {
			(typed.clone(), typed)
		};
		self.create_and_open_chat(title_seed, FirstLine::Typed(prompt), Held { words, files: drafts, ..Held::default() }, cx);
	}

	/// Starts a chat named `title` that opens with a pick from Ideas, and opens it on `LessonPage`;
	/// the words in the box stay. Send's gate holds it: while the teacher is not connected, the
	/// connect step shows over the box.
	pub(crate) fn send_idea(&mut self, pick: IdeaPick, on: IdeaOn, title: SharedString, cx: &mut Context<Self>) {
		if !self.health.askable {
			return;
		}
		// Ideas is inactive while a chat starts, so only a press that raced it lands here.
		if self.sending() || self.frame.upgrade().is_some_and(|frame| frame.read(cx).lesson_start_busy()) {
			self.send_error = Some(NOT_SENT.into());
			cx.notify();
			return;
		}
		self.create_and_open_chat(title.to_string(), FirstLine::Idea(pick, on), Held::default(), cx);
	}

	/// Makes the chat and opens it with what the send took out of the box, `held`. When it cannot be
	/// made, `held` goes back in the box, ahead of what was added since.
	fn create_and_open_chat(&mut self, title_seed: String, first: FirstLine, held: Held, cx: &mut Context<Self>) {
		let space = self.new_chat_space_id(cx);
		let space_shared = space.clone().map(SharedString::from);
		let sent_from = self.quick_check.loaded_space.clone();
		self.send_error = None;

		let Some(app) = self.app.clone() else {
			self.persist_draft(cx);
			self.open_made_chat(space_shared, "chat_local".to_owned(), first, held, cx);
			cx.notify();
			return;
		};

		self.sending = Some(held);
		self.persist_draft(cx);
		cx.notify();
		self._send = bridge::read(
			cx,
			"create-chat",
			move || create_chat(&app, &title_seed, space.as_deref()),
			move |page, result, cx| {
				// The window closed meanwhile, and what was sent waits for the next one.
				let Some(held) = page.sending.take() else { return };
				let made = match result.and_then(|r| r) {
					Ok(Ok(chat)) => match chat["id"].str_or_empty() {
						"" => Err(("the new chat has no id".to_owned(), NOT_SENT.into())),
						id => Ok(id.to_owned()),
					},
					// The space was closed or deleted meanwhile: the learner reads why.
					Ok(Err(refused)) => Err((refused.error.to_owned(), SharedString::from(refused.error))),
					Err(why) => Err((why, NOT_SENT.into())),
				};
				match made {
					Ok(chat_id) => {
						page.persist_draft(cx);
						page.open_made_chat(space_shared, chat_id, first, held, cx);
					}
					Err((why, shown)) => {
						eprintln!("[ask] couldn't create chat: {why}");
						// A box that moved to another space meanwhile is not told about this one.
						let shown = (page.quick_check.loaded_space == sent_from).then_some(shown);
						page.put_sent_back(held, shown, cx);
					}
				}
				cx.notify();
			},
		);
	}

	fn open_made_chat(&self, space: Option<SharedString>, chat_id: String, first: FirstLine, held: Held, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.open_started_chat(space, chat_id, Some(first), held.files, cx));
			});
		}
	}

	/// Puts what a send that made no chat `held` back in the box, and says `why` under it.
	fn put_sent_back(&mut self, held: Held, why: Option<SharedString>, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| {
			if let Some(words) = held.words {
				box_.put_words_back(words, cx);
			}
			box_.restore_drafts(held.files, cx);
		});
		self.persist_draft(cx);
		self.sync_writing_box(cx);
		if why.is_some() {
			// Files put back count as a change of the box, which takes a failed send's line away, so
			// the line comes after it.
			let page = cx.entity();
			cx.defer(move |cx| {
				page.update(cx, |page, cx| {
					page.send_error = why;
					cx.notify();
				});
			});
		}
	}
}
