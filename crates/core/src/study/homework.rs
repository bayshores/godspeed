//! Homework: an assignment's problems, worked one at a time (homework.ts).

use gs_base::text::composed;
use gs_json::{Json, Obj, json};

use crate::contracts::space::{display_name, extension_of, is_recording_file};
use crate::session::practice_outcomes::Outcome;
use crate::spaces::space_deadlines::problem_number;
use crate::spaces::today_note::{clock_label, wall_clock};
use super::latest_session;
use super::study::is_topic_latest_wrong;

/// The kinds of deadline that have problems to work on.
pub fn has_problems(kind: &str) -> bool {
	kind == "homework" || kind == "project"
}

/// The posted list, each problem keeping its done mark by number.
pub fn merge_problems(previous: &[Json], posted: &[Json]) -> Vec<Json> {
	posted
		.iter()
		.map(|p| {
			let number = problem_number(p);
			// A later problem with the same number wins, like a Map built from the list.
			let done = previous.iter().rev().find(|q| problem_number(q) == number).map(|q| q["done"].clone()).filter(|d| !d.is_null());
			let mut merged = p.as_obj().cloned().unwrap_or_else(Obj::new);
			merged.insert("done", done.unwrap_or(Json::Bool(false)));
			Json::Obj(merged)
		})
		.collect()
}

/// How many problems are done, `{ done, total }`; None with none posted.
pub fn problems_done(problems: &Json) -> Option<Json> {
	let list = problems.items();
	if list.is_empty() {
		return None;
	}
	Some(json!({ "done": list.iter().filter(|p| p["done"].truthy()).count(), "total": list.len() }))
}

/// The chat id of the homework session on a deadline created last, which Work on reopens.
pub fn latest_homework(deadline_id: &str, sessions: &[Json]) -> Option<String> {
	latest_session(deadline_id, sessions, "createdAt").and_then(|s| s["chatId"].as_str().map(str::to_owned))
}

/// Whether a conclude outcome marks the problem done.
pub fn conclude_marks_done(outcome: &Json) -> bool {
	outcome.as_str().and_then(Outcome::parse).is_some_and(Outcome::solved)
}

/// The track record line: the deadline's topics Study would teach first (untested, or weak with
/// the latest answer wrong), and the rest. `topics` are progress topics.
fn track_record_line(topics: &[Json]) -> String {
	if topics.is_empty() {
		return "Track record on its topics: none yet, so every problem is Teach first.".to_owned();
	}
	let (teach, open): (Vec<&Json>, Vec<&Json>) = topics.iter().partition(|t| t["status"].as_str() == Some("untested") || is_topic_latest_wrong(t));
	let group = |label: &str, list: &[&Json]| (!list.is_empty()).then(|| format!(" {label}: {}.", list.iter().map(|t| t["name"].str_or_empty()).collect::<Vec<_>>().join(", ")));
	format!("Track record on its topics.{}{}", group("Teach first", &teach).unwrap_or_default(), group("Open right away", &open).unwrap_or_default())
}

/// Splits text into lowercase alphabetic runs and numeric runs (with leading zeros stripped from
/// numbers so "HW07" and "HW 7" match cleanly). "Programming" before "assignment" becomes "pa",
/// its short form; alone it stays a plain word, because a course can be called "Programming 2".
fn name_tokens(text: &str) -> Vec<String> {
	let mut tokens = Vec::new();
	let mut current = String::new();
	let mut kind: Option<bool> = None; // Some(true) = digit, Some(false) = alpha
	let flush = |current: &mut String, kind: &mut Option<bool>, tokens: &mut Vec<String>| {
		if current.is_empty() {
			return;
		}
		if *kind == Some(true) {
			let trimmed = current.trim_start_matches('0');
			tokens.push(if trimmed.is_empty() { "0".to_owned() } else { trimmed.to_owned() });
		} else {
			let word = current.to_lowercase();
			if let Some(last) = tokens.last_mut().filter(|t| word == "assignment" && t.as_str() == "programming") {
				*last = "pa".to_owned();
			}
			tokens.push(word);
		}
		current.clear();
		*kind = None;
	};
	for ch in composed(text).chars() {
		if ch.is_ascii_digit() {
			if kind != Some(true) {
				flush(&mut current, &mut kind, &mut tokens);
				kind = Some(true);
			}
			current.push(ch);
		} else if ch.is_alphabetic() {
			if kind != Some(false) {
				flush(&mut current, &mut kind, &mut tokens);
				kind = Some(false);
			}
			current.push(ch);
		} else {
			flush(&mut current, &mut kind, &mut tokens);
		}
	}
	flush(&mut current, &mut kind, &mut tokens);
	tokens
}

