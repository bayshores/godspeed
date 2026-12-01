//! Home's page state and its model, with no look in it. `HomePage` keeps what lasts between frames
//! (the study field, the space it studies in, a nudge of the box); `HomeModel` is what the page
//! shows, worked out from the feed on each frame.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, App, Context, Entity, SharedString, Subscription, WeakEntity, Window};
use gs_core::study::progress::TopicStatus;

use super::home_next::{Starter, continue_lessons, starters};
use crate::later::update_later;
use crate::derive::gap_card::overdue_to_ask;
use crate::derive::home::{CardWords, home_lists, next_card, no_deadlines_line};
use crate::derive::spaces::{new_files_line, space_line, status_segments};
use crate::derive::studied::studied_line;
use crate::derive::week::{WeekColumn, week_columns};
use crate::frame::Frame;
use crate::kit::home_continue::ContinueLesson;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::deadlines::Deadline;
use crate::records::feed::{Feed, Snapshot};
use crate::records::lesson_start::LessonStartState;
use crate::records::ticks::Ticks;
use crate::records::progress::{Count, DeadlineProgress, SpaceProgress};
use crate::records::spaces::Space;

/// What Home keeps between frames.
pub(crate) struct HomePage {
	frame: WeakEntity<Frame>,
	field: Entity<TextareaState>,
	/// The space the box's chip names, once the learner picked one.
	chosen: Option<SharedString>,
	/// When "Study" was pressed with nothing typed, which steps the box's fill up for a moment.
	nudged: Option<Moment>,
	/// The week shows every block, not only the first few of a full day.
	unfolded: bool,
	/// Deadline highlighted once after returning from a lesson's Done for today.
	lit_deadline: Option<(SharedString, Moment)>,
	_field: Subscription,
}

impl HomePage {
	pub(crate) fn new(frame: WeakEntity<Frame>, window: &mut Window, cx: &mut Context<Self>) -> HomePage {
		let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder("What do you want to study?"));
		let _field = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| match event {
			InputEvent::PressEnter { .. } => page.study(window, cx),
			InputEvent::Change => {
				if let Some(frame) = page.frame.upgrade() {
					frame.update(cx, |frame, cx| {
						frame.clear_lesson_start_error(cx);
						frame.note_typing(cx);
					});
				}
			}
			_ => {}
		});
		HomePage { frame, field, chosen: None, nudged: None, unfolded: false, lit_deadline: None, _field }
	}

	/// Restores `topic` into the study field after a failed lesson start so the learner's words
	/// are never lost.
	pub(crate) fn restore_topic(&mut self, topic: String, window: AnyWindowHandle, cx: &mut Context<Self>) {
		update_later(window, self.field.clone(), cx, move |field, window, cx| {
			if field.value().trim().is_empty() {
				field.set_value(&topic, window, cx);
			}
		});
		cx.notify();
	}

	/// Lights up `deadline_id` once in Home's week after returning from a lesson's Done for today
	/// or a Follow visit.
	pub(crate) fn light_deadline(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		self.lit_deadline = Some((deadline_id, Moment::now(cx)));
		cx.notify();
	}

	/// The "+2" under a full day: every block shows, or only the first few again.
	pub(crate) fn unfold(&mut self, cx: &mut Context<Self>) {
		self.unfolded = !self.unfolded;
		cx.notify();
	}

	/// "Study": with words typed, starts a real lesson on that topic in the chip's space; with
	/// none, the field takes the keys and the box steps up for a moment.
	pub(crate) fn study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		if frame.read(cx).lesson_start_busy() {
			return;
		}
		let topic = self.field.read(cx).value().trim().to_owned();
		if topic.is_empty() {
			self.nudged = Some(Moment::now(cx));
			self.field.update(cx, |field, cx| field.focus(window, cx));
			cx.notify();
			return;
		}
		self.field.update(cx, |field, cx| field.set_value("", window, cx));
		let space = {
			let frame = frame.read(cx);
			let refs = open_refs(frame.feed().read(cx).data());
			studied_in(self.chosen.as_ref(), frame.last_space(), &refs).map(|space| space.id.clone())
		};
		frame.update(cx, |frame, cx| frame.study_topic(space, topic, cx));
	}

	/// `words` typed into the field and "Study" pressed, as a learner does: the measure run's way into
	/// a lesson.
	pub(crate) fn type_and_study(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
		self.field.update(cx, |field, cx| field.set_value(words, window, cx));
		self.study(window, cx);
	}

	/// What the field holds.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn typed(&self, cx: &App) -> String {
		self.field.read(cx).value().to_string()
	}

	/// Whether the field has the keyboard, and what of it is selected.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn field_focus(&self, window: &Window, cx: &App) -> (bool, std::ops::Range<usize>) {
		let field = self.field.read(cx);
		(gpui_kit::Focusable::focus_handle(field, cx).is_focused(window), field.selected_range())
	}

	pub(crate) fn choose(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.chosen = Some(space);
		cx.notify();
	}
}

