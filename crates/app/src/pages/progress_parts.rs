//! Minimal Progress state classifiers kept for One Window Space landing (`Now::Path` on spaces
//! without a linked folder, plus teacher's italic note).

use super::progress::{Now, PathMark, PathNow, TeacherNote};
use crate::derive::progress::{path_view, shown_deadline, upcoming};
use crate::records::deadlines::Deadline;
use crate::records::progress::SpaceProgress;
use crate::records::space_study::Path;

/// Classifies a space's current state (upcoming deadline, active path, all deadlines past, topic,
/// or no topic yet) for One Window's no-folder Path header and layout-gate state coverage.
pub(super) fn now_of(progress: &SpaceProgress, (open, done): (&[&Deadline], &[&Deadline]), any_deadline: bool, now_ms: i64) -> Now {
	let ahead = upcoming(open, now_ms);
	if shown_deadline(&ahead, done, None).is_some() {
		return Now::Deadline;
	}
	if let Some(now) = progress.path.as_ref().and_then(path_now) {
		return Now::Path(now);
	}
	if any_deadline {
		return Now::AllPast;
	}
	if !progress.work_on_next.is_empty() {
		Now::Topic
	} else {
		Now::NoTopic
	}
}

/// The path's next topic, with its step count and segment marks; none once no topic is next.
fn path_now(path: &Path) -> Option<PathNow> {
	let view = path_view(path, false);
	let (next, count) = (view.next?, view.count?);
	let at = path.topics.iter().position(|topic| topic.id == next.id)?;
	let marks = (0..path.topics.len())
		.map(|index| if index < at { PathMark::Done } else if index == at { PathMark::Here } else { PathMark::Ahead })
		.collect();
	Some(PathNow { id: next.id.clone(), name: next.name.clone(), count, covers: next.covers.clone(), marks })
}

/// The teacher's italic note for the no-folder Path view.
pub(super) fn note(progress: &SpaceProgress) -> Option<TeacherNote> {
	let note = progress.note.as_ref()?;
	Some(TeacherNote { text: note.text.clone() })
}
