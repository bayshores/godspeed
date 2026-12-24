//! Mock Exam page state (`/space/mock/:spaceId/:mockId`): owns the loaded `MockViewRecord`,
//! per-question working buffers (`Work`), live 1-second exam countdown while running, 4-second
//! and blur/switch auto-save, and live `EventKind::MocksChanged` reloads. Interactive mutations
//! live in `pages/mock_actions.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{EditorState, InputEvent, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, px};
use gs_base::clock;
use gs_base::events::EventKind;
use gs_core::mocks::mock::{MockLanguage, MockState};
use gs_services::mocks::mocks::NO_SUCH_MOCK;

use crate::bridge;
use crate::derive::mock::{Work, answer_json, is_answered, is_saved, starter_code, work_of};
use crate::derive::progress::join_and;
use crate::frame::Frame;
use gs_json::Json;
use crate::kit::dialog::Open;
use crate::motion::scroll;
use crate::pages::space_files::tell;
use crate::pages::{Place, SpacePage};
use crate::reading::TeacherText;
use crate::records::Read;
use crate::records::mock::{MockQuestion, MockRecord, MockViewRecord, QuestionBody, RunOutcomeRecord, read_mock_view};
use crate::writing::put_words;

const SAVE_EVERY: Duration = Duration::from_secs(4);
const TICK_EVERY: Duration = Duration::from_secs(1);
/// The page looks at the clock every `SAVE_EVERY`, so in a longer gap than this the computer slept.
const ASLEEP_AFTER_MS: i64 = 60_000;
/// What the page says of a mock that could not be read, alone or under the answer it still holds.
pub(crate) const COULD_NOT_LOAD: &str = "This mock couldn't load.";

