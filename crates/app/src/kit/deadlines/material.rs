//! Pure "What's on it" material helpers for the Deadline detail page: finds unincluded study days
//! before the deadline, lists left-out days, and counts still-reading covered files.

use std::collections::{BTreeMap, HashSet};

use gpui_kit::SharedString;
use gs_core::spaces::file_series::date_in_name;
use gs_core::spaces::file_state::{FileKind, FileStatus};

use crate::records::deadlines_page::SpaceDeadlineRecord;
use crate::records::files::SpaceFile;

/// One space day (all files dated that day) or one undated file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MaterialDay {
	pub(crate) key: SharedString,
	pub(crate) date: Option<String>,
	pub(crate) title: String,
	pub(crate) file_ids: Vec<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeadlineMaterial {
	pub(crate) not_included: Vec<MaterialDay>,
	pub(crate) left_out: Vec<MaterialDay>,
	pub(crate) reading: usize,
}

const PART_WORDS: &[&str] = &["transcript", "slides", "notes", "annotated", "recording", "handout", "worksheet", "solutions", "discussion"];
const GENERIC_WORDS: &[&str] = &["lecture", "week", "day", "class", "evening", "morning", "section", "lab", "and", "the", "of"];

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

fn day_title(files: &[&SpaceFile]) -> String {
	let titles: Vec<String> = files
		.iter()
		.map(|f| {
			let cleaned = strip_parens(&plain_stem(&f.name));
			if cleaned.is_empty() { f.name.to_string() } else { cleaned }
		})
		.collect();
	titles
		.into_iter()
		.max_by(|a, b| topic_word_count(a).cmp(&topic_word_count(b)).then_with(|| a.len().cmp(&b.len())))
		.unwrap_or_default()
}

fn build_day(key: SharedString, date: Option<String>, files: &[&SpaceFile]) -> MaterialDay {
	MaterialDay {
		key,
		date,
		title: day_title(files),
		file_ids: files.iter().map(|f| f.id.clone()).collect(),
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

/// Computes unincluded study days before the deadline, left-out days, and still-reading count.
pub(crate) fn deadline_material(
	files: &[SpaceFile],
	deadline: &SpaceDeadlineRecord,
	all_deadlines: &[SpaceDeadlineRecord],
) -> DeadlineMaterial {
	let covered: HashSet<&str> = deadline.file_ids.iter().map(SharedString::as_ref).collect();
	let left_out_set: HashSet<&str> = deadline.left_out_ids.iter().map(SharedString::as_ref).collect();
	let shown: Vec<&SpaceFile> = files.iter().filter(|f| covered.contains(f.id.as_ref())).collect();
	let days = days_of(&shown);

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
		not_included: days_of(&candidates),
		left_out: days_of(&left_out_files),
		reading: shown.iter().filter(|f| matches!(f.status, FileStatus::Pending | FileStatus::Extracting)).count(),
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::files::parse_space_file;

	#[test]
	fn detects_unincluded_days_left_out_days_and_reading_count() {
		let files = vec![
			parse_space_file(&json!({ "id": "f1", "name": "2026-10-05 Intro and Counting (lecture slides).pdf", "kind": "study", "status": "ready" })),
			parse_space_file(&json!({ "id": "f2", "name": "2026-10-05 Intro and Counting (transcript).txt", "kind": "study", "status": "extracting" })),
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
		let mat = deadline_material(&files, &deadline, std::slice::from_ref(&deadline));
		assert_eq!(mat.reading, 1);
		assert_eq!(mat.not_included.len(), 1);
		assert_eq!(mat.not_included[0].title, "Conditional Probability");
		assert_eq!(mat.not_included[0].file_ids, vec![SharedString::from("f3")]);
		assert_eq!(mat.left_out.len(), 1);
		assert_eq!(mat.left_out[0].file_ids, vec![SharedString::from("f4")]);
	}
}
