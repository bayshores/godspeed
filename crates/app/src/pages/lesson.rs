//! The lesson page's state and model, with no look in it. `LessonPage` holds the open lesson's
//! persisted blocks, live work, waiting question or next key, writing box, find state and scroll
//! handles. `lesson_stream` owns the live `gs_services` turn stream and mutations.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::contracts::chat::ChatKind;
use gs_core::contracts::ideas::IdeaPick;
use gs_core::session::turn_cause::TurnCause;

use super::activity::Doing;
use super::lesson_approvals::ApprovalUi;
use super::lesson_move_offer::MoveOfferUi;
use super::lesson_find::{Find, Reveal};
pub(crate) use super::lesson_find::shown_words;
use super::lesson_homework::LessonHomework;
use super::lesson_next::derive_waits;
use super::lesson_turns::Failed;
pub(crate) use super::lesson_panels::LessonPanels;
pub(crate) use super::lesson_state::{Answer, AnsweredBlock, Arrivals, Asking, CitationOpened, ColumnMoves, HoveredCitation, LessonPlanSnapshot, Waits};
use crate::derive::ideas::IdeaFacts;
use crate::derive::learner_files::LearnerFile;
use crate::frame::Frame;
use crate::kit::dialog::Open;
use crate::kit::lesson::code_question::{CodeEditorBox, CodeEvent};
use crate::kit::pan_zoom::FitView;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::agent_models::AgentModels;
use crate::records::feed::Feed;
use crate::records::lesson::{ApprovalItem, BackgroundJob, KeptItem, LessonLoad, LessonRecord, StepJump};
use crate::records::lesson_items::{ConcludedRecord, FigureData};
use crate::records::lesson_start::FirstLine;
use crate::records::lesson_sheets::VisualFigure;
use crate::records::plugins_runtime::DemoArtifact;
use crate::view_state::{LessonDraft, ViewState, dock_key};
use crate::writing::{BoxEvent, MathBand, WritingBox};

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
	/// The next topic's title above its opener.
	UpNext { title: SharedString },
}

/// What the wait shows while the teacher or a background helper works.
#[derive(Clone)]
pub(crate) struct Work {
	/// True while a main teacher turn is running; false when only background jobs or their approvals wait.
	pub(crate) turn_live: bool,
	pub(crate) cause: TurnCause,
	pub(crate) number: Option<usize>,
	pub(crate) opened: Moment,
	pub(crate) writing: Option<Moment>,
	pub(crate) approvals: Vec<ApprovalItem>,
	pub(crate) reading: Option<FigureData>,
	pub(crate) jobs: Vec<BackgroundJob>,
}

