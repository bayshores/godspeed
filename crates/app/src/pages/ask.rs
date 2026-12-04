//! The Ask page's state and view model: chats list, active talk chat, `TeacherText` passages,
//! `WritingBox` with draft persistence, model selection, contextual ideas, interactive permission
//! and plan approvals, and agent setup health.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_models::Model;

use crate::bridge;
use crate::derive::ideas::{IdeaFacts, IdeaGroup, Starter, everything, starters_for};
use crate::derive::learner_files::LearnerFile;
use crate::derive::settings_agent::agent_health_summary;
#[cfg(all(test, target_os = "macos"))]
use crate::derive::talk::EarlierWord;
use crate::derive::activity::{Ago, ago, ago_label};
use crate::derive::effort::{EffortChoice, effort_choices};
use crate::derive::models::shown_model;
use crate::derive::talk::{FailLine, Speaker, TalkLine, talk_error};
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
use crate::pages::Place;
use crate::pages::ask_next::NextChat;
use crate::pages::home::{SpaceRef, open_refs};
pub(crate) use crate::pages::lesson_approvals::ApprovalHost;
use crate::pages::lesson_approvals::ApprovalUi;
use crate::reading::{TeacherText, reveal_in};
use crate::records::Read;
use crate::records::ask::{AgentHealthSummary, AskChatLoad, AskDesk, TalkChatSummary};
use crate::records::feed::Feed;
use crate::records::lesson_approvals::ApprovalItem;
#[cfg(all(test, target_os = "macos"))]
use crate::records::lesson_approvals::ApprovalKind;
use crate::view_state::LessonDraft;
use crate::writing::{BoxEvent, WritingBox};

/// Persisted draft key for the Ask page's writing box.
pub(crate) fn ask_draft_key(chat_id: Option<&SharedString>) -> String {
	match chat_id {
		Some(id) => format!("ask:{id}"),
		None => "ask:new".to_owned(),
	}
}

/// One rendered message block in the active Ask thread.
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

/// Immutable snapshot of the Ask page passed to `quiet::ask` for one render.
pub(crate) struct AskModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) ask: Entity<AskPage>,
	pub(crate) teacher: SharedString,
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) chats: Read<Vec<TalkChatSummary>>,
	pub(crate) chats_mixed: bool,
	pub(crate) now_ms: i64,
	pub(crate) thread: Vec<AskThreadItem>,
	pub(crate) asks_date: bool,
	pub(crate) running: bool,
	pub(crate) desk: Option<AskDesk>,
	pub(crate) failure: Option<FailLine>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	pub(crate) models: Vec<Model>,
	pub(crate) current_model_id: Option<SharedString>,
	pub(crate) current_model_label: Option<SharedString>,
	/// The current model's effort choices, none when it takes no effort, and the one picked.
	pub(crate) efforts: Vec<EffortChoice>,
	pub(crate) effort_picked: usize,
	pub(crate) starters: Vec<Starter>,
	pub(crate) all_ideas: Vec<IdeaGroup>,
	pub(crate) all_ideas_open: bool,
	pub(crate) health: AgentHealthSummary,
	pub(crate) setup_busy: bool,
	pub(crate) setup_error: Option<SharedString>,
	pub(crate) login_code_input: Entity<InputState>,
	pub(crate) thread_scroll: ScrollHandle,
	pub(crate) chats_scroll: ScrollHandle,
	/// The open spaces, for the picker.
	pub(crate) open: Vec<SpaceRef>,
	/// Every space, closed ones too, for the color square of a chat or idea about one.
	pub(crate) known: Vec<SpaceRef>,
	/// The space a new chat is about: the picked one, or else the one whose page was open last.
	pub(crate) space: Option<SpaceRef>,
	/// The italic line beside the page title.
	pub(crate) line: SharedString,
}

