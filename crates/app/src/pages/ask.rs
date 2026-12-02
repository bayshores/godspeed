//! The Ask page's state and view model: chats list, active talk chat, `TeacherText` passages,
//! `WritingBox` with draft persistence, model selection, contextual ideas, interactive permission
//! and plan approvals, and agent setup health.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};

use crate::derive::ideas::{IdeaFacts, IdeaGroup, Starter, everything, starters_for};
use crate::derive::learner_files::LearnerFile;
#[cfg(all(test, target_os = "macos"))]
use crate::derive::talk::EarlierWord;
use crate::derive::activity::{Ago, ago, ago_label};
use crate::derive::effort::{EffortChoice, effort_choices, model_row};
use crate::derive::talk::{Speaker, TalkLine, shown_model};
use crate::frame::{Frame, keep_later};
use crate::pages::Place;
use crate::pages::home::{SpaceRef, open_refs};
use crate::reading::{TeacherText, reveal_in};
use crate::records::Read;
use crate::records::ask::{AgentHealthSummary, ApprovalCardKind, AskChatLoad, AskDesk, TalkChatSummary};
use crate::records::settings_agent::AgentModelOption;
use crate::records::feed::Feed;
use crate::view_state::{LessonDraft, NEXT_MODEL_KEY};
use gs_json::{Json, Obj};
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
	pub(crate) failure: Option<SharedString>,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) can_send: bool,
	pub(crate) models: Vec<AgentModelOption>,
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
	pub(crate) plan_checked: HashMap<SharedString, HashSet<SharedString>>,
	pub(crate) steering_approval: Option<SharedString>,
	pub(crate) steer_input: Entity<InputState>,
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
		let model_tuples: Vec<(SharedString, SharedString, bool)> = page.models.iter().map(|m| (m.id.clone().into(), m.name.clone().into(), m.is_default)).collect();
		let current_model_label = shown_model(&model_tuples, current_model_id.as_deref());
		let (efforts, effort_picked) = model_row(&page.models, current_model_id.as_deref()).map_or((Vec::new(), 0), |row| effort_choices(row, page.active_effort().as_deref()));

		let has_text = !page.writing.read(cx).text(cx).trim().is_empty();
		let has_files = page.writing.read(cx).has_files();
		let can_send = if page.running && page.chat_id.is_some() {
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
			setup_busy: page.setup_busy,
			setup_error: page.setup_error.clone(),
			plan_checked: page.plan_checked.clone(),
			steering_approval: page.steering_approval.clone(),
			steer_input: page.steer_input.clone(),
			login_code_input: page.login_code_input.clone(),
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
	pub(super) chat_id: Option<SharedString>,
	pub(super) chats: Read<Vec<TalkChatSummary>>,
	pub(super) chat_model: Option<SharedString>,
	/// The open chat's own effort pick: None runs at the saved effort, Some(None) at the model's
	/// own default.
	pub(super) chat_effort: Option<Option<SharedString>>,
	pub(super) thread: Vec<AskThreadItem>,
	pub(super) passages: HashMap<SharedString, Entity<TeacherText>>,
	pub(super) stream_passage: Option<(Entity<TeacherText>, String)>,
	pub(super) stream_chat: Option<SharedString>,
	pub(super) asks_date: bool,
	pub(super) running: bool,
	pub(super) sending: bool,
	pub(super) desk: Option<AskDesk>,
	pub(super) failure: Option<SharedString>,
	pub(super) writing: Entity<WritingBox>,
	pub(super) pre_model: Option<SharedString>,
	/// The model picked for a new chat in an earlier run, as `(agent, model)`, until a chat takes it.
	pub(super) kept_model: Option<(SharedString, SharedString)>,
	pub(super) default_model: Option<SharedString>,
	/// The effort picked for the next new chat in this run, as `chat_effort`.
	pub(super) pre_effort: Option<Option<SharedString>>,
	/// The effort the learner saved for new chats and lessons.
	pub(super) default_effort: Option<SharedString>,
	pub(super) models: Vec<AgentModelOption>,
	pub(super) health: AgentHealthSummary,
	pub(super) setup_busy: bool,
	pub(super) setup_error: Option<SharedString>,
	pub(super) notes_folder: bool,
	pub(super) all_ideas_open: bool,
	pub(super) plan_checked: HashMap<SharedString, HashSet<SharedString>>,
	pub(super) steering_approval: Option<SharedString>,
	pub(super) steer_input: Entity<InputState>,
	pub(super) login_code_input: Entity<InputState>,
	pub(super) thread_scroll: ScrollHandle,
	pub(super) chats_scroll: ScrollHandle,
	/// The space picked for a new chat, `Some(None)` for "No space"; None follows the space whose
	/// page was open last.
	pub(super) space: Option<Option<SharedString>>,
	pub(super) following: bool,
	pub(super) _writing_sub: Subscription,
	pub(super) _events: Task<()>,
	pub(super) _chats_load: Task<()>,
	pub(super) _chat_load: Task<()>,
	pub(super) _models_load: Task<()>,
	pub(super) _stream: Task<()>,
	pub(super) _send: Task<()>,
	pub(super) _setup: Task<()>,
}

