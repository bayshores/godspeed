//! Home's page state and its model, with no look in it. `HomePage` keeps what lasts between frames
//! (picked week item, ticked deadline, unfolded days, date calendar); `HomeModel` is what the page
//! shows, worked out from the feed on each frame.

use std::collections::HashMap;

use gpui_kit::component::calendar::{CalendarEvent, CalendarState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, SharedString, Subscription, WeakEntity, Window};
use gs_core::spaces::sync_overview::{ManualReminder, SpaceSyncStatus, SyncItemKind};
use gs_core::study::progress::TopicStatus;

use super::home_next::{Starter, continue_lessons, starters};
use crate::derive::home::{CardWords, home_lists, next_card, no_deadlines_line};
use crate::derive::spaces::{new_files_line, space_line, status_segments};
use crate::derive::studied::studied_line;
use crate::derive::time_left;
use crate::derive::week::{Thing, WeekColumn, week_columns};
use crate::frame::{Frame, move_deadline};
use crate::kit::date::{format_date, parse_date};
use crate::kit::deadlines::model::day_end_ms;
use crate::kit::home_continue::ContinueLesson;
use crate::kit::popup::PopupControl;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::feed::{Feed, Snapshot};
use crate::records::progress::{Count, DeadlineProgress};
use crate::records::spaces::Space;
use crate::records::ticks::Ticks;
use crate::view_state::ViewState;

/// What Home keeps between frames.
pub(crate) struct HomePage {
	frame: WeakEntity<Frame>,
	/// The week shows every block, not only the first few of a full day.
	unfolded: bool,
	/// Deadline highlighted once after returning from a lesson's Done for today.
	lit_deadline: Option<(SharedString, Moment)>,
	/// The deadline ticked done on the card, which stays on it until Home is left.
	pub(crate) ticked: Option<SharedString>,
	/// The block last clicked in the week, which the card above shows while it is listed.
	pub(crate) picked: Option<Thing>,
	/// The card's Change date calendar, for the deadline it last opened on.
	date_pick: Option<DatePick>,
}

/// A calendar is made again when its deadline moved, so it always opens on the day it is on now.
struct DatePick {
	id: SharedString,
	day: String,
	calendar: Entity<CalendarState>,
	_picked: Subscription,
}

impl HomePage {
	pub(crate) fn new(frame: WeakEntity<Frame>) -> HomePage {
		HomePage { frame, unfolded: false, lit_deadline: None, ticked: None, picked: None, date_pick: None }
	}

	/// Lights up `deadline_id` once in Home's week after returning from a lesson's Done for today
	/// or a Follow visit.
	pub(crate) fn light_deadline(&mut self, deadline_id: SharedString, cx: &mut Context<Self>) {
		self.lit_deadline = Some((deadline_id, Moment::now(cx)));
		cx.notify();
	}

	/// Shows `thing` in the card above the week. A deadline ticked done there lets go, as Tauri's does.
	pub(crate) fn pick(&mut self, thing: Thing, cx: &mut Context<Self>) {
		self.ticked = None;
		self.picked = Some(thing);
		cx.notify();
	}

	/// The card's Change date calendar for the deadline `id` (named `name`, in the space color
	/// `color`), on its day `day`: a day picked on it closes the card and moves the deadline there.
	pub(crate) fn date_calendar(&mut self, (id, name, color): (&SharedString, &SharedString, Option<usize>), day: &str, card: PopupControl, window: &mut Window, cx: &mut Context<Self>) -> Entity<CalendarState> {
		if let Some(pick) = self.date_pick.as_ref().filter(|pick| pick.id == *id && pick.day == day) {
			return pick.calendar.clone();
		}
		let calendar = cx.new(|cx| {
			let mut calendar = CalendarState::new(window, cx);
			if let Some(day) = parse_date(day) {
				calendar.set_date(day, window, cx);
			}
			calendar
		});
		let (deadline, name) = (id.clone(), name.clone());
		let picked = cx.subscribe_in(&calendar, window, move |page, _, event: &CalendarEvent, window, cx| {
			let CalendarEvent::Selected(date) = event;
			let Some(day) = date.start() else { return };
			card.close(window, cx);
			match page.frame.upgrade() {
				Some(frame) => move_deadline(&frame, (&deadline, &name, color), &format_date(day), cx),
				None => eprintln!("[home] couldn't move {deadline}: the window is gone"),
			}
		});
		self.date_pick = Some(DatePick { id: id.clone(), day: day.to_owned(), calendar: calendar.clone(), _picked: picked });
		calendar
	}