/// Home opened: its field takes the keys once the work at hand is over, as a window is focused only
/// outside its own update.
pub(crate) fn focus_field(home: &Entity<HomePage>, window: AnyWindowHandle, cx: &mut App) {
	let field = home.read(cx).field.clone();
	update_later(window, field, cx, |field, window, cx| field.focus(window, cx));
}

/// Which composition Home takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HomeForm {
	WithData,
	/// No space yet.
	NewLearner,
	/// Spaces, and no deadline or outline in any of them.
	NoDeadlines,
}

pub(crate) struct HomeModel {
	/// For the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<HomePage>,
	pub(crate) form: HomeForm,
	pub(crate) field: Entity<TextareaState>,
	pub(crate) nudged: Option<Moment>,
	/// What the learner ticked, with the moment each tick's move starts from.
	pub(crate) ticks: Ticks,
	pub(crate) unfolded: bool,
	/// The space the box studies in, with two or more open spaces to choose from.
	pub(crate) chip: Option<SpaceRef>,
	/// The open spaces, for the box's chip and "Add a deadline".
	pub(crate) open: Vec<SpaceRef>,
	/// The starter rows, read once everything they depend on is, so they never change under the
	/// reader.
	pub(crate) starters: Read<Vec<Starter>>,
	pub(crate) week: Read<Week>,
	pub(crate) spaces: Read<Vec<SpaceRow>>,
	/// "No deadlines yet. Quigley can add them from your files."
	pub(crate) no_deadlines: String,
	pub(crate) teacher: SharedString,
	/// Unfinished lessons shown in the Continue card under deadlines.
	pub(crate) continue_lessons: Vec<ContinueLesson>,
	/// Overdue deadlines asking "Done?" / "Not yet", paired with their space colors.
	pub(crate) overdue: Vec<(Deadline, usize)>,
	pub(crate) overdue_ticked: HashSet<SharedString>,
	pub(crate) overdue_busy: bool,
	pub(crate) overdue_error: Option<SharedString>,
	/// In-flight lesson start guard key and last failure message.
	pub(crate) lesson_busy: Option<SharedString>,
	pub(crate) lesson_error: Option<SharedString>,
	/// Deadline id highlighted once on return from a lesson.
	pub(crate) lit_deadline: Option<(SharedString, Moment)>,
	/// "You studied 4 of the last 7 days and answered 31 questions.", once every open space has loaded.
	pub(crate) studied: Option<SharedString>,
}

#[derive(Clone)]
pub(crate) struct SpaceRef {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
}

impl SpaceRef {
	pub(crate) fn of(space: &Space) -> SpaceRef {
		SpaceRef { id: space.id.clone(), name: space.name.clone(), color_index: space.color_index }
	}
}

pub(crate) struct Week {
	pub(crate) columns: Vec<WeekColumn>,
	/// What each block's pop-up says, by the thing it stands for.
	pub(crate) cards: HashMap<SharedString, Card>,
}

impl Week {
	/// Some deadline is due within the week, late, or done today.
	pub(crate) fn has_this_week(&self) -> bool {
		self.columns.iter().filter(|column| column.date.is_some()).any(|column| !column.items.is_empty())
	}
}

