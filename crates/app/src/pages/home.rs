//! One Window Home page state and model, with no look in it. `HomePage` keeps what lasts between
//! frames (`Earlier` expansion and scroll positions); `HomeModel` is derived from the feed on each
//! frame.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{App, Entity, ScrollHandle, SharedString};
use gs_core::study::progress::TopicStatus;

use super::EarlierState;
use super::ask::AskModel;
use crate::derive::one_window::{
	ContinueHero, EarlierRow, FeaturedDeadline, HOME_EARLIER_LIMIT, LaterDeadline, MadeItem, earlier_rows, home_continue_hero, made_rows, right_deadlines,
};
use crate::derive::spaces::status_segments;
use crate::derive::studied::studied_line;
use crate::frame::Frame;
use crate::kit::one_window::right_column::RightGapData;
use crate::motion::moment::Moment;
use crate::records::Read;
use crate::records::feed::{Feed, Snapshot};
use crate::records::progress::{DeadlineProgress, LessonRow, SpaceProgress};
use crate::records::spaces::Space;

/// What Home keeps between frames.
pub(crate) struct HomePage {
	/// Whether `Earlier` on Home is expanded to show every session.
	pub(crate) earlier: EarlierState,
	pub(crate) middle_scroll: ScrollHandle,
	pub(crate) right_scroll: ScrollHandle,
}

impl HomePage {
	pub(crate) fn new() -> HomePage {
		HomePage {
			earlier: EarlierState::default(),
			middle_scroll: ScrollHandle::new(),
			right_scroll: ScrollHandle::new(),
		}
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
	pub(crate) frame: Entity<Frame>,
	pub(crate) page: Entity<HomePage>,
	pub(crate) form: HomeForm,
	/// Combined readiness of spaces and deadlines, for Home's waiting/failed placeholder.
	pub(crate) ready: Read<()>,
	/// The open spaces, for "Add a deadline" and Quick check.
	pub(crate) open: Vec<SpaceRef>,
	pub(crate) spaces: Read<Vec<SpaceRow>>,
	/// "You studied 4 of the last 7 days and answered 31 questions.", once every open space has loaded.
	pub(crate) studied: Option<SharedString>,
	/// Shared composer model reused inside Home's One Window middle sheet.
	pub(crate) ask_model: Rc<AskModel>,
	/// Teacher question card at the top of the right column when a gap exists.
	pub(crate) right_gap: Option<RightGapData>,
	/// Featured Continue hero across open spaces.
	pub(crate) continue_hero: Option<ContinueHero>,
	/// Due spaced-repetition review questions across open spaces.
	pub(crate) due_reviews: usize,
	/// Space to open when pressing `Quick check N due` on Home (prefers composer space if it has
	/// due reviews, otherwise the first open space with due reviews).
	pub(crate) quick_check_space: Option<SharedString>,
	/// Earlier sessions across spaces (compact or expanded) + total count.
	pub(crate) earlier: Vec<EarlierRow>,
	pub(crate) total_sessions: usize,
	pub(crate) earlier_expanded: bool,
	pub(crate) earlier_expanded_at: Option<Moment>,
	/// Featured next deadline + later deadlines for the right column.
	pub(crate) featured_deadline: Option<FeaturedDeadline>,
	pub(crate) later_deadlines: Vec<LaterDeadline>,
	/// Unified Made list (cheat sheets, mocks, Obsidian/Notes) across open spaces.
	pub(crate) made: Vec<MadeItem>,
	pub(crate) middle_scroll: ScrollHandle,
	pub(crate) right_scroll: ScrollHandle,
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

pub(crate) struct SpaceRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) color_index: usize,
	/// Its topics by status, strongest first; empty with none.
	pub(crate) segments: Vec<(TopicStatus, u32)>,
}

impl HomeModel {
	pub(crate) fn new(
		feed: &Feed,
		now_ms: i64,
		(frame, page): (Entity<Frame>, Entity<HomePage>),
		ask_model: Rc<AskModel>,
		right_gap: Option<RightGapData>,
		cx: &App,
	) -> HomeModel {
		let data = feed.data();
		let open: Vec<&Space> = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).collect();
		let refs = open_refs(data);
		let known_refs: Vec<SpaceRef> = data.spaces.ready().into_iter().flatten().map(SpaceRef::of).collect();
		let form = match (&data.spaces, &data.deadlines) {
			(Read::Ready(_), _) if open.is_empty() => HomeForm::NewLearner,
			(Read::Ready(_), Read::Ready(lists)) if lists.open.is_empty() && lists.done_on(now_ms).is_empty() && lists.outlines.is_empty() => HomeForm::NoDeadlines,
			_ => HomeForm::WithData,
		};
		let ready = match (&data.spaces, &data.deadlines) {
			(Read::Failed(why), _) | (_, Read::Failed(why)) => Read::Failed(why.clone()),
			(Read::Waiting { since }, _) | (_, Read::Waiting { since }) => Read::Waiting { since: *since },
			(Read::Ready(_), Read::Ready(_)) => Read::Ready(()),
		};

