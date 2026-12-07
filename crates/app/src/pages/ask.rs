//! The unified Study hub's state and view model: unified Sessions list (Lessons and quick Talk
//! chats), space filter, active quick chat thread, `TeacherText` passages, `WritingBox` with draft
//! persistence, model/effort selection, graph fact picks, contextual ideas, interactive permission
//! and plan approvals, and agent setup health.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::spaces::agent_folder::FolderAgent;
#[cfg(all(test, target_os = "macos"))]
use gs_services::app::agent_models::Model;

use super::ask_actions::AskActions;
#[cfg(all(test, target_os = "macos"))]
use super::ask_actions::SessionFilter;
use super::ask_facts::AskFacts;
#[cfg(all(test, target_os = "macos"))]
use super::ask_facts::FactPick;
pub(crate) use super::ask_model::{AskModel, AskThreadItem, SessionRow, new_chat_space};
use super::ask_quick_check::AskQuickCheck;
use crate::bridge;
use crate::derive::settings_agent::agent_health_summary;
#[cfg(all(test, target_os = "macos"))]
use crate::derive::talk::EarlierWord;
use crate::derive::talk::{FailLine, Speaker, TalkLine, talk_error};
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
use crate::pages::Place;
pub(crate) use crate::pages::lesson_approvals::ApprovalHost;
use crate::pages::lesson_approvals::ApprovalUi;
use crate::reading::{TeacherText, reveal_in};
use crate::records::Read;
#[cfg(all(test, target_os = "macos"))]
use crate::records::agent_models::AgentModels;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, SessionSummary};
use crate::records::feed::Feed;
use crate::records::lesson_approvals::ApprovalItem;
#[cfg(all(test, target_os = "macos"))]
use crate::records::lesson_approvals::ApprovalKind;
use crate::view_state::LessonDraft;
use crate::writing::{BoxEvent, WritingBox};

/// Persisted draft key for the Study hub's writing box.
pub(crate) fn ask_draft_key(chat_id: Option<&SharedString>) -> String {
	match chat_id {
		Some(id) => format!("study:{id}"),
		None => "study:new".to_owned(),
	}
}

/// Live entity owning the Study hub's sessions list, active quick chat thread, graph fact picks,
/// session management actions, streaming passages, and setup controls.
pub(crate) struct AskPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) feed: Entity<Feed>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) active: bool,
	pub(super) watching_events: bool,
	pub(super) chat_id: Option<SharedString>,
	pub(super) active_title: Option<SharedString>,
	pub(super) active_space_id: Option<SharedString>,
	pub(super) chats: Read<Vec<SessionSummary>>,
	pub(super) chat_model: Option<SharedString>,
	/// The effort the open chat's next reply asks for, as its record was read or its pick since;
	/// None is the model's own default.
	pub(super) chat_effort: Option<SharedString>,
	pub(super) thread: Vec<AskThreadItem>,
	pub(super) passages: HashMap<SharedString, Entity<TeacherText>>,
	pub(super) stream_passage: Option<(Entity<TeacherText>, String)>,
	pub(super) stream_chat: Option<SharedString>,
	pub(super) asks_date: bool,
	pub(super) running: bool,
	pub(super) sending: bool,
	pub(super) desk: Option<AskDesk>,
	pub(super) failure: Option<FailLine>,
	pub(super) writing: Entity<WritingBox>,
	pub(super) health: AgentHealthSummary,
	pub(super) setup: Entity<AgentSetupState>,
	pub(super) notes_folder: bool,
	pub(super) all_ideas_open: bool,
	pub(crate) approvals: ApprovalUi,
	pub(crate) stopping_jobs: HashSet<SharedString>,
	pub(crate) facts: AskFacts,
	pub(crate) quick_check: AskQuickCheck,
	pub(crate) actions: AskActions,
	pub(super) thread_scroll: ScrollHandle,
	pub(super) chats_scroll: ScrollHandle,
	/// The space picked for a new session, `Some(None)` for "No space"; None follows the space
	/// whose page was open last.
	pub(crate) space: Option<Option<SharedString>>,
	/// Space file currently open inline in Space's middle sheet (`(file_id, file_name)`), if any.
	pub(super) inline_file: Option<(SharedString, SharedString)>,
	pub(super) following: bool,
	pub(super) _writing_sub: Subscription,
	pub(super) _setup_sub: Subscription,
	pub(super) _events: Task<()>,
	pub(super) _chats_load: Task<()>,
	pub(super) _chat_load: Task<()>,
	pub(super) _notes_load: Task<()>,
	pub(super) _stream: Task<()>,
	pub(super) _send: Task<()>,
}

