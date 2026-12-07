//! Activity's open state, its live 4-section panel model, Follow slip model, sidebar teacher
//! popover model, and its room, with no look in it. Activity starts closed; the learner opens or
//! closes it, and a key that asks the teacher to do something while the learner stays and watches
//! opens it by itself. Nothing closes it but the learner: a change of page leaves it as it is.

use std::collections::{HashMap, HashSet};

use gpui_kit::{Pixels, SharedString, px};

use crate::derive::activity::{ActivityFeedData, AgentActionRecord, AskedRow, GraphCostData, ReadyLesson, RecentRow, TimelineRow};
use crate::derive::follow::SlipView;
use crate::pages::Place;

/// The least the page keeps beside Activity.
const PAGE_LEAST: f32 = 480.;
/// A page beside Activity narrower than this is squeezed, and Activity's head offers "Hide".
const PAGE_SQUEEZED: f32 = 800.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivityState {
	open: bool,
}

impl ActivityState {
	pub(crate) fn is_open(self) -> bool {
		self.open
	}

	/// The teacher's key: the learner opens it, or closes it.
	pub(crate) fn toggle(&mut self) {
		self.open = !self.open;
	}

	/// The close key, or "Hide": the learner closes it.
	pub(crate) fn close(&mut self) {
		self.open = false;
	}

	/// A "stay and watch" key asked the teacher something: it opens by itself, and stays open.
	pub(crate) fn watch(&mut self) {
		self.open = true;
	}
}

/// What the teacher is doing, as its row in the sidebar says it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Doing {
	Idle,
	/// Working, on its newest step once it has one.
	Working(Option<SharedString>),
	/// A reply waits in another lesson (`your turn`).
	YourTurn,
	/// An Allow card waits for the learner.
	NeedsYou,
}

/// A row of what the teacher did, in Activity's scripted list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ActivityRow {
	/// "You asked", with what the key asked.
	Asked(SharedString),
	/// The lesson's wait sentence, while the teacher works on a turn.
	Working(SharedString),
	/// One step of the teacher's work.
	Step(SharedString),
	/// The teacher's reply is ready, with "Read".
	Replied,
}

/// A failed `ask_teacher` prompt remembered with its target space so Try again preserves scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnsentAsk {
	pub(crate) line: SharedString,
	pub(crate) space_id: Option<SharedString>,
}

/// Live 4-section data drawn inside Activity (`You asked`, `Running in the background`, `Recent`,
/// `Graph costs`).
#[derive(Clone, Debug, Default)]
pub(crate) struct ActivityPanelModel {
	pub(crate) asked_rows: Vec<AskedRow>,
	pub(crate) asked_unsent: Vec<UnsentAsk>,
	pub(crate) round_chat_id: Option<SharedString>,
	pub(crate) round_rows: Vec<TimelineRow>,
	pub(crate) stopping_talks: HashSet<SharedString>,
	pub(crate) stop_errors: HashMap<SharedString, SharedString>,
	pub(crate) feed: ActivityFeedData,
	pub(crate) open_blob: Option<SharedString>,
	pub(crate) abort_pending: HashSet<SharedString>,
	pub(crate) abort_failed: HashSet<SharedString>,
	pub(crate) recent: Vec<RecentRow>,
	pub(crate) graph_costs: Option<GraphCostData>,
	pub(crate) now_ms: i64,
}

impl ActivityPanelModel {
	pub(crate) fn is_empty(&self) -> bool {
		self.asked_rows.is_empty()
			&& self.asked_unsent.is_empty()
			&& self.feed.blobs.is_empty()
			&& self.feed.failed.is_empty()
			&& self.recent.is_empty()
			&& self.graph_costs.is_none()
	}
}

/// Render model for Quiet's Follow slip docked at the page's foot.
#[derive(Clone, Debug)]
pub(crate) struct FollowSlipModel {
	pub(crate) view: SlipView,
	pub(crate) chat_id: Option<SharedString>,
	pub(crate) following: bool,
	pub(crate) return_to_name: Option<SharedString>,
	pub(crate) go_label: Option<SharedString>,
	pub(crate) open: bool,
	pub(crate) stopping: bool,
	pub(crate) stop_error: bool,
}

