//! Immutable per-frame view model of the overview composer (`AskModel`), computed from `AskPage`
//! and `Feed`.

use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, SharedString, WeakEntity};

use super::ask::AskPage;
use crate::derive::ideas::{FileFact, IdeaFacts};
use crate::derive::settings_agent::AgentHealthSummary;
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
use crate::records::agent_models::AgentModels;
use crate::records::spaces::{SpaceRef, open_refs};
use crate::records::feed::Feed;
use crate::records::lesson_start::LessonStartState;
use crate::writing::WritingBox;

/// Immutable snapshot of overview composer and quick-check state for one render.
pub(crate) struct AskModel {
	pub(crate) ask: Entity<AskPage>,
	pub(crate) frame: WeakEntity<Frame>,
	pub(crate) send_error: Option<SharedString>,
	pub(crate) lesson_error: Option<SharedString>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	/// No words, files or open file to send, so Send waits out of sight.
	pub(crate) nothing_to_send: bool,
	pub(crate) study_file_only: bool,
	pub(crate) agent_models: AgentModels,
	pub(crate) quick_check_open: bool,
	/// What Ideas aims at from this Ask box.
	pub(crate) ideas: Rc<IdeaFacts>,
	/// A chat is being started: Ideas waits, inactive in its place.
	pub(crate) ideas_off: bool,
	pub(crate) setup: SetupCard,
	/// The space a new chat is about: the open space page's, while that space is open.
	pub(crate) space: Option<SpaceRef>,
}

/// What the setup card above an Ask box shows.
pub(crate) struct SetupCard {
	pub(crate) ask: Entity<AskPage>,
	/// What this card and the model card change the agent through.
	pub(crate) setup: Entity<AgentSetupState>,
	pub(crate) health: AgentHealthSummary,
	/// The last check found nothing that keeps the agent from running.
	pub(crate) runs: bool,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) code_input: Entity<InputState>,
}

impl SetupCard {
	pub(crate) fn of(ask: Entity<AskPage>, cx: &App) -> SetupCard {
		let page = ask.read(cx);
		let (setup, health) = (page.setup.clone(), page.health.clone());
		let state = setup.read(cx);
		let runs = state.health.as_ref().is_some_and(|health| health.failing.is_none());
		let (busy, error, code_input) = (state.busy, state.error.clone(), state.code_input.clone());
		SetupCard { ask, setup, health, runs, busy, error, code_input }
	}
}

impl AskModel {
	/// Builds the view model from `AskPage` and `Feed` for one frame.
	pub(crate) fn new(
		feed: &Feed,
		ask: Entity<AskPage>,
		active_space: &SharedString,
		start: &LessonStartState,
		cx: &App,
	) -> AskModel {
		let page = ask.read(cx);
		let data = feed.data();
		let open = open_refs(data);
		let space = new_chat_space(Some(active_space), &open).cloned();
		let file = page.inline_file.as_ref().zip(page.inline_file_name(cx)).map(|((_, id), name)| FileFact { id: id.clone(), name });
		let ideas = Rc::new(IdeaFacts::of_space(data, space.as_ref().map(|space| &space.id), file));

		let writing = page.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let lesson_busy = start.busy_on.is_some();
		let lesson_error = start.error.clone();
		let has_file_target = has_files || page.inline_file.is_some();
		let can_send = !loading_files && page.health.askable && !page.sending() && !lesson_busy && (has_text || has_file_target);
		let study_file_only = !has_text && has_file_target;

		AskModel {
			frame: page.frame.clone(),
			setup: SetupCard::of(ask.clone(), cx),
			ask,
			send_error: page.send_error.clone(),
			lesson_error,
			writing: page.writing.clone(),
			can_send,
			nothing_to_send: !has_text && !has_file_target,
			study_file_only,
			agent_models: data.models.clone(),
			quick_check_open: page.quick_check.shown(),
			ideas,
			ideas_off: page.sending() || lesson_busy,
			space,
		}
	}
}

/// The space a new chat is about: `active_space` while it is open.
pub(crate) fn new_chat_space<'a>(active_space: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	active_space.and_then(|id| open.iter().find(|space| &space.id == id))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn space(id: &str) -> SpaceRef {
		SpaceRef { id: id.into(), name: id.into(), color_index: 0, unnamed: false }
	}

	#[test]
	fn a_new_chat_is_about_the_active_space_while_it_is_open() {
		let open = [space("a"), space("b")];
		let (a, gone) = (SharedString::from("a"), SharedString::from("gone"));
		let id = |found: Option<&SpaceRef>| found.map(|space| space.id.to_string());
		assert_eq!(id(new_chat_space(None, &open)), None);
		assert_eq!(id(new_chat_space(Some(&a), &open)), Some("a".to_owned()), "Space defaults to itself");
		assert_eq!(id(new_chat_space(Some(&gone), &open)), None);
	}
}
