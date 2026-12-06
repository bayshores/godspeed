//! Page state, with no look in it.

pub(crate) mod activity;
pub(crate) mod ask;
pub(crate) mod ask_actions;
pub(crate) mod ask_facts;
pub(crate) mod ask_model;
pub(crate) mod ask_quick_check;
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
mod files_nav;
pub(crate) mod files_state;
mod files_tree;
pub(crate) mod graph;
mod graph_camera;
mod graph_drag;
pub(crate) mod graph_keys;
mod graph_actions;
pub(crate) mod home;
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
mod progress_parts;
pub(crate) mod settings;
pub(crate) mod settings_instructions;
pub(crate) mod settings_plugins;
pub(crate) mod settings_teacher;
pub(crate) mod settings_teaching;
pub(crate) mod space_dialog;

use gpui_kit::SharedString;

/// Where the window is: every page of today's app (`docs/features.md`), built or not yet, but the
/// first launch's Welcome and Onboarding, which today's app shows over every page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
	Home,
	/// Unified Study hub (`None` for New Session composer, `Some(id)` for an open quick chat).
	Study(Option<SharedString>),
	Settings,
	/// One of a space's pages.
	Space { id: SharedString, page: SpacePage },
	/// A plugin's tab in a space, by the plugin's id.
	Plugin { space: SharedString, plugin: SharedString },
	/// Global Knowledge Graph for lessons and notes outside any space (`/graph`).
	Graph,
	/// A deadline's own page, by its id.
	Deadline(SharedString),
	/// A deadline's cheat sheet, by the deadline's id.
	CheatSheet(SharedString),
	/// A mock exam, by its space and its own id.
	Mock { space: SharedString, mock: SharedString },
	/// A lesson inside the Study hub, by its chat id.
	SavedLesson(SharedString),
	/// An address that leads to no page.
	Gone(SharedString),
}

impl Place {
	/// The space whose page it is, which must stay open for the page to stay.
	pub(crate) fn space(&self) -> Option<&SharedString> {
		match self {
			Place::Space { id: space, .. } | Place::Plugin { space, .. } | Place::Mock { space, .. } => Some(space),
			_ => None,
		}
	}
}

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

/// Shared expand/collapse state for the `Earlier` session list on Home and Space pages.
#[derive(Default)]
pub(crate) struct EarlierState {
	pub(crate) expanded: bool,
	pub(crate) expanded_at: Option<crate::motion::moment::Moment>,
}

impl EarlierState {
	pub(crate) fn toggle(&mut self, cx: &gpui_kit::App) {
		self.expanded = !self.expanded;
		self.expanded_at = self.expanded.then(|| crate::motion::moment::Moment::now(cx));
	}

	pub(crate) fn reset(&mut self) {
		self.expanded = false;
		self.expanded_at = None;
	}
}
