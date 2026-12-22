//! A lecture recording whose transcript is already in the space: it isn't transcribed again and
//! its facts come from the transcript. Purely from names.

use std::sync::LazyLock;

use gs_base::{locale, re::Re};
use gs_json::Json;

use super::file_state::{FileKind, FileStatus};
use super::file_series::{date_in_name, split_date, stem};
use crate::contracts::space::{FILE_NOT_FOUND, is_recording_file, is_transcript_file, name_of};

/// Captions, or another file (a PDF, notes) whose name says "transcript". A longer word, as in
/// "Lecture 7 Transcription", is a biology topic.
fn reads_as_transcript(name: &str) -> bool {
	static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"transcripts?(?![a-z])", "i"));
	is_transcript_file(name) || (!is_recording_file(name) && WORD.test(name))
}

fn lecture_of(name: &str) -> Option<f64> {
	static NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"lecture[\s_\-.]*0*(\d+)", "i"));
	NUMBER.captures(name).map(|m| m.get(1).and_then(|n| n.parse().ok()).unwrap_or(f64::NAN))
}

/// Which part of a lecture the name says it is: "part 2", "pt 2", "part II" and "part b", or right
/// after the lecture number "3b" and "3.2". A date in the name is no part.
fn part_of(name: &str) -> Option<u32> {
	static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?<![a-z])(?:part|pt)(?:[\s_\-.]*0*(\d+)|[\s_\-.]+(i{1,3}|iv|[a-z])(?![a-z]))", "i"));
	static AFTER_NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"lecture[\s_\-.]*\d+(?:\.0*(\d{1,2})(?![\d.])|([a-z])(?![a-z]))", "i"));
	let (rest, _) = split_date(&stem(name));
	let part = WORD.captures(&rest).or_else(|| AFTER_NUMBER.captures(&rest))?;
	let Some(letters) = part.get(2) else { return part.get(1)?.parse().ok() };
	let letters = letters.to_ascii_lowercase();
	match ["i", "ii", "iii", "iv", "v"].iter().position(|roman| *roman == letters) {
		Some(at) => u32::try_from(at + 1).ok(),
		None => letters.chars().next().map(|c| u32::from(c) - u32::from('a') + 1),
	}
}

/// Both names say which part of the lecture they are, and the parts differ.
fn are_other_parts(a: &Json, b: &Json) -> bool {
	matches!((part_of(name_of(a)), part_of(name_of(b))), (Some(a), Some(b)) if a != b)
}

/// The study transcript that covers a study recording: a .srt/.vtt file or a file whose name
/// says "transcript", with the same date in its name (and not another lecture number), or, when
/// either name has no date, the same lecture number. One of another part of the lecture never
/// does. The one named like the recording wins, then captions over other transcripts; then name
/// order. None when none.
pub fn transcript_for<'a>(recording: &Json, files: &'a [Json]) -> Option<&'a Json> {
	if FileKind::of(recording) != Some(FileKind::Study) || !is_recording_file(name_of(recording)) {
		return None;
	}
	let date = date_in_name(name_of(recording));
	let lecture = lecture_of(name_of(recording));
	let mut matches: Vec<&Json> = files
		.iter()
		.filter(|f| {
			if f["id"] == recording["id"] || FileKind::of(f) != Some(FileKind::Study) || !reads_as_transcript(name_of(f)) {
				return false;
			}
			let other = date_in_name(name_of(f));
			let other_lecture = lecture_of(name_of(f));
			// A day's office hours aren't that day's lecture.
			let same_lecture = match (&date, &other) {
				(Some(date), Some(other)) => date == other && (lecture.is_none() || other_lecture.is_none() || lecture == other_lecture),
				_ => lecture.is_some() && lecture == other_lecture,
			};
			same_lecture && !are_other_parts(recording, f)
		})
		.collect();
	let own_name = stem(name_of(recording)).to_lowercase();
	let rank = |f: &Json| (stem(name_of(f)).to_lowercase() != own_name, !is_transcript_file(name_of(f)));
	matches.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| locale::compare(name_of(a), name_of(b))));
	matches.first().copied()
}

