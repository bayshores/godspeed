//! Passage snippets for search results: show whole passages up to 800 characters, otherwise a
//! 600-character window centered on the rarest matching whole query word (skipping common stop
//! words) and sliced on UTF-8 character boundaries.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use gs_base::re::collapse_spaces;
use gs_base::text::{composed, is_unspaced, split_word_break, trim};

/// Passages up to this length (in Unicode characters) are shown in full without ellipsis.
const WHOLE_PASSAGE_MAX_CHARS: usize = 800;
/// Window length (in Unicode characters) shown around the best match for longer passages.
const SNIPPET_WINDOW_CHARS: usize = 600;
/// Maximum characters a clipped edge may shift to avoid splitting a word in half.
const BOUNDARY_SNAP_CHARS: usize = 20;

/// Common English function words skipped when anchoring snippets and matching file names.
/// Kept strictly sorted for binary search.
const STOP_WORDS: &[&str] = &[
	"a", "about", "all", "am", "an", "and", "any", "are", "as", "at", "be", "been", "being", "but", "by", "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "he", "her", "here", "hers", "him", "his", "how", "i", "if", "in", "into", "is", "it", "its", "just", "may", "me", "might", "more", "most", "must", "my", "no", "not", "of", "on", "or", "our", "out", "she", "should", "so", "some", "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this", "those", "to", "too", "up", "us", "very", "was", "we", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with", "would", "you", "your",
];

/// True when `word` (already lowercased) is a common stop word.
pub(crate) fn is_stop_word(word: &str) -> bool {
	STOP_WORDS.binary_search(&word).is_ok()
}

fn is_token_char(ch: char) -> bool {
	// Keep math and code symbols attached (C++, n+1), but not the marks `keyword::without_marks` takes out.
	ch.is_alphanumeric() || matches!(ch, '+' | '±' | '×' | '÷' | '≤' | '≥' | '≠' | '≈' | '∑' | '∫' | '√' | '∞')
}

/// Whole words in `text` as `(start_char, end_char, lowercased_word)`, split as the keyword index
/// splits them, whose counts are looked up by these words: math and code symbols (`+`, `≤`) stay
/// attached, and each character of a language with no space between words is its own word. Character indices refer to `text` itself, so Unicode case expansion (such as `İ`) never shifts
/// slice positions.
fn word_spans(text: &str) -> Vec<(usize, usize, String)> {
	let mut out = Vec::new();
	let mut start: Option<(usize, usize)> = None;
	let mut total_chars = 0;
	for (char_idx, (byte_idx, ch)) in text.char_indices().enumerate() {
		total_chars = char_idx + 1;
		let alone = is_unspaced(ch);
		if (alone || !is_token_char(ch))
			&& let Some((s_char, s_byte)) = start.take()
		{
			out.push((s_char, char_idx, text[s_byte..byte_idx].to_lowercase()));
		}
		if alone {
			out.push((char_idx, char_idx + 1, ch.to_string()));
		} else if is_token_char(ch) && start.is_none() {
			start = Some((char_idx, byte_idx));
		}
	}
	if let Some((s_char, s_byte)) = start {
		out.push((s_char, total_chars, text[s_byte..].to_lowercase()));
	}
	out
}

/// The words `flat` holds split at a line end, whole, each over both its halves in `words`: the
/// keyword index finds them whole. `flat` holds a space for each line end, so a space counts as one.
fn split_words(flat: &str, words: &[(usize, usize, String)]) -> Vec<(usize, usize, String)> {
	let chars: Vec<char> = flat.chars().map(|ch| if ch == ' ' { '\n' } else { ch }).collect();
	words
		.windows(2)
		.filter_map(|pair| {
			let [(start, half, first), (_, end, second)] = pair else { return None };
			split_word_break(chars[..*half].last().copied(), chars[*half..].iter().copied()).map(|_| (*start, *end, format!("{first}{second}")))
		})
		.collect()
}

/// Distinct lowercased whole words from a query, in order of first appearance.
fn query_terms(query: &str) -> Vec<String> {
	let mut seen = HashSet::new();
	let mut terms = Vec::new();
	for (_, _, word) in word_spans(query) {
		if seen.insert(word.clone()) {
			terms.push(word);
		}
	}
	terms
}

