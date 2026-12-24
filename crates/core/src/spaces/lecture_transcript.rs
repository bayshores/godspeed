//! A lecture recording whose transcript is already in the space: it isn't transcribed again and
//! its facts come from the transcript. Purely from names.

use std::sync::LazyLock;

use gs_base::{locale, re::Re};
use gs_json::Json;

use super::file_state::{FileKind, FileStatus};
use super::file_series::{date_in_name, split_date, stem};
use super::tex_source::folder_of;
use crate::contracts::space::{FILE_NOT_FOUND, is_recording_file, is_transcript_file, name_of};

/// Captions, or another file (a PDF, notes) whose name says "transcript". A longer word, as in
/// "Lecture 7 Transcription", is a biology topic.
fn reads_as_transcript(name: &str) -> bool {
	static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"transcripts?(?![a-z])", "i"));
	is_transcript_file(name) || (!is_recording_file(name) && WORD.test(name))
}

/// The lecture number in a name. A date right after the word, as in "Lecture 2026-10-14", is none.
fn lecture_of(name: &str) -> Option<f64> {
	static NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"lecture[\s_\-.]*(?!\d{4}-\d{2}-\d{2}|20\d{6}(?!\d))0*(\d+)", "i"));
	NUMBER.captures(name).map(|m| m.get(1).and_then(|n| n.parse().ok()).unwrap_or(f64::NAN))
}

/// Which part of a lecture the name says it is: "part 2", "pt 2", "part II" and "part b", or right
/// after the lecture number "3b", "3.2" and "3-2", which may also be the month and the day ("10-01").
/// A full date in the name is no part.
fn part_of(name: &str) -> Option<u32> {
	static WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?<![a-z])(?:part|pt)(?:[\s_\-.]*0*(\d+)|[\s_\-.]+(i{1,3}|iv|[a-z])(?![a-z]))", "i"));
	static AFTER_NUMBER: LazyLock<Re> = LazyLock::new(|| Re::new(r"lecture[\s_\-.]*\d+(?:[.\-_]0*(\d{1,2})(?!\d|\.\d)|([a-z])(?![a-z]))", "i"));
	let (rest, _) = split_date(&stem(name));
	let part = WORD.captures(&rest).or_else(|| AFTER_NUMBER.captures(&rest))?;
	let Some(letters) = part.get(2) else { return part.get(1)?.parse().ok() };
	let letters = letters.to_ascii_lowercase();
	match ["i", "ii", "iii", "iv", "v"].iter().position(|roman| *roman == letters) {
		Some(at) => u32::try_from(at + 1).ok(),
		None => letters.chars().next().map(|c| u32::from(c) - u32::from('a') + 1),
	}
}

/// Where a file says what it is of: its name, then its linked folders from the nearest up.
fn places_of(file: &Json) -> impl Iterator<Item = &str> {
	std::iter::once(name_of(file)).chain(folder_of(file).unwrap_or_default().rsplit('/'))
}

/// The number after a word such as "week" in the file's name, or in the nearest linked folder that
/// has one when the name has none.
fn number_in_place(file: &Json, number: &Re) -> Option<String> {
	places_of(file).find_map(|place| number.captures(place)?.get(1))
}

/// Which kind of session other than a lecture a file is of, such as office hours, or None. The first
/// place that names a kind decides, and "lecture" goes first there: "Lecture 5 - Lab safety" is a
/// lecture. A numbered section is a part of the course.
fn other_session(file: &Json) -> Option<usize> {
	static KINDS: LazyLock<[Re; 5]> = LazyLock::new(|| {
		["[a-z]*lecture[a-z]*", r"office[\s_\-]*hours?", r"discussions?|disc|recitations?|tutorials?|seminars?|sections?(?![\s_\-.]*\d)", "labs?", r"review[\s_\-]*sessions?"]
			.map(|word| Re::new(&format!("(?<![a-z])(?:{word})(?![a-z])"), "i"))
	});
	let kind = places_of(file).find_map(|place| {
		let (place, _) = split_date(place);
		KINDS.iter().position(|kind| kind.test(&place))
	});
	kind.filter(|kind| *kind > 0)
}