pub fn is_number(token: &str) -> bool {
	token.chars().all(|c| c.is_ascii_digit())
}

/// Groups of shorthand and full words that refer to the same kind of coursework.
const WORD_SYNONYMS: [&[&str]; 6] = [
	&["hw", "homework", "assignment"],
	&["ps", "pset", "problem"],
	&["pa", "project", "proj", "prog"],
	&["lab", "laboratory"],
	&["quiz", "qz"],
	&["midterm", "mt"],
];

const STOP_WORDS: [&str; 10] = ["the", "of", "and", "for", "a", "an", "in", "on", "to", "set"];

fn word_matches_tokens(word: &str, file_tokens: &[String]) -> bool {
	if file_tokens.iter().any(|tok| tok == word || (word.len() >= 4 && tok.starts_with(word))) {
		return true;
	}
	WORD_SYNONYMS
		.iter()
		.any(|group| group.contains(&word) && file_tokens.iter().any(|tok| group.contains(&tok.as_str())))
}

/// The first coursework words of a name that a number follows, and the numbers right after them:
/// "CSE 21 Problem Set 3 (Ch. 4)" gives "problem" and 3. None when no number follows such a word.
fn coursework_number(tokens: &[String]) -> Option<(Vec<&str>, Vec<&str>)> {
	let mut words: Vec<&str> = Vec::new();
	for (at, token) in tokens.iter().enumerate() {
		let token = token.as_str();
		if is_number(token) {
			if !words.is_empty() {
				return Some((words, tokens[at..].iter().map(String::as_str).take_while(|t| is_number(t)).collect()));
			}
		} else if WORD_SYNONYMS.iter().any(|group| group.contains(&token)) {
			words.push(token);
		} else if token != "set" {
			words.clear();
		}
	}
	None
}

/// Ranks likely assignment document formats ahead of source or caption files so a PDF is not
/// crowded past the 5-candidate cap by `.tex` or `.vtt` companions.
fn assignment_format_rank(name: &str) -> u8 {
	match extension_of(name).as_str() {
		".pdf" => 0,
		".docx" | ".doc" | ".md" | ".txt" | ".rtf" | ".html" | ".pptx" => 1,
		_ => 2,
	}
}