/// Best whole-word match `(start_char, end_char)` in `flat` for `query`, preferring non-stop words
/// and breaking ties by lowest corpus frequency, lowest in-passage count, longest word, then
/// earliest position. Returns None when no target word matches so the snippet starts at char 0.
fn best_anchor(flat: &str, query: &str, doc_freq: impl Fn(&str) -> Option<usize>) -> Option<(usize, usize)> {
	let terms = query_terms(query);
	if terms.is_empty() {
		return None;
	}
	let content: Vec<&str> = terms.iter().map(String::as_str).filter(|w| !is_stop_word(w)).collect();
	let targets: HashSet<&str> = if content.is_empty() { terms.iter().map(String::as_str).collect() } else { content.into_iter().collect() };
	let mut matches: HashMap<String, (usize, usize, usize)> = HashMap::new();
	let words = word_spans(flat);
	let split = split_words(flat, &words);
	for (start, end, word) in words.into_iter().chain(split) {
		if !targets.contains(word.as_str()) {
			continue;
		}
		matches.entry(word).and_modify(|entry| entry.2 += 1).or_insert((start, end, 1));
	}
	matches
		.into_iter()
		.min_by_key(|(word, (start, _, count))| (doc_freq(word).unwrap_or(usize::MAX), *count, Reverse(word.chars().count()), *start))
		.map(|(_, (start, end, _))| (start, end))
}

fn is_space_at(flat: &str, offsets: &[usize], char_idx: usize) -> bool {
	offsets
		.get(char_idx)
		.zip(offsets.get(char_idx + 1))
		.and_then(|(&a, &b)| flat.get(a..b))
		.and_then(|s| s.chars().next())
		.is_some_and(char::is_whitespace)
}

/// `text` in one form, however it keeps its accents and hides its hyphenation points.
fn plain_form(text: &str) -> String {
	composed(text).replace('\u{ad}', "")
}

/// Whitespace-collapsed passage text: the whole passage up to 800 characters, otherwise a
/// 600-character window centered on the rarest whole-word query match.
pub(crate) fn snippet_of(raw: &str, query: &str, doc_freq: impl Fn(&str) -> Option<usize>) -> String {
	let collapsed = collapse_spaces(&plain_form(raw));
	let flat = trim(&collapsed);
	let mut offsets: Vec<usize> = flat.char_indices().map(|(byte_idx, _)| byte_idx).collect();
	offsets.push(flat.len());
	let len = offsets.len() - 1;
	if len <= WHOLE_PASSAGE_MAX_CHARS {
		return flat.to_owned();
	}
	let anchor = best_anchor(flat, &plain_form(query), doc_freq);
	let (mut start, mut end) = match anchor {
		Some((m_start, m_end)) => {
			let center = m_start + (m_end - m_start) / 2;
			let start = center.saturating_sub(SNIPPET_WINDOW_CHARS / 2).min(len - SNIPPET_WINDOW_CHARS);
			(start, start + SNIPPET_WINDOW_CHARS)
		}
		None => (0, SNIPPET_WINDOW_CHARS),
	};
	if start > 0 && !is_space_at(flat, &offsets, start - 1) && !is_space_at(flat, &offsets, start) {
		let ceil = (start + BOUNDARY_SNAP_CHARS).min(anchor.map_or(end, |(m_start, _)| m_start.max(start))).min(end);
		if let Some(space) = (start..ceil).find(|&i| is_space_at(flat, &offsets, i)) {
			start = space + 1;
		}
	}
	if end < len && !is_space_at(flat, &offsets, end - 1) && !is_space_at(flat, &offsets, end) {
		let floor = end.saturating_sub(BOUNDARY_SNAP_CHARS).max(anchor.map_or(start, |(_, m_end)| m_end.min(end))).max(start);
		if let Some(space) = (floor..end).rev().find(|&i| is_space_at(flat, &offsets, i)) {
			end = space;
		}
	}
	let slice = offsets.get(start).zip(offsets.get(end)).and_then(|(&a, &b)| flat.get(a..b)).unwrap_or_default();
	format!("{}{}{}", if start > 0 { "…" } else { "" }, trim(slice), if end < len { "…" } else { "" })
}

