//! A space page's composer state: `WritingBox` with draft persistence,
//! model/effort selection, inline file context, inline Quick check, and agent setup
//! health.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{AnyWindowHandle, App, AppContext as _, Context, Entity, SharedString, Subscription, Task, WeakEntity, Window};
use gs_base::events::EventKind;
use gs_core::spaces::agent_folder::FolderAgent;
#[cfg(all(test, target_os = "macos"))]
use gs_services::app::agent_models::Model;

pub(crate) use super::ask_model::{AskModel, SetupCard, new_chat_space};
use super::ask_quick_check::AskQuickCheck;
use super::lesson_sent::Held;
use crate::bridge;
use crate::derive::lesson_box::{ask_hint, typed_hint};
use crate::derive::settings_agent::{AgentHealthSummary, agent_health_summary};
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
#[cfg(all(test, target_os = "macos"))]
use crate::records::agent_models::{AgentModels, ModelList};
use crate::records::feed::Feed;
use crate::view_state::{LessonDraft, words_before};
use crate::writing::attachments::WaitingFiles;
use crate::writing::{BoxEvent, WritingBox};

/// Persisted draft key for the overview composer's writing box.
pub(crate) fn ask_draft_key() -> String {
	"study:new".to_owned()
}

/// Live entity owning the overview composer, inline Quick check, and setup controls.
pub(crate) struct AskPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(crate) feed: Entity<Feed>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) active: bool,
	pub(super) watching_events: bool,
	/// What the send whose chat is being made took out of the box; empty for a pick from Ideas.
	pub(super) sending: Option<Held>,
	pub(super) send_error: Option<SharedString>,
	pub(super) writing: Entity<WritingBox>,
	pub(super) health: AgentHealthSummary,
	pub(super) setup: Entity<AgentSetupState>,
	pub(crate) quick_check: AskQuickCheck,
	/// Space file currently open inline in Space's middle sheet (`(file_id, file_name)`), if any.
	pub(super) inline_file: Option<(SharedString, SharedString)>,
	pub(super) _writing_sub: Subscription,
	pub(super) _setup_sub: Subscription,
	_feed_sub: Subscription,
	/// An empty space's box typing its answers, while it does.
	typing: Option<Task<()>>,
	/// The window the page is drawn in, which must be in front for the box to type.
	window: AnyWindowHandle,
	pub(super) _events: Task<()>,
	pub(super) _send: Task<()>,
}

