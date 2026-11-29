//! A space's Progress page, with no look in it. `ProgressPage` keeps what lasts between frames
//! (the deadline Now turned to, the day groups folded or shown whole, the lesson whose detail is
//! open); `ProgressModel` is what the page shows, worked out from the feed on each frame.

use std::collections::{BTreeMap, HashSet};

use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, WeakEntity};
use gs_core::study::progress::TopicStatus;

use super::Place;
use super::home::{Meter, SpaceRef};
use super::progress_parts::{confidence, detail, facts, lessons, needed, note, now_of, path_side};
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::progress::SpaceProgress;
use crate::derive::home::CardWords;
use crate::derive::progress::FactCell;
use crate::frame::{Frame, mark_done};
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::feed::Feed;
use crate::records::ticks::Ticks;
use crate::records::progress::Count;
use crate::records::space_study::Outcome;

/// What the page keeps between frames, for the space it was last opened on.
pub(crate) struct ProgressPage {
	frame: WeakEntity<Frame>,
	space: Option<SharedString>,
	/// The deadline "Next" turned Now to, or the one ticked done on it, which stays for "Undo".
	picked: Option<SharedString>,
	/// The day groups showing every row, by their keys. Fold state lives in `view_state`.
	whole: HashSet<SharedString>,
	path_whole: bool,
	notes_whole: bool,
	/// The finished lesson whose detail is open beside the list.
	detail: Option<SharedString>,
	/// When the detail last opened, closed or turned to another lesson, for its move.
	detail_changed: Option<Moment>,
	/// How far the page is scrolled.
	scroll: ScrollHandle,
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>) -> ProgressPage {
		ProgressPage { frame, space: None, picked: None, whole: HashSet::new(), path_whole: false, notes_whole: false, detail: None, detail_changed: None, scroll: ScrollHandle::new() }
	}

	/// The page of `space` opened: another space's page starts afresh.
	pub(crate) fn open(&mut self, space: &SharedString) {
		if self.space.as_ref() != Some(space) {
			*self = ProgressPage { space: Some(space.clone()), ..ProgressPage::new(self.frame.clone()) };
		}
	}

	/// "Next": Now turns to the deadline `id`.
	pub(crate) fn turn_to(&mut self, id: SharedString, cx: &mut Context<Self>) {
		self.picked = Some(id);
		cx.notify();
	}

	/// "Mark done", or with `done` false "Undo". The deadline stays in Now, so its "Undo" is there.
	pub(crate) fn set_done(&mut self, id: SharedString, done: bool, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		mark_done(&frame, &id, done, cx);
		self.picked = Some(id);
		cx.notify();
	}

	/// A day group's head: it folds, or opens again, persisted through `view_state`.
	pub(crate) fn fold(&mut self, group: SharedString, cx: &mut Context<Self>) {
		let (Some(frame), Some(space)) = (self.frame.upgrade(), self.space.clone()) else { return };
		frame.update(cx, |frame, cx| frame.toggle_progress_fold(&space, &group, cx));
		cx.notify();
	}

	/// "Show all" under a day group.
	pub(crate) fn show_whole(&mut self, group: SharedString, cx: &mut Context<Self>) {
		self.whole.insert(group);
		cx.notify();
	}

	pub(crate) fn show_whole_path(&mut self, cx: &mut Context<Self>) {
		self.path_whole = true;
		cx.notify();
	}

	/// The notes' "All": the row grows into a grid, or goes back to one row.
	pub(crate) fn toggle_notes(&mut self, cx: &mut Context<Self>) {
		self.notes_whole = !self.notes_whole;
		cx.notify();
	}

	/// A finished lesson's row: its detail opens beside the list, or closes on a second click.
	pub(crate) fn pick_lesson(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		self.detail = if self.detail.as_ref() == Some(&chat_id) { None } else { Some(chat_id) };
		self.detail_changed = Some(Moment::now(cx));
		cx.notify();
	}

	/// Esc on the page: the picked lesson's detail closes, where one is open.
	pub(crate) fn escape(&mut self, cx: &mut Context<Self>) {
		if self.detail.is_some() {
			self.close_detail(cx);
		}
	}

	/// The detail's close key, or "Back" on a narrow page.
	pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
		self.detail = None;
		self.detail_changed = Some(Moment::now(cx));
		cx.notify();
	}
}

/// What the page's state says, read once for the frame being drawn.
pub(crate) struct Kept<'a> {
	pub(crate) picked: Option<&'a SharedString>,
	pub(crate) folds: &'a BTreeMap<String, bool>,
	pub(crate) whole: &'a HashSet<SharedString>,
	pub(crate) path_whole: bool,
	pub(crate) notes_whole: bool,
	pub(crate) detail: Option<&'a SharedString>,
}