#[cfg(test)]
mod tests {
	use gs_core::messages::quote_find::check_quote;

	use super::*;

	fn plain(text: &str, query: &str) -> String {
		snippet_of(text, query, |_| None)
	}

	#[test]
	fn stop_words_are_strictly_sorted() {
		for pair in STOP_WORDS.windows(2) {
			assert!(pair[0] < pair[1], "stop words out of order: {} >= {}", pair[0], pair[1]);
		}
	}

	#[test]
	fn whole_passage_returned_up_to_800_chars_and_windowed_at_600_above() {
		assert_eq!(plain("  short\n\ttext ", "x"), "short text");
		let exact_800 = "a".repeat(800);
		assert_eq!(plain(&exact_800, "missing"), exact_800);
		let over_800 = format!("{} target {}", "lead ".repeat(120), "tail ".repeat(120));
		assert!(over_800.chars().count() > 800);
		let windowed = plain(&over_800, "target");
		assert!(windowed.starts_with('…') && windowed.ends_with('…'), "{windowed}");
		assert!(windowed.contains("target"), "{windowed}");
		let body_chars = windowed.trim_matches('…').chars().count();
		assert!((550..=600).contains(&body_chars), "expected ~600 chars, got {body_chars}");
	}

	#[test]
	fn words_copied_from_a_snippet_are_found_in_the_raw_passage() {
		let raw = "Un cafe\u{301} noir,\nalgo\u{ad}rithm design";
		let shown = plain(raw, "missing");
		assert_eq!(shown, "Un caf\u{e9} noir, algorithm design");
		assert_eq!(check_quote(raw, &shown), Ok((0, gs_base::text::len16(raw))));
	}

	#[test]
	fn whole_word_anchor_skips_stop_words_and_substrings() {
		let passage = format!(
			"There is plenty of background here, and there are finally several topics before the exam. {} The final covers induction, recurrences, and graphs in full detail. {}",
			"context word ".repeat(45),
			"closing detail ".repeat(45),
		);
		assert!(passage.chars().count() > 800);
		let s = plain(&passage, "what is on the final");
		assert!(s.contains("The final covers induction"), "expected anchor on whole word 'final': {s}");
		assert!(!s.starts_with("There is plenty"), "must not anchor on 'the' inside 'there': {s}");
		assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
	}

	#[test]
	fn rarer_query_word_wins_by_corpus_frequency_and_passage_rarity() {
		let passage = format!(
			"Recurrence relations appear early. {} Later we prove the master theorem cleanly. {}",
			"filler text ".repeat(55),
			"more notes ".repeat(55),
		);
		let by_corpus = snippet_of(&passage, "recurrence master", |w| match w {
			"recurrence" => Some(40),
			"master" => Some(2),
			_ => None,
		});
		assert!(by_corpus.contains("master theorem"), "rarer corpus word should anchor: {by_corpus}");
		assert!(!by_corpus.starts_with("Recurrence relations"), "{by_corpus}");

		// Without corpus counts, a word appearing once in the passage beats one repeated often.
		let repeated = format!("{} {} unique_lemma {}", "common ".repeat(10), "filler ".repeat(100), "tail ".repeat(100));
		let by_local = plain(&repeated, "common unique_lemma");
		assert!(by_local.contains("unique_lemma"), "{by_local}");
	}

	#[test]
	fn missing_content_word_falls_back_to_start_instead_of_stop_words() {
		let passage = format!("Opening summary of the lecture. {} the final paragraph has the word the. {}", "body ".repeat(140), "end ".repeat(100));
		let s = plain(&passage, "what is on the quantum");
		assert!(s.starts_with("Opening summary"), "must not jump to stop word 'the': {s}");
	}