/// Returns up to 5 non-recording space files `(name, id)` whose names look like `deadline_name`,
/// preferring PDFs and readable documents ahead of companion files so an unlinked homework lesson
/// can attach the right file immediately without searching. A name such as "CSE 21 HW 3" asks only
/// for its homework number, so the course or chapter number may be missing from the file's name.
fn matching_assignment_files<'a>(deadline_name: &str, space_files: &'a [Json]) -> Vec<(&'a str, &'a str)> {
	let tokens = name_tokens(deadline_name);
	let nums: Vec<&str> = tokens.iter().filter(|t| is_number(t)).map(String::as_str).collect();
	let words: Vec<&str> = tokens.iter().filter(|t| !is_number(t) && !STOP_WORDS.contains(&t.as_str())).map(String::as_str).collect();
	if nums.is_empty() && words.is_empty() {
		return Vec::new();
	}
	let coursework = coursework_number(&tokens);
	let mut ranked: Vec<((bool, u8), &'a str, &'a str)> = Vec::new();
	for file in space_files {
		let Some(name) = file["name"].as_str().filter(|n| !n.is_empty()) else { continue };
		let Some(id) = file["id"].as_str().filter(|i| !i.is_empty()) else { continue };
		if is_recording_file(name) {
			continue;
		}
		let stem = display_name(name);
		let file_tokens = name_tokens(&stem);
		let has_all = |wanted: &[&str]| wanted.iter().all(|num| file_tokens.iter().any(|tok| tok == num));
		let matched = if let Some((kinds, number)) = &coursework {
			// "Week 3 HW 2" is not homework 3, so a file's own homework number decides when it has one.
			// HW3.pdf stays a match for "Homework 3.2", and HW3.1.pdf does not.
			let same_number = match coursework_number(&file_tokens) {
				Some((_, file_number)) => number.iter().zip(&file_number).all(|(wanted, found)| wanted == found),
				None => has_all(number),
			};
			same_number && kinds.iter().any(|w| word_matches_tokens(w, &file_tokens))
		} else if !nums.is_empty() {
			has_all(&nums) && (words.is_empty() || words.iter().any(|w| word_matches_tokens(w, &file_tokens)))
		} else {
			words.iter().all(|w| word_matches_tokens(w, &file_tokens))
		};
		if matched {
			// A file that carries every number of the name is the closest, so the cap never drops it first.
			ranked.push(((!has_all(&nums), assignment_format_rank(name)), name, id));
		}
	}
	ranked.sort_by_key(|(rank, _, _)| *rank);
	ranked.truncate(5);
	ranked.into_iter().map(|(_, name, id)| (name, id)).collect()
}

/// What the teacher knows when a homework session starts (a hidden message at its top).
/// `assignment` is `{ id, name, path }` or null; `topics` are the progress topics the deadline
/// covers; `space_files` are the space's files used to list up to 5 candidates when no assignment
/// file is linked yet.
pub fn homework_context_text(space_id: &str, deadline: &Json, assignment: &Json, problems: &[Json], topics: &[Json], space_files: &[Json]) -> String {
	let text = |v: &Json| v.as_str().map_or_else(|| gs_json::stringify(v), str::to_owned);
	let time = deadline["time"].as_str().filter(|t| !t.is_empty()).map(|t| format!(" {t}")).unwrap_or_default();
	let deadline_name = text(&deadline["name"]);
	let mut lines = vec![format!("[Homework] The learner is working on {deadline_name} ({}), due {}{time}.", text(&deadline["kind"]), text(&deadline["date"]))];
	if assignment.is_null() {
		let candidates = matching_assignment_files(&deadline_name, space_files);
		let listed = if candidates.is_empty() {
			"none".to_owned()
		} else {
			candidates.iter().map(|(name, id)| format!("{name} (file id {id})")).collect::<Vec<_>>().join(", ")
		};
		lines.push(format!(
			"No assignment file is linked to {deadline_name}. Space files whose names look like it: {listed}. One of them is it: attach it with update_space_deadline (space_id {space_id}, deadline_id {}, assignment_file_id) and post its problems. None is: in your first reply ask the learner in one short line to attach the assignment PDF in this chat or paste its problems; look nowhere else.",
			text(&deadline["id"])
		));
	} else {
		let at = assignment["path"].as_str().filter(|p| !p.is_empty()).map(|p| format!(", at {p}")).unwrap_or_default();
		lines.push(format!("Its assignment is the space file {} (file id {}){at}. No search to find it: read_passage by file id, or pdf by its path.", text(&assignment["name"]), text(&assignment["id"])));
	}
	lines.push(track_record_line(topics));
	if problems.is_empty() {
		if assignment.is_null() {
			lines.push("When this lesson started: no problems were posted.".to_owned());
		} else {
			lines.push("When this lesson started: no problems were posted. Read the assignment and post them all with post_problems first.".to_owned());
		}
	} else {
		lines.push("Its problems, posted before:".to_owned());
		lines.extend(problem_lines(problems));
	}
	lines.join("\n")
}

