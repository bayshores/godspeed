//! Page state, with no look in it.

pub(crate) mod activity;
pub(crate) mod ask;
pub(crate) mod ask_next;
mod ask_stream;
pub(crate) mod cheat_sheet;
mod cheat_sheet_actions;
pub(crate) mod cheat_sheet_canvas;
pub(crate) mod deadline_detail;
pub(crate) mod deadline_dialog_state;
pub(crate) mod deadlines;
pub(crate) mod file_tree;
pub(crate) mod files;
pub(crate) mod files_cache;
pub(crate) mod files_state;
mod files_tree;
pub(crate) mod graph;
mod graph_camera;
mod graph_drag;
pub(crate) mod graph_keys;
mod graph_actions;
pub(crate) mod home;
pub(crate) mod home_next;
pub(crate) mod lesson;
mod lesson_actions;
mod lesson_approvals;
mod lesson_drafts;
mod lesson_find;
mod lesson_input;
pub(crate) mod lesson_next;
pub(crate) mod lesson_homework;
pub(crate) mod lesson_panels;
mod lesson_review;
mod lesson_stream;
mod lesson_turns;
mod live_stream;
pub(crate) mod lesson_state;
pub(crate) mod mock;
mod mock_actions;
pub(crate) mod onboarding;
pub(crate) mod progress;
pub(crate) mod progress_actions;
mod progress_parts;
pub(crate) mod settings;
pub(crate) mod settings_instructions;
pub(crate) mod settings_plugins;
pub(crate) mod settings_teacher;
pub(crate) mod settings_teaching;
pub(crate) mod space_dialog;
pub(crate) mod study;

use gpui_kit::SharedString;

/// Where the window is: every page of today's app (`docs/features.md`), built or not yet, but the
/// first launch's Welcome and Onboarding, which today's app shows over every page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
	Home,
	/// The dedicated Study start page (`/new`).
	Study,
	/// The teacher's chats, where a question is typed (`None` for a new chat, `Some(id)` for a saved one).
	Ask(Option<SharedString>),
	Settings,
	/// One of a space's pages.
	Space { id: SharedString, page: SpacePage },
	/// A plugin's tab in a space, by the plugin's id.
	Plugin { space: SharedString, plugin: SharedString },
	/// A space's page for the lessons with no space, which have only Progress and the Graph: an
	/// opened page with no space leads there.
	NoSpace(SpacePage),
	/// A deadline's own page, by its id.
	Deadline(SharedString),
	/// A deadline's cheat sheet, by the deadline's id.
	CheatSheet(SharedString),
	/// A mock exam, by its space and its own id.
	Mock { space: SharedString, mock: SharedString },
	/// A lesson, by its chat id.
	SavedLesson(SharedString),
	/// An address that leads to no page.
	Gone(SharedString),
}

impl Place {
	/// Its name over its page, as the window's title names it in today's app.
	pub(crate) fn name(&self) -> SharedString {
		let name = match self {
			Place::Home => "Home",
			Place::Study => "Study",
			Place::Ask(_) => "Ask",
			Place::Settings => "Settings",
			Place::Space { page, .. } | Place::NoSpace(page) => page.name(),
			Place::Plugin { plugin, .. } => return plugin.clone(),
			Place::Deadline(_) => "Deadline",
			Place::CheatSheet(_) => "Cheat sheet",
			Place::Mock { .. } => "Mock",
			Place::SavedLesson(_) => "Lesson",
			Place::Gone(_) => GONE,
		};
		name.into()
	}

	/// The space whose page it is, which must stay open for the page to stay.
	pub(crate) fn space(&self) -> Option<&SharedString> {
		match self {
			Place::Space { id: space, .. } | Place::Plugin { space, .. } | Place::Mock { space, .. } => Some(space),
			_ => None,
		}
	}
}

/// What a page that is gone says, as today's app says it.
pub(crate) const GONE: &str = "This page doesn't exist.";

/// A space's pages, in the order of their tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpacePage {
	Progress,
	Files,
	Graph,
	Deadlines,
}

impl SpacePage {
	pub(crate) const ALL: [SpacePage; 4] = [SpacePage::Progress, SpacePage::Files, SpacePage::Graph, SpacePage::Deadlines];

	pub(crate) fn name(self) -> &'static str {
		match self {
			SpacePage::Progress => "Progress",
			SpacePage::Files => "Files",
			SpacePage::Deadlines => "Deadlines",
			SpacePage::Graph => "Graph",
		}
	}
}
