//! Immutable per-frame view model of the unified composer and quick Talk chat (`AskModel`),
//! computed from `AskPage` and `Feed`.

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, ScrollHandle, SharedString};
use gs_services::app::agent_models::Model;

use super::ask::AskPage;
use crate::derive::ideas::{IdeaFacts, IdeaGroup, everything};
use crate::derive::learner_files::LearnerFile;
use crate::derive::talk::FailLine;
use crate::pages::home::{SpaceRef, open_refs};
use crate::reading::TeacherText;
use crate::records::ask::{AgentHealthSummary, AskDesk};
use crate::records::feed::Feed;
use crate::records::lesson_start::LessonStartState;
use crate::writing::WritingBox;

/// One rendered message block in an active quick-chat thread.
#[derive(Clone)]
pub(crate) enum AskThreadItem {
	You {
		text: SharedString,
		files: Vec<LearnerFile>,
	},
	Teacher {
		text: Entity<TeacherText>,
	},
}

/// Immutable snapshot of composer and quick-chat state for one render.
pub(crate) struct AskModel {
	pub(crate) ask: Entity<AskPage>,
	pub(crate) teacher: SharedString,
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) thread: Vec<AskThreadItem>,
	pub(crate) asks_date: bool,
	pub(crate) running: bool,
	pub(crate) desk: Option<AskDesk>,
	pub(crate) failure: Option<FailLine>,
	pub(crate) lesson_error: Option<SharedString>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	pub(crate) can_study: bool,
	pub(crate) can_ask: bool,
	pub(crate) models: Vec<Model>,
	pub(crate) current_model_id: Option<SharedString>,
	pub(crate) current_effort: Option<SharedString>,
	pub(crate) quick_check_open: bool,
	pub(crate) all_ideas: Vec<IdeaGroup>,
	pub(crate) health: AgentHealthSummary,
	pub(crate) setup_busy: bool,
	pub(crate) setup_error: Option<SharedString>,
	pub(crate) login_code_input: Entity<InputState>,
	pub(crate) thread_scroll: ScrollHandle,
	/// Open spaces, for the Home composer space picker.
	pub(crate) open: Vec<SpaceRef>,
	/// The space a new session is about: the picked one, or else the one whose page was open last.
	pub(crate) space: Option<SpaceRef>,
}

impl AskModel {
	/// Builds the view model from `AskPage` and `Feed` for one frame.
	pub(crate) fn new(
		feed: &Feed,
		ask: Entity<AskPage>,
		active_space: Option<&SharedString>,
		start: &LessonStartState,
		cx: &App,
	) -> AskModel {
		let page = ask.read(cx);
		let data = feed.data();
		let teacher = data.teacher_name();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let deadlines = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let open = open_refs(data);
		let space = if page.chat_id.is_some() {
			page.active_chat_space_id().and_then(|id| open.iter().find(|s| s.id == id)).cloned()
		} else {
			new_chat_space(page.space.as_ref(), active_space, &open).cloned()
		};
		let space_id = space.as_ref().map(|space| &space.id);
		let space_files = space_id.and_then(|id| data.progress.get(id)).and_then(|r| r.ready()).map_or(0, |p| p.files);
		let facts = IdeaFacts::from_feed(spaces, space_id, space_files, deadlines, page.notes_folder);
		let all_ideas = everything(&facts);

		let agent_models = &data.models;
		let current_model_id = if page.chat_id.is_some() {
			page.chat_model.clone()
		} else {
			agent_models.default_model.clone()
		};
		let current_effort = if page.chat_id.is_some() {
			page.chat_effort.clone()
		} else {
			agent_models.default_effort.clone()
		};

		let writing = page.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let lesson_busy = start.busy_on.is_some();
		let lesson_error = start.error.clone();
		let can_ask = !loading_files && page.health.askable && !page.sending && !lesson_busy && (has_text || has_files);
		let can_study = !loading_files && page.health.askable && !page.sending && !lesson_busy && (has_text || has_files || page.inline_file.is_some());
		let can_send = if loading_files {
			false
		} else if page.running && page.chat_id.is_some() {
			page.health.askable && !page.sending && has_text && !has_files
		} else {
			page.health.askable && !page.sending && (has_text || has_files)
		};

		let desk = page.desk.as_ref().filter(|d| d.live || !d.approvals.is_empty() || !d.jobs.is_empty()).cloned();
		let setup = page.setup.read(cx);
		AskModel {
			ask,
			teacher,
			chat_id: page.chat_id.clone(),
			thread: page.thread.clone(),
			asks_date: page.asks_date,
			running: page.running,
			desk,
			failure: page.failure.clone(),
			lesson_error,
			writing: page.writing.clone(),
			can_send,
			can_study,
			can_ask,
			models: agent_models.models.clone(),
			current_model_id,
			current_effort,
			quick_check_open: page.quick_check.open && page.quick_check.current().is_some(),
			all_ideas,
			health: page.health.clone(),
			setup_busy: setup.busy,
			setup_error: setup.error.clone(),
			login_code_input: setup.code_input.clone(),
			thread_scroll: page.thread_scroll.clone(),
			open,
			space,
		}
	}
}

/// The space a new session is about: the one picked on the page (`Some(None)` is "No space"), or
/// else `last` (the space whose page was open last), while it is open.
pub(crate) fn new_chat_space<'a>(picked: Option<&Option<SharedString>>, last: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	let named = |id: &SharedString| open.iter().find(|space| &space.id == id);
	match picked {
		Some(picked) => picked.as_ref().and_then(named),
		None => last.and_then(named),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn space(id: &str) -> SpaceRef {
		SpaceRef { id: id.into(), name: id.into(), color_index: 0 }
	}

	#[test]
	fn a_new_chat_follows_the_last_space_until_the_learner_picks_one_or_no_space() {
		let open = [space("a"), space("b")];
		let (a, b, gone) = (SharedString::from("a"), SharedString::from("b"), SharedString::from("gone"));
		let id = |found: Option<&SpaceRef>| found.map(|space| space.id.to_string());
		assert_eq!(id(new_chat_space(None, Some(&a), &open)), Some("a".to_owned()));
		assert_eq!(id(new_chat_space(None, None, &open)), None);
		assert_eq!(id(new_chat_space(None, Some(&gone), &open)), None);
		assert_eq!(id(new_chat_space(Some(&Some(b.clone())), Some(&a), &open)), Some("b".to_owned()));
		assert_eq!(id(new_chat_space(Some(&None), Some(&a), &open)), None);
		assert_eq!(id(new_chat_space(Some(&Some(gone)), Some(&a), &open)), None);
	}
}