impl Work {
	/// Whether the page waits on it: a turn runs, or a request waits for its answer.
	pub(crate) fn is_waited_for(&self) -> bool {
		self.turn_live || !self.approvals.is_empty()
	}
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
	/// The Ideas rows its teacher can carry out, as the service read them; until then, those
	/// needing no tool.
	pub(crate) ideas: Vec<IdeaPick>,
	/// The model the lesson's next reply runs on; None is the agent's own default.
	pub(crate) chat_model: Option<SharedString>,
	/// The reasoning effort the lesson's next reply asks for; None is the model's own default.
	pub(crate) chat_effort: Option<SharedString>,
	/// What the go-ahead key says depends on these, from the record.
	pub(crate) kind: ChatKind,
	pub(crate) plan_running: bool,
	/// A question waits that the learner must answer first, so a line sent now goes around it.
	pub(super) must_answer_first: bool,
	pub(super) teacher_spoke: bool,
	/// The record holds no learner line or pick yet.
	pub(super) unstarted: bool,
	/// The newest problem was given up or discarded, so the go-ahead waits while its solution is read.
	pub(super) after_give_up: bool,
	/// The lesson rests at its last topic's stop.
	pub(crate) at_end: bool,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) plan_jumps: Vec<Option<StepJump>>,
	/// Which steps the teacher asked about before the current one, and the plan's links, for its map.
	pub(crate) plan_visited: Vec<bool>,
	pub(crate) plan_links: Vec<(usize, usize)>,
	pub(crate) done: usize,
	pub(crate) current: Option<usize>,
	pub(crate) lit: Option<(usize, Moment)>,
	pub(crate) printed: bool,
	pub(crate) blocks: Rc<Vec<Block>>,
	pub(crate) kept: Vec<KeptItem>,
	pub(crate) reading_file_id: Option<SharedString>,
	pub(crate) hovered_citation: Option<HoveredCitation>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) work: Option<Work>,
	pub(crate) waits: Waits,
	pub(crate) waits_changed: Option<Moment>,
	pub(crate) failure: Option<Failed>,
	pub(crate) sending: bool,
	pub(super) ending_plan: bool,
	pub(crate) show_thinking: bool,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) written_input: Entity<TextareaState>,
	/// A written answer drawn as math while it is typed.
	pub(crate) written_math: Entity<MathBand>,
	pub(super) written_pending: Option<String>,
	pub(crate) code_editor: Entity<CodeEditorBox>,
	pub(crate) column: ScrollHandle,
	pub(crate) following: bool,
	pub(crate) moves: ColumnMoves,
	/// Set when a fresh check arrives live so short windows scroll its prompt into view at the top.
	pub(crate) pending_check_scroll: Cell<bool>,
	/// True when the lesson is currently drawn inside the wide (`>= 960 pt`) workspace shell
	/// rather than the standalone narrow lesson sheet (which also shows when a side pane leaves the
	/// page less than `960 pt`).
	pub(crate) in_wide_workspace: Cell<bool>,
	pub(crate) find: Option<Find>,
	pub(super) reveal: Reveal,
	pub(super) saved_draft: Option<LessonDraft>,
	pub(crate) homework: LessonHomework,
	pub(crate) panels: LessonPanels,
	pub(crate) approvals: ApprovalUi,
	pub(crate) move_offer: MoveOfferUi,
	pub(crate) stopping_jobs: HashSet<SharedString>,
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
	pub(super) _written_input: Subscription,
	pub(super) _written_math: Subscription,
	pub(super) _code_editor: Subscription,
	pub(super) _opened: HashMap<EntityId, [Subscription; 4]>,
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
		let written_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Your answer").auto_grow(3, 8).submit_on_enter(false));
		let _written_input = cx.subscribe(&written_input, |page, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				page.persist_draft(cx);
				cx.notify();
			}
		});
		let written_math = cx.new(|cx| MathBand::new(&written_input, cx));
		let _written_math = cx.observe(&written_math, |_, _, cx| cx.notify());
		let code_editor = cx.new(|cx| CodeEditorBox::new(window, cx));
		// Its one event is a change.
		let _code_editor = cx.subscribe(&code_editor, |page, _, _: &CodeEvent, cx| {
			page.sync_writing_box(cx);
			page.persist_draft(cx);
			cx.notify();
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
			ideas: IdeaPick::needing_no_tool(),
			chat_model: None,
			chat_effort: None,
			kind: ChatKind::Chat,
			plan_running: false,
			must_answer_first: false,
			teacher_spoke: false,
			unstarted: true,
			after_give_up: false,
			at_end: false,
			plan_steps: Vec::new(),
			plan_jumps: Vec::new(),
			plan_visited: Vec::new(),
			plan_links: Vec::new(),
			done: 0,
			current: None,
			lit: None,
			printed: false,
			blocks: Rc::new(Vec::new()),
			kept: Vec::new(),
			reading_file_id: None,
			hovered_citation: None,
			steps: Vec::new(),
			work: None,
			waits: Waits::Nothing(None),
			waits_changed: None,
			failure: None,
			sending: false,
			ending_plan: false,
			show_thinking: false,
			writing,
			written_input,
			written_math,
			written_pending: None,
			code_editor,
			column: ScrollHandle::new(),
			following: true,
			moves: ColumnMoves::default(),
			pending_check_scroll: Cell::new(false),
			in_wide_workspace: Cell::new(false),
			find: None,
			reveal: Reveal::new(),
			saved_draft: None,
			homework: LessonHomework::new(),
			panels: LessonPanels::new(),
			approvals: ApprovalUi::new(),
			move_offer: MoveOfferUi::default(),
			stopping_jobs: HashSet::new(),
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
			_written_input,
			_written_math,
			_code_editor,
			_opened: HashMap::new(),
		}
	}

	/// The column's layout changes on purpose (a check arrives, an answer glides), so the next draw
	/// takes the view as it finds it, not as moved by the learner.
	pub(crate) fn let_go_of_view(&self) {
		let mut follow = self.moves.follow.get();
		follow.let_go();
		self.moves.follow.set(follow);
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

	/// The folder the chat works in, when it was begun in a terminal (`LessonSummary::folder`).
	pub(crate) fn folder(&self, cx: &App) -> Option<SharedString> {
		let id = self.chat_id.as_ref()?;
		self.feed.read(cx).data().lessons.ready()?.iter().find(|row| row.id == *id)?.folder.clone()
	}

	pub(crate) fn is_record_loaded(&self) -> bool {
		self.record_loaded
	}

	/// A chat in no space, from before every chat had one: read-only until it is moved into one.
	pub(crate) fn unsorted(&self) -> bool {
		self.chat_id.is_some() && self.record_loaded && self.space.is_none()
	}

	/// Whether the right column's Plan tab has something to show: an open problem, a problem list
	/// or a running plan.
	pub(crate) fn has_active_plan(&self) -> bool {
		self.homework.open_problem.is_some() || self.has_problem_list() || (self.plan_running && !self.plan_steps.is_empty())
	}

	/// Readout of any teacher passage in the reading column that carries laid-out math, for the self-test.
	pub(crate) fn passage_readout(&self, cx: &App) -> Option<Result<usize, String>> {
		self.blocks.iter().find_map(|block| match block {
			Block::Passage { text, .. } => text.read(cx).readout(cx),
			_ => None,
		})
	}

	pub(crate) fn busy(&self) -> bool {
		self.work.as_ref().is_some_and(|work| work.turn_live)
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
		} else if let Some(line) = self.work.as_ref().and_then(|work| work.jobs.last()).map(|job| job.line.clone()) {
			Doing::Working(Some(line))
		} else {
			Doing::Idle
		}
	}

	/// Opens a real saved lesson `chat_id` (or resets in fixed-snapshot mode when `app` is None).
	pub(crate) fn open_chat(
		&mut self,
		chat_id: SharedString,
		space_hint: Option<SharedString>,
		first_line: Option<FirstLine>,
		initial_drafts: Vec<crate::writing::attachments::DraftAttachment>,
		view: &ViewState,
		cx: &mut Context<Self>,
	) {
		if self.chat_id.as_ref() == Some(&chat_id) && self.app.is_none() {
			return;
		}
		self.reset_view(Some(chat_id.clone()), space_hint, cx);
		self.apply_saved_draft(view.drafts.get(chat_id.as_ref()).cloned(), cx);
		self.panels.restore_dock(view.kept(&dock_key(&chat_id)));
		if self.app.is_some() {
			self.watch_chat(chat_id.clone(), cx);
			let first = first_line.filter(|first| !first.is_empty()).or_else(|| (!initial_drafts.is_empty()).then(|| FirstLine::Typed(String::new())));
			if let Some(first) = first {
				self.read_title(chat_id.clone(), cx);
				self.start_initial_turn(first, initial_drafts, cx);
			} else {
				self.reload_chat(chat_id.clone(), cx);
				self.refresh_review(chat_id, cx);
			}
		}
		cx.notify();
	}

	/// Detaches live listeners when leaving the lesson page and returns the departing chat's
	/// snapshot draft so `Frame` persists it synchronously before switching `chat_id`.
	pub(crate) fn leave_chat(&mut self, cx: &mut Context<Self>) -> Option<(String, LessonDraft)> {
		let outgoing = self.take_current_draft(cx);
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._extras = Task::ready(());
		self._work = Task::ready(());
		// With its listener gone the work would go stale, so the teacher's key stops reading it.
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.lesson_work(None, Vec::new(), cx)));
		}
		self._stream = Task::ready(());
		self._stream_flush = Task::ready(());
		self.stream_buffered = None;
		self.stream_last_flush = None;
		self.stream_flush_pending = false;
		self.stream_passage = None;
		self.stream_chat = None;
		self.reading_file_id = None;
		self.hovered_citation = None;
		self.enlarged = None;
		self.panels.cancel_doc_loads();
		outgoing
	}

	pub(super) fn reset_view(&mut self, chat_id: Option<SharedString>, space: Option<SharedString>, cx: &mut Context<Self>) {
		let known = chat_id.as_ref().and_then(|id| {
			self.feed.read(cx).data().lessons.ready()?.iter().find(|row| row.id == *id).cloned()
		});
		self.chat_id = chat_id;
		self.title = known.as_ref().map(|row| row.title.clone()).unwrap_or_else(|| SharedString::from("Lesson"));
		self.record_loaded = false;
		self.moves = ColumnMoves::default();
		self.space = space.or_else(|| known.and_then(|row| row.space_id));
		self.deadline_id = None;
		self.ideas = IdeaPick::needing_no_tool();
		let defaults = self.feed.read(cx).data().models.clone();
		self.chat_model = defaults.default_model;
		self.chat_effort = defaults.default_effort;
		self.kind = ChatKind::Chat;
		self.plan_running = false;
		self.teacher_spoke = false;
		self.unstarted = true;
		(self.after_give_up, self.at_end) = (false, false);
		self.plan_steps.clear();
		self.plan_jumps.clear();
		self.plan_visited.clear();
		self.plan_links.clear();
		self.reveal.clear();
		self.done = 0;
		self.current = None;
		self.lit = None;
		self.printed = false;
		Rc::make_mut(&mut self.blocks).clear();
		self.kept.clear();
		self.reading_file_id = None;
		self.hovered_citation = None;
		self.steps.clear();
		self.work = None;
		self.waits = Waits::Nothing(None);
		self.waits_changed = None;
		self.failure = None;
		self.sending = false;
		self.ending_plan = false;
		self.show_thinking = false;
		self.following = true;
		self.pending_check_scroll.set(false);
		self.find = None;
		self.saved_draft = None;
		self.homework.reset();
		self.panels.reset();
		self.approvals.reset();
		self.move_offer = MoveOfferUi::default();
		self.stopping_jobs.clear();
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
		self.set_written_text(String::new());
		self.code_editor.update(cx, |ed, cx| ed.clear(cx));
		self.tell_frame_work(cx);
	}

	/// Applies a loaded snapshot of a persisted lesson and its live work.
	pub(crate) fn apply_load(&mut self, load: LessonLoad, cx: &mut Context<Self>) {
		self.chat_model = load.model;
		self.chat_effort = load.effort;
		// A pick that never reached the record is newer than any failure saved there, so Try again
		// sends it, not an older turn.
		let saved = load.failure.map(Failed::line);
		self.failure = self.failure.take().filter(|failed| failed.pick.is_some()).or_else(|| saved.clone());
		let space = self.space.clone();
		// The open problem first, so the record's go-ahead and box words read the current one.
		self.apply_extras(load.extras, false, cx);
		if let Some(record) = load.record {
			self.apply_record(record, load.running, cx);
		}
		// Its thing gone (the plan ended, the problem closed, the chat moved space), the pick goes.
		if self.failure.as_ref().and_then(|failed| failed.pick.as_ref()).is_some_and(|(_, on)| self.space != space || !self.chat_fact().holds(on)) {
			self.failure = saved;
		}
		self.hydrate_review_marker(&load.reviews);
		self.apply_work(load.work, load.running, cx);
		self.refresh_frame(cx);
		cx.notify();
	}

	pub(crate) fn apply_record(&mut self, record: LessonRecord, running: bool, cx: &mut Context<Self>) {
		let first_load = !self.record_loaded;
		let was_end = self.at_end;
		let prev_done = self.done;
		let prev_turn = self.in_turn_id().cloned();
		self.title = record.title;
		if self.app.is_some() || record.space_id.is_some() {
			self.space = record.space_id;
		}
		self.deadline_id = record.deadline_id;
		(self.kind, self.plan_running, self.teacher_spoke, self.after_give_up, self.unstarted) = (record.kind, record.plan_running, record.teacher_spoke, record.after_give_up, record.unstarted);
		self.at_end = record.at_end && record.pending.is_none();
		self.must_answer_first = record.must_answer_first;
		self.plan_visited = record.plan.steps.iter().map(|s| s.visited).collect();
		self.plan_links = record.plan.links;
		(self.plan_steps, self.plan_jumps) = record.plan.steps.into_iter().map(|s| (s.title, s.jump)).unzip();
		self.done = record.plan.done;
		self.current = record.plan.current;
		if self.done > prev_done && prev_done > 0 {
			self.lit = Some((self.done - 1, Moment::now(cx)));
		}
		self.kept = record.kept;
		let gained = self.rebuild_blocks(record.items, &record.sheet_labels, running, cx);
		self.record_loaded = true;
		let mut next_waits = derive_waits(record.pending, record.unstarted, record.teacher_spoke, running, self.failure.is_some());
		// What came shows once the letters above it have begun to show, so the page reads in order.
		let below_last = matches!(next_waits, Waits::Asking(_)) || self.at_end;
		let shows = Moment::now(cx).after(self.hurry_covered_passages(below_last, cx).unwrap_or_default());
		if !first_load {
			self.moves.arrivals.came(gained, shows);
		}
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
				asking.opened = (!first_load).then_some(shows);
				self.pending_check_scroll.set(true);
				self.restore_asking_draft(asking, cx);
			} else {
				self.set_written_text(String::new());
			}
			self.waits = next_waits;
			self.waits_changed = (!first_load).then_some(shows);
			if !first_load {
				self.let_go_of_view();
			}
		}
		self.refresh_go();
		if !first_load && !was_end && self.at_end {
			// The end line rises in from when it shows.
			self.waits_changed = Some(shows);
			self.homework.reveal_end_notes_at_finish(cx);
			self.let_go_of_view();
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

	pub(super) fn sync_writing_box(&self, cx: &mut Context<Self>) {
		let attach = !self.busy() && !self.sending;
		self.writing.update(cx, |box_, cx| box_.set_state(crate::derive::lesson_box::COMPOSER_PLACEHOLDER.into(), attach, cx));
	}

	pub(crate) fn toggle_printed(&mut self, cx: &mut Context<Self>) {
		self.printed = !self.printed;
		cx.notify();
	}

	pub(super) fn tell_frame_work(&self, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		let cause = self.work.as_ref().filter(|work| work.turn_live).map(|work| work.cause);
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
	/// The open problem, from the plan bar of a chat with no right column.
	Problem,
}

/// What the look draws the lesson page from.
pub(crate) struct LessonModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<LessonPage>,
	pub(crate) teacher: SharedString,
	pub(crate) space: Option<crate::records::spaces::SpaceRef>,
	/// The space this chat is offered a move to.
	pub(crate) move_offer: Option<crate::records::spaces::SpaceRef>,
	pub(crate) dock_width: Option<f32>,
	pub(crate) agent_models: AgentModels,
	/// What Ideas aims at besides the chat itself: its space, deadlines and open file.
	pub(crate) ideas: Rc<IdeaFacts>,
}