	/// The "+2" under a full day: every block shows, or only the first few again.
	pub(crate) fn unfold(&mut self, cx: &mut Context<Self>) {
		self.unfolded = !self.unfolded;
		cx.notify();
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

pub(crate) struct HomeSyncBand {
	pub(crate) count: usize,
	pub(crate) all_files: bool,
	pub(crate) has_error: bool,
	pub(crate) title: SharedString,
	pub(crate) detail: SharedString,
	/// Set when the learner clicks "Later" so the band fades out over `moves.pop.leave`.
	pub(crate) leaving: Option<Moment>,
}

pub(crate) struct HomeModel {
	/// For the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<HomePage>,
	pub(crate) form: HomeForm,
	/// Multi-space file-sync band shown on Home only while open spaces need attention.
	pub(crate) sync_band: Option<HomeSyncBand>,
	/// What the learner ticked, with the moment each tick's move starts from.
	pub(crate) ticks: Ticks,
	pub(crate) unfolded: bool,
	/// The open spaces, for "Add a deadline".
	pub(crate) open: Vec<SpaceRef>,
	/// The starter rows, read once everything they depend on is, so they never change under the
	/// reader.
	pub(crate) starters: Read<Vec<Starter>>,
	/// The outline picked in the week, which the card above shows in place of a deadline.
	pub(crate) shown_outline: Option<SharedString>,
	pub(crate) week: Read<Week>,
	pub(crate) spaces: Read<Vec<SpaceRow>>,
	/// "No deadlines yet. Quigley can add them from your files."
	pub(crate) no_deadlines: String,
	pub(crate) teacher: SharedString,
	/// Unfinished lessons shown in the Continue card under deadlines.
	pub(crate) continue_lessons: Vec<ContinueLesson>,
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
	/// What the card above says for each block, by the thing it stands for.
	pub(crate) cards: HashMap<SharedString, Card>,
}

impl Week {
	/// Some deadline is due within the week, late, or done today.
	pub(crate) fn has_this_week(&self) -> bool {
		self.columns.iter().filter(|column| column.date.is_some()).any(|column| !column.items.is_empty())
	}
}

/// What the card above the week says for a block.
#[derive(Clone)]
pub(crate) enum Card {
	Deadline {
		words: CardWords,
	},
	Outline {
		space_id: SharedString,
		/// "HW7?"
		title: SharedString,
		/// "CSE 21. It came every week."
		line: String,
		answer: SharedString,
		/// What asking the teacher about it asks.
		asks: SharedString,
		/// The time left to the end of the day it was expected: "in 2 days".
		left: String,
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
	pub(crate) next_up: Option<SharedString>,
	/// "2 new files since Monday".
	pub(crate) new_files: Option<String>,
	pub(crate) no_files: bool,
}

impl HomeModel {
	pub(crate) fn new(
		(feed, view): (&Feed, &ViewState),
		now_ms: i64,
		sync_leaving: Option<Moment>,
		(frame, page): (Entity<Frame>, Entity<HomePage>),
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
		let week = data.deadlines.map(|lists| week(data, lists, &refs, now_ms));
		// A picked outline takes the card's place while it is listed; a picked deadline that has
		// gone lets the card fall back to the next thing to do.
		let shown_outline = match &state.picked {
			Some(Thing::Outline(key)) => week.ready().filter(|week| matches!(week.cards.get(key), Some(Card::Outline { .. }))).map(|_| key.clone()),
			_ => None,
		};
		let picked_deadline = match &state.picked {
			Some(Thing::Deadline(id)) => Some(id),
			_ => None,
		};
		let teacher = data.teacher_name();
		let continued = continue_lessons(data, &refs, now_ms);
		let sync_band = (form != HomeForm::NewLearner).then(|| build_sync_band(feed.sync_overview(), sync_leaving)).flatten();
		HomeModel {
			form,
			sync_band,
			ticks: feed.ticks().clone(),
			unfolded: state.unfolded,
			starters: starters(data, &refs, picked_deadline.or(state.ticked.as_ref()), &continued, now_ms),
			shown_outline,
			week,
			spaces: data.spaces.map(|_| space_rows(data, &open, view, now_ms)),
			no_deadlines: no_deadlines_line(&teacher),
			teacher,
			continue_lessons: continued,
			lit_deadline: state.lit_deadline.clone(),
			studied: studied_of(data, &open, now_ms),
			open: refs,
			frame,
			page,
		}
	}
}

/// The open spaces, in the order the learner keeps them.
pub(crate) fn open_refs(data: &Snapshot) -> Vec<SpaceRef> {
	data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).map(SpaceRef::of).collect()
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
		let card = Card::Deadline { words: next_card(deadline, done, found, now_ms, false) };
		cards.insert(deadline.id.clone(), card);
	}
	for outline in &lists.outlines {
		let line = format!("{}. {}", space_name(&outline.space_id), outline.line);
		// Due, as a deadline with no time is, at the end of its day.
		let left = day_end_ms(&outline.day).map(|due| time_left::long(due, now_ms)).unwrap_or_default();
		cards.insert(outline.key.clone(), Card::Outline { space_id: outline.space_id.clone(), title: outline.label.clone(), line, answer: outline.answer.clone(), asks: outline.title.clone(), left });
	}
	Week { columns: week_columns(&home, &lists.outlines, now_ms), cards }
}

fn space_rows(data: &Snapshot, open: &[&Space], view: &ViewState, now_ms: i64) -> Vec<SpaceRow> {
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
				next_up: progress.and_then(|progress| progress.next_up.clone()),
				new_files: new_files_line(&space.found, Frame::files_seen(view, &space.id).as_deref(), now_ms),
				no_files: progress.is_some_and(|progress| progress.files == 0),
			}
		})
		.collect()
}

