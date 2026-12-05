//! The lesson page's state and model, with no look in it. `LessonPage` holds the open lesson's
//! persisted blocks, live work, waiting question or next key, writing box, find state and scroll
//! handles. `lesson_stream` owns the live `gs_services` turn stream and mutations.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::contracts::chat::ChatKind;
use gs_core::session::turn_cause::{DONT_KNOW, TurnCause};

use super::activity::Doing;
use super::lesson_approvals::ApprovalUi;
use super::lesson_find::Find;
use super::lesson_homework::LessonHomework;
use super::lesson_next::{NextKey, derive_waits};
use super::lesson_panels::LessonPanels;
use super::{Place, SpacePage};
use crate::derive::learner_files::LearnerFile;
use crate::derive::lesson::Verdict;
use crate::frame::Frame;
use crate::kit::dialog::Open;
use crate::kit::lesson::code_question::{CodeEditorBox, CodeEvent};
use crate::kit::lesson::review::FromEarlierRow;
use crate::kit::pan_zoom::FitView;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::agent_models::AgentModels;
use crate::records::feed::{Feed, Snapshot};
use crate::records::lesson::{ApprovalItem, LessonLoad, LessonRecord, LiveWork, PendingQuestion, StepJump};
use crate::records::lesson_items::{AnsweredRecord, ConcludedRecord, FigureData};
use crate::records::lesson_sheets::VisualFigure;
use crate::records::plugins_runtime::DemoArtifact;
use crate::view_state::{LessonDraft, PLAN_OPEN_KEY, ViewState, dock_key};
use gs_json::Json;
use crate::writing::{BoxEvent, TypedMath, WritingBox};

/// The answer the learner sent to a waiting question, kept until the next record reload lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
	Picked(usize),
	PickedMany(Vec<usize>),
	Typed(TypedMath),
	Code(SharedString),
	DontKnow,
}

/// An answered question drawn in the reading column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnsweredBlock {
	pub(crate) tool_call_id: SharedString,
	pub(crate) question: SharedString,
	pub(crate) options: Vec<SharedString>,
	pub(crate) answer_text: Option<SharedString>,
	pub(crate) typed_answer: Option<TypedMath>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
	pub(crate) typed_right: Option<TypedMath>,
	pub(crate) thinking: Option<SharedString>,
}

impl AnsweredBlock {
	pub(crate) fn from_record(record: AnsweredRecord) -> Self {
		let (answer_text, typed_answer) = if record.is_choice || record.dont_know {
			(record.given_text, None)
		} else {
			(None, record.given_text.map(TypedMath::new))
		};
		let (right_text, typed_right) = if record.is_choice {
			(record.right_text, None)
		} else {
			(None, record.right_text.map(TypedMath::new))
		};
		Self {
			tool_call_id: record.tool_call_id,
			question: record.question,
			options: record.options,
			answer_text,
			typed_answer,
			dont_know: record.dont_know,
			verdict: record.verdict,
			right_text,
			typed_right,
			thinking: record.thinking,
		}
	}
}

/// What sits in the reading column, in order.
#[derive(Clone)]
pub(crate) enum Block {
	Passage { label: Option<SharedString>, text: Entity<TeacherText> },
	Figure(FigureData),
	Visual(VisualFigure),
	Demo(DemoArtifact),
	/// The learner's words and the files sent with them.
	Plate(SharedString, Vec<LearnerFile>),
	Answered(AnsweredBlock),
	Concluded(ConcludedRecord),
	/// A quiet line of what happened to the lesson itself: "Problem 3 discarded", "Stopped".
	Aside(SharedString),
	Thinking { id: SharedString, text: SharedString },
}