/// The date and the lecture number in a file's name.
type Lecture = (Option<String>, Option<f64>);

fn lecture_said(file: &Json) -> Lecture {
	(date_in_name(name_of(file)), lecture_of(name_of(file)))
}

/// Whether two names say the same lecture: by the date and then by a number both have, or without
/// two dates by the number alone. None when they have neither in common to compare.
fn same_lecture(a: &Lecture, b: &Lecture) -> Option<bool> {
	let number = a.1.zip(b.1).map(|(a, b)| a == b);
	match (&a.0, &b.0) {
		(Some(a), Some(b)) => Some(a == b && number != Some(false)),
		_ => number,
	}
}

/// The hour (0 to 23), minute and second right after the date in a name, as in Zoom's
/// "GMT20260928-170012_Recording", "2026-10-14 09-00-05" and "2026-10-14 at 2.00.05 PM". A time with
/// no seconds is not read, since "2026-10-14 10.11" may be section 10.11.
fn clock_time(name: &str) -> Option<(u32, String, String)> {
	static TIME: LazyLock<Re> = LazyLock::new(|| {
		let date = r"(?:\d{4}-\d{2}-\d{2}|(?<!\d)20\d{6})";
		let time = r"([01]\d|2[0-3]|\d(?=[-_.:]))([-_.:]?)([0-5]\d)\2([0-5]\d)(?!\d)";
		Re::new(&format!(r"{date}(?:[\s_\-T]|\sat\s){time}(?:\s?([ap])m)?"), "i")
	});
	let found = TIME.captures(name)?;
	let hour: u32 = found.get(1)?.parse().ok()?;
	let hour = match found.get(5) {
		Some(half) => hour % 12 + if half.eq_ignore_ascii_case("p") { 12 } else { 0 },
		None => hour,
	};
	Some((hour, found.get(3)?, found.get(4)?))
}

/// Whether two files are of different lectures although their lecture numbers or dates agree: both
/// say which part, week, module, unit, chapter, section or topic they are of, or at what time they
/// began, and these differ, or only one is a prelecture or of another kind of session.
fn are_other_lectures(a: &Json, b: &Json) -> bool {
	static PRELECTURE: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?<![a-z])pre[\s_\-]*lecture", "i"));
	// A "CH 101" is the code of a chemistry course.
	static COURSE_PLACES: LazyLock<[Re; 6]> = LazyLock::new(|| ["week|wk", "module", "unit", r"chapter|ch(?=[\s_\-.]*\d{1,2}(?!\d))", "section", "topic"].map(|word| Re::new(&format!(r"(?<![a-z])(?:{word})[\s_\-.]*0*(\d+)"), "i")));
	let other_part = matches!((part_of(name_of(a)), part_of(name_of(b))), (Some(a), Some(b)) if a != b);
	let other_place = COURSE_PLACES.iter().any(|number| matches!((number_in_place(a, number), number_in_place(b, number)), (Some(a), Some(b)) if a != b));
	let other_time = matches!((clock_time(name_of(a)), clock_time(name_of(b))), (Some(a), Some(b)) if a != b);
	let is_prelecture = |file: &Json| PRELECTURE.test(name_of(file)) || PRELECTURE.test(folder_of(file).unwrap_or_default());
	other_part || other_place || other_time || is_prelecture(a) != is_prelecture(b) || other_session(a) != other_session(b)
}

