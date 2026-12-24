//! A space's files in groups, as the Files page and the godspeed folder's spaces/ show them.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use gs_base::re::{Re, collapse_spaces};
use gs_base::locale;
use gs_json::{Json, js_number};
use std::sync::LazyLock;

use super::file_series::{FileSeries, date_in_name, group_file_series, stem};
use super::file_state::FileKind;
use crate::contracts::space::{is_recording_or_captions, name_of};

/// One entry of a group: a number of a series ("Lecture 3", with every file that carries it,
/// notes and transcript together) or one other file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileItem<'a> {
	pub key: String,
	/// "Lecture 3", "Week 2", "6"; None for a file outside any series.
	pub label: Option<String>,
	/// `YYYY-MM-DD` from the item's own or its paired transcript's name.
	pub date: Option<String>,
	pub files: Vec<&'a Json>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileGroup<'a> {
	pub key: String,
	pub label: String,
	/// Files in the group (not entries).
	pub count: usize,
	pub items: Vec<FileItem<'a>>,
}

/// "Day", "Week" from a series label ("Week, Discussion"); None when the names start with the
/// number ("06_Counting") or with codes ("29-fa26-l3").
fn head_of(series: &FileSeries) -> Option<&str> {
	(!series.key.is_empty() && series.label != "Numbered").then(|| series.label.split(", ").next().unwrap_or(""))
}

/// How alike two series' numbers are: shared over all (1 = the same numbers). A number whose
/// items both carry a date shares only when the dates agree (Week 1's discussion is not
/// Lecture 1).
fn likeness(a: &FileSeries, b: &FileSeries) -> f64 {
	let dates: HashMap<u64, Option<&str>> = b.items.iter().map(|i| (i.number.to_bits(), i.date.as_deref())).collect();
	let shared = a
		.items
		.iter()
		.filter(|i| dates.get(&i.number.to_bits()).is_some_and(|other| i.date.is_none() || other.is_none() || i.date.as_deref() == *other))
		.count();
	let all: HashSet<u64> = a.items.iter().chain(&b.items).map(|i| i.number.to_bits()).collect();
	if shared < 2 { 0.0 } else { shared as f64 / all.len() as f64 }
}

/// Splits a key, label or file stem into lowercase alphanumeric tokens, breaking on both
/// punctuation and ASCII letter/digit boundaries (so `"CSE29PA"` yields `["cse", "29", "pa"]`).
fn category_tokens(s: &str) -> Vec<String> {
	let mut tokens = Vec::new();
	let mut cur = String::new();
	let mut prev_digit: Option<bool> = None;
	for ch in s.chars() {
		if !ch.is_alphanumeric() {
			if !cur.is_empty() {
				tokens.push(std::mem::take(&mut cur));
				prev_digit = None;
			}
			continue;
		}
		let digit = ch.is_ascii_digit();
		if let Some(was_digit) = prev_digit
			&& was_digit != digit
			&& !cur.is_empty()
		{
			tokens.push(std::mem::take(&mut cur));
		}
		cur.extend(ch.to_lowercase());
		prev_digit = Some(digit);
	}
	if !cur.is_empty() {
		tokens.push(cur);
	}
	tokens
}

fn token_coursework_category(token: &str) -> Option<&'static str> {
	match token {
		"hw" | "hws" | "homework" | "homeworks" | "assignment" | "assignments" | "ps" | "pset" | "psets" | "pa" | "pas" | "mp" | "mps" | "project" | "projects" | "proj" | "problem" | "problems"
		| "problemset" => Some("assignment"),
		"quiz" | "quizzes" | "exam" | "exams" | "midterm" | "midterms" | "final" | "finals" | "test" | "tests" => Some("exam"),
		"lab" | "labs" => Some("lab"),
		"discussion" | "discussions" | "disc" | "section" | "sections" | "recitation" | "recitations" | "tutorial" | "tutorials" | "seminar" | "seminars" => Some("discussion"),
		"worksheet" | "worksheets" | "practice" | "exercise" | "exercises" | "drill" | "drills" | "review" | "reviews" | "prelecture" => Some("practice"),
		"reading" | "readings" | "chapter" | "chapters" | "ch" | "chap" | "textbook" => Some("reading"),
		"handout" | "handouts" => Some("handout"),
		"email" | "piazza" | "gradescope" | "receipt" | "digest" | "syllabus" => Some("admin"),
		_ => None,
	}
}