/// One line per listed problem with its done mark, then where to go on.
fn problem_lines(problems: &[Json]) -> Vec<String> {
	let text = |v: &Json| v.as_str().map_or_else(|| gs_json::stringify(v), str::to_owned);
	let mut lines: Vec<String> = problems.iter().map(|p| format!("- {}: {}{}", text(&p["number"]), text(&p["title"]), if p["done"].truthy() { " (done)" } else { "" })).collect();
	lines.push("Next is the first one not done unless the learner picks another.".to_owned());
	lines
}

const READ_BY_ID: &str = "No search to find them: read_passage by file id, or pdf by its path. A file built from a .tex says so here; none named, none to look for. Search inside them as usual.";

/// What the teacher knows when a lesson on files starts, under its study plan. `files` are
/// `{ id, name, path, source? }` (`source`: the `{ name, path }` of the .tex a PDF is built from),
/// the first file first; `problems` are the first file's listed problems.
pub fn files_context_text(files: &[Json], problems: &[Json]) -> String {
	let at = |f: &Json| f["path"].as_str().filter(|p| !p.is_empty()).map(|p| format!(", at {p}")).unwrap_or_default();
	let named: Vec<String> = files.iter().map(|f| format!("{} (file id {}{})", f["name"].str_or_empty(), f["id"].str_or_empty(), at(f))).collect();
	let mut lines = vec![format!("[Files] Lesson works from {}.", named.join("; "))];
	for f in files.iter().filter(|f| f["source"].as_obj().is_some()) {
		lines.push(format!("{} is built from {}{}.", f["name"].str_or_empty(), f["source"]["name"].str_or_empty(), at(&f["source"])));
	}
	lines.push(READ_BY_ID.to_owned());
	if problems.is_empty() {
		lines.push("No problems posted yet.".to_owned());
	} else {
		lines.push(format!("Problems of {}, posted before:", files.first().map_or("", |f| f["name"].str_or_empty())));
		lines.extend(problem_lines(problems));
	}
	lines.join("\n")
}

/// The clock a homework lesson's turns end with on the day it is due, so the teacher can
/// pace it. None on any other day, or once the deadline is done.
pub fn due_today_line(deadline: &Json, now_ms: i64) -> Option<String> {
	let clock = wall_clock(now_ms);
	if deadline["done"].truthy() || deadline["date"].as_str() != Some(clock.day.as_str()) {
		return None;
	}
	let due = deadline["time"].as_str().filter(|t| !t.is_empty()).map_or_else(|| "today, no time set".to_owned(), clock_label);
	Some(format!("Now {}; due {due}.", clock_label(&clock.time)))
}

#[cfg(test)]
mod tests {
	use gs_json::stringify;

	use super::*;