/// Whether `captions` cover another recording than this one: they are of another lecture, or stand
/// in another folder beside the recording of their own lecture. That one has only its lecture number
/// in common with this one, unless both names say the same date.
fn cover_another(captions: &Json, recording: &Json, files: &[Json]) -> bool {
	let folder = folder_of(captions);
	let is_theirs = |f: &Json| is_recording_file(name_of(f)) && folder_of(f) == folder && lecture_of(name_of(f)) == lecture_of(name_of(captions)) && !are_other_lectures(f, captions);
	let date = date_in_name(name_of(recording));
	let same_day = date.is_some() && date == date_in_name(name_of(captions));
	are_other_lectures(recording, captions) || (!same_day && folder != folder_of(recording) && files.iter().any(is_theirs))
}

/// The study transcript that covers a study recording: a .srt/.vtt file or a file whose name
/// says "transcript", with the same date in its name (and not another lecture number), or, when
/// either name has no date, the same lecture number. One that covers another recording never does
/// (`cover_another`). The one named like the recording wins, then one with its lecture number, then
/// captions over other transcripts, then one in the recording's own folder; then name order. None
/// when none.
pub fn transcript_for<'a>(recording: &Json, files: &'a [Json]) -> Option<&'a Json> {
	if FileKind::of(recording) != Some(FileKind::Study) || !is_recording_file(name_of(recording)) {
		return None;
	}
	let said = lecture_said(recording);
	let mut matches: Vec<&Json> = files
		.iter()
		.filter(|f| {
			let is_transcript = f["id"] != recording["id"] && FileKind::of(f) == Some(FileKind::Study) && reads_as_transcript(name_of(f));
			is_transcript && same_lecture(&said, &lecture_said(f)) == Some(true) && !cover_another(f, recording, files)
		})
		.collect();
	let own_name = stem(name_of(recording)).to_lowercase();
	let rank = |f: &Json| (stem(name_of(f)).to_lowercase() != own_name, lecture_of(name_of(f)) != said.1, !is_transcript_file(name_of(f)), folder_of(f) != folder_of(recording));
	matches.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| locale::compare(name_of(a), name_of(b))));
	matches.first().copied()
}