/// A block's pop-up.
#[derive(Clone)]
pub(crate) enum Card {
	Deadline {
		id: SharedString,
		space_id: SharedString,
		words: CardWords,
		/// Its topics' statuses, weakest first, or its problems.
		meter: Meter,
		done: bool,
	},
	Outline {
		key: SharedString,
		space_id: SharedString,
		/// "HW7?"
		title: SharedString,
		/// "CSE 21. It came every week."
		line: String,
		answer: SharedString,
		/// What asking the teacher about it asks.
		asks: SharedString,
	},
}

#[derive(Clone)]
pub(crate) enum Meter {
	Topics(Vec<TopicStatus>),
	Problems(Count),
	None,
}

pub(crate) struct SpaceRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
	/// "18 topics, 9 strong, 3 shaky, 6 not tested", "No study files yet." and the like.
	pub(crate) line: String,
	/// Its topics by status, strongest first; empty with none.
	pub(crate) segments: Vec<(TopicStatus, u32)>,
	/// Its topics as a share of the most any open space has, 0 to 1.
	pub(crate) share: f32,
	pub(crate) next_up: Option<SharedString>,
	/// "2 new files since Monday".
	pub(crate) new_files: Option<String>,
	pub(crate) no_files: bool,
}

impl HomeModel {
	/// `last` is the space whose page was open last, which the box's chip starts on.
	pub(crate) fn new(
		feed: &Feed,
		now_ms: i64,
		(frame, page): (Entity<Frame>, Entity<HomePage>),
		last: Option<&SharedString>,
		start_state: &LessonStartState,
		(overdue_ticked, overdue_busy, overdue_error): (&HashSet<SharedString>, bool, Option<&SharedString>),
		cx: &App,
	) -> HomeModel {
		let data = feed.data();
		let open: Vec<&Space> = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).collect();
		let refs = open_refs(data);
		let form = match (&data.spaces, &data.deadlines) {
			(Read::Ready(_), _) if open.is_empty() => HomeForm::NewLearner,
			(Read::Ready(_), Read::Ready(lists)) if !lists.any() => HomeForm::NoDeadlines,
			_ => HomeForm::WithData,
		};
		let state = page.read(cx);
		let chip = studied_in(state.chosen.as_ref(), last, &refs).filter(|_| refs.len() > 1).cloned();
		let teacher = data.teacher_name();
		let overdue = data
			.deadlines
			.ready()
			.map(|lists| {
				overdue_to_ask(&lists.open, &lists.overdue_asked, now_ms)
					.into_iter()
					.map(|d| (d.clone(), color_index_of(&refs, &d.space_id)))
					.collect()
			})
			.unwrap_or_default();
		HomeModel {
			form,
			field: state.field.clone(),
			nudged: state.nudged,
			ticks: feed.ticks().clone(),
			unfolded: state.unfolded,
			chip,
			starters: starters(data, &refs, now_ms),
			week: data.deadlines.map(|lists| week(data, lists, &refs, now_ms)),
			spaces: data.spaces.map(|_| space_rows(data, &open, now_ms)),
			no_deadlines: no_deadlines_line(&teacher),
			teacher,
			continue_lessons: continue_lessons(data, &refs, now_ms),
			overdue,
			overdue_ticked: overdue_ticked.clone(),
			overdue_busy,
			overdue_error: overdue_error.cloned(),
			lesson_busy: start_state.busy_on.clone(),
			lesson_error: start_state.error.clone(),
			lit_deadline: state.lit_deadline.clone(),
			studied: studied_of(data, &open, now_ms),
			open: refs,
			frame,
			page,
		}
	}
}

fn open_refs(data: &Snapshot) -> Vec<SpaceRef> {
	data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).map(SpaceRef::of).collect()
}

/// The space a topic typed in Home's box is studied in: the one its chip names, picked by the
/// learner or the one whose page was open last, and otherwise the first open space.
fn studied_in<'a>(chosen: Option<&SharedString>, last: Option<&SharedString>, open: &'a [SpaceRef]) -> Option<&'a SpaceRef> {
	let named = |id: &SharedString| open.iter().find(|space| &space.id == id);
	chosen.and_then(named).or_else(|| last.and_then(named)).or(open.first())
}

