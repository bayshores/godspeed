//! Search: scoring, match ranges and grouping by space. Pure: typed words rank the chats, then
//! the chats group by space with the highest-ranked space first.

use std::ops::Range;

use gpui_kit::SharedString;
use gs_base::text::{composed, searched, straight_quote};
use gs_core::contracts::space::UNSORTED;
use gs_json::Json;

use crate::derive::progress::day_word;
use crate::records::spaces::Space;

/// One session's summary as `list_chats()` sends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LessonSummary {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) space_id: Option<SharedString>,
	pub(crate) updated_at: SharedString,
	/// The folder a chat begun in a terminal works in.
	pub(crate) folder: Option<SharedString>,
}

impl LessonSummary {
	pub(crate) fn from_summary(summary: &Json) -> Option<LessonSummary> {
		let id = summary["id"].as_str().filter(|id| !id.is_empty())?;
		let title = summary["title"].as_str().unwrap_or("Untitled");
		let space_id = summary["spaceId"].as_str().filter(|id| !id.is_empty()).map(SharedString::from);
		let updated_at = summary["updatedAt"].as_str().or_else(|| summary["createdAt"].as_str()).unwrap_or_default();
		let folder = summary["folder"].as_str().filter(|folder| !folder.is_empty()).map(SharedString::from);
		Some(LessonSummary { id: id.to_owned().into(), title: title.to_owned().into(), space_id, updated_at: updated_at.to_owned().into(), folder })
	}
}

/// One matched chat inside a space group, with the byte ranges of `title` that matched the query
/// and the day it was last worked in, shown at its row's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MatchedLesson {
	pub(crate) id: SharedString,
	pub(crate) title: SharedString,
	pub(crate) highlights: Vec<Range<usize>>,
	pub(crate) day: SharedString,
}

/// Matching chats grouped under their space's name, or Unsorted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchGroup {
	pub(crate) space_id: Option<SharedString>,
	pub(crate) space_name: SharedString,
	pub(crate) lessons: Vec<MatchedLesson>,
}

/// The words of `query` as a name is searched for them.
pub(crate) fn typed_words(query: &str) -> Vec<String> {
	searched(query).split_whitespace().map(str::to_owned).collect()
}

/// Scores `title` against space-separated `query` tokens:
/// exact match 100, prefix 60, substring `30 - min(index, 27)`, plus 50 when the joined query
/// appears verbatim. None when any token is missing; `Some(0)` when `query` is blank.
pub(crate) fn fuzzy_score(query: &str, title: &str) -> Option<i32> {
	let tokens = typed_words(query);
	if tokens.is_empty() {
		return Some(0);
	}
	let hay = searched(title);
	let mut total = 0_i32;
	for token in &tokens {
		if hay == *token {
			total += 100;
		} else if hay.starts_with(token.as_str()) {
			total += 60;
		} else {
			let byte_at = hay.find(token.as_str())?;
			let char_at = hay[..byte_at].chars().count().min(27) as i32;
			total += 30 - char_at;
		}
	}
	let joined = tokens.join(" ");
	if hay.contains(joined.as_str()) {
		total += 50;
	}
	Some(total)
}

/// Sorted, non-overlapping UTF-8 byte ranges in `title` matching `query`'s tokens, for drawing
/// matched words in text-1 and the rest in text-2. Empty when `query` is blank. The ranges are of
/// the title given, so it must be `composed` for an accented word to be found in it.
pub(crate) fn match_ranges(query: &str, title: &str) -> Vec<Range<usize>> {
	let tokens = typed_words(query);
	if tokens.is_empty() || title.is_empty() {
		return Vec::new();
	}
	// Map each byte offset of `lower` back to its byte offset in `title` so multi-byte or
	// length-changing case folds never slice mid-character.
	let mut lower = String::with_capacity(title.len());
	let mut map = Vec::with_capacity(title.len() + 1);
	for (orig_start, ch) in title.char_indices() {
		let orig_end = orig_start + ch.len_utf8();
		for lc in ch.to_lowercase().map(straight_quote) {
			for _ in 0..lc.len_utf8() {
				map.push((orig_start, orig_end));
			}
			lower.push(lc);
		}
	}
	let mut raw: Vec<Range<usize>> = Vec::new();
	for token in &tokens {
		let mut from = 0;
		while let Some(rel) = lower[from..].find(token.as_str()) {
			let start = from + rel;
			let end = start + token.len();
			if let (Some(&(orig_s, _)), Some(&(_, orig_e))) = (map.get(start), map.get(end.saturating_sub(1))) {
				raw.push(orig_s..orig_e);
			}
			from = end;
		}
	}
	raw.sort_by_key(|range| (range.start, range.end));
	let mut merged: Vec<Range<usize>> = Vec::new();
	for range in raw {
		if let Some(last) = merged.last_mut()
			&& range.start <= last.end
		{
			last.end = last.end.max(range.end);
		} else {
			merged.push(range);
		}
	}
	merged
}