impl AskPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, feed: Entity<Feed>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| {
			let mut box_ = WritingBox::new(window, cx);
			box_.set_state("A topic to study, or a quick question".into(), false, true, cx);
			box_
		});
		let _writing_sub = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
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
				if page.chat_id.is_none() {
					page.start_lesson_from_box(cx);
				} else {
					page.submit_box(cx);
				}
			}
		});
		let setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let _setup_sub = cx.observe(&setup, |page, setup, cx| {
			page.sync_setup(&setup, cx);
			cx.notify();
		});
		let facts = AskFacts::new(window, cx);

		AskPage {
			frame,
			feed,
			app: app.clone(),
			active: false,
			watching_events: false,
			chat_id: None,
			active_title: None,
			active_space_id: None,
			chats: if app.is_some() { Read::Waiting { since: std::time::Instant::now() } } else { Read::Ready(Vec::new()) },
			chat_model: None,
			chat_effort: None,
			thread: Vec::new(),
			passages: HashMap::new(),
			stream_passage: None,
			stream_chat: None,
			asks_date: false,
			running: false,
			sending: false,
			desk: None,
			failure: None,
			writing,
			health: AgentHealthSummary::default(),
			setup,
			notes_folder: false,
			all_ideas_open: false,
			approvals: ApprovalUi::new(),
			stopping_jobs: HashSet::new(),
			facts,
			quick_check: AskQuickCheck::default(),
			actions: AskActions::default(),
			thread_scroll: ScrollHandle::new(),
			chats_scroll: ScrollHandle::new(),
			space: None,
			inline_file: None,
			following: true,
			_writing_sub,
			_setup_sub,
			_events: Task::ready(()),
			_chats_load: Task::ready(()),
			_chat_load: Task::ready(()),
			_notes_load: Task::ready(()),
			_stream: Task::ready(()),
			_send: Task::ready(()),
		}
	}

	/// Opens `/study` (`None`) or `/study/<id>` (`Some(id)`), restoring any saved draft for that slot.
	pub(crate) fn open_place(&mut self, next_id: Option<SharedString>, saved_draft: Option<LessonDraft>, resolved_space: Option<SharedString>, cx: &mut Context<Self>) {
		let was_active = self.active;
		self.active = true;
		let same = self.chat_id == next_id;
		if !same {
			self.close_stream(cx);
			self.stream_chat = None;
			self._stream = Task::ready(());
			self.chat_id = next_id.clone();
			self.active_title = next_id.as_ref().and_then(|id| self.chats.ready()?.iter().find(|s| &s.id == id).map(|s| s.title.clone()));
			self.active_space_id = next_id.as_ref().and_then(|id| self.chats.ready()?.iter().find(|s| &s.id == id).and_then(|s| s.space_id.clone()));
			self.chat_model = None;
			self.chat_effort = None;
			self.thread.clear();
			self.passages.clear();
			self.asks_date = false;
			self.running = false;
			self.sending = false;
			self.desk = None;
			self.failure = None;
			self.actions.renaming = None;
			self.facts.picker = None;
			self.approvals.reset();
			self.stopping_jobs.clear();
			self.following = true;
			let draft_text = saved_draft.map(|d| d.composer).unwrap_or_default();
			self.writing.update(cx, |box_, cx| {
				box_.clear(cx);
				if !draft_text.is_empty() {
					box_.set_text(draft_text, cx);
				}
			});
			self.sync_writing_box(cx);
		}
		if next_id.is_none() {
			self.reload_facts(resolved_space.clone(), cx);
			self.reload_quick_check(resolved_space, cx);
		} else {
			self.inline_file = None;
			self.facts.picker = None;
			self.quick_check.open = false;
		}
		if self.app.is_some() {
			self.sync_event_watch(cx);
			self.setup.update(cx, |s, cx| s.set_active(true, cx));
			self.reload_chats(cx);
			self.reload_notes_folder(cx);
			if let Some(id) = next_id
				&& (!was_active || !(same && (self.sending || self.running)))
			{
				self.reload_chat(id, cx);
			}
		}
		cx.notify();
	}

	/// Focuses the Study writing box.
	pub(crate) fn focus_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		self.writing.update(cx, |box_, cx| box_.focus(window, cx));
	}

	/// Title of the currently open Talk chat (for top-bar crumb and dialogs). Reads `self.chats`
	/// first so external renames and `ChatsChanged` reloads immediately supersede the seed title.
	pub(crate) fn active_chat_title(&self) -> SharedString {
		if let Some(id) = &self.chat_id
			&& let Some(row) = self.chats.ready().and_then(|list| list.iter().find(|s| &s.id == id))
		{
			return row.title.clone();
		}
		if let Some(title) = &self.active_title
			&& !title.is_empty()
		{
			return title.clone();
		}
		SharedString::from("Untitled chat")
	}

	/// Space id of the currently open Talk chat (for top-bar color square and Move dialog). Reads
	/// `self.chats` first so space deletion or external moves immediately clear stale values.
	pub(crate) fn active_chat_space_id(&self) -> Option<SharedString> {
		if let Some(id) = &self.chat_id
			&& let Some(row) = self.chats.ready().and_then(|list| list.iter().find(|s| &s.id == id))
		{
			return row.space_id.clone();
		}
		self.active_space_id.clone()
	}

	/// Detaches event listeners and live streams when leaving the Study hub (unless the lesson
	/// Sessions rail stays open, in which case `ChatsChanged`/turn events keep updating the list).
	pub(crate) fn leave_ask(&mut self, cx: &mut Context<Self>) {
		self.active = false;
		self.inline_file = None;
		self.facts.picker = None;
		self.setup.update(cx, |s, cx| s.set_active(false, cx));
		self.sync_event_watch(cx);
		self._chats_load = Task::ready(());
		self._chat_load = Task::ready(());
		self._notes_load = Task::ready(());
		self.facts._load = Task::ready(());
		self.close_stream(cx);
		self.stream_chat = None;
		self._stream = Task::ready(());
	}

	/// Keeps the `gs_services` event subscription alive whenever either the Study hub or the
	/// active Lesson's collapsible Sessions rail is open.
	pub(super) fn sync_event_watch(&mut self, cx: &mut Context<Self>) {
		let needed = self.app.is_some() && (self.active || self.actions.lesson_sidebar.open);
		if needed && !self.watching_events {
			self.watching_events = true;
			self.watch_events(cx);
		} else if !needed && self.watching_events {
			self.watching_events = false;
			self._events = Task::ready(());
		}
	}

	/// Picks the space a new session is about and reloads that space's graph facts and due reviews.
	pub(crate) fn choose_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.space = Some(space.clone());
		self.reload_facts(space.clone(), cx);
		self.reload_quick_check(space, cx);
		cx.notify();
	}

	pub(crate) fn open_all_ideas(&mut self, cx: &mut Context<Self>) {
		self.all_ideas_open = true;
		cx.notify();
	}

	/// None is the agent's own default model.
	pub(crate) fn pick_model(&mut self, model_id: Option<SharedString>, cx: &mut Context<Self>) {
		let model = model_id.filter(|id| !id.is_empty() && id.as_ref() != "default");
		if let Some(chat_id) = self.chat_id.clone() {
			self.chat_model.clone_from(&model);
			self.feed.update(cx, |feed, cx| feed.note_sticky_model(model.clone(), cx));
			self.save_chat_model(chat_id, model, cx);
		} else {
			self.feed.update(cx, |feed, cx| feed.pick_default_model(model, cx));
		}
		cx.notify();
	}

	/// None is the model's own default effort.
	pub(crate) fn pick_effort(&mut self, level: Option<SharedString>, cx: &mut Context<Self>) {
		let level = level.filter(|id| !id.is_empty() && id.as_ref() != "default");
		if let Some(chat_id) = self.chat_id.clone() {
			self.chat_effort.clone_from(&level);
			self.feed.update(cx, |feed, cx| feed.note_sticky_effort(level.clone(), cx));
			self.save_chat_effort(chat_id, level, cx);
		} else {
			self.feed.update(cx, |feed, cx| feed.pick_default_effort(level, cx));
		}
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

	pub(super) fn apply_load(&mut self, load: AskChatLoad, cx: &mut Context<Self>) {
		self.active_title = Some(load.title);
		self.active_space_id = load.space_id;
		self.chat_model = load.model;
		self.chat_effort = load.effort;
		self.asks_date = load.asks_date;
		self.running = load.running;
		self.failure = load.failure.as_deref().map(talk_error);
		self.sync_approvals(&load.desk);
		self.desk = Some(load.desk);
		self.rebuild_thread(&load.lines, cx);
		if load.running {
			if let Some((passage, _)) = &self.stream_passage {
				self.thread.push(AskThreadItem::Teacher { text: passage.clone() });
			}
		} else {
			self.close_stream(cx);
		}
		self.sync_writing_box(cx);
		self.follow_end();
		cx.notify();
	}

	/// Sets or clears the space file currently open inline in Space's middle sheet so the pinned
	/// composer prompts `"A question about this file"` and attaches the file on Ask / Study.
	pub(crate) fn set_inline_file(&mut self, file: Option<(SharedString, SharedString)>, cx: &mut Context<Self>) {
		if self.inline_file != file {
			self.inline_file = file;
			self.sync_writing_box(cx);
			cx.notify();
		}
	}

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let attach_allowed = !(self.running && self.chat_id.is_some());
		let placeholder = if self.chat_id.is_none() {
			if self.inline_file.is_some() { "A question about this file" } else { "A topic to study, or a quick question" }
		} else {
			"Ask anything"
		};
		self.writing.update(cx, |box_, cx| box_.set_state(placeholder.into(), false, attach_allowed, cx));
	}

	pub(super) fn sync_approvals(&mut self, desk: &AskDesk) {
		let live_ids: Vec<SharedString> = desk.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		let live_jobs: HashSet<&SharedString> = desk.jobs.iter().map(|j| &j.id).collect();
		self.stopping_jobs.retain(|id| live_jobs.contains(id));
	}

	/// Stops a running background helper job for this Study chat from the inline status row.
	pub(crate) fn stop_background_job(&mut self, job_id: SharedString, cx: &mut Context<Self>) {
		if self.stopping_jobs.contains(&job_id) {
			return;
		}
		let Some(app) = self.app.clone() else {
			if let Some(desk) = &mut self.desk {
				desk.jobs.retain(|job| job.id != job_id);
			}
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.stopping_jobs.insert(job_id.clone());
		cx.notify();
		let id = job_id.to_string();
		bridge::read(
			cx,
			"stop study background job",
			move || gs_services::jobs::abort_job(&app, &id),
			move |page, result, cx| {
				page.stopping_jobs.remove(&job_id);
				if let Err(why) = result {
					eprintln!("[study] couldn't stop background job {job_id}: {why}");
				}
				page.reload_work(chat_id, cx);
				cx.notify();
			},
		)
		.detach();
	}

	pub(super) fn rebuild_thread(&mut self, lines: &[TalkLine], cx: &mut Context<Self>) {
		let mut items = Vec::with_capacity(lines.len());
		let mut keep = HashSet::new();
		for line in lines {
			match line.who {
				Speaker::You => items.push(AskThreadItem::You { text: line.text.clone(), files: line.files.clone() }),
				Speaker::Teacher => {
					keep.insert(line.key.clone());
					let entity = match self.passages.get(&line.key) {
						Some(existing) => existing.clone(),
						None => {
							let created = self.new_passage(&line.text, cx);
							self.passages.insert(line.key.clone(), created.clone());
							created
						}
					};
					items.push(AskThreadItem::Teacher { text: entity });
				}
			}
		}
		self.passages.retain(|key, _| keep.contains(key));
		self.thread = items;
	}

	pub(super) fn new_passage(&self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let reveal = reveal_in(self.thread_scroll.clone());
		cx.new(|cx| TeacherText::new(text, Some(reveal), cx))
	}

	pub(super) fn follow_end(&self) {
		if self.following {
			self.thread_scroll.scroll_to_bottom();
		}
	}

	pub(super) fn persist_draft(&self, cx: &mut Context<Self>) {
		let key = ask_draft_key(self.chat_id.as_ref());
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

	pub(super) fn navigate_to_chat(&self, chat_id: SharedString, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.go(Place::Study(Some(chat_id)), cx));
			});
		}
	}

	pub(super) fn navigate_to_lesson(&self, chat_id: SharedString, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.go(Place::SavedLesson(chat_id), cx));
			});
		}
	}
}