fn is_explicit_lecture_token(token: &str) -> bool {
	matches!(token, "lecture" | "lectures" | "lec" | "lecs" | "notes" | "slides" | "recording" | "recordings" | "transcript" | "transcripts" | "caption" | "captions")
}

fn is_time_bucket_token(token: &str) -> bool {
	matches!(token, "week" | "weeks" | "wk" | "wks" | "module" | "modules" | "unit" | "units")
}

/// Non-lecture coursework category named by a series' key, label or member filenames (for example
/// `"hw"`, `"pa"`, `"quiz"`, `"discussion"`, `"lab"`, `"reading"`, `"week"`). A transcript or
/// recording series only pairs with a notes series of the same category, so `"Lecture01..10.srt"`
/// never swallows `"HW1..7"`, `"PA1..5"`, `"Lab 1..8"`, `"Week 1..10 Discussion"` or readings.
fn series_category(files: &[Json], series: &FileSeries) -> Option<&'static str> {
	let key_tokens = category_tokens(&series.key);
	if let Some(cat) = key_tokens.iter().find_map(|t| token_coursework_category(t)) {
		return Some(cat);
	}
	// Explicit lecture/notes prefixes stay lecture-compatible even if one topic title says "Midterm Review".
	if key_tokens.iter().any(|t| is_explicit_lecture_token(t)) {
		return None;
	}
	if let Some(cat) = category_tokens(&series.label).iter().find_map(|t| token_coursework_category(t)) {
		return Some(cat);
	}
	// Mixed remainders under a generic prefix (e.g. "Week 1 Discussion" + "Week 2 Worksheet") drop
	// the remainder word from `series.label`; inspect member stems when every item is coursework.
	let mut item_cat: Option<&'static str> = None;
	let all_items_coursework = !series.items.is_empty()
		&& series.items.iter().all(|item| {
			item.files.iter().any(|&idx| {
				let tokens = category_tokens(&stem(name_of(&files[idx])));
				if tokens.iter().any(|t| is_explicit_lecture_token(t)) {
					return false;
				}
				if let Some(cat) = tokens.iter().find_map(|t| token_coursework_category(t)) {
					item_cat.get_or_insert(cat);
					true
				} else {
					false
				}
			})
		});
	if all_items_coursework && item_cat.is_some() {
		return item_cat;
	}
	key_tokens.iter().any(|t| is_time_bucket_token(t)).then_some("week")
}

/// Which notes series each transcript series pairs with (transcript index to notes index): a
/// series made only of transcripts or recordings pairs with the one series that has none, belongs
/// to the same coursework category (so lectures never pair with homework, labs, discussions, or
/// exams), and shares the most of its numbers (at least two, and at least half of all their
/// numbers). Names that start with their number ("01_Logic") are chapters or readings, not lecture
/// notes, so they never pair. A tie pairs nothing, and a notes series pairs once.
pub fn pair_series(files: &[Json], series: &[FileSeries]) -> HashMap<usize, usize> {
	let all = |s: &FileSeries, test: fn(&str) -> bool| s.items.iter().all(|i| i.files.iter().all(|f| test(name_of(&files[*f]))));
	let transcripts: Vec<usize> = (0..series.len()).filter(|&i| all(&series[i], is_recording_or_captions)).collect();
	let notes: Vec<usize> = (0..series.len()).filter(|&i| !series[i].key.is_empty() && all(&series[i], |n| !is_recording_or_captions(n))).collect();
	// (transcript, notes, score) in transcript order.
	let mut best: Vec<(usize, usize, f64)> = Vec::new();
	for &t in &transcripts {
		let t_cat = series_category(files, &series[t]);
		let mut scored: Vec<(usize, f64)> = notes
			.iter()
			.copied()
			.filter(|&n| series_category(files, &series[n]) == t_cat)
			.map(|n| (n, likeness(&series[t], &series[n])))
			.filter(|(_, score)| *score >= 0.5)
			.collect();
		scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
		if scored.is_empty() || scored.get(1).is_some_and(|second| second.1 == scored[0].1) {
			continue;
		}
		best.push((t, scored[0].0, scored[0].1));
	}
	let mut pairs = HashMap::new();
	for &(t, pick, score) in &best {
		if best.iter().any(|&(other, p, s)| other != t && p == pick && s >= score) {
			continue;
		}
		pairs.insert(t, pick);
	}
	pairs
}