/// Filters `lessons` by `query` (keeping scored order, ties in services' order) and groups them by
/// space in the order each space first appears among the matches, Unsorted last. `only_unsorted`
/// keeps only the chats in no space, as the Menu's Unsorted chats opens Search.
pub(crate) fn search_groups(lessons: &[LessonSummary], spaces: &[Space], (query, only_unsorted): (&str, bool), now_ms: i64) -> Vec<SearchGroup> {
	let mut scored: Vec<(i32, &LessonSummary)> = lessons
		.iter()
		.filter(|lesson| !only_unsorted || lesson.space_id.is_none())
		.filter_map(|lesson| fuzzy_score(query, &lesson.title).map(|score| (score, lesson)))
		.collect();
	if !query.trim().is_empty() {
		// Stable sort preserves the services' newest-first order on equal scores.
		scored.sort_by_key(|a| std::cmp::Reverse(a.0));
	}
	let mut groups: Vec<SearchGroup> = Vec::new();
	for (_, lesson) in scored {
		let title = composed(&lesson.title);
		let matched = MatchedLesson {
			id: lesson.id.clone(),
			highlights: match_ranges(query, &title),
			title: title.into(),
			day: day_word(&lesson.updated_at, now_ms).into(),
		};
		if let Some(group) = groups.iter_mut().find(|group| group.space_id == lesson.space_id) {
			group.lessons.push(matched);
			continue;
		}
		let space_name = match &lesson.space_id {
			None => SharedString::from(UNSORTED),
			Some(id) => spaces.iter().find(|space| &space.id == id).map_or_else(|| SharedString::from("Unknown space"), |space| space.name.clone()),
		};
		groups.push(SearchGroup { space_id: lesson.space_id.clone(), space_name, lessons: vec![matched] });
	}
	// Stable: the spaces keep their order.
	groups.sort_by_key(|group| group.space_id.is_none());
	groups
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn sample(id: &str, title: &str, space: Option<&str>) -> LessonSummary {
		LessonSummary { id: id.to_owned().into(), title: title.to_owned().into(), space_id: space.map(|s| s.to_owned().into()), updated_at: "2026-11-28T12:00:00Z".into(), folder: None }
	}

	#[test]
	fn a_chat_begun_in_a_terminal_carries_its_folder() {
		let folder_chat = LessonSummary::from_summary(&json!({ "id": "c1", "title": "Pointers", "folder": "/code/cse29" })).map(|chat| chat.folder);
		assert_eq!(folder_chat, Some(Some("/code/cse29".into())));
		let window_chat = LessonSummary::from_summary(&json!({ "id": "c2", "title": "Bayes", "folder": "" })).map(|chat| chat.folder);
		assert_eq!(window_chat, Some(None));
	}

	#[test]
	fn fuzzy_score_ranks_exact_over_prefix_over_buried_and_rewards_contiguity() {
		assert_eq!(fuzzy_score("", "Anything"), Some(0));
		assert!(fuzzy_score("bayes", "Bayes") > fuzzy_score("bayes", "Bayes' rule"));
		assert!(fuzzy_score("bayes", "Bayes' rule") > fuzzy_score("bayes", "Intro to Bayes' rule"));
		assert!(fuzzy_score("bayes rule", "Bayes rule intro") > fuzzy_score("bayes rule", "Bayes and the rule"));
		assert_eq!(fuzzy_score("missing", "Bayes' rule"), None);
	}

	#[test]
	fn search_groups_keeps_match_order_and_groups_by_space() {
		let spaces = vec![
			Space::from_summary(&json!({ "id": "s1", "name": "Probability", "color": 1 })),
			Space::from_summary(&json!({ "id": "s2", "name": "Algebra", "color": 2 })),
		];
		let lessons = vec![
			sample("c1", "Intro to Bayes", Some("s1")),
			sample("c2", "Bayes", Some("s2")),
			sample("c3", "Bayes' rule", Some("s1")),
			sample("c4", "Logarithms", None),
		];
		let groups = search_groups(&lessons, &spaces, ("bayes", false), 0);
		// Exact match "Bayes" in s2 ranks first, so Algebra comes first; inside Probability,
		// prefix "Bayes' rule" beats buried "Intro to Bayes".
		assert_eq!(groups.len(), 2);
		assert_eq!(groups[0].space_name, "Algebra");
		assert_eq!(groups[0].lessons.iter().map(|l| l.id.as_ref()).collect::<Vec<_>>(), vec!["c2"]);
		assert_eq!(groups[1].space_name, "Probability");
		assert_eq!(groups[1].lessons.iter().map(|l| l.id.as_ref()).collect::<Vec<_>>(), vec!["c3", "c1"]);
	}

	#[test]
	fn chats_in_no_space_group_last_under_unsorted_as_on_the_graph() {
		let spaces = vec![Space::from_summary(&json!({ "id": "s1", "name": "Probability", "color": 1 }))];
		let lessons = vec![sample("c1", "Bayes", None), sample("c2", "Intro to Bayes", Some("s1")), sample("c3", "Logarithms", None)];
		let groups = search_groups(&lessons, &spaces, ("", false), 0);
		assert_eq!(groups.iter().map(|g| g.space_name.as_ref()).collect::<Vec<_>>(), vec!["Probability", "Unsorted"], "Unsorted comes last though its chat ranked first");
		assert_eq!(groups[1].lessons.iter().map(|l| l.id.as_ref()).collect::<Vec<_>>(), vec!["c1", "c3"]);
		let only = search_groups(&lessons, &spaces, ("", true), 0);
		assert_eq!(only.iter().map(|g| g.space_name.as_ref()).collect::<Vec<_>>(), vec!["Unsorted"], "opened from the Menu, Search holds only the unsorted chats");
		assert_eq!(search_groups(&lessons, &spaces, ("log", true), 0)[0].lessons.iter().map(|l| l.id.as_ref()).collect::<Vec<_>>(), vec!["c3"]);
	}

	#[test]
	fn a_title_with_separate_accents_is_found_and_its_word_lit() {
		let lessons = [sample("c1", "Mes re\u{301}visions", None)];
		for typed in ["r\u{e9}visions", "re\u{301}visions"] {
			let groups = search_groups(&lessons, &[], (typed, false), 0);
			let found = &groups[0].lessons[0];
			assert_eq!((found.title.as_ref(), found.highlights.first()), ("Mes r\u{e9}visions", Some(&(4..14))));
		}
	}

	#[test]
	fn a_quote_is_found_whether_it_is_curly_or_straight() {
		assert!(fuzzy_score("newton's", "Newton\u{2019}s second law").is_some());
		assert!(fuzzy_score("newton\u{2019}s", "Newton's second law").is_some());
		assert_eq!(match_ranges("newton's", "Newton\u{2019}s second law"), vec![0..10], "the lit range covers the curly one's three bytes");
		assert_eq!(match_ranges("\"first\"", "The \u{201c}First\u{201d} law"), vec![4..15]);
	}

	#[test]
	fn match_ranges_highlights_matched_tokens_without_overlapping() {
		assert_eq!(match_ranges("bayes rule", "Intro to Bayes' rule"), vec![9..14, 16..20]);
		assert!(match_ranges("", "Anything").is_empty());
	}
}
