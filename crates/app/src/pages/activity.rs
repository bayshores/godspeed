//! What the teacher's sheet shows, with no look in it: what the teacher is doing, the rows of what
//! needs the learner, what runs now and what it did, and the model of Follow's slip.

use std::collections::{HashMap, HashSet};

use gpui_kit::SharedString;

use crate::derive::activity::{ActivityFeedData, AgentActionRecord, AskedRow, ReadyLesson, RecentRow, TimelineRow};
use crate::derive::follow::SlipView;

/// What the teacher is doing, as its key's tip says it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Doing {
	Idle,
	/// Working, on its newest step once it has one.
	Working(Option<SharedString>),
	/// A reply waits in another lesson (`your turn`).
	YourTurn,
	/// Something waits on the learner: an ask or a chat's turn that did not go through, or a chat or
	/// lesson whose card waits for an answer.
	NeedsYou,
}

/// A row of the list a "stay and watch" key starts, or of a lesson's turn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ActivityRow {
	/// What the key asked, and the chat the ask made once it is made.
	Asked { line: SharedString, chat: Option<SharedString> },
	/// The lesson's wait sentence, while the teacher works on a turn.
	Working(SharedString),
	/// One step of the teacher's work.
	Step(SharedString),
}

/// A failed `ask_teacher` prompt remembered with its target space so Try again preserves scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnsentAsk {
	pub(crate) line: SharedString,
	pub(crate) space_id: SharedString,
}

/// What waits on the learner, the teacher's sheet's first rows: asks that did not go through, the
/// chats whose turn did not go through, and the chats and lessons whose card waits for an answer,
/// leaving out the one in front of the learner, which is on screen. The teacher's key reads "Needs
/// you" exactly while it holds one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Waiting {
	pub(crate) unsent: Vec<UnsentAsk>,
	/// Each chat's id and title.
	pub(crate) failed: Vec<(SharedString, SharedString)>,
	/// Each chat or lesson's id and title.
	pub(crate) chats: Vec<(SharedString, SharedString)>,
}

impl Waiting {
	pub(crate) fn any(&self) -> bool {
		!self.unsent.is_empty() || !self.failed.is_empty() || !self.chats.is_empty()
	}
}

/// Everything the teacher's sheet lists, built only while the sheet shows.
#[derive(Clone, Debug, Default)]
pub(crate) struct TeacherSheetModel {
	/// Set on the copy of the last frame's model that a row leaving the sheet is drawn from.
	pub(crate) leaving: bool,
	/// What a "stay and watch" key asked and the steps since, each row with the number its fade
	/// is kept by.
	pub(crate) watched: Vec<(u64, ActivityRow)>,
	pub(crate) asked_rows: Vec<AskedRow>,
	pub(crate) waiting: Waiting,
	pub(crate) round_chat_id: Option<SharedString>,
	/// The title of the lesson the teacher works in, when it is not in front of the learner.
	pub(crate) round_lesson: Option<SharedString>,
	pub(crate) round_rows: Vec<TimelineRow>,
	pub(crate) stopping_talks: HashSet<SharedString>,
	pub(crate) stop_errors: HashMap<SharedString, SharedString>,
	pub(crate) feed: ActivityFeedData,
	pub(crate) open_blob: Option<SharedString>,
	pub(crate) abort_pending: HashSet<SharedString>,
	pub(crate) abort_failed: HashSet<SharedString>,
	/// Follow's offer to go where the teacher just changed something: its key's words and the change.
	pub(crate) go_offer: Option<(SharedString, AgentActionRecord)>,
	pub(crate) ready_lessons: Vec<ReadyLesson>,
	pub(crate) recent: Vec<RecentRow>,
	pub(crate) due_soon: Option<DueSoonCard>,
	/// Whether Follow is on.
	pub(crate) follow: bool,
	pub(crate) now_ms: i64,
}

impl TeacherSheetModel {
	/// True when the sheet has nothing to list above its Follow row.
	pub(crate) fn is_empty(&self) -> bool {
		self.watched.is_empty()
			&& self.asked_rows.is_empty()
			&& self.round_lesson.is_none()
			&& !self.waiting.any()
			&& self.feed.blobs.is_empty()
			&& self.feed.failed.is_empty()
			&& self.go_offer.is_none()
			&& self.ready_lessons.is_empty()
			&& self.recent.is_empty()
			&& self.due_soon.is_none()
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

/// The soonest deadline inside its last 24 hours, as the teacher's sheet lists it.
#[derive(Clone, Debug)]
pub(crate) struct DueSoonCard {
	pub(crate) space_id: SharedString,
	pub(crate) space: SharedString,
	pub(crate) name: SharedString,
	pub(crate) left: SharedString,
}