/// Soonest deadline inside its last 24 hours, shown in the sidebar teacher popover.
#[derive(Clone, Debug)]
pub(crate) struct DueSoonCard {
	pub(crate) space_id: SharedString,
	pub(crate) space_color: usize,
	pub(crate) name: SharedString,
	pub(crate) left: SharedString,
}

/// One running background item shown in the right-strip Peek sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackgroundPeekItem {
	pub(crate) id: SharedString,
	pub(crate) line: SharedString,
}

/// Render model for Quiet's right-edge strip Peek sheet.
#[derive(Clone, Debug, Default)]
pub(crate) struct TeacherPopoverModel {
	pub(crate) teacher: SharedString,
	pub(crate) activity_open: bool,
	pub(crate) waits_at: Option<Place>,
	pub(crate) ready_lessons: Vec<ReadyLesson>,
	pub(crate) background_items: Vec<BackgroundPeekItem>,
	pub(crate) go_offer: Option<(SharedString, AgentActionRecord)>,
	pub(crate) due_soon: Option<DueSoonCard>,
}

impl TeacherPopoverModel {
	/// True when the sidebar teacher row has live peek items worth offering a popover for.
	pub(crate) fn has_items(&self) -> bool {
		self.waits_at.is_some() || !self.ready_lessons.is_empty() || !self.background_items.is_empty() || self.go_offer.is_some() || self.due_soon.is_some()
	}
}

/// Where an open Activity goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ActivityRoom {
	/// Docked beside the page, which keeps `page`.
	Beside { page: Pixels },
	/// In the page's whole area, under the same head.
	TakesPage,
}

impl ActivityRoom {
	/// Where Activity `activity` wide goes, `gap` from a page that is `page` wide without it.
	pub(crate) fn of(page: Pixels, activity: Pixels, gap: Pixels) -> ActivityRoom {
		let beside = page - activity - gap;
		if beside >= px(PAGE_LEAST) { ActivityRoom::Beside { page: beside } } else { ActivityRoom::TakesPage }
	}

	/// "Hide" shows while the page beside is squeezed, and where there is no page beside.
	pub(crate) fn hides(self) -> bool {
		match self {
			ActivityRoom::Beside { page } => page < px(PAGE_SQUEEZED),
			ActivityRoom::TakesPage => true,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn it_starts_closed_and_only_the_learners_keys_change_it() {
		let mut state = ActivityState::default();
		assert!(!state.is_open());
		state.toggle();
		assert!(state.is_open());
		state.toggle();
		assert!(!state.is_open());
		state.toggle();
		state.close();
		state.close();
		assert!(!state.is_open());
	}

	#[test]
	fn stay_and_watch_opens_it_and_never_closes_it() {
		let mut state = ActivityState::default();
		state.watch();
		assert!(state.is_open());
		state.watch();
		assert!(state.is_open(), "a second ask leaves it open");
		state.close();
		assert!(!state.is_open());
	}

	#[test]
	fn it_docks_while_the_page_keeps_480_and_offers_hide_under_800() {
		let room = |page: f32| ActivityRoom::of(px(page + 368.), px(360.), px(8.));
		assert_eq!(room(479.), ActivityRoom::TakesPage);
		assert_eq!(room(480.), ActivityRoom::Beside { page: px(480.) });
		assert_eq!([room(479.).hides(), room(799.).hides(), room(800.).hides()], [true, true, false]);
	}

	#[test]
	fn background_only_enables_teacher_peek() {
		let mut model = TeacherPopoverModel::default();
		assert!(!model.has_items());
		model.background_items.push(BackgroundPeekItem { id: "j1".into(), line: "Reading HW5.pdf".into() });
		assert!(model.has_items());
	}
}