impl AskPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
		let steer_input = cx.new(|cx| InputState::new(window, cx).placeholder("Tell the teacher what to do instead..."));
		let login_code_input = cx.new(|cx| InputState::new(window, cx).placeholder("Paste the sign-in code"));

		let mut page = AskPage {
			frame,
			app: app.clone(),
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
			pre_model: None,
			kept_model: None,
			default_model: None,
			pre_effort: None,
			default_effort: None,
			models: Vec::new(),
			health: AgentHealthSummary::default(),
			setup_busy: false,
			setup_error: None,
			notes_folder: false,
			all_ideas_open: false,
			plan_checked: HashMap::new(),
			steering_approval: None,
			steer_input,
			login_code_input,
			thread_scroll: ScrollHandle::new(),
			chats_scroll: ScrollHandle::new(),
			space: None,
			following: true,
			_writing_sub,
			_events: Task::ready(()),
			_chats_load: Task::ready(()),
			_chat_load: Task::ready(()),
			_models_load: Task::ready(()),
			_stream: Task::ready(()),
			_send: Task::ready(()),
			_setup: Task::ready(()),
		};
		if app.is_some() {
			page.watch_events(cx);
			page.reload_chats(cx);
			page.reload_health_and_models(cx);
		}
		page
	}

	/// Opens `/ask` (`None`) or `/ask/<id>` (`Some(id)`), restoring any saved draft for that slot.
	pub(crate) fn open_place(&mut self, next_id: Option<SharedString>, saved_draft: Option<LessonDraft>, kept_model: Option<&Json>, cx: &mut Context<Self>) {
		let text = |field: &str| kept_model.and_then(|kept| kept[field].as_str()).filter(|s| !s.is_empty()).map(|s| SharedString::from(s.to_owned()));
		self.kept_model = text("agent").zip(text("model"));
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
			self.steering_approval = None;
			self.following = true;
			let draft_text = saved_draft.map(|d| d.composer).unwrap_or_default();
			self.writing.update(cx, |box_, cx| box_.set_text(draft_text, cx));
			self.sync_writing_box(cx);
		}
		if self.app.is_some() {
			self.reload_chats(cx);
			self.reload_health_and_models(cx);
			if let Some(id) = next_id
				&& !(same && (self.sending || self.running))
			{
				self.reload_chat(id, cx);
			}
		}
		cx.notify();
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
			let kept = Obj::from_iter([("agent", self.health.agent.as_ref()), ("model", model_id.as_ref())]);
			keep_later(&self.frame, NEXT_MODEL_KEY.to_owned(), Some(Json::Obj(kept)), cx);
			self.pre_model = Some(model_id);
		}
		cx.notify();
	}

	/// None is the model's own default effort.
	pub(crate) fn pick_effort(&mut self, level: Option<SharedString>, cx: &mut Context<Self>) {
		if let Some(chat_id) = self.chat_id.clone() {
			self.chat_effort = Some(level.clone());
			self.save_chat_effort(chat_id, level, cx);
		} else {
			self.pre_effort = Some(level);
		}
		cx.notify();
	}

	pub(crate) fn toggle_plan_item(&mut self, approval_id: &SharedString, item_id: &SharedString, cx: &mut Context<Self>) {
		let entry = self.plan_checked.entry(approval_id.clone()).or_default();
		if !entry.remove(item_id) {
			entry.insert(item_id.clone());
		}
		cx.notify();
	}

	pub(crate) fn open_approval_steer(&mut self, approval_id: SharedString, placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		self.steering_approval = Some(approval_id);
		self.steer_input.update(cx, |input, cx| {
			input.set_value(String::new(), window, cx);
			input.set_placeholder(placeholder, window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn close_approval_steer(&mut self, cx: &mut Context<Self>) {
		self.steering_approval = None;
		cx.notify();
	}

	pub(crate) fn submit_approval_steer(&mut self, approval_id: SharedString, cx: &mut Context<Self>) {
		let note = self.steer_input.read(cx).value().trim().to_owned();
		if note.is_empty() {
			return;
		}
		self.steering_approval = None;
		self.send_approval(approval_id, false, Some(note), None, cx);
	}

	pub(crate) fn submit_plan_approval(&mut self, approval_id: SharedString, allow: bool, has_items: bool, cx: &mut Context<Self>) {
		let selected = if allow && has_items {
			let picked: Vec<String> = self
				.desk
				.as_ref()
				.and_then(|desk| desk.approvals.iter().find(|a| a.id == approval_id))
				.and_then(|approval| match &approval.kind {
					ApprovalCardKind::Plan { items, .. } => {
						let set = self.plan_checked.get(&approval_id);
						Some(
							items
								.iter()
								.filter(|item| set.is_none_or(|s| s.contains(&item.id)))
								.map(|item| item.id.to_string())
								.collect(),
						)
					}
					ApprovalCardKind::Permission { .. } => None,
				})
				.unwrap_or_default();
			if picked.is_empty() {
				return;
			}
			Some(picked)
		} else {
			None
		};
		self.steering_approval = None;
		self.send_approval(approval_id, allow, None, selected, cx);
	}

	pub(crate) fn submit_login_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let code = self.login_code_input.read(cx).value().trim().to_owned();
		if code.is_empty() {
			return;
		}
		self.send_setup_login_code(code, window.window_handle(), cx);
	}

	pub(super) fn active_model_id(&self) -> Option<SharedString> {
		if self.chat_id.is_some() {
			self.chat_model.clone().or_else(|| self.default_model.clone())
		} else {
			self.next_model().or_else(|| self.default_model.clone())
		}
	}

	/// The effort the open chat, or the next new one, asks for; None is the model's own default.
	/// The model shows it as Default when it does not offer it.
	pub(super) fn active_effort(&self) -> Option<SharedString> {
		let own = if self.chat_id.is_some() { self.chat_effort.clone() } else { self.pre_effort.clone() };
		own.unwrap_or_else(|| self.default_effort.clone())
	}

	/// The model picked for the next new chat: this run's pick, or one kept for the same agent.
	pub(super) fn next_model(&self) -> Option<SharedString> {
		self.pre_model.clone().or_else(|| self.kept_model.as_ref().filter(|(agent, _)| *agent == self.health.agent).map(|(_, model)| model.clone()))
	}

	/// A new chat took the picked model, so the next new chat starts on the default again.
	pub(super) fn spend_next_model(&mut self, cx: &mut Context<Self>) -> Option<SharedString> {
		let model = self.next_model();
		if self.pre_model.take().is_some() || self.kept_model.take().is_some() {
			keep_later(&self.frame, NEXT_MODEL_KEY.to_owned(), None, cx);
		}
		model
	}

	pub(super) fn apply_load(&mut self, load: AskChatLoad, cx: &mut Context<Self>) {
		self.chat_model = load.model;
		self.chat_effort = load.effort;
		self.asks_date = load.asks_date;
		self.running = load.running;
		self.failure = load.failure;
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
		let live_ids: HashSet<SharedString> = desk.approvals.iter().map(|a| a.id.clone()).collect();
		self.plan_checked.retain(|id, _| live_ids.contains(id));
		if self.steering_approval.as_ref().is_some_and(|id| !live_ids.contains(id)) {
			self.steering_approval = None;
		}
		for approval in &desk.approvals {
			if let ApprovalCardKind::Plan { items, .. } = &approval.kind {
				self.plan_checked.entry(approval.id.clone()).or_insert_with(|| items.iter().map(|item| item.id.clone()).collect());
			}
		}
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

#[cfg(all(test, target_os = "macos"))]
pub(crate) struct AskFixture {
	pub(crate) chats: Vec<TalkChatSummary>,
	pub(crate) active_id: Option<SharedString>,
	pub(crate) active: Option<AskChatLoad>,
	pub(crate) models: Vec<AgentModelOption>,
	pub(crate) health: AgentHealthSummary,
	pub(crate) earlier: Vec<EarlierWord>,
}

#[cfg(all(test, target_os = "macos"))]
impl AskPage {
	pub(crate) fn thread_items(&self) -> &[AskThreadItem] {
		&self.thread
	}

	pub(crate) fn effort_pick(&self) -> Option<Option<SharedString>> {
		self.chat_effort.clone()
	}

	pub(crate) fn plan_checked_count(&self, approval_id: &str) -> usize {
		self.plan_checked.get(approval_id).map_or(0, HashSet::len)
	}

	/// Test-only helper for layout checks: populates chats, models, health, and an optional active
	/// chat thread without touching disk or spawning real agent turns.
	pub(crate) fn set_fixture(&mut self, fixture: AskFixture, cx: &mut Context<Self>) {
		self.chats = Read::Ready(fixture.chats);
		self.models = fixture.models;
		self.health = fixture.health;
		self.setup_error = None;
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