fn series_group<'a>(files: &'a [Json], series: &FileSeries, partner: Option<&FileSeries>) -> FileGroup<'a> {
	let head = head_of(series);
	let mut items: Vec<(f64, FileItem<'a>)> = Vec::new();
	let mut item_at: HashMap<u64, usize> = HashMap::new();
	let mut add = |from: &FileSeries, first: bool| {
		for item in &from.items {
			let at = *item_at.entry(item.number.to_bits()).or_insert_with(|| {
				let number = js_number(item.number);
				let label = head.map_or_else(|| number.clone(), |h| format!("{h} {number}"));
				items.push((item.number, FileItem { key: format!("{}#{number}", series.key), label: Some(label), date: None, files: vec![] }));
				items.len() - 1
			});
			let entry = &mut items[at].1;
			let added = item.files.iter().map(|&f| &files[f]);
			entry.files = if first { added.chain(entry.files.drain(..)).collect() } else { entry.files.drain(..).chain(added).collect() };
			entry.date = item.date.clone().or(entry.date.take());
		}
	};
	// Notes first, then the transcript; the transcript's date wins.
	if let Some(partner) = partner {
		add(partner, true);
	}
	add(series, false);
	items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
	let list: Vec<FileItem<'a>> = items.into_iter().map(|(_, item)| item).collect();
	FileGroup {
		key: partner.map_or_else(|| series.key.clone(), |p| format!("{}+{}", series.key, p.key)),
		label: series.label.clone(),
		count: list.iter().map(|i| i.files.len()).sum(),
		items: list,
	}
}