		let state = page.read(cx);
		let progress_by_space: HashMap<SharedString, &SpaceProgress> = open
			.iter()
			.filter_map(|sp| data.progress.get(&sp.id).and_then(Read::ready).map(|p| (sp.id.clone(), p)))
			.collect();
		let open_deadlines_slice = data.deadlines.ready().map(|d| d.open.as_slice()).unwrap_or(&[]);
		let open_deadlines_refs: Vec<_> = open_deadlines_slice.iter().collect();
		let dl_prog = deadline_progress(data);

		let continue_hero = home_continue_hero(&refs, &progress_by_space, open_deadlines_slice);
		let due_reviews: usize = progress_by_space.values().map(|p| p.due_reviews).sum();
		let preferred_qc = ask_model.space.as_ref().map(|s| &s.id);
		let quick_check_space = pick_quick_check_space(preferred_qc, &refs, &progress_by_space);
		let all_progress_lessons: Vec<&LessonRow> = progress_by_space
			.values()
			.flat_map(|p| p.lessons.iter())
			.chain(data.no_space.ready().into_iter().flat_map(|p| p.lessons.iter()))
			.collect();
		let sessions_slice = data.lessons.ready().map(Vec::as_slice).unwrap_or(&[]);
		let limit = (!state.earlier.expanded).then_some(HOME_EARLIER_LIMIT);
		let (earlier, total_sessions) = earlier_rows(
			sessions_slice,
			&all_progress_lessons,
			&known_refs,
			None,
			continue_hero.as_ref().and_then(ContinueHero::chat_id),
			limit,
			now_ms,
		);
		let (featured_deadline, later_deadlines) = right_deadlines(&open_deadlines_refs, &refs, &dl_prog, now_ms);
		let made = made_rows(&refs, &progress_by_space, None);

		HomeModel {
			form,
			ready,
			spaces: data.spaces.map(|_| space_rows(data, &open)),
			studied: studied_of(data, &open, now_ms),
			open: refs,
			ask_model,
			right_gap,
			continue_hero,
			due_reviews,
			quick_check_space,
			earlier,
			total_sessions,
			earlier_expanded: state.earlier.expanded,
			earlier_expanded_at: state.earlier.expanded_at,
			featured_deadline,
			later_deadlines,
			made,
			middle_scroll: state.middle_scroll.clone(),
			right_scroll: state.right_scroll.clone(),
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
fn deadline_progress(data: &Snapshot) -> HashMap<&str, &DeadlineProgress> {
	data.progress.values().filter_map(Read::ready).flat_map(|space| &space.deadlines).map(|d| (&*d.id, d)).collect()
}

fn space_rows(data: &Snapshot, open: &[&Space]) -> Vec<SpaceRow> {
	open.iter()
		.map(|space| {
			let progress = data.progress.get(&space.id).and_then(Read::ready);
			SpaceRow {
				id: space.id.clone(),
				name: space.name.clone(),
				color_index: space.color_index,
				segments: progress.map(status_segments).unwrap_or_default(),
			}
		})
		.collect()
}

fn pick_quick_check_space(preferred: Option<&SharedString>, open: &[SpaceRef], progress_by_space: &HashMap<SharedString, &SpaceProgress>) -> Option<SharedString> {
	if let Some(id) = preferred
		&& progress_by_space.get(id).is_some_and(|p| p.due_reviews > 0)
	{
		return Some(id.clone());
	}
	open.iter()
		.find(|sp| progress_by_space.get(&sp.id).is_some_and(|p| p.due_reviews > 0))
		.map(|sp| sp.id.clone())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn sp(id: &str) -> SpaceRef {
		SpaceRef { id: id.to_owned().into(), name: id.to_owned().into(), color_index: 0 }
	}

	#[test]
	fn pick_quick_check_space_skips_spaces_with_zero_due_reviews() {
		let open = vec![sp("spc_1"), sp("spc_2")];
		let p1 = SpaceProgress { due_reviews: 0, ..Default::default() };
		let p2 = SpaceProgress { due_reviews: 3, ..Default::default() };
		let mut by_space = HashMap::new();
		by_space.insert(SharedString::from("spc_1"), &p1);
		by_space.insert(SharedString::from("spc_2"), &p2);

		assert_eq!(pick_quick_check_space(None, &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_1")), &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_2")), &open, &by_space), Some(SharedString::from("spc_2")));
	}

	#[test]
	fn pick_quick_check_space_prefers_composer_space_when_it_has_due_reviews() {
		let open = vec![sp("spc_1"), sp("spc_2")];
		let p1 = SpaceProgress { due_reviews: 2, ..Default::default() };
		let p2 = SpaceProgress { due_reviews: 1, ..Default::default() };
		let mut by_space = HashMap::new();
		by_space.insert(SharedString::from("spc_1"), &p1);
		by_space.insert(SharedString::from("spc_2"), &p2);

		assert_eq!(pick_quick_check_space(Some(&SharedString::from("spc_2")), &open, &by_space), Some(SharedString::from("spc_2")));
		assert_eq!(pick_quick_check_space(None, &open, &by_space), Some(SharedString::from("spc_1")));
	}
}
