//! The lesson page's state and model, with no look in it. `LessonPage` holds the open lesson's
//! persisted blocks, live work, waiting question or next key, writing box, find state and scroll
//! handles. `lesson_stream` owns the live `gs_services` turn stream and mutations.

use std::sync::Arc;

use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::session::turn_cause::{DONT_KNOW, TurnCause};

use super::activity::Doing;
use super::lesson_find::Find;
use super::lesson_homework::LessonHomework;
use super::lesson_panels::LessonPanels;
use super::{Place, SpacePage};
use crate::derive::lesson::{DONE_FOR_TODAY, LAST_TOPIC, Verdict, stop_line};
use crate::frame::Frame;
use crate::kit::lesson::code_question::{CodeEditorBox, CodeEvent};
use crate::kit::lesson::review::FromEarlierRow;
use crate::motion::moment::Moment;
use crate::reading::{FoundAgain, SourceOpened, TeacherText, reveal_in};
use crate::records::feed::{Feed, Snapshot};
use crate::records::lesson::{AnsweredRecord, ApprovalItem, FigureData, LessonLoad, LessonRecord, LessonStop, LiveWork, PendingQuestion, QuestionKind, RecordItem, StopKind};
use crate::records::lesson_sheets::VisualFigure;
use crate::records::plugins_runtime::{DemoArtifact, PluginAnsweredInfo, PluginQuestionInfo, build_lesson_context};
use crate::view_state::LessonDraft;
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
	pub(crate) answer_text: Option<SharedString>,
	pub(crate) typed_answer: Option<TypedMath>,
	pub(crate) dont_know: bool,
	pub(crate) verdict: Option<Verdict>,
	pub(crate) right_text: Option<SharedString>,
	pub(crate) typed_right: Option<TypedMath>,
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
		Self { tool_call_id: record.tool_call_id, question: record.question, answer_text, typed_answer, dont_know: record.dont_know, verdict: record.verdict, right_text, typed_right }
	}
}

/// What sits in the reading column, in order.
#[derive(Clone)]
pub(crate) enum Block {
	Passage { label: Option<SharedString>, text: Entity<TeacherText> },
	Figure(FigureData),
	Visual(VisualFigure),
	Demo(DemoArtifact),
	Plate(SharedString),
	Answered(AnsweredBlock),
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

/// The key that moves the lesson on when nothing waits to be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NextKey {
	Continue { stop_of: Option<SharedString>, next_title: Option<SharedString> },
	DoneForToday,
	StartAgain,
}