impl ApprovalHost for AskPage {
	fn approvals_ui(&self) -> &ApprovalUi {
		&self.approvals
	}

	fn approvals_ui_mut(&mut self) -> &mut ApprovalUi {
		&mut self.approvals
	}

	fn approval_items(&self) -> &[ApprovalItem] {
		self.desk.as_ref().map_or(&[], |desk| desk.approvals.as_slice())
	}

	fn send_approval_answer(&mut self, approval_id: SharedString, allow: bool, message: Option<String>, selected_ids: Option<Vec<String>>, cx: &mut Context<Self>) {
		self.send_approval(approval_id, allow, message, selected_ids, cx);
	}
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) struct AskFixture {
	pub(crate) chats: Vec<SessionSummary>,
	pub(crate) active_id: Option<SharedString>,
	pub(crate) active: Option<AskChatLoad>,
	pub(crate) models: Vec<Model>,
	pub(crate) health: AgentHealthSummary,
	pub(crate) earlier: Vec<EarlierWord>,
}

#[cfg(all(test, target_os = "macos"))]
impl AskPage {
	pub(crate) fn thread_items(&self) -> &[AskThreadItem] {
		&self.thread
	}

	pub(crate) fn effort_pick(&self) -> Option<SharedString> {
		self.chat_effort.clone()
	}

