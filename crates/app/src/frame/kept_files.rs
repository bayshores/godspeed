//! The files waiting in the boxes of a window that closed, for the window opened next. On the Mac
//! the app runs on with no window, and no draft holds these files. They are never written to disk.

use std::collections::HashMap;

use gpui_kit::{Context, Global, SharedString};

use super::Frame;
use crate::pages::ask::{AskPage, ask_draft_key};
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_sent;
use crate::writing::attachments::WaitingFiles;

#[derive(Default)]
struct KeptFiles {
	/// Those in the chats' boxes, by chat.
	chats: HashMap<SharedString, WaitingFiles>,
	/// Those in the Ask box, which every space's page shares.
	ask: WaitingFiles,
}

impl Global for KeptFiles {}

impl Frame {
	/// Keeps the files waiting in this window's boxes as it closes.
	pub(super) fn keep_waiting_files(&mut self, cx: &mut Context<Self>) {
		let chats = self.lesson.update(cx, LessonPage::take_all_files);
		let ask = self.ask_page.update(cx, AskPage::take_files);
		cx.set_global(KeptFiles { chats, ask });
	}

	/// Puts the files a closed window kept into this new one's boxes, and what was sent from it and
	/// refused since.
	pub(super) fn take_kept_files(&mut self, cx: &mut Context<Self>) {
		let KeptFiles { chats, ask } = std::mem::take(cx.default_global::<KeptFiles>());
		self.lesson.update(cx, |lesson, _| lesson.hold_files(chats));
		if !ask.is_empty() {
			let saved = self.lesson_draft(&ask_draft_key());
			self.ask_page.update(cx, |page, cx| page.put_files_back(saved, ask, cx));
		}
		// Later, since the drafts and the notice need this frame, which is still being made.
		let lesson = self.lesson.clone();
		cx.defer(move |cx| lesson_sent::give_refused(&lesson, cx));
	}
}