impl AskModel {
	/// Builds the view model from `AskPage` and `Feed` for one frame.
	pub(crate) fn new(feed: &Feed, frame: Entity<Frame>, ask: Entity<AskPage>, active_space: Option<&SharedString>, now_ms: i64, cx: &App) -> AskModel {
		let page = ask.read(cx);
		let data = feed.data();
		let teacher = data.teacher_name();
		let spaces = data.spaces.ready().map(Vec::as_slice).unwrap_or(&[]);
		let deadlines = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let gaps = data.deadlines.ready().map(|d| d.gaps.as_slice()).unwrap_or(&[]);
		let open = open_refs(data);
		let known: Vec<SpaceRef> = spaces.iter().map(SpaceRef::of).collect();
		let space = new_chat_space(page.space.as_ref(), active_space, &open).cloned();
		let space_id = space.as_ref().map(|space| &space.id);
		let space_files = space_id.and_then(|id| data.progress.get(id)).and_then(|r| r.ready()).map_or(0, |p| p.files);
		let facts = IdeaFacts::from_feed(spaces, space_id, space_files, deadlines, gaps, page.notes_folder);
		let starters = starters_for(&facts);
		let all_ideas = everything(&facts);

		let chats_mixed = page.chats.ready().is_some_and(|list| {
			let mut first: Option<&str> = None;
			for chat in list {
				match first {
					None => first = Some(chat.agent.as_ref()),
					Some(a) if a != chat.agent.as_ref() => return true,
					_ => {}
				}
			}
			false
		});

		let current_model_id = page.active_model_id();
		let current_model_label = shown_model(&page.models, current_model_id.as_deref());
		let (efforts, effort_picked) = Model::find(&page.models, current_model_id.as_deref()).map_or((Vec::new(), 0), |row| effort_choices(row, page.active_effort().as_deref()));

		let writing = page.writing.read(cx);
		let has_text = writing.has_text(cx);
		let has_files = writing.has_files();
		let loading_files = writing.is_loading_files();
		let can_send = if loading_files {
			false
		} else if page.running && page.chat_id.is_some() {
			page.health.askable && !page.sending && has_text && !has_files
		} else {
			page.health.askable && !page.sending && (has_text || has_files)
		};

		let desk = page.desk.as_ref().filter(|d| d.live || !d.approvals.is_empty()).cloned();
		let line = match (&page.chats, &page.chat_id) {
			(Read::Ready(list), Some(id)) => list.iter().find(|chat| &chat.id == id).map(|chat| chat.title.clone()).unwrap_or_default(),
			(Read::Ready(list), None) => chats_line(list.len(), list.iter().map(|chat| chat.updated_at).max(), now_ms).into(),
			_ => SharedString::default(),
		};

		let setup = page.setup.read(cx);
		AskModel {
			frame,
			ask,
			teacher,
			chat_id: page.chat_id.clone(),
			chats: page.chats.clone(),
			chats_mixed,
			now_ms,
			thread: page.thread.clone(),
			asks_date: page.asks_date,
			running: page.running,
			desk,
			failure: page.failure.clone(),
			writing: page.writing.clone(),
			can_send,
			models: page.models.clone(),
			current_model_id,
			current_model_label,
			efforts,
			effort_picked,
			starters,
			all_ideas,
			all_ideas_open: page.all_ideas_open,
			health: page.health.clone(),
			setup_busy: setup.busy,
			setup_error: setup.error.clone(),
			login_code_input: setup.code_input.clone(),
			thread_scroll: page.thread_scroll.clone(),
			chats_scroll: page.chats_scroll.clone(),
			open,
			known,
			space,
			line,
		}
	}

	/// Relative age label for a chat row in the Chats list.
	pub(crate) fn chat_age(&self, updated_at: i64) -> SharedString {
		ago_label(updated_at, self.now_ms).into()
	}
}

/// The space a new chat is about: the one picked on the page (`Some(None)` is "No space"), or
/// else `last` (the space whose page was open last), while it is open.
pub(crate) fn new_chat_space<'a>(picked: Option<&Option<SharedString>>, last: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	let named = |id: &SharedString| open.iter().find(|space| &space.id == id);
	match picked {
		Some(picked) => picked.as_ref().and_then(named),
		None => last.and_then(named),
	}
}

/// "14 chats, the last one 2 days ago." from the chat count and the newest chat's time.
fn chats_line(count: usize, newest_ms: Option<i64>, now_ms: i64) -> String {
	if count == 0 {
		return "No chats yet.".to_owned();
	}
	let chats = format!("{count} chat{}", if count == 1 { "" } else { "s" });
	let when = match newest_ms.and_then(|newest| ago(newest, now_ms)) {
		None => return format!("{chats}."),
		Some(Ago::Now) => "just now".to_owned(),
		Some(Ago::Yesterday) => "yesterday".to_owned(),
		Some(Ago::Since(span)) => format!("{span} ago"),
		Some(Ago::On(date)) => format!("on {date}"),
	};
	format!("{chats}, the last one {when}.")
}

