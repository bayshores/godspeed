//! Overview composer state shared by Home and Space landing: `WritingBox` with draft persistence,
//! space picker, model/effort selection, inline file context, inline Quick check, and agent setup
//! health.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_core::spaces::agent_folder::FolderAgent;
#[cfg(all(test, target_os = "macos"))]
use gs_services::app::agent_models::Model;

pub(crate) use super::ask_model::{AskModel, new_chat_space};
use super::ask_quick_check::AskQuickCheck;
use crate::bridge;
use crate::derive::settings_agent::{AgentHealthSummary, agent_health_summary};
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
#[cfg(all(test, target_os = "macos"))]
use crate::records::agent_models::AgentModels;
use crate::records::feed::Feed;
use crate::view_state::LessonDraft;
use crate::writing::{BoxEvent, WritingBox};

/// Persisted draft key for the overview composer's writing box.
pub(crate) fn ask_draft_key() -> String {
	"study:new".to_owned()
}

/// Live entity owning the overview composer, space picker, inline Quick check, and setup controls.
pub(crate) struct AskPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) feed: Entity<Feed>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) active: bool,
	pub(super) watching_events: bool,
	pub(super) sending: bool,
	pub(super) send_error: Option<SharedString>,
	pub(super) writing: Entity<WritingBox>,
	pub(super) health: AgentHealthSummary,
	pub(super) setup: Entity<AgentSetupState>,
	pub(super) notes_folder: bool,
	pub(crate) quick_check: AskQuickCheck,
	/// The space picked for a new chat, `Some(None)` for "No space"; None follows the open Space
	/// page (or "No space" on Home).
	pub(crate) space: Option<Option<SharedString>>,
	/// Space file currently open inline in Space's middle sheet (`(file_id, file_name)`), if any.
	pub(super) inline_file: Option<(SharedString, SharedString)>,
	pub(super) _writing_sub: Subscription,
	pub(super) _setup_sub: Subscription,
	pub(super) _events: Task<()>,
	pub(super) _notes_load: Task<()>,
	pub(super) _send: Task<()>,
}