	pub(crate) fn writing(&self) -> &Entity<WritingBox> {
		&self.writing
	}

	pub(crate) fn filter(&self) -> &SessionFilter {
		&self.actions.filter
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

	pub(crate) fn set_fixture_facts(&mut self, facts: Vec<FactPick>, cx: &mut Context<Self>) {
		self.facts.facts = std::rc::Rc::from(facts);
		cx.notify();
	}

	pub(crate) fn plan_checked_count(&self, approval_id: &str) -> usize {
		let id = SharedString::from(approval_id.to_owned());
		self.desk
			.as_ref()
			.and_then(|desk| desk.approvals.iter().find(|a| a.id == id))
			.map_or(0, |card| match &card.kind {
				ApprovalKind::Plan { items, .. } => self.approvals.selected_ids(&id, items).len(),
				ApprovalKind::Permission { .. } => 0,
			})
	}

	/// Test-only helper for layout checks: populates chats, models, health, and an optional active
	/// chat thread without touching disk or spawning real agent turns.
	pub(crate) fn set_fixture(&mut self, fixture: AskFixture, cx: &mut Context<Self>) {
		self.chats = Read::Ready(fixture.chats);
		let agent = FolderAgent::from_name(fixture.health.agent.as_ref()).unwrap_or(FolderAgent::Claude);
		self.feed.update(cx, |feed, cx| {
			feed.set_fixture_models(AgentModels { agent: Some(agent), models: fixture.models, default_model: None, default_effort: None }, cx);
		});
		self.health = fixture.health;
		self.setup.update(cx, |s, _| {
			s.busy = false;
			s.error = None;
		});
		if let Some(mut load) = fixture.active {
			self.chat_id = fixture.active_id;
			if !fixture.earlier.is_empty() {
				let mut prefixed: Vec<TalkLine> = fixture
					.earlier
					.into_iter()
					.enumerate()
					.map(|(at, word)| TalkLine { key: format!("earlier:{at}").into(), who: word.who, text: word.text, files: Vec::new() })
					.collect();
				prefixed.extend(load.lines);
				load.lines = prefixed;
			}
			self.apply_load(load, cx);
		} else {
			self.chat_id = None;
			self.thread.clear();
			self.desk = None;
			self.asks_date = false;
			self.running = false;
			self.failure = None;
			self.sync_writing_box(cx);
			cx.notify();
		}
	}
}