/// A waiting question in Your turn: its question and options, the learner's pick(s), how sure they
/// are, keyboard walking state, and once sent the answer and when the verdict arrived.
#[derive(Clone)]
pub(crate) struct Asking {
	pub(crate) question: PendingQuestion,
	pub(crate) picked: Option<usize>,
	pub(crate) picked_all: Vec<usize>,
	pub(crate) sure: Option<usize>,
	pub(crate) walked: Option<usize>,
	pub(crate) opened: Option<Moment>,
	pub(crate) sent: Option<(Answer, Verdict)>,
	pub(crate) judged: Option<Moment>,
	pub(crate) typed_right: Option<TypedMath>,
	pub(crate) review_row: Option<Box<FromEarlierRow>>,
	pub(crate) why_open: bool,
	pub(crate) thinking_sent: Option<SharedString>,
}

impl Asking {
	pub(crate) fn new(question: PendingQuestion) -> Self {
		let typed_right = question.typed_right().cloned().map(TypedMath::new);
		Self {
			question,
			picked: None,
			picked_all: Vec::new(),
			sure: None,
			walked: None,
			opened: None,
			sent: None,
			judged: None,
			typed_right,
			review_row: None,
			why_open: false,
			thinking_sent: None,
		}
	}

	pub(crate) fn is_picked(&self, at: usize) -> bool {
		self.picked_all.contains(&at)
	}
}

/// What Your turn holds above the writing box.
#[derive(Clone)]
pub(crate) enum Waits {
	Asking(Box<Asking>),
	Nothing(Option<NextKey>),
}

/// What the wait shows while the teacher works.
#[derive(Clone)]
pub(crate) struct Work {
	pub(crate) cause: TurnCause,
	pub(crate) number: Option<usize>,
	pub(crate) opened: Moment,
	pub(crate) writing: Option<Moment>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) reading: Option<FigureData>,
}

pub(crate) struct LessonPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) feed: Entity<Feed>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) record_loaded: bool,
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) title: SharedString,
	pub(crate) space: Option<SharedString>,
	pub(crate) deadline_id: Option<SharedString>,
	/// The model the lesson's next reply runs on; None is the agent's own default.
	pub(crate) chat_model: Option<SharedString>,
	/// The reasoning effort the lesson's next reply asks for; None is the model's own default.
	pub(crate) chat_effort: Option<SharedString>,
	/// What the go-ahead key says depends on these, from the record.
	pub(crate) kind: ChatKind,
	pub(super) teacher_spoke: bool,
	pub(super) posed_problem: bool,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) plan_jumps: Vec<Option<StepJump>>,
	/// Which steps the teacher asked about before the current one, and the plan's links, for its map.
	pub(crate) plan_visited: Vec<bool>,
	pub(crate) plan_links: Vec<(usize, usize)>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) plan_open: bool,
	pub(crate) printed: bool,
	pub(crate) folded: bool,
	pub(crate) blocks: Rc<Vec<Block>>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) work: Option<Work>,
	pub(crate) waits: Waits,
	pub(crate) waits_changed: Option<Moment>,
	pub(crate) failure: Option<SharedString>,
	pub(crate) sending: bool,
	pub(crate) show_thinking: bool,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) code_editor: Entity<CodeEditorBox>,
	pub(crate) column: ScrollHandle,
	pub(crate) turn_scroll: ScrollHandle,
	pub(crate) following: bool,
	/// The last draw asked the column to rest at its end, so an offset above it now was moved.
	pub(crate) rested_at_end: Cell<bool>,
	pub(crate) find: Option<Find>,
	/// The answer to show once the lesson holds it.
	pub(super) reveal: Option<SharedString>,
	pub(super) saved_draft: Option<LessonDraft>,
	pub(crate) homework: LessonHomework,
	pub(crate) panels: LessonPanels,
	pub(crate) approvals: ApprovalUi,
	/// The diagram or figure shown large over the lesson, kept here so a reload never closes it.
	pub(crate) enlarged: Option<(Enlarged, Open, Entity<FitView>)>,
	pub(super) stream_passage: Option<(Entity<TeacherText>, String)>,
	pub(super) stream_chat: Option<SharedString>,
	pub(super) stream_buffered: Option<String>,
	pub(super) stream_last_flush: Option<Instant>,
	pub(super) stream_flush_pending: bool,
	pub(super) _stream_flush: Task<()>,
	pub(super) _events: Task<()>,
	pub(super) _load: Task<()>,
	pub(super) _extras: Task<()>,
	pub(super) _work: Task<()>,
	pub(super) _stream: Task<()>,
	pub(super) _send: Task<()>,
	pub(super) _writing: Subscription,
	pub(super) _code_editor: Subscription,
	pub(super) _opened: HashMap<EntityId, [Subscription; 3]>,
}