/// Files in no series that share a linked subfolder (two or more): one group per folder, named
/// after it, by date in the names.
fn folder_groups<'a>(other: &[&'a Json]) -> (Vec<FileGroup<'a>>, Vec<&'a Json>) {
	let mut by_dir: Vec<(String, Vec<&'a Json>)> = Vec::new();
	for &f in other {
		let path = f["path"].str_or_empty();
		let dir = if f["origin"].as_str() == Some("linked") && path.contains('/') { &path[..path.rfind('/').unwrap_or(0)] } else { "" };
		match by_dir.iter_mut().find(|(d, _)| d == dir) {
			Some((_, list)) => list.push(f),
			None => by_dir.push((dir.to_owned(), vec![f])),
		}
	}
	let mut groups = Vec::new();
	let mut rest = Vec::new();
	for (dir, files) in by_dir {
		if dir.is_empty() || files.len() < 2 {
			rest.extend(files);
			continue;
		}
		let mut items: Vec<FileItem<'a>> =
			files.iter().map(|&f| FileItem { key: f["id"].str_or_empty().to_owned(), label: None, date: date_in_name(name_of(f)), files: vec![f] }).collect();
		items.sort_by(|a, b| {
			locale::compare(a.date.as_deref().unwrap_or("9"), b.date.as_deref().unwrap_or("9"))
				.then_with(|| locale::compare_numeric(name_of(a.files[0]), name_of(b.files[0])))
		});
		let label = dir.rsplit('/').next().unwrap_or("").to_owned();
		groups.push(FileGroup { key: format!("folder:{dir}"), label, count: files.len(), items });
	}
	(groups, rest)
}

/// Parenthetical companion tags that mark two versions of the same lecture or worksheet
/// (for example "(annotated lecture)" and "(lecture slides)" or "(blank)" and "(solutions)").
static COMPANION_TAG: LazyLock<Re> = LazyLock::new(|| {
	Re::new(
		r"\s*\(\s*(?:annotated(?:\s+lecture|\s+notes|\s+slides)?|unannotated|lecture\s+slides|lecture\s+notes|slides|blank|solutions?|sol|notes|recording|transcript|captions|worksheet|handout|key|answer\s+key|filled)\s*\)\s*$",
		"i",
	)
});

/// Strips a trailing companion tag from `name` and returns `(normalized_key, display_title)` when
/// the file carries one of those companion markers, or `None` for plain files.
fn companion_base(name: &str) -> Option<(String, String)> {
	let s = stem(name);
	if !COMPANION_TAG.test(&s) {
		return None;
	}
	let stripped = collapse_spaces(&COMPANION_TAG.replace(&s, ""));
	let key = stripped.to_lowercase();
	// Require enough substance so short filenames never collapse by accident.
	if key.chars().filter(|c| !c.is_whitespace()).count() < 4 || !key.chars().any(char::is_alphabetic) {
		return None;
	}
	Some((key, stripped))
}

/// Companion key used to treat two companion versions of the same item (e.g. slides + annotated
/// lecture) as already paired so semantic "related files" does not repeat them.
pub fn companion_identity(name: &str) -> String {
	if let Some((key, _)) = companion_base(name) {
		return key;
	}
	collapse_spaces(&stem(name)).to_lowercase()
}

/// Short label for a paired companion item: strips a leading YYYY-MM-DD date already shown beneath it.
fn companion_label(display: &str, date: Option<&str>) -> String {
	let cleaned = match date {
		Some(d) => display.strip_prefix(d).map_or(display, |rest| rest.trim_start_matches([' ', '-', '_', '.'])),
		None => display,
	};
	let trimmed = cleaned.trim();
	if trimmed.is_empty() { display.to_owned() } else { trimmed.to_owned() }
}

/// Merges single-file unlabelled entries within the same group when they share a companion base
/// (e.g. same-day "(annotated lecture).pdf" and "(lecture slides).pdf") into one entry.
fn pair_companions<'a>(groups: Vec<FileGroup<'a>>) -> Vec<FileGroup<'a>> {
	groups
		.into_iter()
		.map(|mut group| {
			let mut merged: Vec<FileItem<'a>> = Vec::with_capacity(group.items.len());
			let mut by_base: HashMap<String, (usize, String)> = HashMap::new();
			for item in group.items {
				if item.label.is_none()
					&& item.files.len() == 1
					&& let Some((base_key, display)) = companion_base(name_of(item.files[0]))
				{
					if let Some(&(idx, ref title)) = by_base.get(&base_key) {
						let target = &mut merged[idx];
						target.files.push(item.files[0]);
						if target.date.is_none() {
							target.date = item.date.or_else(|| date_in_name(name_of(item.files[0])));
						}
						target.label = Some(companion_label(title, target.date.as_deref()));
						// Keep study files before info files, then deterministic name order.
						target.files.sort_by(|a, b| {
							let ka = FileKind::of(a) != Some(FileKind::Study);
							let kb = FileKind::of(b) != Some(FileKind::Study);
							ka.cmp(&kb).then_with(|| locale::compare_numeric(name_of(a), name_of(b)))
						});
						continue;
					}
					let idx = merged.len();
					by_base.insert(base_key, (idx, display));
				}
				merged.push(item);
			}
			group.count = merged.iter().map(|i| i.files.len()).sum();
			group.items = merged;
			group
		})
		.collect()
}

/// Each .tex whose PDF is in the space (`pdfId`) leaves its own place and follows the PDF in the
/// PDF's item, so the two are one entry. The server pairs one to one (`tex_output_for`).
fn join_tex_to_pdf<'a>(files: &'a [Json], groups: Vec<FileGroup<'a>>) -> Vec<FileGroup<'a>> {
	let ids: HashSet<&str> = files.iter().filter_map(|f| f["id"].as_str()).collect();
	// The first .tex of each PDF in the space. Only that one moves; any other keeps its own entry.
	let mut tex_by_pdf: HashMap<&str, &'a Json> = HashMap::new();
	for tex in files {
		if let Some(pdf) = tex["pdfId"].as_str().filter(|pdf| ids.contains(pdf)) {
			tex_by_pdf.entry(pdf).or_insert(tex);
		}
	}
	let tex_of = |pdf: &Json| pdf["id"].as_str().and_then(|id| tex_by_pdf.get(id)).copied();
	let follows = |f: &Json| f["pdfId"].as_str().and_then(|id| tex_by_pdf.get(id)).is_some_and(|t| std::ptr::eq(*t, f));
	groups
		.into_iter()
		.filter_map(|mut group| {
			group.items.retain_mut(|item| {
				item.files = item.files.iter().filter(|f| !follows(f)).flat_map(|&f| std::iter::once(f).chain(tex_of(f))).collect();
				!item.files.is_empty()
			});
			group.count = group.items.iter().map(|i| i.files.len()).sum();
			(!group.items.is_empty()).then_some(group)
		})
		.collect()
}

