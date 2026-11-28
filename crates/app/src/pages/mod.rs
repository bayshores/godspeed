//! Page state, with no look in it.

pub(crate) mod activity;
pub(crate) mod home;
pub(crate) mod home_next;
pub(crate) mod lesson;
mod lesson_play;
pub(crate) mod lesson_state;
pub(crate) mod progress;
mod progress_parts;

use gpui_kit::SharedString;

/// Where the window is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
	Home,
	/// The teacher's chats, where a question is typed.
	Ask,
	/// One of a space's pages.
	Space { id: SharedString, page: SpacePage },
	/// The recorded lesson, opened from a space or from none.
	Lesson(Option<SharedString>),
	/// A place the trial leaves out, by the name of the control that leads there, or of the file a
	/// source mark opens.
	Outside(SharedString),
}

/// A space's pages, in the order of their tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpacePage {
	Progress,
	Files,
	Deadlines,
	Graph,
}

impl SpacePage {
	pub(crate) const ALL: [SpacePage; 4] = [SpacePage::Progress, SpacePage::Files, SpacePage::Deadlines, SpacePage::Graph];

	pub(crate) fn name(self) -> &'static str {
		match self {
			SpacePage::Progress => "Progress",
			SpacePage::Files => "Files",
			SpacePage::Deadlines => "Deadlines",
			SpacePage::Graph => "Graph",
		}
	}
}
