//! Home's page state and its model, with no look in it. `HomePage` keeps what lasts between frames
//! (the study field, the space it studies in, a nudge of the box, the deadline the lead was turned
//! to); `HomeModel` is what the page shows, worked out from the feed on each frame.

use std::collections::HashMap;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, SharedString, Subscription, WeakEntity, Window};
use gs_core::study::progress::TopicStatus;

use super::home_next::{Next, next};
use crate::derive::home::{CardWords, date_words, home_lists, next_card, no_deadlines_line};
use crate::derive::nearest::nearest;
use crate::derive::spaces::{new_files_line, space_line, status_segments};
use crate::derive::studied::{Studied, studied};
use crate::derive::week::{WeekColumn, week_columns};
use crate::frame::Frame;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::records::Read;
use crate::records::feed::Snapshot;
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
	/// The field takes the keys the next time Home is drawn.
	wants_focus: bool,
	/// When each deadline was last marked done or undone here, for its move.
	ticked: HashMap<SharedString, Moment>,
	/// The week shows every block, not only the first few of a full day.
	unfolded: bool,
	/// The week's thing the learner turned the lead to, in a look with a lead.
	lead: Option<SharedString>,
	/// When Home was first drawn, for its arrival.
	opened: Moment,
	_field: Subscription,
}

impl HomePage {
	pub(crate) fn new(frame: WeakEntity<Frame>, window: &mut Window, cx: &mut Context<Self>) -> HomePage {
		let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder("What do you want to study?"));
		let _field = cx.subscribe_in(&field, window, |page, _, event: &InputEvent, window, cx| {
			if matches!(event, InputEvent::PressEnter { .. }) {
				page.study(window, cx);
			}
		});
		HomePage { frame, field, chosen: None, nudged: None, wants_focus: true, ticked: HashMap::new(), unfolded: false, lead: None, opened: Moment::now(cx), _field }
	}

	/// Turns the lead to the week's thing `id`, or with none back to the one Home picks.
	pub(crate) fn pick(&mut self, id: Option<SharedString>, cx: &mut Context<Self>) {
		self.lead = id;
		cx.notify();
	}

	/// "Mark done", or with `done` false "Undo", held in memory by the feed.
	pub(crate) fn set_done(&mut self, id: SharedString, done: bool, cx: &mut Context<Self>) {
		let Some(feed) = self.frame.upgrade().map(|frame| frame.read(cx).feed().clone()) else { return };
		feed.update(cx, |feed, cx| feed.set_done(&id, done, cx));
		self.ticked.insert(id, Moment::now(cx));
		cx.notify();
	}

	/// An outline's answer: it goes, and is not asked again in this run.
	pub(crate) fn wave(&mut self, key: &SharedString, cx: &mut Context<Self>) {
		let Some(feed) = self.frame.upgrade().map(|frame| frame.read(cx).feed().clone()) else { return };
		feed.update(cx, |feed, cx| feed.wave(key, cx));
	}

	/// The "+2" under a full day: every block shows, or only the first few again.
	pub(crate) fn unfold(&mut self, cx: &mut Context<Self>) {
		self.unfolded = !self.unfolded;
		cx.notify();
	}

	/// "Study": with words typed, the lesson opens, whatever they are (the trial's one recorded
	/// lesson); with none, the field takes the keys and the box steps up for a moment.
	pub(crate) fn study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.field.read(cx).value().trim().is_empty() {
			self.nudged = Some(Moment::now(cx));
			self.field.update(cx, |field, cx| field.focus(window, cx));
			cx.notify();
			return;
		}
		self.field.update(cx, |field, cx| field.set_value("", window, cx));
		self.go(Place::Lesson, cx);
	}

	pub(crate) fn choose(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.chosen = Some(space);
		cx.notify();
	}

	/// Home opened: its field takes the keys when it is next drawn.
	pub(crate) fn ask_focus(&mut self) {
		self.wants_focus = true;
	}

	/// Gives the field the keys if Home was just opened.
	pub(crate) fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if std::mem::take(&mut self.wants_focus) {
			let field = self.field.clone();
			window.defer(cx, move |window, cx| field.update(cx, |field, cx| field.focus(window, cx)));
		}
	}

	fn go(&self, place: Place, cx: &mut App) {
		// The frame outlives its pages: it is gone only once the window has closed.
		let _ = self.frame.update(cx, |frame, cx| frame.go(place, cx));
	}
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
	pub(crate) ticked: HashMap<SharedString, Moment>,
	pub(crate) unfolded: bool,
	/// The space the box studies in, with two or more open spaces to choose from.
	pub(crate) chip: Option<SpaceRef>,
	/// The open spaces, for the box's chip and "Add a deadline".
	pub(crate) open: Vec<SpaceRef>,
	/// What to do next, read once everything it depends on is, so it never changes under the
	/// reader.
	pub(crate) next: Read<Next>,
	pub(crate) week: Read<Week>,
	pub(crate) spaces: Read<Vec<SpaceRow>>,
	/// "No deadlines yet. Quigley can add them from your files."
	pub(crate) no_deadlines: String,
	pub(crate) teacher: SharedString,
	/// "Friday, November 27".
	pub(crate) date: SharedString,
	/// The days studied, once every read they count is in.
	pub(crate) studied: Option<Studied>,
	pub(crate) opened: Moment,
	/// The time the page counts from.
	pub(crate) now_ms: i64,
}

