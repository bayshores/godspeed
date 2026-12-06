//! A space's status segments and newly scanned files.

use gs_core::spaces::new_files::is_recent;
use gs_core::study::progress::TopicStatus;

use crate::records::progress::SpaceProgress;

/// The topic statuses, strongest first.
const STATUSES: [TopicStatus; 4] = [TopicStatus::Strong, TopicStatus::Shaky, TopicStatus::Weak, TopicStatus::Untested];

/// A space's topics by status, strongest first, the statuses with none left out: the segments of
/// its meter.
pub(crate) fn status_segments(progress: &SpaceProgress) -> Vec<(TopicStatus, u32)> {
	let c = progress.counts;
	STATUSES.into_iter().zip([c.strong, c.shaky, c.weak, c.untested]).filter(|(_, count)| *count > 0).collect()
}

/// The files found lately in a space that its Files page has not shown yet.
pub(crate) fn new_files<'a>(found: &'a [String], seen: Option<&str>, now_ms: i64) -> Vec<&'a String> {
	found.iter().filter(|at| is_recent(Some(at.as_str()), now_ms) && seen.is_none_or(|seen| at.as_str() > seen)).collect()
}

#[cfg(test)]
mod tests {
	use gs_base::time::parse_date;

	use super::*;
	use crate::records::progress::StatusCounts;

	fn progress(counts: [u32; 4]) -> SpaceProgress {
		let [strong, shaky, weak, untested] = counts;
		SpaceProgress { counts: StatusCounts { strong, shaky, weak, untested }, ..SpaceProgress::default() }
	}

	#[test]
	fn the_meters_segments_are_the_statuses_with_topics_strongest_first() {
		assert_eq!(status_segments(&progress([9, 3, 0, 6])), [(TopicStatus::Strong, 9), (TopicStatus::Shaky, 3), (TopicStatus::Untested, 6)]);
	}

	fn found(day: u32, hour: u32) -> String {
		gs_base::time::iso(parse_date(&format!("2026-11-{day:02}T{hour:02}:00")).unwrap())
	}

	#[test]
	fn new_files_excludes_seen_and_old_scans() {
		let now = parse_date("2026-11-13T10:00").unwrap();
		let seen = found(12, 9);
		assert_eq!(new_files(&[found(1, 9), found(11, 9), found(12, 9), found(13, 9)], Some(&seen), now).len(), 1);
	}
}