/// Live entity owning the Ask page's chats, active thread, streaming passages, and setup controls.
pub(crate) struct AskPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) active: bool,
	pub(super) chat_id: Option<SharedString>,
	pub(super) chats: Read<Vec<TalkChatSummary>>,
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
	/// The picks for the next new chat, kept across runs.
	pub(super) next_chat: Option<NextChat>,
	pub(super) default_model: Option<SharedString>,
	/// The effort the learner saved for new chats and lessons.
	pub(super) saved_effort: Option<SharedString>,
	pub(super) models: Vec<Model>,
	pub(super) health: AgentHealthSummary,
	pub(super) setup: Entity<AgentSetupState>,
	pub(super) notes_folder: bool,
	pub(super) all_ideas_open: bool,
	pub(crate) approvals: ApprovalUi,
	pub(super) thread_scroll: ScrollHandle,
	pub(super) chats_scroll: ScrollHandle,
	/// The space picked for a new chat, `Some(None)` for "No space"; None follows the space whose
	/// page was open last.
	pub(super) space: Option<Option<SharedString>>,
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
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, next_chat: Option<NextChat>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| {
			let mut box_ = WritingBox::new(window, cx);
			box_.set_state("Ask anything".into(), false, true, cx);
			box_
		});
		let _writing_sub = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
				page.persist_draft(cx);
				cx.notify();
			}
			BoxEvent::Enter => page.submit_box(cx),
		});
		let setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let _setup_sub = cx.observe(&setup, |page, setup, cx| {
			page.sync_setup(&setup, cx);
			cx.notify();
		});

		AskPage {
			frame,
			app: app.clone(),
			active: false,
			chat_id: None,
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
			next_chat,
			default_model: None,
			saved_effort: None,
			models: Vec::new(),
			health: AgentHealthSummary::default(),
			setup,
			notes_folder: false,
			all_ideas_open: false,
			approvals: ApprovalUi::new(),
			thread_scroll: ScrollHandle::new(),
			chats_scroll: ScrollHandle::new(),
			space: None,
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

	/// Opens `/ask` (`None`) or `/ask/<id>` (`Some(id)`), restoring any saved draft for that slot.
	pub(crate) fn open_place(&mut self, next_id: Option<SharedString>, saved_draft: Option<LessonDraft>, cx: &mut Context<Self>) {
		let was_active = self.active;
		self.active = true;
		let same = self.chat_id == next_id;
		if !same {
			self.close_stream(cx);
			self.stream_chat = None;
			self._stream = Task::ready(());
			self.chat_id = next_id.clone();
			self.chat_model = None;
			self.chat_effort = None;
			self.thread.clear();
			self.passages.clear();
			self.asks_date = false;
			self.running = false;
			self.sending = false;
			self.desk = None;
			self.failure = None;
			self.approvals.reset();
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
		if self.app.is_some() {
			if !was_active {
				self.watch_events(cx);
			}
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

	/// Detaches event listeners and live streams when leaving the Ask page.
	pub(crate) fn leave_ask(&mut self, cx: &mut Context<Self>) {
		self.active = false;
		self.setup.update(cx, |s, cx| s.set_active(false, cx));
		self._events = Task::ready(());
		self._chats_load = Task::ready(());
		self._chat_load = Task::ready(());
		self._notes_load = Task::ready(());
		self.close_stream(cx);
		self.stream_chat = None;
		self._stream = Task::ready(());
	}

	/// Picks the space the next new chat is about.
	pub(crate) fn choose_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.space = Some(space);
		cx.notify();
	}

	pub(crate) fn open_all_ideas(&mut self, cx: &mut Context<Self>) {
		self.all_ideas_open = true;
		cx.notify();
	}

	pub(crate) fn pick_model(&mut self, model_id: SharedString, cx: &mut Context<Self>) {
		if let Some(chat_id) = self.chat_id.clone() {
			self.chat_model = Some(model_id.clone());
			self.save_chat_model(chat_id, model_id, cx);
		} else {
			self.pick_next(|next| next.model = Some(model_id), cx);
		}
		cx.notify();
	}

	/// None is the model's own default effort.
	pub(crate) fn pick_effort(&mut self, level: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(chat_id) = self.chat_id.clone() {
			self.chat_effort.clone_from(&level);
			self.save_chat_effort(chat_id, level, cx);
		} else {
			self.pick_next(|next| next.effort = Some(level), cx);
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
		if let Some(list) = &s.models
			&& list.agent == s.current_agent()
		{
			self.models = list.models.clone();
		} else if self.app.is_some() {
			self.models.clear();
		}
		if let Some(folder) = &s.folder {
			let agent = s.current_agent();
			self.default_model = folder.saved_model(agent).map(|m| SharedString::from(m.to_owned()));
			self.saved_effort = folder.saved_effort(agent).map(|e| SharedString::from(e.to_owned()));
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

	pub(super) fn active_model_id(&self) -> Option<SharedString> {
		if self.chat_id.is_some() {
			self.chat_model.clone()
		} else {
			self.next_model().or_else(|| self.default_model.clone())
		}
	}

	/// The effort the open chat, or the next new one, asks for; None is the model's own default.
	/// The model shows it as Default when it does not offer it.
	pub(super) fn active_effort(&self) -> Option<SharedString> {
		if self.chat_id.is_some() {
			return self.chat_effort.clone();
		}
		self.next_chat().and_then(|next| next.effort.clone()).unwrap_or_else(|| self.saved_effort.clone())
	}

	pub(super) fn apply_load(&mut self, load: AskChatLoad, cx: &mut Context<Self>) {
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

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let attach_allowed = !(self.running && self.chat_id.is_some());
		self.writing.update(cx, |box_, cx| box_.set_state("Ask anything".into(), false, attach_allowed, cx));
	}

	pub(super) fn sync_approvals(&mut self, desk: &AskDesk) {
		let live_ids: Vec<SharedString> = desk.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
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
		let _ = self.frame.update(cx, |frame, _| frame.save_lesson_draft(key, draft));
	}

	/// The id of the open space a new chat made now is about, as `AskModel::space` shows it.
	pub(super) fn new_chat_space_id(&self, cx: &App) -> Option<String> {
		let frame = self.frame.upgrade()?;
		frame.read(cx).new_chat_space_id(self.space.as_ref(), cx)
	}

	pub(super) fn navigate_to_chat(&self, chat_id: SharedString, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.go(Place::Ask(Some(chat_id)), cx));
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
	pub(crate) chats: Vec<TalkChatSummary>,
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
		self.models = fixture.models;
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

#[cfg(test)]
mod tests {
	use super::*;

	const DAY: i64 = 86_400_000;

	fn space(id: &str) -> SpaceRef {
		SpaceRef { id: id.into(), name: id.into(), color_index: 0 }
	}

	#[test]
	fn the_chats_line_counts_chats_and_says_how_long_ago_the_last_was() {
		let now = 100 * DAY;
		assert_eq!(chats_line(0, None, now), "No chats yet.");
		assert_eq!(chats_line(1, Some(now), now), "1 chat, the last one just now.");
		assert_eq!(chats_line(3, Some(now - 3 * DAY), now), "3 chats, the last one 3 days ago.");
		assert_eq!(chats_line(2, Some(now - DAY), now), "2 chats, the last one yesterday.");
		assert_eq!(chats_line(2, Some(0), now), "2 chats.");
	}

	#[test]
	fn a_new_chat_follows_the_last_space_until_the_learner_picks_one_or_no_space() {
		let open = [space("a"), space("b")];
		let (a, b, gone) = (SharedString::from("a"), SharedString::from("b"), SharedString::from("gone"));
		let id = |found: Option<&SpaceRef>| found.map(|space| space.id.to_string());
		assert_eq!(id(new_chat_space(None, Some(&a), &open)), Some("a".to_owned()));
		assert_eq!(id(new_chat_space(Some(&Some(b)), Some(&a), &open)), Some("b".to_owned()));
		assert_eq!(id(new_chat_space(Some(&None), Some(&a), &open)), None);
		assert_eq!(id(new_chat_space(None, Some(&gone), &open)), None);
	}
}
