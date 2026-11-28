//! A space's line on Home, ported from today's browser (`spaceRow` in `space-list-model.ts`) with
//! its tests.

use crate::records::progress::SpaceProgress;

/// The topic statuses in the words the learner sees, strongest first (`STATUS_LEGEND` in
/// `overview-model.ts`).
const STATUS_WORDS: [&str; 4] = ["strong", "shaky", "weak", "not tested"];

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
		SpaceProgress { deadlines: vec![], counts: StatusCounts { strong, shaky, weak, untested }, files, next_up: next_up.map(Into::into) }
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