/// Which composition the page takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProgressForm {
	WithData,
	/// No files, no deadline, no path and no lesson yet.
	NewSpace,
	/// No deadline ahead and no path: Now holds the most needed topic, or a way to start.
	NoDeadlineNoPath,
}

pub(crate) struct ProgressModel {
	/// For the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<ProgressPage>,
	pub(crate) space: SpaceRef,
	pub(crate) teacher: SharedString,
	/// What the learner ticked, with the moment each tick's move starts from.
	pub(crate) ticks: Ticks,
	pub(crate) detail_changed: Option<Moment>,
	pub(crate) scroll: ScrollHandle,
	pub(crate) shown: Read<Shown>,
}

/// The page once the space's progress and the deadlines are read.
pub(crate) struct Shown {
	pub(crate) form: ProgressForm,
	/// The new space's line under "Start this space".
	pub(crate) description: Option<SharedString>,
	pub(crate) now: Now,
	pub(crate) lessons: Lessons,
	pub(crate) note: Option<TeacherNote>,
	pub(crate) facts: Facts,
	pub(crate) needed: Option<Needed>,
	pub(crate) path: Option<PathSide>,
	pub(crate) confidence: Option<Confidence>,
	/// The notes pages, weakest topic first, and whether "All" grew them into a grid.
	pub(crate) notes: (Vec<SharedString>, bool),
	pub(crate) detail: Option<Detail>,
}

/// The Now object's forms.
pub(crate) enum Now {
	Deadline(DeadlineNow),
	/// No deadline ahead, and the path's next topic.
	Path(PathNow),
	/// No deadline and no path: the topic to work on, by its status word.
	Topic { name: SharedString, status: &'static str, meter: Vec<(TopicStatus, u32)> },
	/// No deadline, no path and no topic yet.
	NoTopic,
	/// Deadlines, all past.
	AllPast,
}

pub(crate) struct DeadlineNow {
	pub(crate) id: SharedString,
	pub(crate) words: CardWords,
	/// "in 2 days", "5 hours late".
	pub(crate) left: String,
	pub(crate) tone: Tone,
	pub(crate) meter: Meter,
	/// Ticked done here.
	pub(crate) done: bool,
	/// The deadline "Next" turns to, by id and name.
	pub(crate) next: Option<(SharedString, SharedString)>,
}

/// How the time left is colored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
	Ahead,
	/// Under an hour left.
	Soon,
	Late,
}

pub(crate) struct PathNow {
	pub(crate) name: SharedString,
	/// "3 of 7".
	pub(crate) count: String,
	pub(crate) covers: SharedString,
	/// The path's topics in order: those before this one, this one, those after.
	pub(crate) marks: Vec<PathMark>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathMark {
	Done,
	Here,
	Ahead,
}

pub(crate) struct Lessons {
	pub(crate) count: usize,
	pub(crate) groups: Vec<Group>,
}

pub(crate) struct Group {
	/// "Unfinished", "Today", "Monday", "Last week".
	pub(crate) name: SharedString,
	/// What its fold is kept by: a day's date, or the name of a group that is not one day.
	pub(crate) key: SharedString,
	pub(crate) count: usize,
	pub(crate) open: bool,
	pub(crate) rows: Vec<Row>,
	/// "Show all 16": the count, while rows are left out.
	pub(crate) show_all: Option<usize>,
}

pub(crate) struct Row {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) marks: Marks,
	/// The counts the marks draw: "Step 2 of 5", "5 of 7 right".
	pub(crate) tip: Option<String>,
	pub(crate) unfinished: bool,
	/// Its detail is open.
	pub(crate) picked: bool,
}

/// What a lesson's row draws.
pub(crate) enum Marks {
	/// An unfinished lesson's steps, or its problems.
	Blocks(Count),
	/// A finished lesson's answers, in order.
	Answers(Vec<Outcome>),
	None,
}

pub(crate) struct TeacherNote {
	pub(crate) text: SharedString,
	/// "Quigley, after Tuesday's lesson"; none when the note has no time.
	pub(crate) by: Option<String>,
}

pub(crate) enum Facts {
	NoFiles,
	/// Files, and no fact read from them yet.
	NotRead,
	Grid { cells: Vec<FactCell>, studied: usize },
}

pub(crate) struct Needed {
	pub(crate) name: SharedString,
	/// "Most needed for Midterm 2 and Quiz 4".
	pub(crate) line: String,
}