/// Recordings to process again after the file list changed: one whose transcript left (or
/// became space info), is of another part of the lecture or does not read as one, is transcribed
/// after all, one that a better transcript now covers takes that, and a settled one a newly added
/// transcript covers drops its own facts. Files still waiting or being read see the change when
/// their turn comes, and a recording that is gone waits for the folder scan.
pub fn recordings_to_recheck(files: &[Json]) -> Vec<String> {
	files
		.iter()
		.filter(|f| {
			if f["transcriptId"].truthy() {
				let taken = files.iter().find(|t| t["id"] == f["transcriptId"] && FileKind::of(t) == Some(FileKind::Study));
				return taken.is_none_or(|t| are_other_parts(f, t) || !reads_as_transcript(name_of(t))) || transcript_for(f, files).is_some_and(|t| t["id"] != f["transcriptId"]);
			}
			!FileStatus::of(f).is_some_and(FileStatus::is_waiting) && f["error"].as_str() != Some(FILE_NOT_FOUND) && transcript_for(f, files).is_some()
		})
		.map(|f| f["id"].str_or_empty().to_owned())
		.collect()
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn file(id: &str, name: &str, kind: &str) -> Json {
		json!({ "id": id, "name": name, "kind": kind })
	}

	#[test]
	fn captions_with_the_same_date_cover_a_recording() {
		let files = vec![file("r", "CSE 21 Lecture 3 2026-10-01.mp4", "study"), file("t", "Lecture 3 2026-10-01.srt", "study"), file("n", "Lecture 3 2026-10-01 transcript.pdf", "study")];
		assert_eq!(transcript_for(&files[0], &files).map(|f| f["id"].clone()), Some(json!("t")));
		assert!(transcript_for(&files[1], &files).is_none());
	}

	#[test]
	fn slides_on_transcription_are_no_transcript() {
		let recording = file("r", "Lecture 7.mp4", "study");
		for (name, covers) in [
			("Lecture 7 Transcription.pdf", false),
			("Lecture 7 - Transcription and Translation.pptx", false),
			("Lecture 7 Transcriptomics.pdf", false),
			("Lecture 7 transcript.pdf", true),
			("Lecture_7_transcript.docx", true),
			("Lecture 7 Transcripts.pdf", true),
			("LectureTranscript7 lecture 7.pdf", true),
			("Lecture 7 VideoTranscript.pdf", true),
		] {
			let files = [recording.clone(), file("t", name, "study")];
			assert_eq!(transcript_for(&recording, &files).is_some(), covers, "{name}");
			let taken = json!({ "id": "r", "name": "Lecture 7.mp4", "kind": "study", "status": "ready", "transcriptId": "t" });
			assert_eq!(recordings_to_recheck(&[taken, file("t", name, "study")]).is_empty(), covers, "a recording that took {name}");
		}
	}

	#[test]
	fn another_lecture_number_does_not_match() {
		let files = vec![file("r", "Lecture 3 2026-10-01.mp4", "study"), file("t", "Lecture 4 2026-10-01.srt", "study")];
		assert!(transcript_for(&files[0], &files).is_none());
	}

	#[test]
	fn each_part_of_a_lecture_takes_only_its_own_captions() {
		let name_for = |recording: &str, transcripts: &[&str]| {
			let files: Vec<Json> = [recording].iter().chain(transcripts).enumerate().map(|(i, name)| file(&format!("f{i}"), name, "study")).collect();
			transcript_for(&files[0], &files).map(|f| name_of(f).to_owned())
		};
		assert_eq!(name_for("Lecture 3 part 2.mp4", &["Lecture 3 part 1.srt"]), None);
		assert_eq!(name_for("Lecture 3 part 2 2026-10-01.mp4", &["Lecture 3 part 1 2026-10-01.srt"]), None);
		assert_eq!(name_for("Lecture 3b.mp4", &["Lecture 3a.srt"]), None);
		assert_eq!(name_for("Lecture 3.2.mp4", &["Lecture 3.1.srt"]), None);
		assert_eq!(name_for("Lecture 3 Part I.mp4", &["Lecture 3 Part II.srt"]), None);
		assert_eq!(name_for("Lecture 3 Part I.mp4", &["Lecture 3 Part 1.srt"]).as_deref(), Some("Lecture 3 Part 1.srt"));
		let both = ["Lecture 3 part 1.srt", "Lecture 3 part 2.srt"];
		assert_eq!(name_for("Lecture 3 part 1.mp4", &both).as_deref(), Some(both[0]));
		assert_eq!(name_for("Lecture 3 part 2.mp4", &both).as_deref(), Some(both[1]));
		assert_eq!(name_for("CSE 21 Lecture 3b.mp4", &both).as_deref(), Some(both[1]));
		// One that names no part covers every part, but the one named like the recording wins.
		assert_eq!(name_for("Lecture 3 part 2.mp4", &["Lecture 3.srt"]).as_deref(), Some("Lecture 3.srt"));
		assert_eq!(name_for("Lecture 3.mp4", &["Lecture 3 - Limits part 2.srt", "Lecture 3.srt"]).as_deref(), Some("Lecture 3.srt"));
	}

	#[test]
	fn a_part_is_read_apart_from_dates_and_other_words() {
		for (name, part) in [("Lecture_03_pt.02.mp4", Some(2)), ("Part B of lecture 3.mov", Some(2)), ("lecture3c.srt", Some(3)), ("Lecture 3 Part IV.mp4", Some(4)), ("Lecture 3 pt_v.mp4", Some(5)), ("Lecture 3.10.srt", Some(10))] {
			assert_eq!(part_of(name), part, "{name}");
		}
		for name in ["Lecture 3.mp4", "Lecture01_2026-09-25-copy.srt", "Lecture 3 2026-10-01.mp4", "Lecture 3 recording.mp4", "Lecture 3 apart 2.mp4", "Lecture 3 party.mp4", "Lecture 3.10.2026.mp4", "Lecture 3rd.mp4"] {
			assert_eq!(part_of(name), None, "{name}");
		}
	}

	#[test]
	fn a_recording_that_took_another_parts_captions_is_rechecked() {
		let taken = |name: &str, transcript: &str| json!({ "id": "r", "name": name, "kind": "study", "status": "ready", "transcriptId": transcript });
		let one = file("t1", "Lecture 3 part 1.srt", "study");
		assert_eq!(recordings_to_recheck(&[taken("Lecture 3 part 2.mp4", "t1"), one.clone()]), ["r"]);
		assert!(recordings_to_recheck(&[taken("Lecture 3 part 1.mp4", "t1"), one]).is_empty());
		// Its own captions came after one that names no part.
		let (whole, own) = (file("t0", "Lecture 3.srt", "study"), file("t2", "Lecture 3 part 2.srt", "study"));
		assert_eq!(recordings_to_recheck(&[taken("Lecture 3 part 2.mp4", "t0"), whole.clone(), own.clone()]), ["r"]);
		assert!(recordings_to_recheck(&[taken("Lecture 3 part 2.mp4", "t2"), whole, own]).is_empty());
	}

	#[test]
	fn a_recording_with_a_covering_transcript_is_rechecked() {
		let files = vec![file("r", "Lecture 3.mp4", "study"), file("t", "Lecture 3.vtt", "study")];
		assert_eq!(recordings_to_recheck(&files), ["r"]);
	}
}