#[derive(Clone)]
pub(crate) struct SpaceRef {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) colour: usize,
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
		/// "exam", "homework", "quiz", "project", "interview".
		kind: SharedString,
		words: CardWords,
		/// How ready the learner is for it, 0 to 1, where the record says.
		ready: Option<f32>,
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
	/// Its topics' statuses and names, weakest first.
	Topics(Vec<(TopicStatus, SharedString)>),
	Problems(Count),
	None,
}

pub(crate) struct SpaceRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) colour: usize,
	/// "18 topics, 9 strong, 3 shaky, 6 not tested", "No study files yet." and the like.
	pub(crate) line: String,
	/// Its topics by status, strongest first; empty with none.
	pub(crate) segments: Vec<(TopicStatus, u32)>,
	/// Its topics as a share of the most any open space has, 0 to 1.
	pub(crate) share: f32,
	pub(crate) next_up: Option<SharedString>,
	/// Its nearest open deadline and its time left, "Midterm 2, in 2 days".
	pub(crate) next_deadline: Option<String>,
	/// "2 new files since Monday".
	pub(crate) new_files: Option<String>,
	pub(crate) no_files: bool,
	/// Its progress could not be read, which its line says.
	pub(crate) failed: bool,
}

impl HomeModel {
	/// `last` is the space whose page was open last, which the box's chip starts on.
	pub(crate) fn new(data: &Snapshot, now_ms: i64, (frame, page): (Entity<Frame>, Entity<HomePage>), last: Option<&SharedString>, cx: &App) -> HomeModel {
		let open: Vec<&Space> = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).collect();
		let refs: Vec<SpaceRef> = open.iter().map(|space| SpaceRef { id: space.id.clone(), name: space.name.clone(), colour: space.colour }).collect();
		let form = match (&data.spaces, &data.deadlines) {
			(Read::Ready(_), _) if open.is_empty() => HomeForm::NewLearner,
			(Read::Ready(_), Read::Ready(lists)) if !lists.any() => HomeForm::NoDeadlines,
			_ => HomeForm::WithData,
		};
		let state = page.read(cx);
		let pick = state.chosen.clone().or_else(|| last.cloned()).filter(|id| refs.iter().any(|space| &space.id == id));
		let chip = (refs.len() > 1).then(|| pick.and_then(|id| refs.iter().find(|space| space.id == id)).unwrap_or(&refs[0]).clone());
		let teacher = data.teacher.ready().cloned().unwrap_or_default();
		let week = data.deadlines.map(|lists| week(data, lists, &refs, now_ms));
		HomeModel {
			form,
			field: state.field.clone(),
			nudged: state.nudged,
			ticked: state.ticked.clone(),
			unfolded: state.unfolded,
			chip,
			next: next(data, &refs, week.ready(), state.lead.as_ref(), now_ms),
			week,
			spaces: data.spaces.map(|_| space_rows(data, &open, now_ms)),
			no_deadlines: no_deadlines_line(&teacher),
			teacher,
			date: date_words(now_ms, false).into(),
			studied: studied_of(data, &open, now_ms),
			opened: state.opened,
			now_ms,
			open: refs,
			frame,
			page,
		}
	}
}