/// The 7-day studying summary once every open space's progress and unspaced lessons have come back.
fn studied_of(data: &Snapshot, open: &[&Space], now_ms: i64) -> Option<SharedString> {
	if open.is_empty() {
		return None;
	}
	let reads: Vec<_> = open.iter().map(|space| data.progress.get(&space.id)).chain([Some(&data.no_space)]).collect::<Option<_>>()?;
	if reads.iter().any(|read| matches!(read, Read::Waiting { .. })) {
		return None;
	}
	Some(studied_line(&reads.iter().filter_map(|read| read.ready()).collect::<Vec<_>>(), now_ms).into())
}

/// Every open space's deadline progress, by deadline id.
pub(super) fn deadline_progress(data: &Snapshot) -> HashMap<&str, &DeadlineProgress> {
	data.progress.values().filter_map(Read::ready).flat_map(|space| &space.deadlines).map(|d| (&*d.id, d)).collect()
}

/// A deadline's meter: its problems, else its topics' statuses weakest first.
pub(super) fn meter_of(found: Option<&DeadlineProgress>) -> Meter {
	match found {
		Some(p) if p.problems.is_some() => p.problems.map_or(Meter::None, Meter::Problems),
		Some(p) if !p.topics.is_empty() => Meter::Topics(p.statuses()),
		_ => Meter::None,
	}
}

/// The color of the open space `space_id`; the first color if it is not open.
pub(crate) fn color_index_of(open: &[SpaceRef], space_id: &str) -> usize {
	open.iter().find(|space| space.id == space_id).map_or(0, |space| space.color_index)
}

fn week(data: &Snapshot, lists: &crate::records::deadlines::Deadlines, open: &[SpaceRef], now_ms: i64) -> Week {
	let home = home_lists(lists, now_ms);
	let progress = deadline_progress(data);
	let space_name = |id: &str| open.iter().find(|space| space.id == id).map(|space| space.name.clone()).unwrap_or_default();
	let mut cards = HashMap::new();
	for (deadline, done) in home.today.iter().chain(&home.later).map(|d| (*d, false)).chain(home.done.iter().map(|d| (*d, true))) {
		let found = progress.get(&*deadline.id).copied();
		let card = Card::Deadline { id: deadline.id.clone(), space_id: deadline.space_id.clone(), words: next_card(deadline, done, found, now_ms, false), meter: meter_of(found), done };
		cards.insert(deadline.id.clone(), card);
	}
	for outline in &lists.outlines {
		let line = format!("{}. {}", space_name(&outline.space_id), outline.line);
		cards.insert(outline.key.clone(), Card::Outline { key: outline.key.clone(), space_id: outline.space_id.clone(), title: outline.label.clone(), line, answer: outline.answer.clone(), asks: outline.title.clone() });
	}
	Week { columns: week_columns(&home, &lists.outlines, now_ms), cards }
}

fn space_rows(data: &Snapshot, open: &[&Space], now_ms: i64) -> Vec<SpaceRow> {
	let total = |progress: &SpaceProgress| status_segments(progress).iter().map(|(_, count)| *count).sum::<u32>();
	let most = open.iter().filter_map(|space| data.progress.get(&space.id).and_then(Read::ready)).map(total).max().unwrap_or(0).max(1);
	open.iter()
		.map(|space| {
			let read = data.progress.get(&space.id);
			let progress = read.and_then(Read::ready);
			SpaceRow {
				id: space.id.clone(),
				name: space.name.clone(),
				color_index: space.color_index,
				line: space_line(progress, matches!(read, Some(Read::Failed(_)))),
				segments: progress.map(status_segments).unwrap_or_default(),
				share: progress.map_or(0., |progress| total(progress) as f32 / most as f32),
				next_up: progress.and_then(|progress| progress.next_up.clone()),
				new_files: new_files_line(&space.found, now_ms),
				no_files: progress.is_some_and(|progress| progress.files == 0),
			}
		})
		.collect()
}
