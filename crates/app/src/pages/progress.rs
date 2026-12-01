//! A space's Progress page, with no look in it. `ProgressPage` keeps what lasts between frames
//! (the deadline Now turned to, the day groups folded or shown whole, the lesson whose detail is
//! open); `ProgressModel` is what the page shows, worked out from the feed on each frame.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, Context, Entity, ScrollHandle, SharedString, WeakEntity};
use gs_core::study::progress::TopicStatus;

use super::home::{Meter, SpaceRef};
use super::progress_actions::ProgressActions;
use super::progress_parts::{confidence, detail, facts, lessons_and_continue, needed, note, now_of, path_side};
use crate::derive::home::CardWords;
use crate::derive::progress::FactCell;
use crate::frame::{Frame, mark_done};
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::deadlines::{Deadline, Deadlines};
use crate::records::feed::Feed;
use crate::records::progress::{Count, LessonRow, SpaceProgress};
use crate::records::space_study::{NotePage, Outcome};
use crate::records::ticks::Ticks;

/// What the page keeps between frames, for the space it was last opened on.
pub(crate) struct ProgressPage {
	pub(super) frame: WeakEntity<Frame>,
	pub(super) app: Option<Arc<gs_services::App>>,
	pub(super) space: Option<SharedString>,
	/// The deadline "Next" turned Now to, or the one ticked done on it, which stays for "Undo".
	picked: Option<SharedString>,
	/// The day groups showing every row, by their keys. Fold state lives in `view_state`.
	whole: HashSet<SharedString>,
	path_whole: bool,
	notes_whole: bool,
	/// The finished lesson whose detail is open beside the list.
	pub(super) detail: Option<SharedString>,
	/// When the detail last opened, closed or turned to another lesson, for its move.
	detail_changed: Option<Moment>,
	/// How far the page is scrolled.
	scroll: ScrollHandle,
	/// Lesson More menu actions, inline rename, Move/Delete/NotePreview dialogs.
	pub(crate) actions: ProgressActions,
}

impl ProgressPage {
	pub(crate) fn new(frame: WeakEntity<Frame>, app: Option<Arc<gs_services::App>>) -> ProgressPage {
		ProgressPage {
			frame,
			app,
			space: None,
			picked: None,
			whole: HashSet::new(),
			path_whole: false,
			notes_whole: false,
			detail: None,
			detail_changed: None,
			scroll: ScrollHandle::new(),
			actions: ProgressActions::default(),
		}
	}

	/// The page of `space` opened (or `None` for "Lessons with no space"): another space starts
	/// afresh, and revisiting the same space drops stale optimistic titles so renames done inside
	/// a lesson show through.
	pub(crate) fn open(&mut self, space: Option<&SharedString>) {
		if self.space.as_ref() != space {
			*self = ProgressPage { space: space.cloned(), ..ProgressPage::new(self.frame.clone(), self.app.clone()) };
		} else {
			self.actions.optimistic_titles.clear();
			self.actions.rename_from.clear();
		}
	}

	/// Drops optimistic lesson renames and hidden ids once `Feed` reflects the saved state, so
	/// later edits made outside Progress (e.g. inside a lesson) are never shadowed.
	pub(crate) fn reconcile_feed(&mut self, feed: &Entity<Feed>, cx: &App) {
		if self.actions.optimistic_titles.is_empty() && self.actions.hidden_lessons.is_empty() {
			return;
		}
		let data = feed.read(cx).data();
		let progress = match &self.space {
			Some(id) => data.progress.get(id).and_then(Read::ready),
			None => data.no_space.ready(),
		};
		let Some(progress) = progress else { return };
		let rename_from = &self.actions.rename_from;
		self.actions.optimistic_titles.retain(|chat_id, expected| {
			progress.lessons.iter().find(|lesson| &lesson.chat_id == chat_id).is_some_and(|lesson| {
				&lesson.title != expected && rename_from.get(chat_id).is_none_or(|old| &lesson.title == old)
			})
		});
		self.actions.rename_from.retain(|chat_id, _| self.actions.optimistic_titles.contains_key(chat_id));
		self.actions.hidden_lessons.retain(|chat_id| progress.lessons.iter().any(|lesson| &lesson.chat_id == chat_id));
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
		let Some(frame) = self.frame.upgrade() else { return };
		let space = self.space.clone().unwrap_or_else(|| SharedString::from("no-space"));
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
	pub(crate) continue_whole: bool,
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
	/// "Lessons with no space": Continue + finished lessons + confidence (or Pick a space).
	NoSpace,
}

pub(crate) struct ProgressModel {
	/// For the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<ProgressPage>,
	pub(crate) space: SpaceRef,
	pub(crate) has_space: bool,
	pub(crate) open_spaces: Vec<SpaceRef>,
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
	/// Unfinished lessons card at the top of the side column (newest large + older rows).
	pub(crate) continue_card: Option<ContinueData>,
	pub(crate) lessons: Lessons,
	pub(crate) note: Option<TeacherNote>,
	pub(crate) facts: Facts,
	pub(crate) needed: Option<Needed>,
	pub(crate) path: Option<PathSide>,
	pub(crate) confidence: Option<Confidence>,
	/// The notes pages, weakest topic first, and whether "All" grew them into a grid.
	pub(crate) notes: (Vec<NotePage>, bool),
	pub(crate) detail: Option<Detail>,
}

/// Unfinished lessons shown in Progress's Continue card.
pub(crate) struct ContinueData {
	pub(crate) newest: ContinueRow,
	pub(crate) older: Vec<ContinueRow>,
	/// "Show all N" when older unfinished lessons are hidden.
	pub(crate) show_all: Option<usize>,
}

/// One unfinished lesson in Progress's Continue card.
pub(crate) struct ContinueRow {
	pub(crate) chat_id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) when: String,
	pub(crate) blocks: Option<Count>,
	pub(crate) is_homework: bool,
	pub(crate) key_label: &'static str,
	pub(crate) tip: Option<String>,
}

