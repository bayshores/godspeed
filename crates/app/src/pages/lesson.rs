//! The lesson page's state and model, with no look in it. `LessonPage` holds the open lesson's
//! persisted blocks, live work, waiting question or next key, writing box, find state and scroll
//! handles. `lesson_stream` owns the live `gs_services` turn stream and mutations.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::TextareaState;
use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window};
use gs_core::contracts::chat::ChatKind;
use gs_core::contracts::ideas::IdeaPick;

use super::activity::Doing;
use super::lesson_approvals::ApprovalUi;
use super::lesson_move_offer::MoveOfferUi;
use super::lesson_drafts::LessonEditors;
use super::lesson_find::{Find, Reveal};
pub(crate) use super::lesson_find::shown_words;
use super::lesson_homework::LessonHomework;
use super::lesson_next::derive_waits;
pub(crate) use super::lesson_panels::LessonPanels;
pub(crate) use super::lesson_state::{
	Answer, AnsweredBlock, Arrivals, Asking, CitationOpened, ColumnMoves, Enlarged, Failed, FixturePausedPlan, HoveredCitation, LessonPlanSnapshot, TryAgain, Waits, Work,
};
use crate::derive::ideas::IdeaFacts;
use crate::derive::learner_files::LearnerFile;
use crate::frame::Frame;
use crate::kit::agent_card::AgentSetupState;
use crate::kit::dialog::Open;
use crate::kit::lesson::code_question::CodeEditorBox;
use crate::kit::lesson::review::FromEarlierRow;
use crate::kit::pan_zoom::FitView;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::agent_models::AgentModels;
use crate::records::feed::Feed;
use crate::records::lesson::{KeptItem, LessonLoad, LessonRecord, StepJump};
use crate::records::lesson_items::{ConcludedRecord, FigureData, ToolGroupRecord};
use crate::records::lesson_start::FirstLine;
use crate::records::lesson_sheets::{PosedProblem, VisualFigure};
use crate::records::plugins_runtime::DemoArtifact;
use crate::view_state::{LessonDraft, ViewState, dock_key};
use crate::writing::attachments::{DraftAttachment, WaitingFiles};
use crate::writing::{MathBand, WritingBox};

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
	/// An answered question from earlier: its marker's `id`, the key it was `asked` under and its card.
	FromEarlier { id: SharedString, asked: SharedString, row: Box<FromEarlierRow> },
	Problem(Box<PosedProblem>),
	Concluded(ConcludedRecord),
	/// A quiet line of what happened to the lesson itself: "Problem 3 discarded", "Stopped".
	Aside(SharedString),
	Thinking { id: SharedString, text: SharedString, files: Vec<LearnerFile> },
	/// The next topic's title above its opener.
	UpNext { title: SharedString },
	/// One or more consecutive inline tool calls grouped right where they ran.
	ToolGroup(ToolGroupRecord),
	/// Visible card where the learner ended a study plan; only the latest resumable one shows
	/// `Resume plan`.
	PlanEnded { id: SharedString, can_resume: bool },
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
	/// The newest problem was given up or discarded, so the lesson waits for the learner's go-ahead.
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
	/// The agent's setup, read while a failed reply shows: its card takes the line's place while the
	/// agent cannot run.
	pub(crate) setup: Entity<AgentSetupState>,
	pub(crate) sending: bool,
	pub(crate) resuming_plan: bool,
	/// Floating Undo notice id raised when ending the plan, dismissed if Resume is clicked first.
	pub(crate) plan_ended_notice: Option<u64>,
	/// Stashed wait state for fixture-mode (`app == None`) End -> Undo / Resume fidelity.
	pub(super) fixture_paused_plan: Option<FixturePausedPlan>,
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
	/// The pictures and PDFs waiting in the boxes of the chats the learner left, by chat. They live
	/// only here, and are never written to disk.
	pub(super) waiting_files: HashMap<SharedString, WaitingFiles>,
	pub(crate) homework: LessonHomework,
	pub(crate) panels: LessonPanels,
	pub(crate) approvals: ApprovalUi,
	pub(crate) move_offer: MoveOfferUi,
	pub(crate) stopping_jobs: HashSet<SharedString>,
	/// The diagram or figure shown large over the lesson, kept here so a reload never closes it.
	pub(crate) enlarged: Option<(Enlarged, Open, Entity<FitView>)>,
	pub(super) stream_passage: Option<(Entity<TeacherText>, String)>,
	/// Starting index in `self.blocks` of the active turn's live tail (passages + inline tool
	/// groups), preserved across mid-turn `RecordChanged` reloads without duplicating blocks.
	pub(crate) live_blocks_start: Option<usize>,
	/// Moments when inline tool rows were toggled, so `check_gliding` suppresses false `scrolled_up`.
	pub(crate) tool_toggle_moments: HashMap<SharedString, Moment>,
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
	/// Counts the sends, and the times the page left a chat, so a late answer to a send knows the
	/// page has moved on.
	pub(super) sends: u64,
	pub(super) _setup: [Subscription; 2],
	pub(super) _writing: Subscription,
	pub(super) _written_input: Subscription,
	pub(super) _written_math: Subscription,
	pub(super) _code_editor: Subscription,
	pub(super) _opened: HashMap<EntityId, [Subscription; 4]>,
}