/// State entity owned by `Frame` for the active Mock Exam page.
pub(crate) struct MockPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(crate) space_id: SharedString,
	pub(crate) mock_id: SharedString,
	pub(crate) view: Read<MockViewRecord>,
	pub(crate) at: usize,
	pub(crate) works: HashMap<String, Work>,
	loaded_mock: Option<SharedString>,
	pub(super) preferred_lang: MockLanguage,
	pub(super) dirty: bool,
	/// Question ids whose latest local edits have not yet been acknowledged by the server.
	pub(crate) unsaved: HashSet<String>,
	opened_at_ms: i64,
	/// When the page last looked at the clock for the time on the question.
	seen_at_ms: i64,
	pub(crate) clock_left: Option<u64>,
	pub(super) time_up_fired: bool,
	pub(super) active: bool,
	freeze_clock: bool,
	pub(crate) action_busy: bool,
	pub(crate) action_error: Option<SharedString>,
	pub(crate) confirm_end: Option<Open>,
	pub(crate) confirm_remove: bool,
	pub(crate) confirm_start_over: bool,
	pub(crate) running_examples: bool,
	/// The last run of each question in each language, with the code that ran.
	pub(crate) run_outcomes: HashMap<(String, &'static str), (String, RunOutcomeRecord)>,
	/// Questions started over in a language since their last run there began, whose results are not wanted.
	pub(super) started_over: HashSet<(String, &'static str)>,
	pub(crate) wrote_open: HashSet<String>,
	pub(crate) text_input: Entity<TextareaState>,
	pub(crate) code_editor: Entity<EditorState>,
	loading_inputs: bool,
	pub(super) pending_text_load: Option<String>,
	pub(super) pending_code_load: Option<(MockLanguage, String)>,
	statement_texts: HashMap<String, Entity<TeacherText>>,
	feedback_texts: HashMap<String, Entity<TeacherText>>,
	pub(crate) page_scroll: ScrollHandle,
	_load: Task<()>,
	pub(super) saves: HashMap<String, Task<()>>,
	pub(super) _action: Task<()>,
	pub(super) _run: Task<()>,
	pub(super) _timer: Task<()>,
	pub(super) _autosave: Task<()>,
	_events: Task<()>,
	_inputs: [Subscription; 2],
}

impl MockPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
		let text_input = cx.new(|cx| TextareaState::new(window, cx).placeholder("Write your answer here.").auto_grow(6, 20).submit_on_enter(false));
		let code_editor = cx.new(|cx| EditorState::new(window, cx).language("javascript").folding(false).scroll_beyond_last_line(Some(0)));
		let sub_text = cx.subscribe(&text_input, |this, state, event: &InputEvent, cx| match event {
			InputEvent::Change if !this.loading_inputs => {
				let text = state.read(cx).value().to_string();
				this.on_text_change(text, cx);
			}
			InputEvent::Blur if !this.loading_inputs && this.dirty => this.save_current_answer(cx),
			_ => {}
		});
		let sub_code = cx.subscribe(&code_editor, |this, state, event: &InputEvent, cx| match event {
			InputEvent::Change if !this.loading_inputs => {
				let code = state.read(cx).value().to_string();
				this.on_code_change(code, cx);
			}
			InputEvent::Blur if !this.loading_inputs && this.dirty => this.save_current_answer(cx),
			_ => {}
		});
		Self {
			frame,
			app,
			space_id: SharedString::default(),
			mock_id: SharedString::default(),
			view: Read::Waiting { since: Instant::now() },
			at: 0,
			works: HashMap::new(),
			loaded_mock: None,
			preferred_lang: MockLanguage::Javascript,
			dirty: false,
			unsaved: HashSet::new(),
			opened_at_ms: clock::now_ms(),
			seen_at_ms: clock::now_ms(),
			clock_left: None,
			time_up_fired: false,
			active: false,
			freeze_clock: false,
			action_busy: false,
			action_error: None,
			confirm_end: None,
			confirm_remove: false,
			confirm_start_over: false,
			running_examples: false,
			run_outcomes: HashMap::new(),
			started_over: HashSet::new(),
			wrote_open: HashSet::new(),
			text_input,
			code_editor,
			loading_inputs: false,
			pending_text_load: None,
			pending_code_load: None,
			statement_texts: HashMap::new(),
			feedback_texts: HashMap::new(),
			page_scroll: ScrollHandle::new(),
			_load: Task::ready(()),
			saves: HashMap::new(),
			_action: Task::ready(()),
			_run: Task::ready(()),
			_timer: Task::ready(()),
			_autosave: Task::ready(()),
			_events: Task::ready(()),
			_inputs: [sub_text, sub_code],
		}
	}

	/// Opens `mock` inside `space`, resetting per-mock transient state and subscribing to live
	/// `EventKind::MocksChanged` updates.
	pub(crate) fn open(&mut self, space: SharedString, mock: SharedString, kept_language: Option<&Json>, cx: &mut Context<Self>) {
		if let Some(language) = kept_language.and_then(MockLanguage::parse) {
			self.preferred_lang = language;
		}
		let same = self.space_id == space && self.mock_id == mock && !matches!(self.view, Read::Failed(_));
		if same && self.active {
			return;
		}
		self.active = true;
		if same {
			// The time away from the page is not time spent on the question.
			self.count_from_now();
			self.subscribe_events(space, cx);
			self.sync_loops(cx);
			self.reload(cx);
			cx.notify();
			return;
		}
		// The page forgets the mock it leaves behind, so what is still unsaved there is sent a last
		// time, and a save refused after this says so in a notice.
		self.save_refused_answers(cx);
		for (_, save) in self.saves.drain() {
			save.detach();
		}
		self.space_id = space.clone();
		self.mock_id = mock;
		self.view = Read::Waiting { since: Instant::now() };
		self.at = 0;
		self.works.clear();
		self.loaded_mock = None;
		self.dirty = false;
		self.unsaved.clear();
		self.count_from_now();
		self.clock_left = None;
		self.time_up_fired = false;
		self.freeze_clock = false;
		self.action_busy = false;
		self.action_error = None;
		self.confirm_end = None;
		self.confirm_remove = false;
		self.confirm_start_over = false;
		self.running_examples = false;
		self.run_outcomes.clear();
		self.wrote_open.clear();
		self.statement_texts.clear();
		self.feedback_texts.clear();
		self._action = Task::ready(());
		self._run = Task::ready(());
		self._timer = Task::ready(());
		self._autosave = Task::ready(());
		self.subscribe_events(space, cx);
		self.reload(cx);
		cx.notify();
	}

	fn subscribe_events(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self._events = match &self.app {
			Some(app) => bridge::on_event(&app.events, &[EventKind::MocksChanged], cx, move |this: &mut MockPage, event, cx| {
				if event.payload["spaceId"].as_str() == Some(space.as_ref()) {
					this.reload(cx);
				}
			}),
			None => Task::ready(()),
		};
	}

	/// Leaves the mock page: saves the open answer and the time spent on it, and stops live loops.
	/// The autosave stops itself once no answer is unsaved.
	pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
		// A pause or an end under way has sent the answers already, and would refuse one that comes after it.
		if self.dirty || !self.action_busy {
			self.save_current_answer(cx);
		}
		self.save_refused_answers(cx);
		self.active = false;
		self._timer = Task::ready(());
		self._events = Task::ready(());
		self.confirm_end = None;
	}

	/// Forgets the unsaved answers of a mock that was removed, because no save of them can go
	/// through anymore.
	pub(crate) fn forget_answers(&mut self) {
		self.unsaved.clear();
		self.saves.clear();
		self._action = Task::ready(());
		self._autosave = Task::ready(());
	}

	/// Re-reads the current mock from `gs_services`.
	pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let (space_id, mock_id) = (self.space_id.to_string(), self.mock_id.to_string());
		if space_id.is_empty() || mock_id.is_empty() {
			return;
		}
		if matches!(self.view, Read::Failed(_)) {
			self.view = Read::Waiting { since: Instant::now() };
			cx.notify();
		}
		let (expected_space, expected_mock) = (self.space_id.clone(), self.mock_id.clone());
		self._load = bridge::read(cx, "read mock view", move || read_mock_view(&app, &space_id, &mock_id), move |this, result, cx| {
			if this.space_id != expected_space || this.mock_id != expected_mock {
				return;
			}
			match result {
				Ok(Ok(view)) => this.apply_view(view, cx),
				Ok(Err(why)) | Err(why) => this.read_failed(why, cx),
			}
			cx.notify();
		});
	}

	/// A running mock with an answer not saved yet stays on the page, so its saves go on and the
	/// words are kept until its file can be read again. One that is gone takes no answer anymore.
	fn read_failed(&mut self, why: String, cx: &mut Context<Self>) {
		eprintln!("[mock] couldn't read {} of space {}: {why}", self.mock_id, self.space_id);
		if why != NO_SUCH_MOCK && self.is_running() && (self.dirty || !self.unsaved.is_empty()) {
			// The line about a refused answer says more, and stays.
			self.action_error.get_or_insert_with(|| COULD_NOT_LOAD.into());
			return;
		}
		self.view = Read::Failed(why);
		self.sync_loops(cx);
	}

	fn apply_view(&mut self, view: MockViewRecord, cx: &mut Context<Self>) {
		let prev_state = self.view.ready().map(|v| v.mock.state);
		let next_state = view.mock.state;
		let is_new_load = self.loaded_mock.as_ref() != Some(&view.mock.id) || self.works.is_empty();
		if is_new_load && !view.mock.questions.is_empty() {
			self.loaded_mock = Some(view.mock.id.clone());
			self.works = view
				.mock
				.questions
				.iter()
				.map(|q| (q.id.clone(), work_of(q.code_fn(), view.mock.answers.get(&q.id), self.preferred_lang)))
				.collect();
			self.at = view.mock.questions.iter().position(|q| !self.works.get(&q.id).is_some_and(|w| is_answered(q.code_fn(), w))).unwrap_or(0);
			self.count_from_now();
		} else {
			for q in &view.mock.questions {
				self.works.entry(q.id.clone()).or_insert_with(|| work_of(q.code_fn(), view.mock.answers.get(&q.id), self.preferred_lang));
			}
			if !view.mock.questions.is_empty() && self.at >= view.mock.questions.len() {
				self.at = 0;
			}
		}
		if prev_state != Some(next_state) || self.action_error.as_deref() == Some(COULD_NOT_LOAD) {
			self.action_error = None;
		}
		if prev_state == Some(MockState::Running) && matches!(next_state, MockState::Grading | MockState::Graded) {
			self.tell_unsaved_at_the_end(&view.mock, cx);
		}
		// The time on the start page or in a pause is not time spent on the question.
		if next_state == MockState::Running && prev_state.is_some_and(|prev| prev != MockState::Running) {
			self.count_from_now();
		}
		if next_state != MockState::Running {
			self.confirm_end = None;
		}
		self.rebuild_text_caches(&view, cx);
		let untimed_ready = next_state == MockState::Ready && view.mock.format_minutes.is_none();
		self.view = Read::Ready(view);
		if is_new_load || prev_state != Some(next_state) {
			self.queue_current_inputs();
			// Another mock or another stage of this one opens at its top.
			scroll::place(&self.page_scroll, px(0.));
		}
		// Only a timed mock waits for the learner: with no clock, the questions show as soon as they are written.
		if untimed_ready && !self.action_busy && self.action_error.is_none() {
			self.start_mock(cx);
		}
		self.sync_loops(cx);
	}

	/// Names in a notice the questions whose last changes the ended mock does not hold.
	fn tell_unsaved_at_the_end(&mut self, ended: &MockRecord, cx: &mut Context<Self>) {
		self.sync_open_widget_into_work(cx);
		let lost: Vec<SharedString> = ended
			.questions
			.iter()
			.enumerate()
			.filter(|(_, q)| self.works.get(&q.id).is_some_and(|work| !is_saved(q.code_fn(), work, ended.answers.get(&q.id))))
			.map(|(at, _)| (at + 1).to_string().into())
			.collect();
		if lost.is_empty() {
			return;
		}
		let questions = if lost.len() == 1 { "question" } else { "questions" };
		tell(&self.frame, format!("Mock {} ended before your last changes to {questions} {} were saved.", ended.n, join_and(&lost)).into(), true, cx);
	}

	fn rebuild_text_caches(&mut self, view: &MockViewRecord, cx: &mut Context<Self>) {
		for q in &view.mock.questions {
			if !self.statement_texts.contains_key(&q.id) {
				let statement = q.statement.clone();
				self.statement_texts.insert(q.id.clone(), cx.new(|cx| TeacherText::new(&statement, None, cx)));
			}
			if let Some(grade) = view.mock.grades.as_ref().and_then(|g| g.get(&q.id))
				&& !grade.feedback.is_empty()
				&& !self.feedback_texts.contains_key(&q.id)
			{
				let feedback = grade.feedback.clone();
				self.feedback_texts.insert(q.id.clone(), cx.new(|cx| TeacherText::new(&feedback, None, cx)));
			}
		}
	}

	fn sync_loops(&mut self, cx: &mut Context<Self>) {
		let Some(view) = self.view.ready() else {
			self.clock_left = None;
			self._timer = Task::ready(());
			self._autosave = Task::ready(());
			return;
		};
		let state = view.mock.state;
		let timed = view.mock.format_minutes.is_some();
		self.clock_left = match state {
			MockState::Running => view.mock.seconds_left(clock::now_ms()),
			MockState::Paused => view.mock.paused_left,
			_ => None,
		};
		self._timer = if state == MockState::Running && timed && !self.freeze_clock {
			if self.clock_left == Some(0) && !self.time_up_fired && self.end_mock_inner(true, cx) {
				Task::ready(())
			} else {
				self.spawn_clock_loop(cx)
			}
		} else {
			Task::ready(())
		};
		self._autosave = if state == MockState::Running && self.app.is_some() {
			self.spawn_autosave_loop(cx)
		} else {
			Task::ready(())
		};
	}

	pub(super) fn spawn_clock_loop(&self, cx: &mut Context<Self>) -> Task<()> {
		cx.spawn(async move |this, cx| {
			while {
				cx.background_executor().timer(TICK_EVERY).await;
				this.update(cx, |this, cx| this.on_clock_tick(cx)).unwrap_or(false)
			} {}
		})
	}

	pub(super) fn spawn_autosave_loop(&self, cx: &mut Context<Self>) -> Task<()> {
		cx.spawn(async move |this, cx| {
			while {
				cx.background_executor().timer(SAVE_EVERY).await;
				this.update(cx, |this, cx| this.on_autosave_tick(cx)).unwrap_or(false)
			} {}
		})
	}

	fn on_autosave_tick(&mut self, cx: &mut Context<Self>) -> bool {
		if !self.is_running() {
			return false;
		}
		self.skip_sleep();
		if self.dirty {
			self.save_current_answer(cx);
		}
		self.save_refused_answers(cx);
		self.active || !self.unsaved.is_empty()
	}

	fn on_clock_tick(&mut self, cx: &mut Context<Self>) -> bool {
		let Some(view) = self.view.ready() else {
			return false;
		};
		if view.mock.state != MockState::Running || view.mock.format_minutes.is_none() {
			return false;
		}
		let left = view.mock.seconds_left(clock::now_ms()).unwrap_or(0);
		self.clock_left = Some(left);
		cx.notify();
		!(left == 0 && !self.time_up_fired && self.end_mock_inner(true, cx))
	}

	pub(crate) fn is_running(&self) -> bool {
		self.view.ready().is_some_and(|v| v.mock.state == MockState::Running)
	}

	pub(crate) fn current_question(&self) -> Option<&MockQuestion> {
		self.view.ready()?.mock.questions.get(self.at)
	}

	/// Whether something is written for `question`, reading the open widget directly when it is on screen.
	pub(crate) fn is_answered(&self, question: &MockQuestion, cx: &App) -> bool {
		let Some(work) = self.works.get(&question.id) else { return false };
		if self.current_question().is_some_and(|q| q.id == question.id) {
			match &question.body {
				QuestionBody::Text if self.pending_text_load.is_none() => {
					return !self.text_input.read(cx).value().trim().is_empty();
				}
				QuestionBody::Code { fn_spec, .. } if self.pending_code_load.is_none() => {
					let live = self.code_editor.read(cx).value();
					let trimmed = live.trim();
					if !trimmed.is_empty() && trimmed != starter_code(fn_spec, work.language).trim() {
						return true;
					}
					return MockLanguage::ALL.iter().filter(|&&lang| lang != work.language).any(|&lang| {
						let written = work.code_for(lang).trim();
						!written.is_empty() && written != starter_code(fn_spec, lang).trim()
					});
				}
				_ => {}
			}
		}
		is_answered(question.code_fn(), work)
	}

	/// Whether every question has something written.
	pub(crate) fn all_answered(&self, cx: &App) -> bool {
		self.view.ready().is_some_and(|v| !v.mock.questions.is_empty() && v.mock.questions.iter().all(|q| self.is_answered(q, cx)))
	}

	pub(crate) fn current_work(&self) -> Option<&Work> {
		let q = self.current_question()?;
		self.works.get(&q.id)
	}

	pub(crate) fn statement_entity(&self, question_id: &str) -> Option<&Entity<TeacherText>> {
		self.statement_texts.get(question_id)
	}

	pub(crate) fn feedback_entity(&self, question_id: &str) -> Option<&Entity<TeacherText>> {
		self.feedback_texts.get(question_id)
	}

	/// Applies any queued question text/code load inside render, where `Window` is available.
	pub(crate) fn apply_pending_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(text) = self.pending_text_load.take() {
			self.loading_inputs = true;
			put_words(&self.text_input, text, window, cx);
			self.loading_inputs = false;
		}
		if let Some((lang, code)) = self.pending_code_load.take() {
			self.loading_inputs = true;
			self.code_editor.update(cx, |ed, cx| {
				ed.set_highlighter(lang.as_str(), cx);
				ed.set_value(code, window, cx);
			});
			self.loading_inputs = false;
		}
	}

	pub(super) fn queue_current_inputs(&mut self) {
		let Some(q) = self.current_question().cloned() else { return };
		let Some(work) = self.works.get(&q.id).cloned() else { return };
		match &q.body {
			QuestionBody::Text => self.pending_text_load = Some(work.text),
			QuestionBody::Code { .. } => self.pending_code_load = Some((work.language, work.code_for(work.language).to_owned())),
		}
	}

	fn on_text_change(&mut self, text: String, cx: &mut Context<Self>) {
		let Some(id) = self.current_question().map(|q| q.id.clone()) else { return };
		if let Some(work) = self.works.get_mut(&id) {
			work.text = text;
			self.dirty = true;
			cx.notify();
		}
	}

	fn on_code_change(&mut self, code: String, cx: &mut Context<Self>) {
		let Some(id) = self.current_question().map(|q| q.id.clone()) else { return };
		if let Some(work) = self.works.get_mut(&id) {
			let lang = work.language;
			work.set_code(lang, code);
			self.dirty = true;
			cx.notify();
		}
	}

	/// Syncs the active GPUI input widget's live text into `self.works` so programmatic edits,
	/// pastes, or IME commits are never missed on save, switch, pause, end, or Run examples.
	pub(super) fn sync_open_widget_into_work(&mut self, cx: &App) {
		let Some(q) = self.current_question().cloned() else { return };
		let Some(work) = self.works.get_mut(&q.id) else { return };
		match &q.body {
			QuestionBody::Text if self.pending_text_load.is_none() => {
				work.text = self.text_input.read(cx).value().to_string();
			}
			QuestionBody::Code { .. } if self.pending_code_load.is_none() => {
				let lang = work.language;
				work.set_code(lang, self.code_editor.read(cx).value().to_string());
			}
			_ => {}
		}
	}

	/// Counts the time on the question from now.
	pub(super) fn count_from_now(&mut self) {
		self.seen_at_ms = clock::now_ms();
		self.opened_at_ms = self.seen_at_ms;
	}

	/// Takes the time the computer slept out of the time on the question.
	fn skip_sleep(&mut self) {
		let now = clock::now_ms();
		let gap = now - self.seen_at_ms;
		if gap > ASLEEP_AFTER_MS {
			self.opened_at_ms += gap;
		}
		self.seen_at_ms = now;
	}

	pub(super) fn snapshot_current_for_save(&mut self, cx: &App) -> Option<(String, gs_json::Json)> {
		self.sync_open_widget_into_work(cx);
		let q = self.current_question()?.clone();
		self.skip_sleep();
		// The time on another page is not time spent on the question.
		let elapsed = if self.active { ((self.seen_at_ms - self.opened_at_ms).max(0) as f64) / 1000.0 } else { 0.0 };
		self.opened_at_ms = self.seen_at_ms;
		let work = self.works.get_mut(&q.id)?;
		work.seconds += elapsed;
		self.dirty = false;
		self.unsaved.insert(q.id.clone());
		Some((q.id.clone(), answer_json(q.code_fn(), work)))
	}

	/// Snapshots every unacknowledged question plus the currently open question so `Pause` and
	/// `End` flush all local edits before changing mock state.
	pub(super) fn snapshot_all_pending_saves(&mut self, cx: &App) -> Vec<(String, gs_json::Json)> {
		let _ = self.snapshot_current_for_save(cx);
		self.unsaved_answers()
	}

	/// The answers not known to be saved, as the page holds them.
	pub(super) fn unsaved_answers(&self) -> Vec<(String, gs_json::Json)> {
		let Some(view) = self.view.ready() else {
			return Vec::new();
		};
		view.mock
			.questions
			.iter()
			.filter(|q| self.unsaved.contains(&q.id))
			.filter_map(|q| self.works.get(&q.id).map(|w| (q.id.clone(), answer_json(q.code_fn(), w))))
			.collect()
	}

	/// Destination when clicking the deadline link: the deadline, else the space's page.
	pub(crate) fn back_place(&self) -> Place {
		if let Some(id) = self.view.ready().and_then(|v| v.deadline_id.clone()) {
			return Place::Deadline(id);
		}
		Place::Space { id: self.space_id.clone(), page: SpacePage::Progress }
	}

	/// Drops the End mock dialog once its leave animation finishes, and returns whether it is drawn.
	pub(crate) fn prune_end_dialog(&mut self, window: &mut Window, cx: &App) -> bool {
		if self.confirm_end.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.confirm_end = None;
		}
		self.confirm_end.is_some()
	}

	/// Injects a deterministic mock view for layout checks and unit tests.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_fixture(
		&mut self,
		view: MockViewRecord,
		at: usize,
		outcomes: Vec<((String, MockLanguage), RunOutcomeRecord)>,
		freeze_clock: bool,
		cx: &mut Context<Self>,
	) {
		self.space_id = view.space_id.clone();
		self.mock_id = view.mock.id.clone();
		self.freeze_clock = freeze_clock;
		self.loaded_mock = None;
		self.works.clear();
		self.wrote_open.clear();
		self.action_busy = false;
		self.action_error = None;
		self.confirm_end = None;
		self.confirm_remove = false;
		self.confirm_start_over = false;
		self.statement_texts.clear();
		self.feedback_texts.clear();
		self.apply_view(view, cx);
		self.run_outcomes = outcomes.into_iter().map(|((q, l), r)| ((q.clone(), l.as_str()), (self.works[&q].code_for(l).to_owned(), r))).collect();
		if let Some(ready) = self.view.ready()
			&& at < ready.mock.questions.len()
		{
			self.at = at;
			self.queue_current_inputs();
		}
		cx.notify();
	}

	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn set_failed_fixture(&mut self, why: &str, cx: &mut Context<Self>) {
		self.view = Read::Failed(why.to_owned());
		self.sync_loops(cx);
		cx.notify();
	}
}