/// The Now object's forms.
pub(crate) enum Now {
	Deadline(DeadlineNow),
	/// No deadline ahead, and the path's next topic.
	Path(PathNow),
	/// No deadline and no path: the topic to work on, by its status word.
	Topic { topic_id: SharedString, name: SharedString, status: &'static str, meter: Vec<(TopicStatus, u32)> },
	/// No deadline, no path and no topic yet.
	NoTopic,
	/// Deadlines, all past.
	AllPast,
}

impl Now {
	/// Whether the Now object holds the page's bright main key; Continue uses `KeyKind::Main` only
	/// when Now does not (preserving Quiet's one-bright-key rule).
	pub(crate) fn has_bright_key(&self) -> bool {
		match self {
			Now::Deadline(deadline) => !deadline.done && deadline.words.key.is_some(),
			Now::Path(_) | Now::Topic { .. } | Now::NoTopic | Now::AllPast => true,
		}
	}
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
	pub(crate) id: SharedString,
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
	/// Finished + unfinished lesson count (used to suppress empty-state copy while Continue has lessons).
	pub(crate) total_count: usize,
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
	pub(crate) topic_id: SharedString,
	pub(crate) name: SharedString,
	/// "Most needed for Midterm 2 and Quiz 4".
	pub(crate) line: String,
}

pub(crate) struct PathSide {
	/// "Path, 3 of 7".
	pub(crate) head: String,
	/// The next topic (id and name); none once every topic is strong.
	pub(crate) next: Option<(SharedString, SharedString)>,
	pub(crate) rows: Vec<SharedString>,
	pub(crate) show_all: Option<usize>,
}

pub(crate) struct Confidence {
	pub(crate) takeaway: Option<String>,
	pub(crate) bars: Vec<Bar>,
	/// Each sure-but-wrong answer as `(chat_id, question, tool_call_id)`.
	pub(crate) sure_but_wrong: Vec<(SharedString, SharedString, SharedString)>,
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
	pub(crate) fn new(feed: &Feed, id: Option<&SharedString>, now_ms: i64, (frame, page): (Entity<Frame>, Entity<ProgressPage>), folds: &BTreeMap<String, bool>, cx: &App) -> ProgressModel {
		let data = feed.data();
		let open_spaces: Vec<SpaceRef> = data.spaces.ready().map(|s| s.iter().filter(|sp| !sp.closed).map(SpaceRef::of).collect()).unwrap_or_default();
		let has_space = id.is_some();
		let space = match id {
			Some(space_id) => data
				.spaces
				.ready()
				.and_then(|spaces| spaces.iter().find(|space| &space.id == space_id))
				.map_or_else(|| SpaceRef { id: space_id.clone(), name: SharedString::default(), color_index: 0 }, SpaceRef::of),
			None => SpaceRef { id: SharedString::default(), name: SharedString::from("Lessons with no space"), color_index: 0 },
		};
		let teacher = data.teacher_name();
		let state = page.read(cx);
		let kept = Kept {
			picked: state.picked.as_ref(),
			folds,
			whole: &state.whole,
			path_whole: state.path_whole,
			notes_whole: state.notes_whole,
			continue_whole: state.actions.continue_whole,
			detail: state.detail.as_ref(),
		};
		let edits = (&state.actions.optimistic_titles, &state.actions.hidden_lessons);
		let shown = match id {
			Some(space_id) => match (&data.spaces, data.progress.get(space_id), &data.deadlines) {
				(Read::Failed(why), _, _) | (_, Some(Read::Failed(why)), _) | (_, _, Read::Failed(why)) => Read::Failed(why.clone()),
				(_, Some(Read::Ready(progress)), Read::Ready(deadlines)) => Read::Ready(shown_space(progress, deadlines, (space_id, &teacher), &kept, edits, now_ms)),
				(_, Some(Read::Waiting { since }), _) | (Read::Waiting { since }, _, _) | (_, _, Read::Waiting { since }) => Read::Waiting { since: *since },
				// The spaces are read and this one is not among them: the frame goes Home.
				(Read::Ready(_), None, Read::Ready(_)) => Read::Failed("the space is gone".to_owned()),
			},
			None => match &data.no_space {
				Read::Failed(why) => Read::Failed(why.clone()),
				Read::Waiting { since } => Read::Waiting { since: *since },
				Read::Ready(progress) => Read::Ready(shown_no_space(progress, &kept, edits, now_ms)),
			},
		};
		let (ticks, detail_changed, scroll) = (feed.ticks().clone(), state.detail_changed, state.scroll.clone());
		ProgressModel { frame, page, space, has_space, open_spaces, teacher, ticks, detail_changed, scroll, shown }
	}
}

fn apply_edits(lessons: &[LessonRow], (titles, hidden): (&std::collections::HashMap<SharedString, SharedString>, &HashSet<SharedString>)) -> Vec<LessonRow> {
	lessons
		.iter()
		.filter(|l| !hidden.contains(&l.chat_id))
		.map(|l| match titles.get(&l.chat_id) {
			Some(title) => LessonRow { title: title.clone(), ..l.clone() },
			None => l.clone(),
		})
		.collect()
}

/// Every part of a space's Progress page, from the space's progress and the deadlines.
fn shown_space(
	progress: &SpaceProgress,
	deadlines: &Deadlines,
	(id, teacher): (&SharedString, &SharedString),
	kept: &Kept,
	edits: (&std::collections::HashMap<SharedString, SharedString>, &HashSet<SharedString>),
	now_ms: i64,
) -> Shown {
	let edited_lessons = apply_edits(&progress.lessons, edits);
	let open: Vec<&Deadline> = deadlines.open.iter().filter(|deadline| &deadline.space_id == id).collect();
	let done: Vec<&Deadline> = deadlines.done_on(now_ms).into_iter().filter(|deadline| &deadline.space_id == id).collect();
	let any_deadline = !open.is_empty() || !done.is_empty() || !progress.deadlines.is_empty();
	let now = now_of(progress, (&open, &done), any_deadline, kept, now_ms);
	let blank = progress.files == 0 && !any_deadline && progress.path.is_none() && edited_lessons.is_empty();
	let form = match &now {
		_ if blank => ProgressForm::NewSpace,
		Now::Topic { .. } | Now::NoTopic | Now::AllPast => ProgressForm::NoDeadlineNoPath,
		Now::Deadline(_) | Now::Path(_) => ProgressForm::WithData,
	};
	let holds_deadline = matches!(now, Now::Deadline(_));
	let (continue_card, lessons) = lessons_and_continue(id, &edited_lessons, kept, now_ms);
	Shown {
		form,
		description: progress.description.clone(),
		continue_card,
		lessons,
		note: note(progress, teacher, now_ms),
		facts: facts(progress),
		needed: needed(progress, &open, now_ms),
		path: progress.path.as_ref().filter(|_| holds_deadline).map(|path| path_side(path, kept.path_whole)),
		confidence: confidence(progress),
		notes: (progress.notes.clone(), kept.notes_whole),
		detail: kept.detail.and_then(|chat_id| detail(&edited_lessons, chat_id, now_ms)),
		now,
	}
}

/// Progress view for "Lessons with no space": Continue card, finished lessons, and confidence.
fn shown_no_space(
	progress: &SpaceProgress,
	kept: &Kept,
	edits: (&std::collections::HashMap<SharedString, SharedString>, &HashSet<SharedString>),
	now_ms: i64,
) -> Shown {
	let edited_lessons = apply_edits(&progress.lessons, edits);
	let (continue_card, lessons) = lessons_and_continue("no-space", &edited_lessons, kept, now_ms);
	Shown {
		form: ProgressForm::NoSpace,
		description: None,
		now: Now::NoTopic,
		continue_card,
		lessons,
		note: None,
		facts: Facts::NoFiles,
		needed: None,
		path: None,
		confidence: confidence(progress),
		notes: (Vec::new(), false),
		detail: kept.detail.and_then(|chat_id| detail(&edited_lessons, chat_id, now_ms)),
	}
}