/// Recordings to process again after the file list changed: one whose transcript left (or
/// became space info), is of another lecture or does not read as one, is transcribed after all, one
/// that a better transcript now covers takes that, and a settled one a newly added transcript
/// covers drops its own facts. Files still waiting or being read see the change when their turn
/// comes, and a recording that is gone waits for the folder scan.
pub fn recordings_to_recheck(files: &[Json]) -> Vec<String> {
	files
		.iter()
		.filter(|f| {
			if f["transcriptId"].truthy() {
				let taken = files.iter().find(|t| t["id"] == f["transcriptId"] && FileKind::of(t) == Some(FileKind::Study));
				let is_other = |t: &Json| same_lecture(&lecture_said(t), &lecture_said(f)) == Some(false) || cover_another(t, f, files);
				return taken.is_none_or(|t| is_other(t) || !reads_as_transcript(name_of(t))) || transcript_for(f, files).is_some_and(|t| t["id"] != f["transcriptId"]);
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

	fn linked(path: &str) -> Json {
		json!({ "id": path, "name": path.rsplit('/').next().unwrap(), "path": path, "origin": "linked", "kind": "study" })
	}

	/// The path of the captions the first of these linked files takes.
	fn taken_by_first(paths: &[&str]) -> Option<String> {
		let files: Vec<Json> = paths.iter().map(|path| linked(path)).collect();
		transcript_for(&files[0], &files).map(|f| f["path"].str_or_empty().to_owned())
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
		let accent_apart = "U\u{308}bung Lecture 3.srt";
		assert_eq!(name_for("\u{dc}bung Lecture 3.mp4", &["Lecture 3.srt", accent_apart]).as_deref(), Some(accent_apart));
	}

	#[test]
	fn captions_of_another_week_module_or_unit_do_not_cover_a_recording() {
		for (recording, captions, covers) in [
			("Week 2 Lecture 1.mp4", "Week 1 Lecture 1.srt", false),
			("Week 2 Lecture 1.mp4", "wk02_lecture_1.srt", true),
			("Week 2 Lecture 1.mp4", "Lecture 1.srt", true),
			("Module 2 Week 1 Lecture 1.mp4", "Module 1 Week 1 Lecture 1.srt", false),
			("Unit 2 Lecture 1.mp4", "Week 1 Lecture 1.srt", true),
			("Chapter 2/Lecture 1.mp4", "Chapter 1/Lecture 1.srt", false),
			("Chapter 2/Lecture 3.mp4", "Chapter 2/CH 101 Lecture 3.srt", true),
			("CH 301 Chapter 1 Lecture 3.mp4", "CH 301 Chapter 2 Lecture 3.srt", false),
			("Ch. 2 Lecture 3.mp4", "Chapter 1 Lecture 3.srt", false),
			("Section 2/Lecture 1.mp4", "Section 1/Lecture 1.srt", false),
			("Topic 2/Lecture 1.mp4", "Topic 1/Lecture 1.srt", false),
			("Pre-lecture videos/Lecture 3.mp4", "Lectures/Lecture 3.srt", false),
			("Week 2/Lecture 1.mp4", "Week 1/Lecture 1.vtt", false),
			("Week 2/Videos/Lecture 1.mp4", "Week 2 Lecture 1.vtt", true),
			("Videos/Lecture 1.mp4", "Captions/Lecture 1.srt", true),
			("Prelecture 3.mp4", "Lecture 3.srt", false),
			("Lecture 3.mp4", "Pre-lecture 3.srt", false),
			("Prelecture 3.mp4", "Pre-lecture 3.srt", true),
			("Lecture 10-01.mp4", "Lecture 10-06.srt", false),
			("Lecture 10-01.mp4", "Lecture 10-06.en.srt", false),
			("Lecture 10-01.mp4", "Lecture_10_01.en.srt", true),
		] {
			assert_eq!(taken_by_first(&[recording, captions]).is_some(), covers, "{recording} and {captions}");
		}
		let copied = |id: &str, name: &str| json!({ "id": id, "name": name, "path": format!("{id}/{name}"), "origin": "copied", "kind": "study" });
		let files = [copied("week 2", "Lecture 1.mp4"), copied("week 1", "Lecture 1.srt")];
		assert!(transcript_for(&files[0], &files).is_some(), "the folder of a copy is the app's own");
	}

	#[test]
	fn a_recording_of_another_session_does_not_take_that_days_lecture_captions() {
		for recording in ["Discussion 2026-10-14.mp4", "Office hours 2026-10-14.mp4", "Lab_2026-10-14.mp4", "Section 2026-10-14.mp4", "Review session 2026-10-14.mp4", "Discussions/2026-10-14.mp4"] {
			assert_eq!(taken_by_first(&[recording, "Lecture 6 2026-10-14.srt", "Lecture 6 2026-10-14.mp4"]), None, "{recording}");
			let mut taken = linked(recording);
			taken.as_obj_mut().unwrap().insert("transcriptId", "t");
			assert_eq!(recordings_to_recheck(&[taken, file("t", "Lecture 6 2026-10-14.srt", "study")]), [recording]);
		}
		assert_eq!(taken_by_first(&["Lecture 6 2026-10-14.mp4", "Office hours 2026-10-14 transcript.vtt"]), None);
		assert_eq!(taken_by_first(&["Discussion 2026-10-14.mp4", "2026-10-14.srt"]), None, "captions that name no session are a lecture's");
		for (recording, captions) in [
			("Office hours 2026-10-14.mp4", "Office hours 2026-10-14 transcript.vtt"),
			("Recitation 2026-10-14.mp4", "Discussion 2026-10-14.srt"),
			("Lecture 6 2026-10-14.mp4", "2026-10-14.srt"),
			("Lecture 5 - Lab safety 2026-10-12.mp4", "Lecture 5 2026-10-12.srt"),
			("Labs/Lecture 3.mp4", "Lecture 3.srt"),
			("Section 2 2026-10-14.mp4", "2026-10-14.srt"),
			("MATLAB 2026-10-14.mp4", "2026-10-14.srt"),
		] {
			assert_eq!(taken_by_first(&[recording, captions]).as_deref(), Some(captions), "{recording}");
		}
		// Captions of the day that say no lecture do not win over the lecture's own transcript.
		assert_eq!(taken_by_first(&["Lecture 6 2026-10-14.mp4", "2026-10-14.vtt", "Lecture 6 2026-10-14 transcript.pdf"]).as_deref(), Some("Lecture 6 2026-10-14 transcript.pdf"));
	}

	#[test]
	fn each_zoom_meeting_of_a_day_takes_only_its_own_captions() {
		let (morning, evening) = ("GMT20260928-170012_Recording.transcript.vtt", "GMT20260928-200145_Recording.transcript.vtt");
		assert_eq!(taken_by_first(&["GMT20260928-200145_Recording.mp4", morning]), None);
		assert_eq!(taken_by_first(&["GMT20260928-200145_Recording_1920x1080.mp4", morning, evening]).as_deref(), Some(evening));
	}

	#[test]
	fn each_recording_of_a_day_takes_only_the_captions_that_began_with_it() {
		for (morning, afternoon) in [
			("2026-10-14 09-00-05", "2026-10-14 14-00-05"),
			("Screen Recording 2026-10-14 at 9.00.05 AM", "Screen Recording 2026-10-14 at 2.00.05 PM"),
			("Screen Recording 2026-10-14 at 9.00.05\u{202f}AM", "Screen Recording 2026-10-14 at 9.00.05\u{202f}PM"),
			("Screen Recording 2026-10-14 090005", "Screen Recording 2026-10-14 140005"),
			("WIN_20261014_09_00_05_Pro", "WIN_20261014_14_00_05_Pro"),
		] {
			let (recording, early, own) = (format!("{afternoon}.mp4"), format!("{morning}.srt"), format!("{afternoon}.srt"));
			assert_eq!(taken_by_first(&[&recording, &early]), None, "{recording}");
			assert_eq!(taken_by_first(&[&recording, &early, &own]).as_deref(), Some(own.as_str()), "{recording}");
		}
	}

	#[test]
	fn a_time_of_day_is_read_on_the_24_hour_clock_and_only_with_its_seconds() {
		let hour = |name: &str| clock_time(name).map(|(hour, ..)| hour);
		for (name, hour_read) in [("2026-10-14 at 2.00.05 PM.mov", 14), ("2026-10-14 14-00-05.srt", 14), ("20261014T140005.mp4", 14), ("2026-10-14 at 12.00.05 PM.mov", 12), ("2026-10-14 at 12.00.05 am.mov", 0)] {
			assert_eq!(hour(name), Some(hour_read), "{name}");
		}
		for name in ["2026-10-14.mp4", "2026-10-14 2.mp4", "2026-10-14 10.11.mp4", "2026-10-14 12345.mp4", "2026-10-14 1920x1080.mp4", "Lecture 10.11.12.mp4"] {
			assert_eq!(hour(name), None, "{name}");
		}
	}

	#[test]
	fn a_date_after_the_word_lecture_is_not_its_number() {
		for (recording, captions) in [("Lecture 2026-10-14.m4a", "Lecture 6 2026-10-14.srt"), ("Lecture 6 2026-10-14.mp4", "Lecture 2026-10-14.srt"), ("Lecture_20261014.mp4", "Lecture 6 2026-10-14.srt")] {
			assert_eq!(taken_by_first(&[recording, captions]).as_deref(), Some(captions), "{recording}");
		}
		assert_eq!(taken_by_first(&["Lecture 2026-10-14.mp4", "Lecture 2026-10-16.srt"]), None);
		assert_eq!(lecture_of("Lecture03_2026-09-25.mp4"), Some(3.0));
		assert_eq!(lecture_of("Lecture 2026-10-14 09-00-05.mp4"), None);
	}

	#[test]
	fn a_recording_takes_the_captions_in_its_own_folder_first() {
		assert_eq!(taken_by_first(&["Week 2/Lecture 1.mp4", "Week 1/Lecture 1.vtt", "Week 2/Lecture 1.vtt"]).as_deref(), Some("Week 2/Lecture 1.vtt"));
		assert_eq!(taken_by_first(&["Limits/Lecture 1.mp4", "Intro/Lecture 1.vtt", "Limits/Lecture 1.vtt"]).as_deref(), Some("Limits/Lecture 1.vtt"));
	}

	#[test]
	fn captions_beside_their_own_recording_cover_no_other_folders_lecture() {
		for theirs in ["Intro/Lecture 1.vtt", "Intro/Lecture 1.en.vtt", "Intro/Lecture 1 transcript.pdf"] {
			assert_eq!(taken_by_first(&["Limits/Lecture 1.mp4", theirs, "Intro/Lecture 1.mp4"]), None, "{theirs}");
		}
		let one_day = ["Zoom/Lecture 1 2026-10-01.mp4", "Podcast/Lecture 1 2026-10-01.vtt", "Podcast/Lecture 1 2026-10-01.mp4"];
		assert!(taken_by_first(&one_day).is_some(), "two recordings of one day's lecture");
	}

	#[test]
	fn a_part_is_read_apart_from_dates_and_other_words() {
		for (name, part) in [("Lecture_03_pt.02.mp4", Some(2)), ("Part B of lecture 3.mov", Some(2)), ("lecture3c.srt", Some(3)), ("Lecture 3 Part IV.mp4", Some(4)), ("Lecture 3 pt_v.mp4", Some(5)), ("Lecture 3.10.srt", Some(10)), ("Lecture 10-01.mp4", Some(1))] {
			assert_eq!(part_of(name), part, "{name}");
		}
		for name in ["Lecture 3.mp4", "Lecture01_2026-09-25-copy.srt", "Lecture 3 2026-10-01.mp4", "Lecture 3 recording.mp4", "Lecture 3 apart 2.mp4", "Lecture 3 party.mp4", "Lecture 3.10.2026.mp4", "Lecture 3rd.mp4"] {
			assert_eq!(part_of(name), None, "{name}");
		}
	}

	#[test]
	fn a_recording_that_took_another_lectures_captions_is_rechecked() {
		let taken = |name: &str, transcript: &str| json!({ "id": "r", "name": name, "kind": "study", "status": "ready", "transcriptId": transcript });
		let one = file("t1", "Lecture 3 part 1.srt", "study");
		assert_eq!(recordings_to_recheck(&[taken("Lecture 3 part 2.mp4", "t1"), one.clone()]), ["r"]);
		assert!(recordings_to_recheck(&[taken("Lecture 3 part 1.mp4", "t1"), one]).is_empty());
		// The learner gave the captions or the recording another name.
		for (recording, captions) in [("Lecture 3.mp4", "Lecture 4.srt"), ("2026-10-02 Lecture 3.mp4", "2026-10-09.srt"), ("2026-10-02 Lecture 3.mp4", "2026-10-02 Lecture 4.srt")] {
			assert_eq!(recordings_to_recheck(&[taken(recording, "t1"), file("t1", captions, "study")]), ["r"], "{recording}, {captions}");
		}
		assert!(recordings_to_recheck(&[taken("Sorting.mp4", "t1"), file("t1", "Lecture 4.srt", "study")]).is_empty(), "the new name says nothing of another lecture");
		assert_eq!(recordings_to_recheck(&[taken("Week 2 Lecture 1.mp4", "t1"), file("t1", "Week 1 Lecture 1.srt", "study")]), ["r"]);
		assert!(recordings_to_recheck(&[taken("Week 2 Lecture 1.mp4", "t1"), file("t1", "Week 2 Lecture 1.srt", "study")]).is_empty());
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