impl AskPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, feed: Entity<Feed>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| {
			let mut box_ = WritingBox::new(window, cx);
			box_.set_state("Ask anything".into(), false, true, cx);
			box_
		});
		let _writing_sub = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
				page.send_error = None;
				if let Some(frame) = page.frame.upgrade() {
					cx.defer(move |cx| {
						frame.update(cx, |frame, cx| {
							frame.clear_lesson_start_error(cx);
							frame.note_typing(cx);
						});
					});
				}
				page.persist_draft(cx);
				cx.notify();
			}
			BoxEvent::Enter => {
				page.submit_box(cx);
			}
		});
		let setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let _setup_sub = cx.observe(&setup, |page, setup, cx| {
			page.sync_setup(&setup, cx);
			cx.notify();
		});

		AskPage {
			frame,
			feed,
			app,
			active: false,
			watching_events: false,
			sending: false,
			send_error: None,
			writing,
			health: AgentHealthSummary::default(),
			setup,
			notes_folder: false,
			quick_check: AskQuickCheck::default(),
			space: None,
			inline_file: None,
			_writing_sub,
			_setup_sub,
			_events: Task::ready(()),
			_notes_load: Task::ready(()),
			_send: Task::ready(()),
		}
	}

	/// Opens the overview composer on Home or Space landing, restoring any saved draft on entry.
	pub(crate) fn open_place(&mut self, saved_draft: Option<LessonDraft>, resolved_space: Option<SharedString>, cx: &mut Context<Self>) {
		let was_active = self.active;
		self.active = true;
		if !was_active {
			self.sending = false;
			self.send_error = None;
			let draft_text = saved_draft.map(|d| d.composer).unwrap_or_default();
			self.writing.update(cx, |box_, cx| {
				box_.clear(cx);
				if !draft_text.is_empty() {
					box_.set_text(draft_text, cx);
				}
			});
			self.sync_writing_box(cx);
		}
		self.reload_quick_check(resolved_space, cx);
		if self.app.is_some() {
			self.sync_event_watch(cx);
			self.setup.update(cx, |s, cx| s.set_active(true, cx));
			self.reload_notes_folder(cx);
		}
		cx.notify();
	}

	/// Focuses the overview writing box.
	pub(crate) fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| box_.focus(window, cx));
	}

	/// Clears the overview composer (when starting a fresh chat on the same overview) and focuses it.
	pub(crate) fn clear_and_focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| {
			box_.clear(cx);
			box_.focus(window, cx);
		});
		self.persist_draft(cx);
		cx.notify();
	}

	pub(crate) fn leave_ask(&mut self, cx: &mut Context<Self>) {
		self.active = false;
		self.inline_file = None;
		self.space = None;
		self.setup.update(cx, |s, cx| s.set_active(false, cx));
		self.sync_event_watch(cx);
		self._notes_load = Task::ready(());
	}

	fn sync_event_watch(&mut self, cx: &mut Context<Self>) {
		let needed = self.app.is_some() && self.active;
		if needed && !self.watching_events {
			self.watching_events = true;
			self.watch_events(cx);
		} else if !needed && self.watching_events {
			self.watching_events = false;
			self._events = Task::ready(());
		}
	}

	fn watch_events(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._events = bridge::on_event(&app.events, &[EventKind::RecordChanged], cx, move |page: &mut AskPage, _, cx| {
			if page.active {
				let scope = page.quick_check.loaded_space.clone();
				page.reload_quick_check(scope, cx);
			}
		});
	}

	/// Picks the space a new session is about and reloads that space's due reviews.
	pub(crate) fn choose_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.space = Some(space.clone());
		self.reload_quick_check(space, cx);
		cx.notify();
	}

	/// None is the agent's own default model.
	pub(crate) fn pick_model(&mut self, model_id: Option<SharedString>, cx: &mut Context<Self>) {
		let model = model_id.filter(|id| !id.is_empty() && id.as_ref() != "default");
		self.feed.update(cx, |feed, cx| feed.pick_default_model(model, cx));
		cx.notify();
	}

	/// None is the model's own default effort.
	pub(crate) fn pick_effort(&mut self, level: Option<SharedString>, cx: &mut Context<Self>) {
		let level = level.filter(|id| !id.is_empty() && id.as_ref() != "default");
		self.feed.update(cx, |feed, cx| feed.pick_default_effort(level, cx));
		cx.notify();
	}

	pub(crate) fn open_setup_link(&mut self, url: &str, cx: &mut Context<Self>) {
		self.setup.update(cx, |s, cx| s.open_link(url, cx));
	}

	pub(crate) fn start_setup_login(&mut self, cx: &mut Context<Self>) {
		self.setup.update(cx, AgentSetupState::start_login);
	}

	pub(crate) fn submit_login_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.setup.update(cx, |s, cx| s.send_code(window, cx));
	}

	pub(crate) fn cancel_setup_login(&mut self, cx: &mut Context<Self>) {
		self.setup.update(cx, AgentSetupState::cancel_login);
	}

	pub(crate) fn start_setup_update(&mut self, cx: &mut Context<Self>) {
		self.setup.update(cx, AgentSetupState::start_update);
	}

	pub(crate) fn recheck_setup(&mut self, cx: &mut Context<Self>) {
		self.setup.update(cx, AgentSetupState::check_again);
	}

	pub(crate) fn switch_agent(&mut self, agent_name: &'static str, cx: &mut Context<Self>) {
		if self.app.is_none() {
			self.health.agent = SharedString::from(agent_name);
			self.health.askable = true;
			self.health.title = None;
			cx.notify();
			return;
		}
		let agent = FolderAgent::from_name(agent_name).unwrap_or(FolderAgent::Claude);
		self.setup.update(cx, |s, cx| s.pick_agent(agent, cx));
	}

	fn sync_setup(&mut self, setup: &Entity<AgentSetupState>, cx: &App) {
		let s = setup.read(cx);
		if let Some(view) = &s.health {
			self.health = agent_health_summary(view, s.update.as_ref());
		}
	}

	fn reload_notes_folder(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self._notes_load = bridge::read(
			cx,
			"ask-notes-folder",
			move || {
				let settings = app.stores.settings.read_settings().ok().flatten();
				settings.as_ref().and_then(|s| s["vault"]["path"].as_str()).is_some_and(|p| !p.trim().is_empty())
			},
			|page, result, cx| {
				if let Ok(has_notes) = result {
					page.notes_folder = has_notes;
					cx.notify();
				}
			},
		);
	}

	/// Sets or clears the space file currently open in the right column so the composer can start a
	/// chat about it directly and include its filename in the opening prompt.
	pub(crate) fn set_inline_file(&mut self, file: Option<(SharedString, SharedString)>, cx: &mut Context<Self>) {
		if self.inline_file != file {
			self.inline_file = file;
			self.sync_writing_box(cx);
			cx.notify();
		}
	}

	fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let placeholder = if self.inline_file.is_some() { "A question about this file" } else { "Ask anything" };
		self.writing.update(cx, |box_, cx| box_.set_state(placeholder.into(), false, true, cx));
	}

	pub(super) fn persist_draft(&self, cx: &mut Context<Self>) {
		let key = ask_draft_key();
		let composer = self.writing.read(cx).text(cx).to_string();
		let draft = LessonDraft { composer, questions: Default::default() };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, _| frame.save_lesson_draft(key, draft));
			});
		}
	}

	/// The id of the open space a new chat made now is about, as `AskModel::space` shows it.
	pub(super) fn new_chat_space_id(&self, cx: &App) -> Option<String> {
		let frame = self.frame.upgrade()?;
		frame.read(cx).new_chat_space_id(self.space.as_ref(), cx)
	}
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) struct AskFixture {
	pub(crate) models: Vec<Model>,
	pub(crate) health: AgentHealthSummary,
}

#[cfg(all(test, target_os = "macos"))]
impl AskPage {
	pub(crate) fn writing(&self) -> &Entity<WritingBox> {
		&self.writing
	}

	pub(crate) fn typed(&self, cx: &App) -> String {
		self.writing.read(cx).text(cx).to_string()
	}

	pub(crate) fn field_focus(&self, window: &Window, cx: &App) -> (bool, std::ops::Range<usize>) {
		use gpui_kit::Focusable as _;
		let input = self.writing.read(cx).input().read(cx);
		(input.focus_handle(cx).is_focused(window), input.selected_range())
	}

	pub(crate) fn focus_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| box_.focus(window, cx));
	}

	/// Test-only helper for layout checks: populates models and agent setup health without touching
	/// disk or spawning real agent turns.
	pub(crate) fn set_fixture(&mut self, fixture: AskFixture, cx: &mut Context<Self>) {
		let agent = FolderAgent::from_name(fixture.health.agent.as_ref()).unwrap_or(FolderAgent::Claude);
		self.feed.update(cx, |feed, cx| {
			feed.set_fixture_models(AgentModels { agent: Some(agent), models: fixture.models, default_model: None, default_effort: None }, cx);
		});
		self.health = fixture.health;
		self.setup.update(cx, |s, _| {
			s.busy = false;
			s.error = None;
		});
		self.sending = false;
		self.send_error = None;
		self.sync_writing_box(cx);
		cx.notify();
	}
}