/// The studied days, once every open space's progress and the lessons' with no space have come
/// back. A space whose progress failed is left out of the count, as today.
pub(crate) fn studied_of(data: &Snapshot, open: &[&Space], now_ms: i64) -> Option<Studied> {
	let reads: Vec<_> = open.iter().map(|space| data.progress.get(&space.id)).chain([Some(&data.no_space)]).collect::<Option<_>>()?;
	if reads.iter().any(|read| matches!(read, Read::Waiting { .. })) {
		return None;
	}
	Some(studied(&reads.iter().filter_map(|read| read.ready()).collect::<Vec<_>>(), now_ms))
}

/// Every open space's deadline progress, by deadline id.
pub(super) fn deadline_progress(data: &Snapshot) -> HashMap<&str, &DeadlineProgress> {
	data.progress.values().filter_map(Read::ready).flat_map(|space| &space.deadlines).map(|d| (&*d.id, d)).collect()
}

/// The colour of the open space `space_id`; the first colour if it is not open.
pub(crate) fn colour_of(open: &[SpaceRef], space_id: &str) -> usize {
	open.iter().find(|space| space.id == space_id).map_or(0, |space| space.colour)
}

fn week(data: &Snapshot, lists: &crate::records::deadlines::Deadlines, open: &[SpaceRef], now_ms: i64) -> Week {
	let home = home_lists(lists, now_ms);
	let progress = deadline_progress(data);
	let space_name = |id: &str| open.iter().find(|space| space.id == id).map(|space| space.name.clone()).unwrap_or_default();
	let mut cards = HashMap::new();
	for (deadline, done) in home.today.iter().chain(&home.later).map(|d| (*d, false)).chain(home.done.iter().map(|d| (*d, true))) {
		let found = progress.get(&*deadline.id).copied();
		let meter = match found {
			Some(p) if p.problems.is_some() => p.problems.map_or(Meter::None, Meter::Problems),
			Some(p) if !p.topics.is_empty() => Meter::Topics(p.named_topics()),
			_ => Meter::None,
		};
		let ready = found.and_then(|p| p.ready).map(|ready| ready as f32);
		let card = Card::Deadline { id: deadline.id.clone(), space_id: deadline.space_id.clone(), kind: deadline.kind.clone(), words: next_card(deadline, done, found, now_ms), ready, meter, done };
		cards.insert(deadline.id.clone(), card);
	}
	for outline in &lists.outlines {
		let line = format!("{}. {}", space_name(&outline.space_id), outline.line);
		cards.insert(outline.key.clone(), Card::Outline { key: outline.key.clone(), space_id: outline.space_id.clone(), title: outline.label.clone(), line, answer: outline.answer.clone(), asks: outline.title.clone() });
	}
	Week { columns: week_columns(&home, &lists.outlines, now_ms), cards }
}

fn space_rows(data: &Snapshot, open: &[&Space], now_ms: i64) -> Vec<SpaceRow> {
	let spaces: Vec<Space> = open.iter().map(|space| (*space).clone()).collect();
	let soonest = data.deadlines.ready().map(|lists| nearest(&lists.open, &spaces, now_ms)).unwrap_or_default();
	let total = |progress: &SpaceProgress| status_segments(progress).iter().map(|(_, count)| *count).sum::<u32>();
	let most = open.iter().filter_map(|space| data.progress.get(&space.id).and_then(Read::ready)).map(total).max().unwrap_or(0).max(1);
	open.iter()
		.map(|space| {
			let read = data.progress.get(&space.id);
			let progress = read.and_then(Read::ready);
			SpaceRow {
				id: space.id.clone(),
				name: space.name.clone(),
				colour: space.colour,
				line: space_line(progress, matches!(read, Some(Read::Failed(_)))),
				segments: progress.map(status_segments).unwrap_or_default(),
				share: progress.map_or(0., |progress| total(progress) as f32 / most as f32),
				next_up: progress.and_then(|progress| progress.next_up.clone()),
				next_deadline: soonest.iter().find(|near| near.space_id == space.id).map(|near| format!("{}, {}", near.name, near.long)),
				new_files: new_files_line(&space.found, now_ms),
				no_files: progress.is_some_and(|progress| progress.files == 0),
				failed: matches!(read, Some(Read::Failed(_))),
			}
		})
		.collect()
}