impl LessonPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, feed: Entity<Feed>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let LessonEditors { writing, written_input, written_math, code_editor, subs: [_writing, _written_input, _written_math, _code_editor] } = LessonEditors::new(window, cx);
		let setup = cx.new(|cx| AgentSetupState::new_deferred(app.clone(), window, cx));
		let _setup = [
			cx.observe(&setup, |_, _, cx| cx.notify()),
			cx.observe_self(|page, cx| {
				let failed = page.reply_failed();
				page.setup.update(cx, |setup, cx| setup.set_active(failed, cx));
			}),
		];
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
			setup,
			sending: false,
			resuming_plan: false,
			plan_ended_notice: None,
			fixture_paused_plan: None,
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
			waiting_files: HashMap::new(),
			homework: LessonHomework::new(),
			panels: LessonPanels::new(),
			approvals: ApprovalUi::new(),
			move_offer: MoveOfferUi::default(),
			stopping_jobs: HashSet::new(),
			enlarged: None,
			stream_passage: None,
			live_blocks_start: None,
			tool_toggle_moments: HashMap::new(),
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
			sends: 0,
			_setup,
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
		initial_drafts: Vec<DraftAttachment>,
		view: &ViewState,
		cx: &mut Context<Self>,
	) {
		if self.chat_id.as_ref() == Some(&chat_id) && self.app.is_none() {
			return;
		}
		self.set_files_aside(cx);
		self.approvals.set_aside(self.chat_id.as_ref());
		self.reset_view(Some(chat_id.clone()), space_hint, cx);
		self.apply_saved_draft(view.drafts.get(chat_id.as_ref()).cloned(), cx);
		self.restore_files(&chat_id, cx);
		self.approvals.restore(&chat_id);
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
		self.sends = self.sends.wrapping_add(1);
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
		self.live_blocks_start = None;
		self.tool_toggle_moments.clear();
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
		self.resuming_plan = false;
		self.plan_ended_notice = None;
		self.fixture_paused_plan = None;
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
		self.live_blocks_start = None;
		self.tool_toggle_moments.clear();
		self.stream_chat = None;
		self.stream_buffered = None;
		self.stream_last_flush = None;
		self.stream_flush_pending = false;
		self._stream_flush = Task::ready(());
		self._events = Task::ready(());
		self._load = Task::ready(());
		self._extras = Task::ready(());
		self._stream = Task::ready(());
		self.sends = self.sends.wrapping_add(1);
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
		// What never reached the record is newer than any failure saved there, so its line stays and
		// Try again sends it, not an older turn. A line with no key gives way to a failed reply's.
		let saved = load.failure.map(Failed::line);
		self.failure = self.failure.take().filter(|failed| !failed.is_reply() && (failed.has_key() || saved.is_none())).or_else(|| saved.clone());
		let space = self.space.clone();
		// The open problem first, so the record's go-ahead and box words read the current one.
		self.apply_extras(load.extras, false, cx);
		// The work before the record, whose go-ahead key shows only once the teacher has stopped.
		self.apply_work(load.work, load.running, cx);
		if let Some(record) = load.record {
			self.apply_record(record, load.running, cx);
		}
		// Its thing gone (the plan ended, the problem closed, the chat moved space), the pick goes.
		if matches!(&self.failure, Some(Failed { again: TryAgain::Pick(_, on), .. }) if self.space != space || !self.chat_fact().holds(on)) {
			self.failure = saved;
		}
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
		(self.kind, self.plan_running, self.teacher_spoke, self.after_give_up) = (record.kind, record.plan_running, record.teacher_spoke, record.after_give_up);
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
		let mut items = record.items;
		let review_stays = self.review_stays(&mut items, running && record.pending.is_none());
		let gained = self.rebuild_blocks(items, &record.sheet_labels, running, cx);
		self.record_loaded = true;
		let mut next_waits = derive_waits(record.pending, record.unstarted, record.teacher_spoke, running, self.reply_failed());
		// What came shows once the letters above it have begun to show, so the page reads in order.
		let below_last = matches!(next_waits, Waits::Asking(_)) || self.at_end;
		let shows = Moment::now(cx).after(self.hurry_covered_passages(below_last, cx).unwrap_or_default());
		if !first_load {
			self.moves.arrivals.came(gained, shows);
		}
		let same_question = matches!((&self.waits, &next_waits), (Waits::Asking(a), Waits::Asking(b)) if a.question.tool_call_id == b.question.tool_call_id);
		if !same_question && !review_stays {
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
			// Find leaves out the card of the check in turn, so another turn changes its count.
			self.refresh_find(cx);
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
		if let Some(chat_id) = self.chat_id.clone() {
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
