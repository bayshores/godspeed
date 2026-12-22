//! Find in the chat: every place a word shows in a text as drawn, and how words drawn outside the
//! teacher's text light them.

use std::ops::Range;

use gpui_kit::{App, HighlightStyle, SharedString};

use super::band::find_tone;
use crate::look::ActiveLook as _;

/// The byte ranges where `word` shows in `text`, ignoring the case of letters, without overlaps.
/// Each range starts and ends on a whole character.
pub(crate) fn places(text: &str, word: &str) -> Vec<Range<usize>> {
	let mut found = Vec::new();
	if word.is_empty() {
		return found;
	}
	let folded: Vec<char> = word.chars().flat_map(without_case).collect();
	// The lights are looked up while drawing, so plain ASCII is compared as bytes, which is quicker.
	let is_ascii = text.is_ascii() && word.is_ascii();
	let mut at = 0;
	while at < text.len() {
		let len = if is_ascii {
			text.as_bytes().get(at..at + word.len()).filter(|part| part.eq_ignore_ascii_case(word.as_bytes())).map(<[u8]>::len)
		} else {
			matched_len(&text[at..], &folded)
		};
		if let Some(len) = len {
			found.push(at..at + len);
		}
		at += len.unwrap_or_else(|| text[at..].chars().next().map_or(1, char::len_utf8));
	}
	found
}

/// How many bytes at the start of `rest` read as `folded`, a word without its case. A character
/// that is several without its case matches with all of them or not at all.
fn matched_len(rest: &str, folded: &[char]) -> Option<usize> {
	let mut left = folded;
	for (at, c) in rest.char_indices() {
		if left.is_empty() {
			return Some(at);
		}
		for c in without_case(c) {
			left = left.strip_prefix(&[c])?;
		}
	}
	left.is_empty().then_some(rest.len())
}

/// `c` in lowercase. The Greek sigma that ends a word counts as the other small one, since one
/// capital stands for both.
fn without_case(c: char) -> impl Iterator<Item = char> {
	c.to_lowercase().map(|c| if c == 'ς' { 'σ' } else { c })
}

/// How Find lights each of a block's words: the ranges it marks in them and how.
pub(crate) type Lights = Vec<Vec<(Range<usize>, HighlightStyle)>>;

/// How Find lights `word` in words drawn outside the teacher's text, as a passage lights it: each
/// of `words`' places, counted in order across them all, the one numbered `shown` strongly and in
/// full words, since some of these words are quiet ones that would not read on the stronger tone.
pub(crate) fn lights(words: &[SharedString], word: &str, shown: Option<usize>, cx: &App) -> Lights {
	let mut place = 0;
	words
		.iter()
		.map(|text| {
			places(text, word)
				.into_iter()
				.map(|range| {
					let is_shown = Some(place) == shown;
					place += 1;
					(range, HighlightStyle { background_color: Some(find_tone(is_shown, cx)), color: is_shown.then(|| cx.look().tokens.text.max), ..HighlightStyle::default() })
				})
				.collect()
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_place_is_found_whatever_its_case() {
		assert_eq!(places("Sum the sum. SUM!", "sum"), [0..3, 8..11, 13..16]);
		assert!(places("sum", "summary").is_empty());
	}

	#[test]
	fn the_case_of_letters_outside_english_is_ignored_too() {
		assert_eq!(places("Энтропия растёт, энтропия!", "энтропия"), [0..16, 31..47]);
		assert_eq!(places("École", "école"), vec![0..6]);
		assert_eq!(places("école", "ÉCOLE"), vec![0..6]);
		assert_eq!(places("Ωμέγα", "ωμέγα"), vec![0..10]);
		assert_eq!(places("ΛΟΓΟΣ λόγος", "λογος"), vec![0..10]);
		assert_eq!(places("ééé", "éé"), vec![0..4], "places overlap");
	}

	#[test]
	fn a_letter_longer_without_its_case_matches_whole_or_not_at_all() {
		// The Turkish dotted capital I is an i and a dot above in lowercase.
		assert!(places("aİb", "i").is_empty());
		assert!(places("aİb", "ai").is_empty());
		assert_eq!(places("aİb", "İ"), vec![1..3]);
		assert_eq!(places("aİb", "i\u{307}b"), vec![1..4]);
	}

	#[test]
	fn places_do_not_overlap_and_an_empty_word_finds_nothing() {
		assert_eq!(places("aaaa", "aa"), [0..2, 2..4]);
		assert!(places("text", "").is_empty());
	}

	#[test]
	fn a_word_beside_wide_characters_is_found_at_its_byte_offset() {
		let found = places("中文 sum 中文", "sum");
		assert_eq!((found.len(), found.first()), (1, Some(&(7..10))));
	}
}