impl LessonPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, feed: Entity<Feed>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let writing = cx.new(|cx| WritingBox::new(window, cx));
		let _writing = cx.subscribe(&writing, |page, _, event: &BoxEvent, cx| match event {
			BoxEvent::Changed => {
				page.sync_writing_box(cx);
				page.persist_draft(cx);
				cx.notify();
			}
			BoxEvent::Enter => page.enter(cx),
		});
		let code_editor = cx.new(|cx| CodeEditorBox::new(window, cx));
		let _code_editor = cx.subscribe(&code_editor, |page, _, event: &CodeEvent, cx| match event {
			CodeEvent::Changed => {
				page.sync_writing_box(cx);
				page.persist_draft(cx);
				cx.notify();
			}
		});
		Self {
			frame,
			feed,
			app,
			record_loaded: false,
			chat_id: None,
			title: SharedString::from("Lesson"),
			space: None,
			deadline_id: None,
			chat_model: None,
			chat_effort: None,
			kind: ChatKind::Study,
			teacher_spoke: false,
			posed_problem: false,
			plan_steps: Vec::new(),
			plan_jumps: Vec::new(),
			plan_visited: Vec::new(),
			plan_links: Vec::new(),
			done: 0,
			current: None,
			lit: None,
			plan_open: false,
			printed: false,
			folded: false,
			blocks: Rc::new(Vec::new()),
			steps: Vec::new(),
			work: None,
			waits: Waits::Nothing(None),
			waits_changed: None,
			failure: None,
			sending: false,
			show_thinking: false,
			writing,
			code_editor,
			column: ScrollHandle::new(),
			turn_scroll: ScrollHandle::new(),
			following: true,
			rested_at_end: Cell::new(false),
			find: None,
			reveal: None,
			saved_draft: None,
			homework: LessonHomework::new(),
			panels: LessonPanels::new(),
			approvals: ApprovalUi::new(),
			enlarged: None,
			stream_passage: None,
			stream_chat: None,
			stream_buffered: None,
			stream_last_flush: None,
			stream_flush_pending: false,
			_stream_flush: Task::ready(()),
			_events: Task::ready(()),
			_load: Task::ready(()),
			_extras: Task::ready(()),
			_work: Task::ready(()),
			_stream: Task::ready(()),
			_send: Task::ready(()),
			_writing,
			_code_editor,
			_opened: HashMap::new(),
		}
	}

	pub(crate) fn code_editor(&self) -> &Entity<CodeEditorBox> {
		&self.code_editor
	}

	pub(crate) fn title(&self) -> &SharedString {
		&self.title
	}

	pub(crate) fn space(&self) -> Option<&SharedString> {
		self.space.as_ref()
	}

	/// Readout of any teacher passage in the reading column that carries laid-out math, for the self-test.
	pub(crate) fn passage_readout(&self, cx: &App) -> Option<Result<usize, String>> {
		self.blocks.iter().find_map(|block| match block {
			Block::Passage { text, .. } => text.read(cx).readout(cx),
			_ => None,
		})
	}

	pub(crate) fn busy(&self) -> bool {
		self.work.is_some()
	}

	/// Whether an approval card is waiting in the wait block.
	pub(crate) fn has_approval(&self) -> bool {
		self.work.as_ref().is_some_and(|work| !work.approvals.is_empty())
	}

	/// What the teacher is doing now, for the sidebar indicator.
	pub(crate) fn doing(&self) -> Doing {
		if self.has_approval() {
			Doing::NeedsYou
		} else if self.busy() {
			Doing::Working(self.steps.last().cloned())
		} else {
			Doing::Idle
		}
	}

	/// Opens a real saved lesson `chat_id` (or resets in fixed-snapshot mode when `app` is None).
	pub(crate) fn open_chat(
		&mut self,
		chat_id: SharedString,
		space_hint: Option<SharedString>,
		initial_prompt: Option<String>,
		initial_attachments: Option<Vec<gs_core::messages::attachments::ChatAttachment>>,
		view: &ViewState,
		cx: &mut Context<Self>,
	) {
		if self.chat_id.as_ref() == Some(&chat_id) && self.app.is_none() {
			return;
		}
		self.reset_view(Some(chat_id.clone()), space_hint, cx);
		self.apply_saved_draft(view.drafts.get(chat_id.as_ref()).cloned(), cx);
		self.plan_open = view.kept(PLAN_OPEN_KEY).and_then(Json::as_bool).unwrap_or(false);
		self.panels.restore_dock(view.kept(&dock_key(&chat_id)));
		if self.app.is_some() {
			self.watch_chat(chat_id.clone(), cx);
			self.reload_panels(chat_id.clone(), cx);
			if let Some(prompt) = initial_prompt.filter(|p| !p.trim().is_empty()) {
				self.read_title(chat_id.clone(), cx);
				self.start_initial_turn(prompt, initial_attachments, cx);
			} else {
				self.reload_chat(chat_id.clone(), cx);
				self.refresh_review(chat_id, cx);
			}
		}
		cx.notify();
	}

	/// Detaches live listeners when leaving the lesson page.
	pub(crate) fn leave_chat(&mut self, cx: &mut Context<Self>) {
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._extras = Task::ready(());
		self._work = Task::ready(());
		self._stream = Task::ready(());
		self._stream_flush = Task::ready(());
		self.stream_buffered = None;
		self.stream_last_flush = None;
		self.stream_flush_pending = false;
		self.stream_passage = None;
		self.stream_chat = None;
		self.enlarged = None;
		self.panels.cancel_doc_loads();
		self.tell_frame_work(cx);
	}

	pub(super) fn reset_view(&mut self, chat_id: Option<SharedString>, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.chat_id = chat_id;
		self.title = SharedString::from("Lesson");
		self.record_loaded = false;
		self.space = space;
		self.deadline_id = None;
		let defaults = self.feed.read(cx).data().models.clone();
		self.chat_model = defaults.default_model;
		self.chat_effort = defaults.default_effort;
		self.plan_steps.clear();
		self.plan_jumps.clear();
		self.plan_visited.clear();
		self.plan_links.clear();
		self.reveal = None;
		self.done = 0;
		self.current = None;
		self.lit = None;
		self.plan_open = false;
		self.printed = false;
		self.folded = false;
		Rc::make_mut(&mut self.blocks).clear();
		self.steps.clear();
		self.work = None;
		self.waits = Waits::Nothing(None);
		self.waits_changed = None;
		self.failure = None;
		self.sending = false;
		self.show_thinking = false;
		self.following = true;
		self.find = None;
		self.saved_draft = None;
		self.homework.reset();
		self.panels.reset();
		self.approvals.reset();
		self.enlarged = None;
		self.stream_passage = None;
		self.stream_chat = None;
		self.stream_buffered = None;
		self.stream_last_flush = None;
		self.stream_flush_pending = false;
		self._stream_flush = Task::ready(());
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._extras = Task::ready(());
		self._stream = Task::ready(());
		self._send = Task::ready(());
		self._opened.clear();
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.code_editor.update(cx, |ed, cx| ed.clear(cx));
		self.tell_frame_work(cx);
	}

	/// Applies a loaded snapshot of a persisted lesson and its live work.
	pub(super) fn apply_load(&mut self, load: LessonLoad, cx: &mut Context<Self>) {
		self.chat_model = load.model;
		self.chat_effort = load.effort;
		self.failure = load.failure;
		// The open problem first, so the record's go-ahead and box words read the current one.
		self.apply_extras(load.extras, false, cx);
		if let Some(record) = load.record {
			self.apply_record(record, load.running, cx);
		}
		self.hydrate_review_marker(&load.reviews);
		self.apply_work(load.work, load.running, cx);
		self.refresh_frame(cx);
		cx.notify();
	}

	pub(crate) fn apply_record(&mut self, record: LessonRecord, running: bool, cx: &mut Context<Self>) {
		let first_load = !self.record_loaded;
		let was_end = matches!(&self.waits, Waits::Nothing(Some(NextKey::DoneForToday)));
		let prev_done = self.done;
		let prev_turn = self.in_turn_id().cloned();
		let prev_space = self.space.clone();
		self.title = record.title;
		if self.app.is_some() || record.space_id.is_some() {
			self.space = record.space_id;
		}
		if !first_load && self.space != prev_space {
			self.reset_space_panels(cx);
		}
		self.deadline_id = record.deadline_id;
		(self.kind, self.teacher_spoke, self.posed_problem) = (record.kind, record.teacher_spoke, record.posed_problem);
		self.plan_visited = record.plan.steps.iter().map(|s| s.visited).collect();
		self.plan_links = record.plan.links;
		(self.plan_steps, self.plan_jumps) = record.plan.steps.into_iter().map(|s| (s.title, s.jump)).unzip();
		self.done = record.plan.done;
		self.current = record.plan.current;
		if self.done > prev_done && prev_done > 0 {
			self.lit = Some((self.done - 1, Moment::now(cx)));
		}
		self.rebuild_blocks(record.items, &record.sheet_labels, running, cx);
		self.record_loaded = true;
		let mut next_waits = derive_waits(record.pending, record.stop, record.unstarted, record.teacher_spoke, running, self.failure.is_some());
		let same_question = match (&self.waits, &next_waits) {
			(Waits::Asking(a), Waits::Asking(b)) => a.question.tool_call_id == b.question.tool_call_id,
			_ => false,
		};
		let preserve_review = matches!(&self.waits, Waits::Asking(a) if a.question.is_review()) && matches!(&next_waits, Waits::Nothing(_));
		if !same_question && !preserve_review {
			let next_turn = match &next_waits {
				Waits::Asking(asking) => Some(asking.question.tool_call_id.clone()),
				Waits::Nothing(_) => None,
			};
			self.note_released_task(prev_turn, next_turn.as_ref(), cx);
			if let Waits::Asking(asking) = &mut next_waits {
				asking.opened = Some(Moment::now(cx));
				self.restore_asking_draft(asking, cx);
			}
			self.waits = next_waits;
			self.waits_changed = Some(Moment::now(cx));
		}
		self.refresh_go();
		let is_end = matches!(&self.waits, Waits::Nothing(Some(NextKey::DoneForToday)));
		if !first_load && !was_end && is_end {
			self.homework.reveal_end_notes_at_finish(cx);
			self.rested_at_end.set(false);
		}
		self.show_revealed(cx);
		if matches!(&self.waits, Waits::Nothing(_))
			&& let Some(chat_id) = self.chat_id.clone()
		{
			self.refresh_review(chat_id, cx);
		}
		self.sync_writing_box(cx);
		if let Some(frame) = self.frame.upgrade() {
			let plugin_ctx = self.plugin_context(cx);
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| frame.sync_lesson_plugin_context(plugin_ctx, cx));
			});
		}
	}

	pub(super) fn apply_work(&mut self, work: LiveWork, running: bool, cx: &mut Context<Self>) {
		let live = running || work.live;
		if !live {
			self.work = None;
			self.approvals.reset();
			if !work.steps.is_empty() {
				self.steps = work.steps.into_iter().map(|s| s.text).collect();
			}
			self.tell_frame_work(cx);
			return;
		}
		let live_ids: Vec<SharedString> = work.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		let cause = work.cause.unwrap_or_else(|| self.work.as_ref().map_or(TurnCause::Message, |w| w.cause));
		let number = self.work.as_ref().and_then(|w| w.number);
		let opened = self.work.as_ref().map_or_else(|| Moment::now(cx), |w| w.opened);
		let writing = self.work.as_ref().and_then(|w| w.writing);
		let reading = self.work.as_ref().and_then(|w| w.reading.clone());
		self.steps = work.steps.into_iter().map(|s| s.text).collect();
		self.work = Some(Work { cause, number, opened, writing, approvals: work.approvals, reading });
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
	}

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		let view = self.box_view(&teacher, cx);
		let math = matches!(&self.waits, Waits::Asking(asking) if !asking.question.is_choice() && asking.sent.is_none());
		self.writing.update(cx, |box_, cx| box_.set_state(view.placeholder.into(), math, view.attach, cx));
	}

	pub(super) fn open_source(&mut self, source: &str, cx: &mut Context<Self>) {
		if self.open_source_in_document(source, cx) {
			return;
		}
		match self.space.clone() {
			Some(space) => {
				if let Some(frame) = self.frame.upgrade() {
					cx.defer(move |cx| {
						frame.update(cx, |frame, cx| frame.go(Place::Space { id: space, page: SpacePage::Files }, cx));
					});
				}
			}
			None => eprintln!("[lesson] {source} was pressed in a lesson with no space, whose files have no page"),
		}
	}

	pub(crate) fn toggle_printed(&mut self, cx: &mut Context<Self>) {
		self.printed = !self.printed;
		cx.notify();
	}

	pub(crate) fn toggle_fold(&mut self, cx: &mut Context<Self>) {
		self.folded = !self.folded;
		cx.notify();
	}

	pub(super) fn tell_frame_work(&self, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		let cause = self.work.as_ref().map(|work| work.cause);
		let steps = self.steps.clone();
		cx.defer(move |cx| {
			frame.update(cx, |frame, cx| frame.lesson_work(cause, steps, cx));
		});
	}

	pub(super) fn refresh_frame(&self, cx: &mut Context<Self>) {
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| {
				frame.update(cx, |_, cx| cx.notify());
			});
		}
	}

	/// Suppresses unused-constant warning for `DONT_KNOW` re-export clarity when checking answers.
	pub(super) fn dont_know_words() -> &'static str {
		DONT_KNOW
	}
}