	#[test]
	fn posted_problems_keep_their_done_marks() {
		let previous = [json!({ "number": "1", "title": "A", "done": true }), json!({ "number": "2", "title": "B", "done": false })];
		let posted = [json!({ "number": "1", "title": "A2" }), json!({ "number": "3", "title": "C" })];
		assert_eq!(stringify(&Json::from(merge_problems(&previous, &posted))), r#"[{"number":"1","title":"A2","done":true},{"number":"3","title":"C","done":false}]"#);
	}

	#[test]
	fn a_lesson_on_files_names_each_file_and_the_first_ones_problems() {
		let files = [json!({ "id": "f1", "name": "Practice midterm.pdf", "path": "/s/Practice midterm.pdf" }), json!({ "id": "f2", "name": "Key.pdf", "path": null })];
		assert_eq!(files_context_text(&files, &[]), "[Files] Lesson works from Practice midterm.pdf (file id f1, at /s/Practice midterm.pdf); Key.pdf (file id f2).\nNo search to find them: read_passage by file id, or pdf by its path. A file built from a .tex says so here; none named, none to look for. Search inside them as usual.\nNo problems posted yet.");
		let built = [json!({ "id": "f3", "name": "HW 3.pdf", "path": "/s/HW 3.pdf", "source": { "name": "HW 3.tex", "path": "/s/HW 3.tex" } })];
		assert_eq!(files_context_text(&built, &[]), "[Files] Lesson works from HW 3.pdf (file id f3, at /s/HW 3.pdf).\nHW 3.pdf is built from HW 3.tex, at /s/HW 3.tex.\nNo search to find them: read_passage by file id, or pdf by its path. A file built from a .tex says so here; none named, none to look for. Search inside them as usual.\nNo problems posted yet.");
		let listed = [json!({ "number": "1", "title": "Limits", "done": true }), json!({ "number": "2", "title": "Series", "done": false })];
		assert_eq!(
			files_context_text(&files[..1], &listed),
			"[Files] Lesson works from Practice midterm.pdf (file id f1, at /s/Practice midterm.pdf).\nNo search to find them: read_passage by file id, or pdf by its path. A file built from a .tex says so here; none named, none to look for. Search inside them as usual.\nProblems of Practice midterm.pdf, posted before:\n- 1: Limits (done)\n- 2: Series\nNext is the first one not done unless the learner picks another."
		);
	}

	#[test]
	fn done_counts_and_conclude_outcomes() {
		assert_eq!(problems_done(&json!([])), None);
		assert_eq!(problems_done(&json!([{ "done": true }, { "done": false }])), Some(json!({ "done": 1, "total": 2 })));
		assert!(conclude_marks_done(&json!("solvedWithHints")));
		assert!(!conclude_marks_done(&json!("movedOn")));
		assert!(!conclude_marks_done(&json!(3)));
	}

	#[test]
	fn the_latest_homework_session_and_the_opening_text() {
		let sessions = [json!({ "chatId": "a", "deadlineId": "d", "createdAt": "1" }), json!({ "chatId": "b", "deadlineId": "d", "createdAt": "2" })];
		assert_eq!(latest_homework("d", &sessions).as_deref(), Some("b"));
		let deadline = json!({ "id": "ddl_4", "name": "HW 4", "kind": "homework", "date": "2026-11-20", "time": "17:00" });
		let text = homework_context_text("spc_1", &deadline, &json!({ "id": "f1", "name": "hw4.pdf", "path": null }), &[json!({ "number": "1", "title": "Sums", "done": true })], &[], &[]);
		assert_eq!(
			text,
			"[Homework] The learner is working on HW 4 (homework), due 2026-11-20 17:00.\nIts assignment is the space file hw4.pdf (file id f1). No search to find it: read_passage by file id, or pdf by its path.\nTrack record on its topics: none yet, so every problem is Teach first.\nIts problems, posted before:\n- 1: Sums (done)\nNext is the first one not done unless the learner picks another."
		);
		let space_files = [
			json!({ "id": "f_hw3", "name": "HW3_F26.pdf" }),
			json!({ "id": "f_hw4", "name": "HW4_F26.pdf" }),
			json!({ "id": "f_hw4b", "name": "Homework 04 Rubric.pdf" }),
			json!({ "id": "f_lec4", "name": "Lecture 4.pdf" }),
			json!({ "id": "f_hw14", "name": "HW14.pdf" }),
		];
		let with_candidates = homework_context_text("spc_1", &deadline, &Json::Null, &[], &[], &space_files);
		assert!(with_candidates.contains("No assignment file is linked to HW 4."), "{with_candidates}");
		assert!(with_candidates.contains("HW4_F26.pdf (file id f_hw4), Homework 04 Rubric.pdf (file id f_hw4b)"), "{with_candidates}");
		assert!(!with_candidates.contains("f_hw3") && !with_candidates.contains("f_lec4") && !with_candidates.contains("f_hw14"), "{with_candidates}");
		assert!(with_candidates.contains("update_space_deadline (space_id spc_1, deadline_id ddl_4, assignment_file_id)"), "{with_candidates}");
		assert!(with_candidates.contains("attach"), "{with_candidates}");
		assert!(!with_candidates.to_lowercase().contains("find") && !with_candidates.contains("search_space_files"), "{with_candidates}");

		let bare = homework_context_text("spc_1", &deadline, &Json::Null, &[], &[], &[]);
		assert!(bare.contains("Space files whose names look like it: none."), "{bare}");
		assert!(bare.contains("ask the learner in one short line to attach the assignment PDF in this chat or paste its problems; look nowhere else."), "{bare}");
		assert!(!bare.to_lowercase().contains("find") && !bare.contains("search_space_files"), "{bare}");

		// 3 matching non-recording files (skipping mp4 walkthrough), then 12 matching files capped at 5
		// with PDFs prioritized ahead of .tex/.vtt companions.
		let three = [
			json!({ "id": "f_vid", "name": "HW4_walkthrough.mp4" }),
			json!({ "id": "f_tex", "name": "HW4.tex" }),
			json!({ "id": "f_md", "name": "HW4_notes.md" }),
			json!({ "id": "f_pdf", "name": "HW4_sheet.pdf" }),
		];
		assert_eq!(matching_assignment_files("HW 4", &three), vec![("HW4_sheet.pdf", "f_pdf"), ("HW4_notes.md", "f_md"), ("HW4.tex", "f_tex")]);

		let mut twelve: Vec<Json> = (0..10).map(|i| json!({ "id": format!("f_tex_{i}"), "name": format!("HW4_part_{i}.tex") })).collect();
		twelve.push(json!({ "id": "f_vtt", "name": "HW4_captions.vtt" }));
		twelve.push(json!({ "id": "f_real_pdf", "name": "HW4_F26.pdf" }));
		let capped = matching_assignment_files("HW 4", &twelve);
		assert_eq!(capped.len(), 5, "should cap candidates at 5: {capped:?}");
		assert_eq!(capped[0], ("HW4_F26.pdf", "f_real_pdf"), "PDF should rank first before .tex/.vtt");
	}

	/// The names `matching_assignment_files` lists for a deadline out of these space files.
	fn listed(deadline_name: &str, files: &[&str]) -> Vec<String> {
		let files: Vec<Json> = files.iter().map(|name| json!({ "id": format!("id of {name}"), "name": *name })).collect();
		matching_assignment_files(deadline_name, &files).into_iter().map(|(name, _)| name.to_owned()).collect()
	}

	#[test]
	fn a_file_name_with_separate_accents_matches_the_typed_name() {
		assert_eq!(listed("\u{dc}bung 3", &["U\u{308}bung 3.pdf", "U\u{308}bung 4.pdf"]), ["U\u{308}bung 3.pdf"]);
		assert_eq!(listed("U\u{308}bung 3", &["\u{dc}bung 3.pdf"]), ["\u{dc}bung 3.pdf"]);
		assert_eq!(listed("\u{acfc}\u{c81c} 3", &["\u{1100}\u{116a}\u{110c}\u{1166} 3.pdf"]), ["\u{1100}\u{116a}\u{110c}\u{1166} 3.pdf"]);
	}

	#[test]
	fn a_course_or_chapter_number_in_the_deadline_name_does_not_hide_its_file() {
		assert_eq!(listed("CSE 21 HW 3", &["HW3.pdf", "HW4.pdf", "HW21.pdf", "CSE 21 syllabus.pdf", "CSE 21 Lecture 3.pdf", "CSE 21 HW 2.pdf"]), ["HW3.pdf"]);
		assert_eq!(listed("Homework 3 (Ch. 4)", &["HW2.pdf", "HW3.pdf", "HW4.pdf"]), ["HW3.pdf"]);
		assert_eq!(listed("Problem Set 3 (Ch. 4)", &["PS3.pdf", "PS4.pdf"]), ["PS3.pdf"]);
		assert_eq!(listed("Programming 2 HW 3", &["HW2.pdf", "HW3.pdf", "Programming 2 Lecture 3.pdf"]), ["HW3.pdf"]);
		// The file's own homework number counts, not its week or course number.
		assert_eq!(listed("Math 3 Homework 3", &["Math 3 HW 2.pdf", "Week 3 HW 1.pdf", "Math 3 HW 3.pdf"]), ["Math 3 HW 3.pdf"]);
		assert_eq!(listed("Homework 3.2", &["HW3.1.pdf", "HW3.2.pdf"]), ["HW3.2.pdf"]);
		// The file with every number of the name comes first.
		assert_eq!(listed("Project 2 Part 1", &["Project 2 Part 2.pdf", "Project 2 Part 1.pdf"]), ["Project 2 Part 1.pdf", "Project 2 Part 2.pdf"]);
	}

	#[test]
	fn short_and_full_project_names_find_each_other() {
		assert_eq!(listed("Programming Assignment 2", &["PA1.pdf", "PA2.pdf"]), ["PA2.pdf"]);
		assert_eq!(listed("PA 2", &["Programming Assignment 1.pdf", "Programming Assignment 2.pdf", "Programming 2 syllabus.pdf"]), ["Programming Assignment 2.pdf"]);
		assert_eq!(listed("Project 2", &["proj1.pdf", "proj2.pdf"]), ["proj2.pdf"]);
	}

	fn topic(name: &str, status: &str, outcomes: &[&str]) -> Json {
		json!({ "name": name, "status": status, "answers": outcomes.iter().map(|o| json!({ "outcome": o })).collect::<Vec<_>>() })
	}

	fn track_record(topics: &[Json]) -> String {
		let text = homework_context_text("spc_1", &json!({ "id": "d", "name": "HW", "kind": "homework", "date": "2026-11-20" }), &Json::Null, &[], topics, &[]);
		text.lines().find(|l| l.starts_with("Track record")).unwrap().to_owned()
	}

	#[test]
	fn the_track_record_sorts_topics_by_the_study_rule() {
		let both = [topic("Sets", "untested", &[]), topic("Logic", "strong", &["right"]), topic("Counting", "weak", &["right", "wrong"])];
		assert_eq!(track_record(&both), "Track record on its topics. Teach first: Sets, Counting. Open right away: Logic.");
		assert_eq!(track_record(&both[..1]), "Track record on its topics. Teach first: Sets.");
		assert_eq!(track_record(&both[1..2]), "Track record on its topics. Open right away: Logic.");
		assert_eq!(track_record(&[]), "Track record on its topics: none yet, so every problem is Teach first.");
	}

	#[test]
	fn the_clock_line_shows_only_on_the_day_it_is_due() {
		let now = gs_base::time::parse_date("2026-11-23T21:41:00-08:00").unwrap();
		let due = |extra: Json| {
			let mut deadline = json!({ "id": "d", "name": "HW 7", "kind": "homework", "date": "2026-11-23" });
			deadline.as_obj_mut().unwrap().extend(extra.as_obj().unwrap().clone());
			due_today_line(&deadline, now)
		};
		assert_eq!(due(json!({ "time": "23:59" })).as_deref(), Some("Now 9:41 PM; due 11:59 PM."));
		assert_eq!(due(json!({})).as_deref(), Some("Now 9:41 PM; due today, no time set."));
		assert_eq!(due(json!({ "time": "23:59", "done": true })), None);
		assert_eq!(due(json!({ "date": "2026-11-24" })), None);
	}

	#[test]
	fn a_weak_topic_answered_right_last_opens_right_away() {
		assert_eq!(track_record(&[topic("Counting", "weak", &["wrong", "right"])]), "Track record on its topics. Open right away: Counting.");
	}
}