	#[test]
	fn a_word_the_index_finds_is_shown_however_it_is_written() {
		let far = |word: &str| format!("Opening. {}{word}{}", "filler ".repeat(100), " tail".repeat(100));
		let chinese = format!("开始。{}光合作用{}", "的是在有".repeat(200), "的是在有".repeat(200));
		assert!(plain(&chinese, "光合").contains("光合作用"), "each character is a word");
		assert!(plain(&far("re\u{301}visions"), "r\u{e9}visions").contains("r\u{e9}visions"), "a separate accent");
		assert!(plain(&far("algo\u{ad}rithm"), "algorithm").contains("algorithm"), "a hyphenation point");
		assert!(plain(&far("representa-\ntion"), "representation").contains("representa- tion"), "a word split at a line end");
	}

	#[test]
	fn utf8_boundaries_and_unicode_case_expansion_never_panic() {
		let passage = format!(
			"İstanbul café naïve {} 蛋白质由核糖体合成 😀😀😀 target 😀😀😀 {}",
			"İ ".repeat(300),
			"文字 ".repeat(200),
		);
		let s = plain(&passage, "target");
		assert!(s.contains("target") && s.contains("😀"), "{s}");
		let turkish = plain(&passage, "İstanbul");
		assert!(turkish.contains("İstanbul"), "{turkish}");
		let solid = "😀".repeat(900);
		let cut = plain(&solid, "missing");
		assert_eq!(cut.trim_matches('…').chars().count(), 600);
		// Multi-byte emoji and CJK landing right on the clipped start and end boundaries.
		let boundary = format!("{}{}{}{}{}", "😀".repeat(150), "核".repeat(250), " pivot ", "😀".repeat(296), "核".repeat(200));
		let b_cut = plain(&boundary, "pivot");
		assert!(b_cut.starts_with('…') && b_cut.ends_with('…') && b_cut.contains("pivot"), "{b_cut}");
	}

	#[test]
	fn boundary_lengths_799_800_801_stop_word_queries_and_symbol_tokens() {
		// Exact lengths 799, 800, 801 with the matched whole word starting at char 795.
		let pad = format!("ab {}", "a ".repeat(396)); // 795 chars ending with a space
		assert_eq!(pad.chars().count(), 795);
		let p799 = format!("{pad}tail"); // 799 chars
		let p800 = format!("{pad}final"); // 800 chars
		let p801 = format!("{pad}finals"); // 801 chars
		assert_eq!((p799.chars().count(), p800.chars().count(), p801.chars().count()), (799, 800, 801));
		assert_eq!(plain(&p799, "tail"), p799);
		assert_eq!(plain(&p800, "final"), p800);
		let s801 = plain(&p801, "finals");
		assert!(s801.starts_with('…') && !s801.ends_with('…') && s801.ends_with("finals"), "{s801}");

		// 100% stop-word query stays safe and anchors on a whole stop word without matching substrings.
		let stop_passage = format!("There are many notes here. {} What is on the board? {}", "filler ".repeat(110), "more ".repeat(100));
		let stop_snip = plain(&stop_passage, "what is on the");
		assert!(stop_snip.contains("What is on the board"), "{stop_snip}");

		// Words with math and code symbols anchor the snippet.
		let sym_passage = format!(
			"Intro to C and loops. {} In C++ templates, we bound b^d using (n+1) steps. {}",
			"background ".repeat(65),
			"closing ".repeat(65),
		);
		for q in ["C++", "b^d", "(n+1)"] {
			let sym_snip = plain(&sym_passage, q);
			assert!(sym_snip.contains("C++ templates, we bound b^d using (n+1) steps"), "query {q}: {sym_snip}");
			assert!(!sym_snip.starts_with("Intro to C"), "query {q} must not anchor on plain 'C': {sym_snip}");
		}
		// LaTeX `$` and markdown backticks stay delimiters so words inside `$final$` or `` `final` `` still anchor.
		let delim_passage = format!("Intro text. {} See $final$ and `recurrence` here. {}", "padding ".repeat(90), "tail ".repeat(90));
		assert!(plain(&delim_passage, "final").contains("$final$"));
		assert!(plain(&delim_passage, "recurrence").contains("`recurrence`"));
	}
}