pub(crate) struct PathSide {
	/// "Path, 3 of 7".
	pub(crate) head: String,
	/// The next topic; none once every topic is strong.
	pub(crate) next: Option<SharedString>,
	pub(crate) rows: Vec<SharedString>,
	pub(crate) show_all: Option<usize>,
}

pub(crate) struct Confidence {
	pub(crate) takeaway: Option<String>,
	pub(crate) bars: Vec<Bar>,
	pub(crate) sure_but_wrong: Vec<SharedString>,
}

pub(crate) struct Bar {
	pub(crate) level: u8,
	/// How often it was right, 0 to 1.
	pub(crate) share: f32,
	/// The share it claims, 0 to 1.
	pub(crate) target: f32,
	/// A sure level right less often than it claims.
	pub(crate) short: bool,
	/// "Fairly sure: 6 of 9 right".
	pub(crate) tip: String,
}

pub(crate) struct Detail {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	/// "Yesterday, 7 questions".
	pub(crate) line: String,
	pub(crate) questions: Vec<(Outcome, SharedString)>,
}

impl ProgressModel {
	/// Where every way into a lesson on this page leads: the recorded lesson, in this space.
	pub(crate) fn lesson(&self) -> Place {
		Place::Lesson(Some(self.space.id.clone()))
	}

	pub(crate) fn new(feed: &Feed, id: &SharedString, now_ms: i64, (frame, page): (Entity<Frame>, Entity<ProgressPage>), folds: &BTreeMap<String, bool>, cx: &App) -> ProgressModel {
		let data = feed.data();
		let found = data.spaces.ready().and_then(|spaces| spaces.iter().find(|space| &space.id == id));
		let space = found.map_or_else(|| SpaceRef { id: id.clone(), name: SharedString::default(), color_index: 0 }, SpaceRef::of);
		let teacher = data.teacher_name();
		let state = page.read(cx);
		let kept = Kept { picked: state.picked.as_ref(), folds, whole: &state.whole, path_whole: state.path_whole, notes_whole: state.notes_whole, detail: state.detail.as_ref() };
		let shown = match (&data.spaces, data.progress.get(id), &data.deadlines) {
			(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
			(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown(progress, deadlines, (id, &teacher), &kept, now_ms)),
			(_, Some(Read::Waiting { since }), _) | (Read::Waiting { since }, _, _) | (_, _, Read::Waiting { since }) => Read::Waiting { since: *since },
			// The spaces are read and this one is not among them: the frame goes Home.
			(Read::Ready(_), None, Read::Ready(_)) => Read::Failed("the space is gone".to_owned()),
		};
		let (ticks, detail_changed, scroll) = (feed.ticks().clone(), state.detail_changed, state.scroll.clone());
		ProgressModel { frame, page, space, teacher, ticks, detail_changed, scroll, shown }
	}
}

/// Every part of the page, from the space's progress and the deadlines.
fn shown(progress: &SpaceProgress, deadlines: &Deadlines, (id, teacher): (&SharedString, &SharedString), kept: &Kept, now_ms: i64) -> Shown {
	let open: Vec<&Deadline> = deadlines.open.iter().filter(|deadline| &deadline.space_id == id).collect();
	let done: Vec<&Deadline> = deadlines.done_on(now_ms).into_iter().filter(|deadline| &deadline.space_id == id).collect();
	let any_deadline = !open.is_empty() || !done.is_empty() || !progress.deadlines.is_empty();
	let now = now_of(progress, (&open, &done), any_deadline, kept, now_ms);
	let blank = progress.files == 0 && !any_deadline && progress.path.is_none() && progress.lessons.is_empty();
	let form = match &now {
		_ if blank => ProgressForm::NewSpace,
		Now::Topic { .. } | Now::NoTopic | Now::AllPast => ProgressForm::NoDeadlineNoPath,
		Now::Deadline(_) | Now::Path(_) => ProgressForm::WithData,
	};
	let holds_deadline = matches!(now, Now::Deadline(_));
	Shown {
		form,
		description: progress.description.clone(),
		lessons: lessons(id, &progress.lessons, kept, now_ms),
		note: note(progress, teacher, now_ms),
		facts: facts(progress),
		needed: needed(progress, &open, now_ms),
		path: progress.path.as_ref().filter(|_| holds_deadline).map(|path| path_side(path, kept.path_whole)),
		confidence: confidence(progress),
		notes: (progress.notes.iter().map(|page| page.name.clone()).collect(), kept.notes_whole),
		detail: kept.detail.and_then(|chat_id| detail(&progress.lessons, chat_id, now_ms)),
		now,
	}
}
