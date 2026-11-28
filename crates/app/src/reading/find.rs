//! Find in the teacher's text: every place a word shows in the text as drawn.

use std::ops::Range;

/// The byte ranges where `word` shows in `text`, ignoring the case of ASCII letters, without
/// overlaps.
pub(crate) fn places(text: &str, word: &str) -> Vec<Range<usize>> {
	let (hay, needle) = (text.as_bytes(), word.as_bytes());
	let mut found = Vec::new();
	if needle.is_empty() {
		return found;
	}
	let mut at = 0;
	while at + needle.len() <= hay.len() {
		// Bytes past ASCII must match exactly, so a match that starts on a character also ends on one.
		if text.is_char_boundary(at) && hay[at..at + needle.len()].eq_ignore_ascii_case(needle) {
			found.push(at..at + needle.len());
			at += needle.len();
		} else {
			at += 1;
		}
	}
	found
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_place_is_found_whatever_its_case() {
		assert_eq!(places("Sum the sum. SUM!", "sum"), [0..3, 8..11, 13..16]);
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
