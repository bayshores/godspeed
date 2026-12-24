//! What a closed window leaves for the window opened next: the files waiting in its boxes, those
//! picked for a box since, the words for what was refused since, the results of space checks the
//! learner had not answered, what waited in the teacher's sheet, and what the services did since
//! that the learner must hear. On the Mac the app runs on with no window, and an open file picker
//! stays.
//! No draft holds these files, and nothing kept here is written to disk.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, Context, Global, SharedString, Task};
use gs_base::events::{Event, EventKind};

use super::Frame;
use super::window::main_window;
use crate::derive::activity::{ChatSummary, keep_ended};
use crate::derive::space_dialog::SpaceCheckCard;
use crate::kit::notice::NoticeSpec;
use crate::kit::space_check::SpaceCheckMode;
use crate::pages::activity::UnsentAsk;
use crate::pages::ask::{AskPage, ask_draft_key};
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_sent;
use crate::records::activity::{ActivitySnapshot, read_activity_snapshot};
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
	/// What the teacher's sheet held as the window closed. None for a window that is still open.
	sheet: Option<KeptSheet>,
	/// The rules saved, the files gone and the space checks ended that no window has told yet.
	missed: Vec<Event>,
	/// Hears those, from the window's close until the next one opens.
	_listening: Option<Task<()>>,
}

impl Global for KeptFiles {}

/// The chats and lessons the teacher's sheet knew, those of them the learner has yet to open, and
/// the asks that did not go through. The next window's first read is compared with these, so it
/// lists what ended since and nothing the learner has read.
struct KeptSheet {
	talks: Vec<ChatSummary>,
	lessons: Vec<ChatSummary>,
	ended_talks: Vec<SharedString>,
	ended_lessons: Vec<SharedString>,
	/// The chats whose turn ended and that `goes_on` has not looked at since.
	settled: Vec<SharedString>,
	unsent_asks: Vec<UnsentAsk>,
}

impl KeptSheet {
	/// Goes on with the chats as they are `now`, as the sheet of an open window does when a turn ends.
	/// A reply read in a terminal, which may close before the next window opens, is not kept.
	fn goes_on(&mut self, now: ActivitySnapshot) {
		let settled = std::mem::take(&mut self.settled);
		self.ended_talks = keep_ended(&self.ended_talks, &self.talks, &now.talks, &settled, None);
		self.ended_lessons = keep_ended(&self.ended_lessons, &self.lessons, &now.lessons, &settled, None);
		(self.talks, self.lessons) = (now.talks, now.lessons);
	}
}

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

/// How many replies the sheet kept for the next window lists, for the frame's own tests.
#[cfg(all(test, target_os = "macos"))]
pub(super) fn replies_kept(cx: &App) -> Option<usize> {
	cx.try_global::<KeptFiles>()?.sheet.as_ref().map(|sheet| sheet.ended_talks.len() + sheet.ended_lessons.len())
}

impl Frame {
	/// Keeps the files waiting in this window's boxes as it closes, the results of space checks the
	/// learner has not undone, what waits in the teacher's sheet, and what this window still held to
	/// tell. An undo under way runs to its end without the window.
	pub(super) fn keep_waiting_files(&mut self, cx: &mut Context<Self>) {
		let chats = self.lesson.update(cx, LessonPage::take_all_files);
		let ask = self.ask_page.update(cx, AskPage::take_files);
		let mut checks = std::mem::take(&mut self.corner.space_checks);
		checks.retain(|(_, mode)| matches!(mode, SpaceCheckMode::Ready | SpaceCheckMode::Error(_)));
		let held = std::mem::take(&mut self.service_notices.held);
		let live = &self.activity_live;
		let sheet = KeptSheet {
			talks: live.snapshot.talks.clone(),
			lessons: live.snapshot.lessons.clone(),
			ended_talks: live.ended_talks.clone(),
			ended_lessons: live.ended_lessons.clone(),
			settled: live.pending_settled.clone(),
			unsent_asks: live.unsent_asks.clone(),
		};
		let kept = cx.default_global::<KeptFiles>();
		(kept.chats, kept.ask, kept.checks, kept.sheet, kept.missed) = (chats, ask, checks, Some(sheet), held);
		let Some(app) = self.app.clone() else { return };
		let mut events = app.events.subscribe();
		let listening = App::spawn(cx, async move |cx| {
			while let Some(event) = events.recv().await {
				match event.kind {
					EventKind::RulesChanged | EventKind::FilesRemoved | EventKind::SpaceChecked => cx.update(|cx| cx.default_global::<KeptFiles>().missed.push(event)),
					EventKind::TurnSettled => {
						let chat = SharedString::from(event.payload["chatId"].str_or_empty().to_owned());
						cx.update(|cx| cx.default_global::<KeptFiles>().sheet.as_mut().map(|sheet| sheet.settled.push(chat)));
						let app = app.clone();
						let now = cx.background_executor().spawn(async move { read_activity_snapshot(&app) }).await;
						cx.update(|cx| cx.default_global::<KeptFiles>().sheet.as_mut().map(|sheet| sheet.goes_on(now)));
					}
					_ => {}
				}
			}
		});
		cx.default_global::<KeptFiles>()._listening = Some(listening);
	}

	/// Puts the files a closed window kept into this one's boxes, and what was sent from it and
	/// refused since, shows the results of space checks it kept, goes on with its teacher's sheet,
	/// and says what else was refused.
	pub(super) fn take_kept_files(&mut self, cx: &mut Context<Self>) {
		let KeptFiles { chats, ask, refused, checks, sheet, missed, .. } = std::mem::take(cx.default_global::<KeptFiles>());
		self.lesson.update(cx, |lesson, cx| lesson.hold_files(chats, cx));
		if !ask.is_empty() {
			let saved = self.lesson_draft(&ask_draft_key());
			self.ask_page.update(cx, |page, cx| page.put_files_back(saved, ask, cx));
		}
		self.corner.space_checks.extend(checks);
		if let Some(sheet) = sheet {
			let live = &mut self.activity_live;
			(live.snapshot.talks, live.snapshot.lessons) = (sheet.talks, sheet.lessons);
			(live.ended_talks, live.ended_lessons, live.unsent_asks) = (sheet.ended_talks, sheet.ended_lessons, sheet.unsent_asks);
			live.pending_settled.extend(sheet.settled);
		}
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