/// The groups: one per numbered series, a lecture's notes and transcript joined (`pair_series`),
/// one per linked subfolder of the rest, study groups first, then "Other". A .tex and its PDF
/// are one entry.
pub fn file_groups(files: &[Json]) -> Vec<FileGroup<'_>> {
	let (series, other) = group_file_series(files);
	let pairs = pair_series(files, &series);
	let paired: HashSet<usize> = pairs.values().copied().collect();
	let other_files: Vec<&Json> = other.iter().map(|&i| &files[i]).collect();
	let (folder_groups, mut rest) = folder_groups(&other_files);
	let mut groups: Vec<FileGroup<'_>> =
		(0..series.len()).filter(|i| !paired.contains(i)).map(|i| series_group(files, &series[i], pairs.get(&i).map(|&p| &series[p]))).collect();
	groups.extend(folder_groups);
	// Groups with study material (lectures, readings) come before space info.
	let has_study = |g: &FileGroup<'_>| g.items.iter().any(|i| i.files.iter().any(|f| FileKind::of(f) == Some(FileKind::Study)));
	groups.sort_by_key(|g| !has_study(g));
	rest.sort_by(|a, b| locale::compare_numeric(name_of(a), name_of(b)));
	if !rest.is_empty() {
		let items = rest.iter().map(|&f| FileItem { key: f["id"].str_or_empty().to_owned(), label: None, date: None, files: vec![f] }).collect();
		groups.push(FileGroup { key: "other".to_owned(), label: "Other".to_owned(), count: rest.len(), items });
	}
	join_tex_to_pdf(files, pair_companions(groups))
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn file(id: &str, name: &str, kind: &str) -> Json {
		json!({ "id": id, "name": name, "kind": kind, "origin": "copied", "path": name })
	}

	#[test]
	fn a_transcript_series_joins_its_notes() {
		let files = vec![
			file("a", "Lecture 1 notes.pdf", "study"),
			file("b", "Lecture 2 notes.pdf", "study"),
			file("c", "Lecture 1 captions.srt", "study"),
			file("d", "Lecture 2 captions.srt", "study"),
			file("e", "syllabus.pdf", "info"),
		];
		let groups = file_groups(&files);
		assert_eq!(groups.len(), 2);
		assert_eq!(groups[0].count, 4);
		assert_eq!(groups[0].items[0].label.as_deref(), Some("Lecture 1"));
		let ids: Vec<&str> = groups[0].items[0].files.iter().map(|f| f["id"].as_str().unwrap()).collect();
		assert_eq!(ids, ["a", "c"]);
		assert_eq!(groups[1].label, "Other");
	}

	#[test]
	fn a_tex_follows_its_pdf_in_one_entry() {
		let tex = json!({ "id": "t", "name": "HW 3.tex", "kind": "study", "origin": "copied", "path": "HW 3.tex", "pdfId": "p" });
		let stale = json!({ "id": "s", "name": "Old.tex", "kind": "study", "origin": "copied", "path": "Old.tex", "pdfId": "gone" });
		let second = json!({ "id": "u", "name": "Zeta.tex", "kind": "study", "origin": "copied", "path": "Zeta.tex", "pdfId": "p" });
		let files = vec![tex, file("a", "Algebra.md", "study"), file("p", "HW 3.pdf", "study"), stale, second];
		let groups = file_groups(&files);
		let entries: Vec<Vec<&str>> = groups[0].items.iter().map(|i| i.files.iter().map(|f| f["id"].as_str().unwrap()).collect()).collect();
		assert_eq!(entries, [vec!["a"], vec!["p", "t"], vec!["s"], vec!["u"]], "a second .tex on one PDF keeps its own entry");
		assert_eq!(groups[0].count, 5);
	}

	#[test]
	fn in_a_large_space_each_pdf_takes_the_tex_a_search_through_all_files_finds() {
		let mut files = Vec::new();
		for n in 0..300 {
			// Some PDFs are gone, some have two .tex, some none.
			let pdf = if n % 3 == 0 { "gone".to_owned() } else { format!("p{}", n - n % 2) };
			files.push(json!({ "id": format!("t{n}"), "name": format!("HW {n}.tex"), "kind": "study", "origin": "copied", "path": format!("HW {n}.tex"), "pdfId": pdf }));
			files.push(file(&format!("p{n}"), &format!("Sheet {n}.pdf"), "study"));
		}
		let tex_of = |pdf: &Json| files.iter().find(|tex| tex["pdfId"] == pdf["id"]);
		let taken: Vec<&Json> = files.iter().filter_map(tex_of).collect();
		let id = |file: &Json| file["id"].str_or_empty().to_owned();
		let mut expected: Vec<Vec<String>> = files
			.iter()
			.filter(|file| !taken.iter().any(|tex| std::ptr::eq(*tex, *file)))
			.map(|file| std::iter::once(file).chain(tex_of(file)).map(id).collect())
			.collect();
		let mut entries: Vec<Vec<String>> =
			file_groups(&files).iter().flat_map(|group| &group.items).map(|item| item.files.iter().copied().map(id).collect()).collect();
		expected.sort();
		entries.sort();
		assert_eq!(entries, expected);
	}

	#[test]
	fn companion_lecture_slides_and_annotated_notes_pair_into_one_entry() {
		let files = vec![
			file("a", "2026-11-30 Graph Search Day 26 (lecture slides).pdf", "info"),
			file("b", "2026-11-30 Graph Search Day 26 (annotated lecture).pdf", "study"),
			file("c", "2026-12-04 Trees Last Class Day 28 (annotated lecture).pdf", "study"),
			file("d", "2026-12-04 Trees Last Class Day 28 (lecture slides).pdf", "info"),
			file("e", "syllabus.pdf", "info"),
		];
		let groups = file_groups(&files);
		assert_eq!(groups.len(), 1);
		assert_eq!(groups[0].count, 5);
		assert_eq!(groups[0].items.len(), 3);
		let first = &groups[0].items[0];
		assert_eq!(first.label.as_deref(), Some("Graph Search Day 26"));
		assert_eq!(first.date.as_deref(), Some("2026-11-30"));
		let first_ids: Vec<&str> = first.files.iter().map(|f| f["id"].as_str().unwrap()).collect();
		assert_eq!(first_ids, ["b", "a"], "study annotated lecture precedes info slides");
		let second = &groups[0].items[1];
		assert_eq!(second.label.as_deref(), Some("Trees Last Class Day 28"));
		assert_eq!(second.date.as_deref(), Some("2026-12-04"));
		let second_ids: Vec<&str> = second.files.iter().map(|f| f["id"].as_str().unwrap()).collect();
		assert_eq!(second_ids, ["c", "d"]);
		assert_eq!(groups[0].items[2].label, None);
	}

	#[test]
	fn two_versions_of_a_file_pair_however_each_stores_its_accent() {
		let (annotated, slides) = ("\u{dc}bung Graphen (annotated lecture).pdf", "U\u{308}bung Graphen (lecture slides).pdf");
		assert_eq!(companion_identity(annotated), companion_identity(slides));
		let files = [file("a", annotated, "study"), file("b", slides, "study")];
		let groups = file_groups(&files);
		assert_eq!(groups.iter().map(|group| group.items.len()).sum::<usize>(), 1, "{groups:?}");
	}

	#[test]
	fn lecture_captions_never_swallow_homework_or_discussion_series() {
		let mut files = Vec::new();
		for n in 1..=10 {
			files.push(file(&format!("srt{n}"), &format!("Lecture{n:02}_2026-09-{:02}.srt", 10 + n), "study"));
		}
		for n in 1..=7 {
			files.push(file(&format!("hw{n}"), &format!("HW{n}_F26.pdf"), "info"));
			files.push(file(&format!("hwsol{n}"), &format!("HW{n}_F26_solutions.pdf"), "info"));
		}
		files.push(file("hw1p", "hw1_practice.pdf", "info"));
		for n in 1..=6 {
			files.push(file(&format!("disc{n}"), &format!("Week {n} Discussion.pdf"), "study"));
		}
		let groups = file_groups(&files);
		let hw = groups.iter().find(|g| g.key == "hw").expect("HW must stay its own group");
		assert_eq!(hw.label, "HW");
		assert_eq!(hw.count, 15);
		assert_eq!(hw.items[0].label.as_deref(), Some("HW 1"));
		assert_eq!(hw.items[0].date, None, "homework must not inherit a lecture caption date");
		let lec = groups.iter().find(|g| g.key == "lecture").expect("Lecture captions stay their own group");
		assert_eq!(lec.count, 10);
		assert!(lec.items.iter().all(|i| i.files.iter().all(|f| f["name"].str_or_empty().ends_with(".srt"))));
	}

	#[test]
	fn real_university_course_layout_keeps_every_series_separate_and_pairs_lecture_media() {
		let mut files = Vec::new();
		// Lectures: video + slides PDF + captions + dated transcript PDFs.
		for n in 1..=5 {
			files.push(file(&format!("mp4_{n}"), &format!("Lecture{n:02}.mp4"), "study"));
			files.push(file(&format!("srt_{n}"), &format!("Lecture{n:02}.srt"), "study"));
			files.push(file(&format!("tr_{n}"), &format!("CSE 21 Lecture {n} (2026-10-{:02}) transcript.pdf", 10 + n), "study"));
		}
		// Programming assignments, labs, quizzes, midterms, worksheets, recitations, readings, discussions.
		for n in 1..=5 {
			files.push(file(&format!("pa_{n}"), &format!("PA{n}.pdf"), "info"));
			files.push(file(&format!("pa_c_{n}"), &format!("pa{n}_starter.c"), "info"));
			files.push(file(&format!("lab_{n}"), &format!("Lab {n}.pdf"), "study"));
			files.push(file(&format!("quiz_{n}"), &format!("Quiz {n}.pdf"), "info"));
			files.push(file(&format!("ws_{n}"), &format!("Worksheet {n}.pdf"), "study"));
			files.push(file(&format!("rec_{n}"), &format!("Recitation {n}.pdf"), "study"));
			files.push(file(&format!("sec_{n}"), &format!("Section {n}.pdf"), "study"));
			files.push(file(&format!("tut_{n}"), &format!("Tutorial {n}.pdf"), "study"));
			files.push(file(&format!("read_{n}"), &format!("Reading {n}.pdf"), "study"));
			files.push(file(&format!("ch_{n}"), &format!("Ch{n}_Topics.pdf"), "study"));
		}
		for n in 1..=2 {
			files.push(file(&format!("mt_{n}"), &format!("Midterm {n}.pdf"), "info"));
		}
		files.push(file("final", "Final.pdf", "info"));
		files.push(file("syl", "Syllabus.pdf", "info"));

		let groups = file_groups(&files);
		let by_key = |k: &str| groups.iter().find(|g| g.key == k);
		// Lecture .mp4/.srt series pairs cleanly with the CSE 21 Lecture transcript PDFs (5 items x 3 files = 15).
		let lec = by_key("lecture+cse 21 lecture").expect("Lecture video/captions pair with CSE 21 Lecture transcript PDFs");
		assert_eq!(lec.count, 15);
		assert_eq!(lec.items[0].date.as_deref(), Some("2026-10-11"), "paired lecture item keeps transcript PDF date");
		// None of the coursework series is swallowed into Lecture.
		for (key, expected_count) in [
			("pa", 10),
			("lab", 5),
			("quiz", 5),
			("worksheet", 5),
			("recitation", 5),
			("section", 5),
			("tutorial", 5),
			("reading", 5),
			("ch", 5),
			("midterm", 2),
		] {
			let g = by_key(key).unwrap_or_else(|| panic!("expected standalone group for {key}"));
			assert_eq!(g.count, expected_count, "wrong count for {key}");
		}
		let other = by_key("other").expect("standalone Syllabus and Final stay in Other");
		assert_eq!(other.count, 2);
	}

	#[test]
	fn concatenated_course_prefixes_and_mixed_week_series_never_pair_with_lectures() {
		let mut files = Vec::new();
		for n in 1..=4 {
			files.push(file(&format!("lec_{n}"), &format!("Lecture{n:02}.srt"), "study"));
			files.push(file(&format!("hw_{n}"), &format!("CSE29HW{n}.pdf"), "info"));
			files.push(file(&format!("pa_{n}"), &format!("CSE29PA{n}.pdf"), "info"));
			files.push(file(&format!("lab_{n}"), &format!("CSE29Lab{n}.pdf"), "study"));
			files.push(file(&format!("q_{n}"), &format!("Math180Quiz{n}.pdf"), "info"));
		}
		// Mixed remainder words under "Week": label collapses to "Week", still never swallowed by Lecture.
		files.push(file("w1", "Week 1 Discussion.pdf", "study"));
		files.push(file("w2", "Week 2 Discussion.pdf", "study"));
		files.push(file("w3", "Week 3 Worksheet.pdf", "study"));
		files.push(file("w4", "Week 4 Practice.pdf", "study"));

		let groups = file_groups(&files);
		let lec = groups.iter().find(|g| g.key == "lecture").expect("Lecture stays unpaired when no lecture notes exist");
		assert_eq!(lec.count, 4);
		for key in ["cse29hw", "cse29pa", "cse29lab", "math180quiz", "week"] {
			assert_eq!(groups.iter().find(|g| g.key == key).map(|g| g.count), Some(4), "group {key} must stay intact");
		}
	}

	#[test]
	fn notes_slides_and_same_category_recordings_still_pair_cleanly() {
		// Lecture captions pair with Slides and with Lecture PDFs whose titles mention "Midterm Review".
		let slide_files = vec![
			file("s1", "Lecture01.srt", "study"),
			file("s2", "Lecture02.srt", "study"),
			file("s3", "Lecture03.srt", "study"),
			file("p1", "Slides 1.pdf", "study"),
			file("p2", "Slides 2.pdf", "study"),
			file("p3", "Slides 3.pdf", "study"),
		];
		let slide_groups = file_groups(&slide_files);
		assert_eq!(slide_groups.len(), 1);
		assert_eq!(slide_groups[0].key, "lecture+slides");
		assert_eq!(slide_groups[0].count, 6);

		let review_title_files = vec![
			file("s1", "Lecture01.srt", "study"),
			file("s2", "Lecture02.srt", "study"),
			file("s3", "Lecture03.srt", "study"),
			file("n1", "CSE 21 Lecture 1 Intro.pdf", "study"),
			file("n2", "CSE 21 Lecture 2 Midterm Review.pdf", "study"),
			file("n3", "CSE 21 Lecture 3 Final Review.pdf", "study"),
		];
		let review_groups = file_groups(&review_title_files);
		assert_eq!(review_groups.len(), 1);
		assert_eq!(review_groups[0].key, "lecture+cse 21 lecture");

		// Same-category recordings pair with their own category notes (e.g. Lab video + Lab PDF).
		let lab_files = vec![
			file("v1", "Lab 1 Walkthrough.mp4", "study"),
			file("v2", "Lab 2 Walkthrough.mp4", "study"),
			file("d1", "CSE29_Lab1.pdf", "study"),
			file("d2", "CSE29_Lab2.pdf", "study"),
			file("l1", "Lecture 1.srt", "study"),
			file("l2", "Lecture 2.srt", "study"),
		];
		let lab_groups = file_groups(&lab_files);
		assert_eq!(lab_groups.iter().find(|g| g.key == "lab+cse29_lab").map(|g| g.count), Some(4));
		assert_eq!(lab_groups.iter().find(|g| g.key == "lecture").map(|g| g.count), Some(2));
	}
}
