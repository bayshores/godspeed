//! Home's model: what the page shows, worked out from the feed, with no look in it.

use std::collections::HashMap;

use gpui_kit::{Entity, SharedString};

use crate::derive::home::{due_this_week, main_key, main_row_id, starter_label};
use crate::derive::spaces::space_line;
use crate::derive::time_left;
use crate::frame::Frame;
use crate::records::Read;
use crate::records::feed::Snapshot;

pub(crate) struct HomeModel {
	/// For the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	/// The row that leads to the deadline Home picks, once everything it depends on is read.
	pub(crate) starter: Option<Starter>,
	pub(crate) spaces: Vec<SpaceRow>,
}

pub(crate) struct Starter {
	/// "Continue Midterm 2"
	pub(crate) label: String,
	/// "in 2 days", "2 days late"
	pub(crate) detail: String,
	pub(crate) late: bool,
	/// Its space's colour, 0 to 7.
	pub(crate) colour: usize,
}

pub(crate) struct SpaceRow {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) colour: usize,
	/// "18 topics, 9 strong, 3 shaky, 6 not tested", "No study files yet." and the like.
	pub(crate) line: String,
}

impl HomeModel {
	pub(crate) fn new(data: &Snapshot, now_ms: i64, frame: Entity<Frame>) -> HomeModel {
		let open: Vec<_> = data.spaces.ready().into_iter().flatten().filter(|space| !space.closed).collect();
		let spaces = open
			.iter()
			.map(|space| {
				let read = data.progress.get(&space.id);
				let line = space_line(read.and_then(Read::ready), matches!(read, Some(Read::Failed(_))));
				SpaceRow { id: space.id.clone(), name: space.name.clone(), colour: space.colour, line }
			})
			.collect();
		// The row waits for every space's progress, so it never changes under the reader.
		let settled = open.iter().all(|space| matches!(data.progress.get(&space.id), Some(Read::Ready(_) | Read::Failed(_))));
		let starter = data.deadlines.ready().filter(|_| settled).and_then(|deadlines| {
			let progress: HashMap<&str, _> = data.progress.values().filter_map(Read::ready).flat_map(|space| &space.deadlines).map(|d| (&*d.id, d)).collect();
			let week: Vec<_> = deadlines.open.iter().filter(|deadline| due_this_week(deadline, now_ms)).collect();
			let picked = main_row_id(&week, &progress, now_ms)?;
			let deadline = week.into_iter().find(|deadline| deadline.id == picked)?;
			let due = deadline.due_ms?;
			let colour = open.iter().find(|space| space.id == deadline.space_id).map_or(0, |space| space.colour);
			let key = main_key(deadline, progress.get(&*deadline.id).copied());
			Some(Starter { label: starter_label(key, &deadline.name), detail: time_left::long(due, now_ms), late: due <= now_ms, colour })
		});
		HomeModel { frame, starter, spaces }
	}
}
