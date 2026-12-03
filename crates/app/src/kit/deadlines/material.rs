//! Pure "What's on it" material grouping for the Deadline detail page: groups covered files into
//! space days and weeks, finds unincluded study days before the deadline, and lists left-out days.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui_kit::SharedString;
use gs_core::spaces::file_series::date_in_name;
use gs_core::spaces::file_state::{FileKind, FileStatus};
use gs_core::study::progress::days_between;

use crate::records::deadlines_page::SpaceDeadlineRecord;
use crate::records::files::{FileCoverage, SpaceFile};

/// Worst status among a day's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DayState {
	Ready,
	Reading,
	Failed,
	Info,
}

impl DayState {
	pub(crate) fn word(self) -> &'static str {
		match self {
			DayState::Ready => "read",
			DayState::Reading => "being read",
			DayState::Failed => "couldn't be read",
			DayState::Info => "space info, no facts",
		}
	}
}

/// One space day (all files dated that day) or one undated file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MaterialDay {
	pub(crate) key: SharedString,
	pub(crate) date: Option<String>,
	pub(crate) title: String,
	pub(crate) parts: Vec<String>,
	pub(crate) file_ids: Vec<SharedString>,
	pub(crate) names: Vec<String>,
	pub(crate) state: DayState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MaterialWeek {
	pub(crate) number: usize,
	pub(crate) days: Vec<MaterialDay>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineMaterial {
	pub(crate) weeks: Vec<MaterialWeek>,
	pub(crate) undated: Vec<MaterialDay>,
	pub(crate) not_included: Vec<MaterialDay>,
	pub(crate) left_out: Vec<MaterialDay>,
	pub(crate) day_count: usize,
	pub(crate) files: usize,
	pub(crate) reading: usize,
	pub(crate) failed: usize,
	pub(crate) facts: usize,
}

const PART_WORDS: &[&str] = &["transcript", "slides", "notes", "annotated", "recording", "handout", "worksheet", "solutions", "discussion"];
const GENERIC_WORDS: &[&str] = &["lecture", "week", "day", "class", "evening", "morning", "section", "lab", "and", "the", "of"];

pub(crate) fn file_day_state(file: &SpaceFile) -> DayState {
	match file.status {
		FileStatus::Failed | FileStatus::NeedsWhisper => DayState::Failed,
		FileStatus::Pending | FileStatus::Extracting => DayState::Reading,
		_ => if file.kind == FileKind::Info { DayState::Info } else { DayState::Ready },
	}
}

fn worst_state(states: &[DayState]) -> DayState {
	for candidate in [DayState::Failed, DayState::Reading, DayState::Ready, DayState::Info] {
		if states.contains(&candidate) {
			return candidate;
		}
	}
	DayState::Ready
}

fn plain_stem(name: &str) -> String {
	let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
	let mut cleaned = String::with_capacity(stem.len());
	let chars: Vec<char> = stem.chars().collect();
	let mut i = 0;
	while i < chars.len() {
		// Strip YYYY-MM-DD dates from the display stem.
		if i + 10 <= chars.len()
			&& chars[i..i + 4].iter().all(|c| c.is_ascii_digit())
			&& chars[i + 4] == '-'
			&& chars[i + 5..i + 7].iter().all(|c| c.is_ascii_digit())
			&& chars[i + 7] == '-'
			&& chars[i + 8..i + 10].iter().all(|c| c.is_ascii_digit())
		{
			cleaned.push(' ');
			i += 10;
			continue;
		}
		cleaned.push(chars[i]);
		i += 1;
	}
	cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_parens(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut depth = 0usize;
	for ch in text.chars() {
		match ch {
			'(' => {
				depth += 1;
				out.push(' ');
			}
			')' => depth = depth.saturating_sub(1),
			_ if depth == 0 => out.push(ch),
			_ => {}
		}
	}
	out.replace('_', " ").trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '.')).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn topic_word_count(title: &str) -> usize {
	title
		.split_whitespace()
		.filter(|w| {
			let lower = w.to_lowercase();
			w.chars().any(|c| c.is_lowercase()) && !w.chars().any(|c| c.is_ascii_digit()) && !PART_WORDS.contains(&lower.as_str()) && !GENERIC_WORDS.contains(&lower.as_str())
		})
		.count()
}

fn part_of(name: &str) -> Option<String> {
	let stem = plain_stem(name);
	if let Some(start) = stem.find('(')
		&& let Some(end) = stem[start + 1..].find(')')
	{
		let inside = stem[start + 1..start + 1 + end].trim();
		if !inside.is_empty() && inside.chars().any(|c| c.is_alphabetic()) && !inside.chars().any(|c| c.is_ascii_digit()) {
			return Some(inside.to_lowercase());
		}
	}
	let lower = name.to_lowercase();
	PART_WORDS.iter().find(|&&w| lower.contains(w)).map(|w| (*w).to_owned())
}

fn build_day(key: SharedString, date: Option<String>, files: &[&SpaceFile]) -> MaterialDay {
	let mut best_title = String::new();
	for f in files {
		let candidate = strip_parens(&plain_stem(&f.name));
		let better = best_title.is_empty() || topic_word_count(&candidate) > topic_word_count(&best_title) || (topic_word_count(&candidate) == topic_word_count(&best_title) && candidate.len() < best_title.len());
		if better && !candidate.is_empty() {
			best_title = candidate;
		}
	}
	let fallback = files.first().map(|f| f.name.to_string()).unwrap_or_default();
	let title = if date.is_some() && !best_title.is_empty() { best_title } else { fallback };
	let mut parts: Vec<String> = files.iter().filter_map(|f| part_of(&f.name)).collect();
	parts.sort();
	parts.dedup();
	let states: Vec<DayState> = files.iter().map(|f| file_day_state(f)).collect();
	MaterialDay {
		key,
		date,
		title,
		parts,
		file_ids: files.iter().map(|f| f.id.clone()).collect(),
		names: files.iter().map(|f| f.name.to_string()).collect(),
		state: worst_state(&states),
	}
}

fn days_of(files: &[&SpaceFile]) -> Vec<MaterialDay> {
	let mut by_date: BTreeMap<String, Vec<&SpaceFile>> = BTreeMap::new();
	let mut undated: Vec<&SpaceFile> = Vec::new();
	for &f in files {
		if let Some(date) = date_in_name(&f.name) {
			by_date.entry(date).or_default().push(f);
		} else {
			undated.push(f);
		}
	}
	undated.sort_by_key(|a| a.name.to_lowercase());
	let mut out: Vec<MaterialDay> = by_date.into_iter().map(|(date, fs)| build_day(SharedString::from(date.clone()), Some(date), &fs)).collect();
	for f in undated {
		out.push(build_day(f.id.clone(), None, &[f]));
	}
	out
}

fn check_from(deadline: &SpaceDeadlineRecord, others: &[SpaceDeadlineRecord], covered_dates: &[&str]) -> Option<String> {
	if deadline.kind.as_ref() == "interview" {
		return None;
	}
	if deadline.kind.as_ref() == "exam" {
		let latest_prev = others.iter().filter(|o| o.id != deadline.id && o.kind.as_ref() == "exam" && o.date < deadline.date).map(|o| o.date.as_str()).max();
		return Some(latest_prev.unwrap_or("").to_owned());
	}
	covered_dates.iter().min().map(|s| (*s).to_owned())
}

/// Groups a deadline's files into weeks/days, unincluded study days before it, and left-out days.
pub(crate) fn deadline_material(
	files: &[SpaceFile],
	deadline: &SpaceDeadlineRecord,
	all_deadlines: &[SpaceDeadlineRecord],
	coverage: &HashMap<SharedString, FileCoverage>,
) -> DeadlineMaterial {
	let covered: HashSet<&str> = deadline.file_ids.iter().map(SharedString::as_ref).collect();
	let left_out_set: HashSet<&str> = deadline.left_out_ids.iter().map(SharedString::as_ref).collect();
	let shown: Vec<&SpaceFile> = files.iter().filter(|f| covered.contains(f.id.as_ref())).collect();
	let days = days_of(&shown);

	let first_date = files.iter().filter(|f| f.kind == FileKind::Study).filter_map(|f| date_in_name(&f.name)).min();
	let mut weeks: Vec<MaterialWeek> = Vec::new();
	for day in days.iter().filter(|d| d.date.is_some()) {
		let number = match (first_date.as_deref(), day.date.as_deref()) {
			(Some(first), Some(cur)) => {
				let diff = days_between(first, cur);
				((diff.max(0) / 7) + 1) as usize
			}
			_ => 1,
		};
		if let Some(last) = weeks.last_mut()
			&& last.number == number
		{
			last.days.push(day.clone());
		} else {
			weeks.push(MaterialWeek { number, days: vec![day.clone()] });
		}
	}

	let covered_dates: Vec<&str> = days.iter().filter_map(|d| d.date.as_deref()).collect();
	let from = check_from(deadline, all_deadlines, &covered_dates);
	let candidates: Vec<&SpaceFile> = match from {
		None => Vec::new(),
		Some(_) if covered.is_empty() => Vec::new(),
		Some(from_date) => files
			.iter()
			.filter(|f| {
				if f.kind != FileKind::Study || covered.contains(f.id.as_ref()) || left_out_set.contains(f.id.as_ref()) {
					return false;
				}
				let Some(date) = date_in_name(&f.name) else { return false };
				date < deadline.date && if deadline.kind.as_ref() == "exam" { date > from_date } else { date >= from_date }
			})
			.collect(),
	};
	let left_out_files: Vec<&SpaceFile> = files.iter().filter(|f| left_out_set.contains(f.id.as_ref())).collect();

	DeadlineMaterial {
		weeks,
		undated: days.iter().filter(|d| d.date.is_none()).cloned().collect(),
		not_included: days_of(&candidates),
		left_out: days_of(&left_out_files),
		day_count: covered_dates.len(),
		files: shown.len(),
		reading: shown.iter().filter(|f| file_day_state(f) == DayState::Reading).count(),
		failed: shown.iter().filter(|f| file_day_state(f) == DayState::Failed).count(),
		facts: shown.iter().map(|f| coverage.get(&f.id).map_or(0, |c| c.facts)).sum(),
	}
}

/// "3 days, 5 files, 1 still being read".
pub(crate) fn material_summary(m: &DeadlineMaterial) -> String {
	let plural = |n: usize, one: &str| if n == 1 { format!("{n} {one}") } else { format!("{n} {one}s") };
	let mut parts = Vec::new();
	if m.day_count > 0 {
		parts.push(plural(m.day_count, "day"));
	}
	parts.push(plural(m.files, "file"));
	if m.reading > 0 {
		parts.push(format!("{} still being read", m.reading));
	}
	if m.failed > 0 {
		parts.push(format!("{} couldn't be read", m.failed));
	}
	parts.join(", ")
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::files::parse_space_file;

	#[test]
	fn groups_dated_files_and_detects_unincluded_days_before_exam() {
		let files = vec![
			parse_space_file(&json!({ "id": "f1", "name": "2026-10-05 Intro and Counting (lecture slides).pdf", "kind": "study", "status": "ready" })),
			parse_space_file(&json!({ "id": "f2", "name": "2026-10-05 Intro and Counting (transcript).txt", "kind": "study", "status": "ready" })),
			parse_space_file(&json!({ "id": "f3", "name": "2026-10-12 Conditional Probability.pdf", "kind": "study", "status": "ready" })),
			parse_space_file(&json!({ "id": "f4", "name": "2026-10-14 Review Sheet.pdf", "kind": "study", "status": "ready" })),
		];
		let deadline = SpaceDeadlineRecord {
			id: "d1".into(),
			kind: "exam".into(),
			name: "Midterm 1".into(),
			date: "2026-10-20".to_owned(),
			time: None,
			due_ms: None,
			file_ids: vec!["f1".into(), "f2".into()],
			left_out_ids: vec!["f4".into()],
			source: None,
			assignment_file_id: None,
			about_file_id: None,
			done: false,
			problems: Vec::new(),
		};
		let mat = deadline_material(&files, &deadline, std::slice::from_ref(&deadline), &HashMap::new());
		assert_eq!(mat.day_count, 1);
		assert_eq!(mat.files, 2);
		assert_eq!(mat.weeks.len(), 1);
		assert_eq!(mat.weeks[0].days[0].title, "Intro and Counting");
		assert_eq!(mat.weeks[0].days[0].parts, vec!["lecture slides", "transcript"]);
		assert_eq!(mat.not_included.len(), 1);
		assert_eq!(mat.not_included[0].file_ids, vec![SharedString::from("f3")]);
		assert_eq!(mat.left_out.len(), 1);
		assert_eq!(material_summary(&mat), "1 day, 2 files");
	}
}