/// What the enlarged view over the lesson shows: a diagram by its Mermaid source, a figure the
/// teacher drew by its SVG and the space color it is inked in, a printed problem page, or the plan.
#[derive(Clone)]
pub(crate) enum Enlarged {
	Diagram(SharedString),
	Figure(SharedString, gpui_kit::Hsla),
	/// The open problem's printed page, drawn as the page shows it (as printed or in the look's ink).
	Page(std::sync::Arc<[u8]>),
	/// The lesson's plan as a map, drawn from the page's plan so it changes as the learner answers.
	Plan,
}

/// What the look draws the lesson page from.
pub(crate) struct LessonModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<LessonPage>,
	pub(crate) teacher: SharedString,
	pub(crate) space: Option<crate::pages::home::SpaceRef>,
	pub(crate) activity_open: bool,
	pub(crate) dock_width: Option<f32>,
	pub(crate) agent_models: AgentModels,
}

impl LessonModel {
	pub(crate) fn new(data: &Snapshot, space: Option<&SharedString>, frame: Entity<Frame>, page: Entity<LessonPage>, activity_open: bool, dock_width: Option<f32>) -> LessonModel {
		let space = space.and_then(|id| data.spaces.ready()?.iter().find(|each| &each.id == id)).map(crate::pages::home::SpaceRef::of);
		LessonModel { frame, page, teacher: data.teacher_name(), space, activity_open, dock_width, agent_models: data.models.clone() }
	}
}