impl NextKey {
	pub(crate) fn words(&self) -> &'static str {
		match self {
			NextKey::Continue { .. } => "Continue",
			NextKey::DoneForToday => DONE_FOR_TODAY,
			NextKey::StartAgain => "Start again",
		}
	}

	pub(crate) fn line(&self) -> Option<String> {
		match self {
			NextKey::Continue { next_title: Some(title), .. } => Some(stop_line(title)),
			NextKey::Continue { next_title: None, .. } => None,
			NextKey::DoneForToday => Some(LAST_TOPIC.to_owned()),
			NextKey::StartAgain => None,
		}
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
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) title: SharedString,
	pub(crate) space: Option<SharedString>,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) plan_open: bool,
	pub(crate) printed: bool,
	pub(crate) folded: bool,
	pub(crate) blocks: Vec<Block>,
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
	pub(crate) find: Option<Find>,
	pub(super) saved_draft: Option<LessonDraft>,
	pub(crate) homework: LessonHomework,
	pub(crate) panels: LessonPanels,
	pub(super) stream_passage: Option<(Entity<TeacherText>, String)>,
	pub(super) stream_chat: Option<SharedString>,
	pub(super) _events: Task<()>,
	pub(super) _load: Task<()>,
	pub(super) _stream: Task<()>,
	pub(super) _send: Task<()>,
	_writing: Subscription,
	_code_editor: Subscription,
	_opened: Vec<Subscription>,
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
			chat_id: None,
			title: SharedString::from("Lesson"),
			space: None,
			plan_steps: Vec::new(),
			done: 0,
			current: None,
			lit: None,
			plan_open: false,
			printed: false,
			folded: false,
			blocks: Vec::new(),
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
			find: None,
			saved_draft: None,
			homework: LessonHomework::new(),
			panels: LessonPanels::new(),
			stream_passage: None,
			stream_chat: None,
			_events: Task::ready(()),
			_load: Task::ready(()),
			_stream: Task::ready(()),
			_send: Task::ready(()),
			_writing,
			_code_editor,
			_opened: Vec::new(),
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
		saved_draft: Option<LessonDraft>,
		cx: &mut Context<Self>,
	) {
		if self.chat_id.as_ref() == Some(&chat_id) && self.app.is_none() {
			return;
		}
		self.reset_view(Some(chat_id.clone()), space_hint, cx);
		self.apply_saved_draft(saved_draft, cx);
		if self.app.is_some() {
			self.watch_chat(chat_id.clone(), cx);
			self.reload_panels(chat_id.clone(), cx);
			if let Some(prompt) = initial_prompt.filter(|p| !p.trim().is_empty()) {
				self.start_initial_turn(prompt, cx);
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
		self._stream = Task::ready(());
		self.stream_passage = None;
		self.stream_chat = None;
		self.tell_frame_work(cx);
	}

	pub(super) fn reset_view(&mut self, chat_id: Option<SharedString>, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.chat_id = chat_id;
		self.title = SharedString::from("Lesson");
		self.space = space;
		self.plan_steps.clear();
		self.done = 0;
		self.current = None;
		self.lit = None;
		self.plan_open = false;
		self.printed = false;
		self.folded = false;
		self.blocks.clear();
		self.steps.clear();
		self.work = None;
		self.waits = Waits::Nothing(None);
		self.waits_changed = None;
		self.failure = None;
		self.sending = false;
		self.following = true;
		self.find = None;
		self.saved_draft = None;
		self.homework.reset();
		self.panels.reset();
		self.stream_passage = None;
		self.stream_chat = None;
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._stream = Task::ready(());
		self._send = Task::ready(());
		self._opened.clear();
		self.writing.update(cx, |box_, cx| box_.clear(cx));
		self.code_editor.update(cx, |ed, cx| ed.clear(cx));
		self.tell_frame_work(cx);
	}

	/// Applies a loaded snapshot of a persisted lesson and its live work.
	pub(super) fn apply_load(&mut self, load: LessonLoad, cx: &mut Context<Self>) {
		self.failure = load.failure;
		if let Some(record) = load.record {
			self.apply_record(record, load.running, cx);
		}
		self.hydrate_review_marker(&load.reviews);
		self.apply_extras(load.extras, cx);
		self.apply_work(load.work, load.running, cx);
		self.refresh_frame(cx);
		cx.notify();
	}

	pub(crate) fn apply_record(&mut self, record: LessonRecord, running: bool, cx: &mut Context<Self>) {
		let prev_done = self.done;
		let prev_turn = self.in_turn_id().cloned();
		self.title = record.title;
		if record.space_id.is_some() {
			self.space = record.space_id;
		}
		self.plan_steps = record.plan.steps.into_iter().map(|s| s.title).collect();
		self.done = record.plan.done;
		self.current = record.plan.current;
		if self.done > prev_done && prev_done > 0 {
			self.lit = Some((self.done - 1, Moment::now(cx)));
		}
		// Rebuild reading column from the authoritative record (preserving live streaming block if
		// a turn is still actively streaming text into it).
		self._opened.clear();
		self.blocks.clear();
		let mut passage_idx: usize = 0;
		for item in record.items {
			match item {
				RecordItem::Teacher(text) => {
					let passage = self.new_passage(&text, cx);
					let label = record.sheet_labels.get(&passage_idx).cloned();
					passage_idx += 1;
					self.blocks.push(Block::Passage { label, text: passage });
				}
				RecordItem::Learner(text) => self.blocks.push(Block::Plate(text)),
				RecordItem::Answered(answered) => self.blocks.push(Block::Answered(AnsweredBlock::from_record(answered))),
				RecordItem::Figure(figure) => self.blocks.push(Block::Figure(figure)),
				RecordItem::Visual(visual) => self.blocks.push(Block::Visual(visual)),
				RecordItem::Demo(demo) => self.blocks.push(Block::Demo(demo)),
			}
		}
		if running && let Some((passage, _)) = &self.stream_passage {
			self.blocks.push(Block::Passage { label: None, text: passage.clone() });
		}
		let mut next_waits = derive_waits(record.pending, record.stop, record.has_teacher_words, running);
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
		if matches!(&self.waits, Waits::Nothing(_))
			&& let Some(chat_id) = self.chat_id.clone()
		{
			self.refresh_review(chat_id, cx);
		}
		self.sync_writing_box(cx);
		if let Some(frame) = self.frame.upgrade() {
			let title = self.title.clone();
			let plugin_ctx = self.plugin_context(cx);
			cx.defer(move |cx| {
				frame.update(cx, |frame, cx| {
					frame.set_lesson_topic(&title, cx);
					frame.sync_lesson_plugin_context(plugin_ctx, cx);
				});
			});
		}
	}

	fn plugin_context(&self, cx: &App) -> gs_json::Json {
		let space_pair = self.space.as_ref().and_then(|id| {
			let name = self.feed.read(cx).data().spaces.ready()?.iter().find(|s| &s.id == id)?.name.to_string();
			Some((id.to_string(), name))
		});
		let question = match &self.waits {
			Waits::Asking(asking) => {
				let options = match &asking.question.kind {
					QuestionKind::Choice { choices, .. } => choices.iter().map(|c| c.label.to_string()).collect(),
					QuestionKind::MultiChoice(spec) => spec.choices.iter().map(|c| c.label.to_string()).collect(),
					_ => Vec::new(),
				};
				Some(PluginQuestionInfo { id: asking.question.tool_call_id.to_string(), text: asking.question.question.to_string(), options })
			}
			Waits::Nothing(_) => None,
		};
		let last_answered = self.blocks.iter().rev().find_map(|b| match b {
			Block::Answered(a) => Some(PluginAnsweredInfo {
				id: a.tool_call_id.to_string(),
				text: a.question.to_string(),
				options: Vec::new(),
				answer: a.right_text.as_ref().map(ToString::to_string).or_else(|| a.typed_right.as_ref().map(|t| t.source.to_string())),
				correct: a.verdict.and_then(|v| match v {
					Verdict::Right => Some(true),
					Verdict::Wrong => Some(false),
					Verdict::DidntKnow => None,
				}),
			}),
			_ => None,
		});
		let teacher_msg = self.blocks.iter().rev().find_map(|b| match b {
			Block::Passage { text, .. } => Some(text.read(cx).written().to_owned()),
			_ => None,
		});
		build_lesson_context(
			space_pair.as_ref().map(|(id, name)| (id.as_str(), name.as_str())),
			self.title.as_ref(),
			question.as_ref(),
			last_answered.as_ref(),
			teacher_msg.as_deref(),
		)
	}

	pub(super) fn apply_work(&mut self, work: LiveWork, running: bool, cx: &mut Context<Self>) {
		let live = running || work.live;
		if !live {
			self.work = None;
			if !work.steps.is_empty() {
				self.steps = work.steps.into_iter().map(|s| s.text).collect();
			}
			self.tell_frame_work(cx);
			return;
		}
		let cause = work.cause.unwrap_or_else(|| self.work.as_ref().map_or(TurnCause::Message, |w| w.cause));
		let number = self.work.as_ref().and_then(|w| w.number);
		let opened = self.work.as_ref().map_or_else(|| Moment::now(cx), |w| w.opened);
		let writing = self.work.as_ref().and_then(|w| w.writing);
		let reading = self.work.as_ref().and_then(|w| w.reading.clone());
		self.steps = work.steps.into_iter().map(|s| s.text).collect();
		self.work = Some(Work { cause, number, opened, writing, approvals: work.approvals, reading });
		self.follow_end();
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
	}

	pub(super) fn follow_end(&self) {
		if self.following {
			self.column.scroll_to_bottom();
		}
	}

	/// Creates a `TeacherText` passage wired to the column reveal handle, source-mark clicks and find updates.
	pub(crate) fn new_passage(&mut self, text: &str, cx: &mut Context<Self>) -> Entity<TeacherText> {
		let passage = cx.new(|cx| TeacherText::new(text, Some(reveal_in(self.column.clone())), cx));
		let opened = cx.subscribe(&passage, |page, _, opened: &SourceOpened, cx| page.open_source(&opened.0, cx));
		let found = cx.subscribe(&passage, |page, _, _: &FoundAgain, cx| page.refresh_find(cx));
		self._opened.push(opened);
		self._opened.push(found);
		passage
	}

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		let view = self.box_view(&teacher, cx);
		let math = matches!(&self.waits, Waits::Asking(asking) if !asking.question.is_choice() && asking.sent.is_none());
		self.writing.update(cx, |box_, cx| box_.set_state(view.placeholder.into(), math, view.attach, cx));
	}

	fn open_source(&mut self, source: &str, cx: &mut Context<Self>) {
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

	pub(crate) fn toggle_plan(&mut self, cx: &mut Context<Self>) {
		self.plan_open = !self.plan_open;
		cx.notify();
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

fn derive_waits(pending: Option<PendingQuestion>, stop: Option<LessonStop>, has_teacher_words: bool, running: bool) -> Waits {
	if let Some(question) = pending {
		return Waits::Asking(Box::new(Asking::new(question)));
	}
	if running {
		return Waits::Nothing(None);
	}
	if let Some(stop) = stop.filter(|s| !s.kept_going) {
		return match stop.kind {
			StopKind::End => Waits::Nothing(Some(NextKey::DoneForToday)),
			StopKind::Topic | StopKind::Problem => Waits::Nothing(Some(NextKey::Continue { stop_of: Some(stop.stop_of), next_title: stop.next_title })),
		};
	}
	if !has_teacher_words {
		return Waits::Nothing(Some(NextKey::StartAgain));
	}
	Waits::Nothing(None)
}

/// What the look draws the lesson page from.
pub(crate) struct LessonModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<LessonPage>,
	pub(crate) teacher: SharedString,
	pub(crate) space: Option<crate::pages::home::SpaceRef>,
	pub(crate) activity_open: bool,
	pub(crate) dock_width: Option<f32>,
}

impl LessonModel {
	pub(crate) fn new(data: &Snapshot, space: Option<&SharedString>, frame: Entity<Frame>, page: Entity<LessonPage>, activity_open: bool, dock_width: Option<f32>) -> LessonModel {
		let space = space.and_then(|id| data.spaces.ready()?.iter().find(|each| &each.id == id)).map(crate::pages::home::SpaceRef::of);
		LessonModel { frame, page, teacher: data.teacher_name(), space, activity_open, dock_width }
	}
}