impl AskPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, feed: Entity<Feed>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| {
			let mut box_ = WritingBox::new(window, cx);
			box_.set_state(ask_hint(false, false).into(), true, cx);
			box_
		});
		let _writing_sub = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
				page.send_error = None;
				if let Some(frame) = page.frame.upgrade() {
					let draft = page.draft(cx);
					cx.defer(move |cx| {
						frame.update(cx, |frame, cx| {
							frame.clear_lesson_start_error(cx);
							frame.note_typing(cx);
							frame.save_typed_draft(ask_draft_key(), draft, cx);
						});
					});
				}
				// Typing stops the box's answers, and emptying it starts them again.
				page.sync_writing_box(cx);
				cx.notify();
			}
			BoxEvent::Enter => {
				page.submit_box(cx);
			}
			// This box belongs to no chat, so what is picked in it always lands in it.
			BoxEvent::PickedFor { .. } => {}
			BoxEvent::PickerFailed(why) => {
				page.send_error = Some(why.clone());
				cx.notify();
			}
		});
		let setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let _setup_sub = cx.observe(&setup, |page, setup, cx| {
			page.sync_setup(&setup, cx);
			cx.notify();
		});
		// The hint follows the space as it gets its first chat or file.
		let _feed_sub = cx.observe(&feed, |page, _, cx| page.sync_writing_box(cx));

		AskPage {
			frame,
			feed,
			app,
			active: false,
			watching_events: false,
			sending: None,
			send_error: None,
			writing,
			health: AgentHealthSummary::default(),
			setup,
			quick_check: AskQuickCheck::default(),
			inline_file: None,
			_writing_sub,
			_setup_sub,
			_feed_sub,
			typing: None,
			window: window.window_handle(),
			_events: Task::ready(()),
			_send: Task::ready(()),
		}
	}

	/// Opens a space page's composer, restoring any saved draft on entry.
	pub(crate) fn open_place(&mut self, saved_draft: Option<LessonDraft>, resolved_space: Option<SharedString>, cx: &mut Context<Self>) {
		let was_active = self.active;
		self.active = true;
		// Why a send failed is about the space it was sent in.
		if self.quick_check.loaded_space != resolved_space {
			self.send_error = None;
		}
		if !was_active {
			self.send_error = None;
			// Only the words: the box is the same one on every space's page, and its files, which no
			// draft keeps, still wait in it.
			self.put_saved_words(saved_draft, cx);
			self.sync_writing_box(cx);
		}
		self.reload_quick_check(resolved_space, cx);
		if self.app.is_some() {
			self.sync_event_watch(cx);
			self.setup.update(cx, |s, cx| s.set_active(true, cx));
		}
		cx.notify();
	}

	/// While a chat is being made the box keeps what was typed since: the saved draft holds the sent
	/// words too, which would show again.
	fn put_saved_words(&self, saved_draft: Option<LessonDraft>, cx: &mut Context<Self>) {
		if self.sending() {
			return;
		}
		let words = saved_draft.map(|d| d.composer).unwrap_or_default();
		self.writing.update(cx, |box_, cx| box_.set_text(words, cx));
	}

	/// Takes the files waiting in the box as the window closes, and first those of a send whose chat
	/// is still being made: with no window left to open that chat in, it is never sent there. Its
	/// words are in the saved draft.
	pub(crate) fn take_files(&mut self, cx: &mut Context<Self>) -> WaitingFiles {
		let mut files = self.writing.update(cx, WritingBox::take_files);
		if let Some(held) = self.sending.take() {
			files.ready.splice(..0, held.files);
		}
		files
	}

	/// Puts the files of a closed window's box in this one. The saved words go in first: a box that
	/// takes files saves the words it holds, and an empty one would wipe the saved words.
	pub(crate) fn put_files_back(&mut self, saved_draft: Option<LessonDraft>, files: WaitingFiles, cx: &mut Context<Self>) {
		self.put_saved_words(saved_draft, cx);
		self.writing.update(cx, |box_, cx| box_.put_files_back(files, cx));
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
		self.sync_writing_box(cx);
		cx.notify();
	}

	pub(crate) fn leave_ask(&mut self, cx: &mut Context<Self>) {
		self.active = false;
		self.inline_file = None;
		self.sync_writing_box(cx);
		self.setup.update(cx, |s, cx| s.set_active(false, cx));
		self.sync_event_watch(cx);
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

	/// Sets or clears the space file currently open in the right column so the composer can start a
	/// chat about it directly and include its filename in the opening prompt.
	pub(crate) fn set_inline_file(&mut self, file: Option<(SharedString, SharedString)>, cx: &mut Context<Self>) {
		if self.inline_file != file {
			self.inline_file = file;
			self.sync_writing_box(cx);
			cx.notify();
		}
	}

	pub(super) fn sync_writing_box(&mut self, cx: &mut Context<Self>) {
		let hint = ask_hint(self.inline_file.is_some(), self.in_empty_space(cx));
		self.writing.update(cx, |box_, cx| box_.set_state(hint.into(), true, cx));
		if !self.types_answers(cx) {
			self.typing = None;
			self.writing.update(cx, |box_, cx| box_.set_typed(None, cx));
		} else if self.typing.is_none() {
			self.typing = Some(self.type_answers(cx));
		}
	}

	fn in_empty_space(&self, cx: &App) -> bool {
		self.quick_check.loaded_space.as_ref().is_some_and(|space| self.feed.read(cx).data().space_is_empty(space))
	}

	/// Whether the box types an empty space's answers as its hint: shown, empty, with no file open
	/// beside it, and with no send under way.
	fn types_answers(&self, cx: &App) -> bool {
		let box_ = self.writing.read(cx);
		self.active && !self.sending() && self.inline_file.is_none() && !box_.has_text(cx) && !box_.has_files() && self.in_empty_space(cx)
	}

	/// Types the answers into the hint, over and over, until the box no longer types them. Under
	/// reduced motion, or while its window is not the one in front, it shows the whole hint and
	/// looks again each second.
	fn type_answers(&self, cx: &mut Context<Self>) -> Task<()> {
		const PAUSED_MS: u64 = 1000;
		let started = cx.background_executor().now();
		cx.spawn(async move |page, cx| {
			loop {
				let wait = page
					.update(cx, |page, cx| {
						if !page.types_answers(cx) {
							page.sync_writing_box(cx);
							return None;
						}
						let (typed, wait) = if cx.reduce_motion() || cx.active_window() != Some(page.window) {
							(None, PAUSED_MS)
						} else {
							let (shown, wait) = typed_hint(cx.background_executor().now().saturating_duration_since(started).as_millis() as u64);
							(Some(shown.into()), wait)
						};
						page.writing.update(cx, |box_, cx| box_.set_typed(typed, cx));
						Some(wait)
					})
					.ok()
					.flatten();
				let Some(wait) = wait else { break };
				cx.background_executor().timer(Duration::from_millis(wait)).await;
			}
		})
	}

	/// The words in the box, as the draft kept for it. Sent words stay ahead of them until their chat
	/// is made, so a window that closes before that loses none.
	fn draft(&self, cx: &App) -> LessonDraft {
		let typed = self.writing.read(cx).text(cx);
		let sent = self.sending.as_ref().and_then(|held| held.words.clone());
		let composer = sent.map_or_else(|| typed.to_string(), |sent| words_before(sent, &typed));
		LessonDraft { composer, questions: Default::default() }
	}

	pub(super) fn persist_draft(&self, cx: &mut Context<Self>) {
		let draft = self.draft(cx);
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, _| frame.save_lesson_draft(ask_draft_key(), draft));
			});
		}
	}

	/// The id of the open space a new chat made now is about.
	pub(super) fn new_chat_space_id(&self, cx: &App) -> Option<String> {
		let frame = self.frame.upgrade()?;
		frame.read(cx).new_chat_space_id(cx)
	}

	/// Whether a chat sent from the box is being made, before the window opens it.
	pub(crate) fn sending(&self) -> bool {
		self.sending.is_some()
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

	/// Whether the box types an empty space's answers as its hint now.
	pub(crate) fn typing_answers(&self) -> bool {
		self.typing.is_some()
	}

	/// The failed send's line the box shows, if any.
	pub(crate) fn failed_line(&self) -> Option<SharedString> {
		self.send_error.clone()
	}

	/// Shows `why` as a failed send's line, for a check of what clears it.
	pub(crate) fn set_fixture_send_error(&mut self, why: &str, cx: &mut Context<Self>) {
		self.send_error = Some(why.to_owned().into());
		cx.notify();
	}

	/// Test-only helper for layout checks: populates models and agent setup health without touching
	/// disk or spawning real agent turns.
	pub(crate) fn set_fixture(&mut self, fixture: AskFixture, cx: &mut Context<Self>) {
		let agent = FolderAgent::from_name(fixture.health.agent.as_ref()).unwrap_or(FolderAgent::Claude);
		self.feed.update(cx, |feed, cx| {
			feed.set_fixture_models(AgentModels { agent: Some(agent), list: ModelList::Ready(fixture.models.into()), default_model: None, default_effort: None }, cx);
		});
		self.health = fixture.health;
		self.setup.update(cx, |s, _| {
			s.busy = false;
			s.error = None;
		});
		self.sending = None;
		self.send_error = None;
		self.sync_writing_box(cx);
		cx.notify();
	}
}
