//! A space's lines on Home, ported from today's browser (`spaceRow` and `newFilesLine` in
//! `space-list-model.ts`) with their tests.

use gs_base::time::parse_date;
use gs_core::spaces::new_files::is_recent;
use gs_core::spaces::today_note::local_day;
use gs_core::study::deadline_plan::add_days;
use gs_core::study::progress::TopicStatus;

use super::home::weekday;
use crate::records::progress::SpaceProgress;

/// The topic statuses in the words the learner sees, strongest first (`STATUS_LEGEND` in
/// `overview-model.ts`).
const STATUS_WORDS: [&str; 4] = ["strong", "shaky", "weak", "not tested"];
/// The statuses in `STATUS_WORDS`' order.
const STATUSES: [TopicStatus; 4] = [TopicStatus::Strong, TopicStatus::Shaky, TopicStatus::Weak, TopicStatus::Untested];

/// A status in the learner's words: "weak", "not tested".
pub(crate) fn status_word(status: TopicStatus) -> &'static str {
	STATUSES.iter().position(|each| *each == status).map_or("not tested", |at| STATUS_WORDS[at])
}

/// A space's topics by status, strongest first, the statuses with none left out: the segments of
/// its meter.
pub(crate) fn status_segments(progress: &SpaceProgress) -> Vec<(TopicStatus, u32)> {
	let c = progress.counts;
	STATUSES.into_iter().zip([c.strong, c.shaky, c.weak, c.untested]).filter(|(_, count)| *count > 0).collect()
}

/// The files found lately in a space that its Files page has not shown yet: what Home's card and
/// the space's tab both call new.
pub(crate) fn new_files<'a>(found: &'a [String], seen: Option<&str>, now_ms: i64) -> Vec<&'a String> {
	found.iter().filter(|at| is_recent(Some(at.as_str()), now_ms) && seen.is_none_or(|seen| at.as_str() > seen)).collect()
}

/// "2 new files since Monday": the files a scan of the linked folder found lately (`found`, when
/// each was added) and after the newest one the learner saw on the space's Files page (`seen`),
/// counted from the day the first of them came; none when there are none. It also says whether
/// the Files tab is marked new.
pub(crate) fn new_files_line(found: &[String], seen: Option<&str>, now_ms: i64) -> Option<String> {
	let fresh = new_files(found, seen, now_ms);
	let first = parse_date(fresh.iter().min()?)?;
	let (day, today) = (local_day(first), local_day(now_ms));
	let since = if day == today {
		"today".to_owned()
	} else if day == add_days(&today, -1) {
		"since yesterday".to_owned()
	} else {
		format!("since {}", weekday(first))
	};
	Some(format!("{} new {} {since}", fresh.len(), if fresh.len() == 1 { "file" } else { "files" }))
}

/// "18 topics, 9 strong, 3 shaky, 6 not tested" (zeros left out), a path's next topic or "No study
/// files yet." with no files, else nothing (its files are still being read, or it is loading). With
/// no progress it is still loading, unless its read `failed`.
pub(crate) fn space_line(progress: Option<&SpaceProgress>, failed: bool) -> String {
	let Some(progress) = progress else { return if failed { "Couldn't load its progress.".to_owned() } else { String::new() } };
	let c = progress.counts;
	let counts = [c.strong, c.shaky, c.weak, c.untested];
	let parts: Vec<String> = counts.iter().zip(STATUS_WORDS).filter(|(count, _)| **count > 0).map(|(count, word)| format!("{count} {word}")).collect();
	if !parts.is_empty() {
		let total: u32 = counts.iter().sum();
		let topics = format!("{total} {}", if total == 1 { "topic" } else { "topics" });
		return std::iter::once(topics).chain(parts).collect::<Vec<_>>().join(", ");
	}
	if progress.files == 0 {
		return progress.next_up.as_ref().map_or_else(|| "No study files yet.".to_owned(), |next| format!("Next up: {next}"));
	}
	String::new()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::records::progress::StatusCounts;

	fn progress(counts: [u32; 4], files: usize, next_up: Option<&str>) -> SpaceProgress {
		let [strong, shaky, weak, untested] = counts;
		SpaceProgress { counts: StatusCounts { strong, shaky, weak, untested }, files, next_up: next_up.map(Into::into), ..SpaceProgress::default() }
	}

	#[test]
	fn the_meters_segments_are_the_statuses_with_topics_strongest_first() {
		assert_eq!(status_segments(&progress([9, 3, 0, 6], 4, None)), [(TopicStatus::Strong, 9), (TopicStatus::Shaky, 3), (TopicStatus::Untested, 6)]);
		assert_eq!([status_word(TopicStatus::Weak), status_word(TopicStatus::Untested)], ["weak", "not tested"]);
	}

	/// Fri Nov 13 2026, 10:00 local, and a file found on day `day` at `hour`.
	fn found(day: u32, hour: u32) -> String {
		gs_base::time::iso(parse_date(&format!("2026-11-{day:02}T{hour:02}:00")).unwrap())
	}

	#[test]
	fn new_files_count_from_the_day_the_first_came_and_old_ones_are_left_out() {
		let now = parse_date("2026-11-13T10:00").unwrap();
		assert_eq!(new_files_line(&[found(11, 9), found(12, 9)], None, now).as_deref(), Some("2 new files since Wednesday"));
		assert_eq!(new_files_line(&[found(12, 9)], None, now).as_deref(), Some("1 new file since yesterday"));
		assert_eq!(new_files_line(&[found(13, 8), found(13, 9)], None, now).as_deref(), Some("2 new files today"));
		assert_eq!(new_files_line(&[found(1, 9)], None, now), None);
		let seen = found(12, 9);
		assert_eq!(new_files_line(&[found(11, 9), found(12, 9), found(13, 9)], Some(&seen), now).as_deref(), Some("1 new file today"), "files seen on the Files page are left out");
		assert_eq!(new_files_line(&[found(12, 9)], Some(&seen), now), None);
	}

	#[test]
	fn the_counts_in_the_graph_pages_words_zeros_left_out_strongest_first() {
		assert_eq!(space_line(Some(&progress([9, 3, 0, 6], 4, None)), false), "18 topics, 9 strong, 3 shaky, 6 not tested");
		assert_eq!(space_line(Some(&progress([0, 0, 2, 0], 4, None)), false), "2 topics, 2 weak");
		assert_eq!(space_line(Some(&progress([0, 0, 0, 1], 4, None)), false), "1 topic, 1 not tested");
	}

	#[test]
	fn no_topics_yet_what_to_add_with_no_files_and_nothing_while_its_files_are_read() {
		assert_eq!(space_line(Some(&progress([0; 4], 0, None)), false), "No study files yet.");
		assert_eq!(space_line(Some(&progress([0; 4], 3, None)), false), "");
	}

	#[test]
	fn a_space_with_a_path_and_no_study_files_names_the_topic_its_study_takes() {
		assert_eq!(space_line(Some(&progress([0; 4], 0, Some("Git"))), false), "Next up: Git");
	}

	#[test]
	fn a_space_whose_progress_failed_says_so_and_one_still_loading_says_nothing() {
		assert_eq!(space_line(None, true), "Couldn't load its progress.");
		assert_eq!(space_line(None, false), "");
	}
}
