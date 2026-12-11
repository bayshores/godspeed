//! A picked Ideas row that starts what a page's own key starts: a deadline's or a file's lesson, or
//! a mock, through the same calls those keys make. A deadline's mock keys call `take_deadline_mock`
//! here too.

use gpui_kit::{Context, SharedString, Window};

use super::Frame;
use crate::bridge;
use crate::derive::ideas::Start;
use crate::kit::notice::NoticeSpec;
use crate::pages::{Place, SpacePage};
use crate::records::deadlines_page::open_mock_id;

impl Frame {
	/// Starts `start`, as the key that starts it elsewhere does.
	pub(crate) fn start_idea(&mut self, start: Start, window: &mut Window, cx: &mut Context<Self>) {
		match start {
			Start::Study { space, deadline, homework } => self.start_deadline_lesson(space, deadline, homework, cx),
			Start::StudyFile { space, file } => self.start_files_lesson(space, vec![file.to_string()], None, cx),
			Start::Mock { space, deadline: Some(deadline) } => self.take_deadline_mock(space, deadline, None, cx),
			// The space's page holds the space's mock dialog, and goes on with its unfinished mock.
			Start::Mock { space, deadline: None } => {
				self.go(Place::Space { id: space, page: SpacePage::Progress }, cx);
				self.progress.update(cx, |progress, cx| progress.open_take_mock(window, cx));
			}
		}
	}

	/// A deadline's mock, from its page's key or an Ideas row: the deadline's unfinished mock when
	/// there is one, else the mock's choices on the deadline's page. `open` is that unfinished mock
	/// when the caller already holds the deadline's mocks, as its page does (`Some(None)`: none
	/// waits). With `None` the mocks are read first, and when they cannot be read, no new one is
	/// offered over one that may wait.
	pub(crate) fn take_deadline_mock(&mut self, space: SharedString, deadline: SharedString, open: Option<Option<SharedString>>, cx: &mut Context<Self>) {
		if let Some(open) = open {
			return self.go_on_with_mock(space, deadline, open, cx);
		}
		let Some(app) = self.app.clone() else { return self.open_mock_choices(deadline, cx) };
		let (space_id, deadline_id) = (space.to_string(), deadline.to_string());
		bridge::read(cx, "deadline-mock", move || open_mock_id(&app, &space_id, Some(&deadline_id)), move |frame, result, cx| match result.and_then(|read| read) {
			Ok(open) => frame.go_on_with_mock(space, deadline, open.map(SharedString::from), cx),
			Err(why) => {
				eprintln!("[deadline-mock] cannot read the mocks of deadline {deadline}: {why}");
				frame.mocks_unread(cx);
			}
		})
		.detach();
	}

	/// Says that a mock key could not read whether a mock waits.
	pub(crate) fn mocks_unread(&mut self, cx: &mut Context<Self>) {
		self.notify_notice(NoticeSpec { space_color: None, words: "Couldn't read your mocks. Try again.".into(), error: true, undo: None }, cx);
	}

	/// The deadline's unfinished mock `open`, else the mock's choices.
	fn go_on_with_mock(&mut self, space: SharedString, deadline: SharedString, open: Option<SharedString>, cx: &mut Context<Self>) {
		match open {
			Some(mock) => self.go(Place::Mock { space, mock }, cx),
			None => self.open_mock_choices(deadline, cx),
		}
	}

	fn open_mock_choices(&mut self, deadline: SharedString, cx: &mut Context<Self>) {
		// On the deadline's own page the key keeps its focus.
		let page = Place::Deadline(deadline);
		if *self.place.shown() != page {
			self.go(page, cx);
		}
		self.deadline_detail.update(cx, |detail, cx| detail.open_mock_box(cx));
	}
}