fn build_sync_band(overview: &[SpaceSyncStatus], leaving: Option<Moment>) -> Option<HomeSyncBand> {
	let needing: Vec<_> = overview.iter().filter(|s| s.attention_count() > 0).collect();
	if needing.is_empty() {
		return None;
	}
	let count: usize = needing.iter().map(|s| s.attention_count()).sum();
	let all_files = needing.iter().all(|s| s.folder_problem.is_none() && s.manual_reminder.is_none());
	let has_error = needing.iter().any(|s| s.has_error());
	let title: SharedString = if needing.len() == 1 {
		format!("Files to sync in {}", needing[0].space_name).into()
	} else {
		format!("Files to sync across {} spaces", needing.len()).into()
	};
	let parts: Vec<String> = needing
		.iter()
		.take(3)
		.map(|s| {
			let failed = s.items.iter().filter(|i| i.kind == SyncItemKind::FailedRead).count();
			let waiting = s.items.iter().filter(|i| i.kind == SyncItemKind::WaitingApproval).count();
			let mut bits = Vec::new();
			if s.folder_problem.is_some() {
				bits.push("folder paused".to_owned());
			}
			if waiting > 0 {
				bits.push(format!("{waiting} new"));
			}
			if failed > 0 {
				bits.push(format!("{failed} timed out"));
			}
			if let Some(rem) = &s.manual_reminder {
				match rem {
					ManualReminder::BeforeDeadline { deadline_name, days_until, .. } => {
						let when = match *days_until {
							0 => "today".to_owned(),
							1 => "tomorrow".to_owned(),
							n => format!("in {n} days"),
						};
						bits.push(format!("{deadline_name} {when}"));
					}
					ManualReminder::Stale { days_since_upload } => {
						bits.push(format!("no uploads in {days_since_upload} days"));
					}
				}
			}
			format!("{} ({})", s.space_name, bits.join(", "))
		})
		.collect();
	let mut detail = parts.join(", ");
	if needing.len() > 3 {
		detail.push_str(&format!(", and {} more", needing.len() - 3));
	}
	Some(HomeSyncBand { count, all_files, has_error, title, detail: detail.into(), leaving })
}
