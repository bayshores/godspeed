//! Immutable per-frame view model of the overview composer (`AskModel`), computed from `AskPage`
//! and `Feed`.

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, SharedString};
use gs_services::app::agent_models::Model;

use super::ask::AskPage;
use crate::derive::ideas::{IdeaFacts, IdeaGroup, everything};
use crate::derive::settings_agent::AgentHealthSummary;
use crate::pages::home::{SpaceRef, open_refs};
use crate::records::feed::Feed;
use crate::records::lesson_start::LessonStartState;
use crate::writing::WritingBox;

/// Immutable snapshot of overview composer and quick-check state for one render.
pub(crate) struct AskModel {
	pub(crate) ask: Entity<AskPage>,
	pub(crate) send_error: Option<SharedString>,
	pub(crate) lesson_error: Option<SharedString>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	pub(crate) study_file_only: bool,
	pub(crate) models: Vec<Model>,
	pub(crate) current_model_id: Option<SharedString>,
	pub(crate) current_effort: Option<SharedString>,
	pub(crate) quick_check_open: bool,
	pub(crate) all_ideas: Vec<IdeaGroup>,
	pub(crate) health: AgentHealthSummary,
	pub(crate) setup_busy: bool,
	pub(crate) setup_error: Option<SharedString>,
	pub(crate) login_code_input: Entity<InputState>,
	/// Open spaces, for the Home composer space picker.
	pub(crate) open: Vec<SpaceRef>,
	/// The space a new chat is about: the picked one, the open Space page, or None ("No space") on Home.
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
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let deadlines = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let open = open_refs(data);
		let space = new_chat_space(page.space.as_ref(), active_space, &open).cloned();
		let space_id = space.as_ref().map(|space| &space.id);
		let space_files = space_id.and_then(|id| data.progress.get(id)).and_then(|r| r.ready()).map_or(0, |p| p.files);
		let facts = IdeaFacts::from_feed(spaces, space_id, space_files, deadlines, page.notes_folder);
		let all_ideas = everything(&facts);

		let agent_models = &data.models;
		let current_model_id = agent_models.default_model.clone();
		let current_effort = agent_models.default_effort.clone();

		let writing = page.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let lesson_busy = start.busy_on.is_some();
		let lesson_error = start.error.clone();
		let has_file_target = has_files || page.inline_file.is_some();
		let can_send = !loading_files && page.health.askable && !page.sending && !lesson_busy && (has_text || has_file_target);
		let study_file_only = !has_text && has_file_target;

		let setup = page.setup.read(cx);
		AskModel {
			ask,
			send_error: page.send_error.clone(),
			lesson_error,
			writing: page.writing.clone(),
			can_send,
			study_file_only,
			models: agent_models.models.clone(),
			current_model_id,
			current_effort,
			quick_check_open: page.quick_check.open && page.quick_check.current().is_some(),
			all_ideas,
			health: page.health.clone(),
			setup_busy: setup.busy,
			setup_error: setup.error.clone(),
			login_code_input: setup.code_input.clone(),
			open,
			space,
		}
	}
}

/// The space a new chat is about: the one picked by the learner (`Some(None)` is "No space"),
/// `active_space` when on a Space (`Some(id)`), or `None` ("No space") on Home (`None`).
pub(crate) fn new_chat_space<'a>(picked: Option<&Option<SharedString>>, active_space: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	let named = |id: &SharedString| open.iter().find(|space| &space.id == id);
	match picked {
		Some(picked) => picked.as_ref().and_then(named),
		None => active_space.and_then(named),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn space(id: &str) -> SpaceRef {
		SpaceRef { id: id.into(), name: id.into(), color_index: 0 }
	}

	#[test]
	fn a_new_chat_defaults_to_no_space_on_home_and_to_active_space_in_a_space() {
		let open = [space("a"), space("b")];
		let (a, b, gone) = (SharedString::from("a"), SharedString::from("b"), SharedString::from("gone"));
		let id = |found: Option<&SpaceRef>| found.map(|space| space.id.to_string());
		assert_eq!(id(new_chat_space(None, None, &open)), None, "Home defaults to No space");
		assert_eq!(id(new_chat_space(None, Some(&a), &open)), Some("a".to_owned()), "Space defaults to itself");
		assert_eq!(id(new_chat_space(None, Some(&gone), &open)), None);
		assert_eq!(id(new_chat_space(Some(&Some(b.clone())), None, &open)), Some("b".to_owned()), "Home honors explicit space pick");
		assert_eq!(id(new_chat_space(Some(&Some(b.clone())), Some(&a), &open)), Some("b".to_owned()));
		assert_eq!(id(new_chat_space(Some(&None), Some(&a), &open)), None, "Explicit No space overrides active space");
		assert_eq!(id(new_chat_space(Some(&Some(gone)), Some(&a), &open)), None);
	}
}
