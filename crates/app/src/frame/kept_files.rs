//! What a closed window leaves for the window opened next: the files waiting in its boxes, those
//! picked for a box since, the words for what was refused since, the results of space checks the
//! learner had not answered, and what the services did since that the learner must hear. On the Mac
//! the app runs on with no window, and an open file picker stays.
//! No draft holds these files, and nothing kept here is written to disk.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, Context, Global, SharedString, Task};
use gs_base::events::{Event, EventKind};

use super::Frame;
use super::window::main_window;
use crate::derive::space_dialog::SpaceCheckCard;
use crate::kit::notice::NoticeSpec;
use crate::kit::space_check::SpaceCheckMode;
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
	/// What to say of the work that was refused while no window was open.
	refused: Vec<SharedString>,
	/// The results of space checks that were up as the window closed.
	checks: Vec<(SpaceCheckCard, SpaceCheckMode)>,
	/// The rules saved, the files gone and the space checks ended that no window has told yet.
	missed: Vec<Event>,
	/// Hears those, from the window's close until the next one opens.
	_listening: Option<Task<()>>,
}

impl Global for KeptFiles {}

/// Takes the files picked for a box whose window closed: the box of `chat`, or the Ask box. They go
/// to the window open now, or wait for the next one.
pub(crate) fn keep_picked(chat: Option<SharedString>, paths: Vec<PathBuf>, cx: &mut App) {
	let kept = cx.default_global::<KeptFiles>();
	let files = match chat {
		Some(chat) => kept.chats.entry(chat).or_default(),
		None => &mut kept.ask,
	};
	files.unread.extend(paths);
	hand_over(cx);
}

/// Says in a notice what was refused, in the window open now or in the next one, for work that can
/// outlive the window it was asked for in. Never call it from inside a window's own update, where
/// that window is not found.
pub(crate) fn say_refused(words: SharedString, cx: &mut App) {
	cx.default_global::<KeptFiles>().refused.push(words);
	hand_over(cx);
}

fn hand_over(cx: &mut App) {
	if let Some((_, frame)) = main_window(cx) {
		frame.update(cx, Frame::take_kept_files);
	}
}

/// How many refusals wait for a window to say them, for the layout checks.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn refusals_waiting(cx: &App) -> usize {
	cx.try_global::<KeptFiles>().map_or(0, |kept| kept.refused.len())
}

impl Frame {
	/// Keeps the files waiting in this window's boxes as it closes, the results of space checks the
	/// learner has not undone, and what this window still held to tell. An undo under way runs to its
	/// end without the window.
	pub(super) fn keep_waiting_files(&mut self, cx: &mut Context<Self>) {
		let chats = self.lesson.update(cx, LessonPage::take_all_files);
		let ask = self.ask_page.update(cx, AskPage::take_files);
		let mut checks = std::mem::take(&mut self.corner.space_checks);
		checks.retain(|(_, mode)| matches!(mode, SpaceCheckMode::Ready | SpaceCheckMode::Error(_)));
		let held = std::mem::take(&mut self.service_notices.held);
		let kept = cx.default_global::<KeptFiles>();
		(kept.chats, kept.ask, kept.checks, kept.missed) = (chats, ask, checks, held);
		let Some(app) = &self.app else { return };
		let mut events = app.events.subscribe();
		let listening = App::spawn(cx, async move |cx| {
			while let Some(event) = events.recv().await {
				if matches!(event.kind, EventKind::RulesChanged | EventKind::FilesRemoved | EventKind::SpaceChecked) {
					cx.update(|cx| cx.default_global::<KeptFiles>().missed.push(event));
				}
			}
		});
		cx.default_global::<KeptFiles>()._listening = Some(listening);
	}

	/// Puts the files a closed window kept into this one's boxes, and what was sent from it and
	/// refused since, shows the results of space checks it kept, and says what else was refused.
	pub(super) fn take_kept_files(&mut self, cx: &mut Context<Self>) {
		let KeptFiles { chats, ask, refused, checks, missed, .. } = std::mem::take(cx.default_global::<KeptFiles>());
		self.lesson.update(cx, |lesson, cx| lesson.hold_files(chats, cx));
		if !ask.is_empty() {
			let saved = self.lesson_draft(&ask_draft_key());
			self.ask_page.update(cx, |page, cx| page.put_files_back(saved, ask, cx));
		}
		self.corner.space_checks.extend(checks);
		for words in refused {
			self.notify_notice(NoticeSpec { space_color: None, words, error: true, key: None }, cx);
		}
		// Later, since the drafts and the notices need this frame, which may still be being made.
		let (lesson, frame) = (self.lesson.clone(), cx.weak_entity());
		cx.defer(move |cx| {
			lesson_sent::give_refused(&lesson, cx);
			let _ = frame.update(cx, |frame, cx| missed.into_iter().for_each(|event| frame.service_event(event, cx)));
		});
	}
}
