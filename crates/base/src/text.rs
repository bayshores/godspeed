//! JavaScript string semantics on Rust strings. `String.length`, `slice`, `substring` and
//! `lastIndexOf` count UTF-16 units, so an emoji is 2 and a cut may split it (the halves become
//! stand-ins, see gs_json::lone). `trim` uses JavaScript's whitespace set.

use std::cmp::Ordering;

use gs_json::lone;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{canonical_combining_class, compose};

use crate::re::collapse_spaces;

/// The words with their first letter made a capital: "tomorrow" becomes "Tomorrow".
pub fn capitalized(words: &str) -> String {
	let mut letters = words.chars();
	letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// `s` with each accent joined to its letter (Unicode's composed form, NFC). A file name often keeps
/// "é" as an "e" and a separate accent, which looks the same but is other text, so a name is compared
/// with a name or a typed word in this form.
pub fn composed(s: &str) -> String {
	s.nfc().collect()
}

/// Whether two names are the same to a reader: in any case, in every language, and however each
/// keeps its accents.
pub fn same_name(a: &str, b: &str) -> bool {
	composed(a).to_lowercase() == composed(b).to_lowercase()
}

/// A curly quotation mark or apostrophe, or a prime, as the straight one a keyboard types. Every other
/// character as it is.
pub fn straight_quote(c: char) -> char {
	match c {
		'\u{2018}'..='\u{201b}' | '\u{2032}' => '\'',
		'\u{201c}'..='\u{201f}' | '\u{2033}' => '"',
		c => c,
	}
}

/// `s` as typed words are looked for in it: in lowercase, however it keeps its accents, and with
/// straight quotes. Only for a search: two names that differ in a quote are two names (`same_name`).
pub fn searched(s: &str) -> String {
	composed(s).to_lowercase().chars().map(straight_quote).collect()
}

/// The ordinary characters for U+2E80 to U+2EF3, in that order. A "-" stands where there is none.
const SUPPLEMENT_RADICALS: &str = "-厂乛乚乙亻冂𠘨刀刂卜㔾小小兀尣尢𡯂巳幺彑彐忄心扌攵-旡日月歺母民氵氺灬爫爫丬牛犭王𤴔目示礻𥫗糹纟罓罒㓁冗𦉫羊𦍌𦍋耂肀聿肉𦥑艹艹艹虎衤覀西见角𧢲讠贝𧾷车辶辶辶邑钅長镸长门𨸏阝雨青韦页风飞食𩙿飠饣𩠐马骨鬼鱼鸟卤麦黄黾斉齐歯齿竜龙龜亀龟";

/// The ordinary Chinese character for one that stands for a radical, a part of characters, and
/// looks the same: U+2F47 is drawn like 日. Some PDFs hold the radical where the page shows the
/// ordinary character. None for every other character.
pub fn ordinary_character(radical: char) -> Option<char> {
	match radical {
		'\u{2e80}'..='\u{2ef3}' => SUPPLEMENT_RADICALS.chars().nth(radical as usize - 0x2e80).filter(|&ordinary| ordinary != '-'),
		'\u{2f00}'..='\u{2fd5}' => std::iter::once(radical).nfkc().next(),
		_ => None,
	}
}

/// How many characters at the start of `from` make up its first letter: one, and the accents or the
/// parts of a Korean syllable after it. `composed` gives the same text letter by letter as at once.
pub fn letter_length(from: impl IntoIterator<Item = char>) -> usize {
	let mut from = from.into_iter();
	let Some(mut last) = from.next() else { return 0 };
	let more = from.take_while(|&c| {
		let joined = compose(last, c);
		last = joined.unwrap_or(c);
		joined.is_some() || canonical_combining_class(c) != 0
	});
	1 + more.count()
}

/// Whether `ch` belongs to Chinese, Japanese, Thai, Lao, Burmese or Khmer, which put no space between
/// words. Korean does.
pub fn is_unspaced(ch: char) -> bool {
	matches!(ch,
		// Thai letters, vowels and digits.
		'\u{e01}'..='\u{e3a}' | '\u{e40}'..='\u{e5b}'
		// Lao.
		| '\u{e80}'..='\u{eff}'
		// Burmese, without its two sentence marks and the four signs after them.
		| '\u{1000}'..='\u{1049}' | '\u{1050}'..='\u{109f}' | '\u{a9e0}'..='\u{a9ff}' | '\u{aa60}'..='\u{aa7f}'
		// Khmer, without its sentence marks.
		| '\u{1780}'..='\u{17d3}' | '\u{17d7}' | '\u{17dc}'..='\u{17e9}'
		// Hiragana and Katakana, half-width ones too.
		| '\u{3041}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}'
		// Chinese characters, and the radicals that look like them.
		| '\u{2e80}'..='\u{2fd5}' | '\u{3005}' | '\u{3007}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// UTF-16 units of one char: 2 above U+FFFF, 1 for a stand-in (it is one lone unit).
fn units(c: char) -> usize {
	if lone::unit_of(c).is_some() { 1 } else { c.len_utf16() }
}

/// `a < b` and the default `sort()` order of JS strings. It differs from Rust's byte order for
/// characters above U+FFFF, which sort between U+D7FF and U+E000 in UTF-16.
pub fn cmp16(a: &str, b: &str) -> Ordering {
	if a.is_ascii() && b.is_ascii() { a.cmp(b) } else { lone::to_utf16(a).cmp(&lone::to_utf16(b)) }
}

/// `s.length`.
pub fn len16(s: &str) -> usize {
	s.chars().map(units).sum()
}

/// A relative index as `slice` takes it: negative counts from the end, then clamped to 0..=len.
fn relative(i: i64, len: usize) -> usize {
	if i < 0 { len.saturating_sub(i.unsigned_abs() as usize) } else { (i as usize).min(len) }
}

/// `s.slice(start, end)`; `end` None is "to the end".
pub fn slice16(s: &str, start: i64, end: Option<i64>) -> String {
	let u = lone::to_utf16(s);
	let from = relative(start, u.len());
	let to = end.map_or(u.len(), |e| relative(e, u.len()));
	if from >= to { String::new() } else { lone::from_utf16(&u[from..to]) }
}

/// The first `max` UTF-16 units of `s`, for words that are shown: an emoji the cut would split is left
/// out whole, where `slice16` keeps its first half.
pub fn cut16(s: &str, max: usize) -> String {
	let mut cut = slice16(s, 0, Some(max as i64));
	if cut.chars().next_back().and_then(lone::unit_of).is_some_and(|half| half < 0xDC00) {
		cut.pop();
	}
	cut
}

/// `s.lastIndexOf(needle)` in UTF-16 units; None for -1.
pub fn last_index_of16(s: &str, needle: &str) -> Option<usize> {
	let (h, n) = (lone::to_utf16(s), lone::to_utf16(needle));
	if n.len() > h.len() {
		return None;
	}
	(0..=h.len() - n.len()).rev().find(|&i| h[i..].starts_with(&n))
}

/// JavaScript's WhiteSpace and LineTerminator (what `trim` and `\s` strip). Unlike Rust's
/// `char::is_whitespace` it includes U+FEFF and excludes U+0085.
pub fn is_js_space(c: char) -> bool {
	matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// True for the marks a word split at a line end may hold: a hyphen, a soft hyphen and U+2010.
pub fn is_hyphen(c: char) -> bool {
	matches!(c, '-' | '\u{ad}' | '\u{2010}')
}

/// How many characters stand between the halves of a word split at a line end: its hyphen, the
/// line end and the spaces around it. `before` is the character before the hyphen, and `from` is
/// the text from the hyphen on. None unless a letter stands before the hyphen and a lowercase
/// letter follows the line end, since other hyphens there are the text's own (`Figure 3-`).
pub fn split_word_break(before: Option<char>, from: impl IntoIterator<Item = char>) -> Option<usize> {
	let mut from = from.into_iter();
	if !before?.is_alphabetic() || !is_hyphen(from.next()?) {
		return None;
	}
	let mut line_ended = false;
	for (length, c) in (1..).zip(from) {
		if !is_js_space(c) {
			return (line_ended && c.is_lowercase()).then_some(length);
		}
		line_ended |= c == '\n';
	}
	None
}

/// `s.trim()`.
pub fn trim(s: &str) -> &str {
	s.trim_matches(is_js_space)
}

/// `s.trimStart()`.
pub fn trim_start(s: &str) -> &str {
	s.trim_start_matches(is_js_space)
}

/// `s.trimEnd()`.
pub fn trim_end(s: &str) -> &str {
	s.trim_end_matches(is_js_space)
}

/// The words of a message, without the empty lines before them and the space after them. The first
/// of several lines keeps its indentation, which lines pasted from the middle of a program need.
pub fn trim_message(s: &str) -> &str {
	let body = trim_end(s);
	let words = trim_start(body);
	if !words.contains('\n') {
		return words;
	}
	let line = body[..body.len() - words.len()].rfind('\n').map_or(0, |end| end + 1);
	&body[line..]
}

/// `s.padStart(width, fill)` counting UTF-16 units (fill is never empty here).
pub fn pad_start(s: &str, width: usize, fill: char) -> String {
	let len = len16(s);
	let mut out = String::new();
	for _ in len..width {
		out.push(fill);
	}
	out.push_str(s);
	out
}

/// The UTF-8 bytes Node writes for a string (`Buffer.from(s)`, `fs.writeFile`, an HTTP body):
/// lone surrogates become U+FFFD.
pub fn utf8_bytes(s: &str) -> std::borrow::Cow<'_, [u8]> {
	match lone::to_well_formed(s) {
		std::borrow::Cow::Borrowed(b) => std::borrow::Cow::Borrowed(b.as_bytes()),
		std::borrow::Cow::Owned(o) => std::borrow::Cow::Owned(o.into_bytes()),
	}
}

/// `buffer.toString("utf8")` / `fs.readFileSync(f, "utf8")`: bad bytes become U+FFFD, a BOM stays.
pub fn from_utf8_lossy(bytes: &[u8]) -> String {
	String::from_utf8_lossy(bytes).into_owned()
}

/// `raw` on one line, cut to at most `max` UTF-16 units with "…".
pub fn one_line(raw: &str, max: usize) -> String {
	let spaced = collapse_spaces(raw);
	let line = trim(&spaced);
	if len16(line) <= max { line.to_owned() } else { format!("{}…", trim_end(&cut16(line, max - 1))) }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_message_of_several_lines_keeps_the_indentation_of_its_first() {
		assert_eq!(trim_message("\n  \n        total += i\n    return total\n  "), "        total += i\n    return total");
		assert_eq!(trim_message("\tx = 1\n\ty = 2"), "\tx = 1\n\ty = 2");
		assert_eq!(trim_message("  my work \n"), "my work", "one line has nothing to stand in line with");
		assert_eq!(trim_message("  \n \t"), "");
	}

	#[test]
	fn one_line_joins_the_lines_and_cuts_a_long_one() {
		assert_eq!(one_line("  why is   the sky\nblue?", 40), "why is the sky blue?");
		let cut = one_line(&"word ".repeat(20), 40);
		assert_eq!(cut.chars().count(), 40);
		assert!(cut.ends_with("word…"));
	}

	#[test]
	fn one_line_never_ends_in_half_a_character() {
		let letters = "x".repeat(38);
		for wide in ["😀", "𝑥"] {
			assert_eq!(one_line(&format!("{letters}{wide} more words"), 40), format!("{letters}…"), "{wide} across the cut");
			assert_eq!(one_line(&format!("{}{wide} more words", &letters[1..]), 40), format!("{}{wide}…", &letters[1..]), "{wide} just before the cut");
		}
	}

	#[test]
	fn composed_joins_an_accent_to_its_letter() {
		assert_eq!(composed("Re\u{301}sume\u{301}.pdf"), "R\u{e9}sum\u{e9}.pdf");
		assert_eq!(composed("\u{1112}\u{1161}\u{11ab}"), "\u{d55c}", "a Korean syllable kept as its parts");
		assert_eq!(composed("notes 3.pdf"), "notes 3.pdf");
	}

	#[test]
	fn a_name_is_the_same_in_any_case_and_however_it_keeps_its_accents() {
		for (a, b) in [("LECTURE 1.pdf", "lecture 1.pdf"), ("\u{dc}bung 3.pdf", "\u{fc}bung 3.pdf"), ("E\u{301}cole.md", "\u{e9}cole.md"), ("Лекция.pdf", "ЛЕКЦИЯ.pdf")] {
			assert!(same_name(a, b), "{a} and {b}");
		}
		assert!(!same_name("resume.pdf", "r\u{e9}sum\u{e9}.pdf"), "a letter without its accent is another letter");
	}

	#[test]
	fn a_radical_reads_as_the_ordinary_character_that_looks_the_same() {
		assert_eq!("\u{2f47}\u{2f08}\u{2f92}\u{2fd5}".chars().filter_map(ordinary_character).collect::<String>(), "日人見龠");
		assert_eq!("\u{2e81}\u{2ec4}\u{2ec5}\u{2ee2}".chars().filter_map(ordinary_character).collect::<String>(), "厂西见马");
		assert_eq!(SUPPLEMENT_RADICALS.chars().count(), 0x2ef3 - 0x2e80 + 1, "one for each character of the range");
		for radical in ['\u{2e9f}', '\u{2ef3}'] {
			assert_eq!(ordinary_character(radical), std::iter::once(radical).nfkc().next(), "the two that Unicode also folds");
		}
		for other in ['日', 'a', '²', '！', '\u{2e80}', '\u{2e9a}', '\u{2ef4}', '\u{2fd6}'] {
			assert_eq!(ordinary_character(other), None, "{other}");
		}
	}

	#[test]
	fn a_letter_takes_in_its_accents_and_the_parts_of_its_syllable() {
		let length = |text: &str| letter_length(text.chars());
		assert_eq!((length(""), length("ab"), length("e\u{301}a")), (0, 1, 2));
		assert_eq!(length("u\u{323}\u{31b}a"), 3, "two accents, whatever their order");
		assert_eq!(length("x\u{323}a"), 2, "an accent with no joined form");
		assert_eq!(length("\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}"), 3, "one Korean syllable");
		for text in ["Tru\u{31b}\u{1a1}\u{300}ng ho\u{323}c", "a\u{307}\u{323}x\u{304}\u{323}", "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}", "か\u{3099}น้ำ \u{301}"] {
			let chars: Vec<char> = text.chars().collect();
			let (mut joined, mut at) = (String::new(), 0);
			while at < chars.len() {
				let length = letter_length(chars[at..].iter().copied());
				joined += &composed(&chars[at..at + length].iter().collect::<String>());
				at += length;
			}
			assert_eq!(joined, composed(text));
		}
	}

	#[test]
	fn utf16_order_puts_astral_before_the_top_of_the_bmp() {
		assert_eq!(cmp16("\u{1F600}", "\u{FF5E}"), Ordering::Less);
		assert!("\u{1F600}" > "\u{FF5E}");
		assert_eq!(cmp16("a", "b"), Ordering::Less);
		assert_eq!(cmp16("B", "a"), Ordering::Less);
	}

	#[test]
	fn lengths_and_cuts_count_utf16_units() {
		let s = "a😀b";
		assert_eq!(len16(s), 4);
		assert_eq!(slice16(s, 0, Some(2)), "a".to_owned() + &lone::from_utf16(&[0xD83D]));
		assert_eq!(len16(&slice16(s, 0, Some(2))), 2);
		assert_eq!(slice16(s, -1, None), "b");
		assert_eq!(slice16(s, 1, Some(3)), "😀");
		assert_eq!(slice16(s, 3, Some(1)), "");
		assert_eq!(last_index_of16("abab", "ab"), Some(2));
		// Rejoined halves are one char again once paired up.
		let joined = slice16(s, 0, Some(2)) + &slice16(s, 2, None);
		assert_eq!(lone::pair_up(&joined), s);
		assert_eq!(&*utf8_bytes(&joined), s.as_bytes());
	}

	#[test]
	fn trim_uses_javascript_whitespace() {
		assert_eq!(trim("\u{feff}\u{a0} x \u{3000}\n"), "x");
		assert_eq!(trim("\u{85}x\u{85}"), "\u{85}x\u{85}");
		assert_eq!(trim_start("  x "), "x ");
		assert_eq!(trim_end("  x "), "  x");
		assert_eq!(pad_start("7", 2, '0'), "07");
	}

	#[test]
	fn a_word_is_split_only_between_a_letter_and_a_lowercase_letter() {
		let after = |before: char, from: &str| split_word_break(Some(before), from.chars());
		assert_eq!(after('u', "-\nlarization"), Some(2));
		assert_eq!(after('u', "\u{2010} \r\n  larization"), Some(6));
		assert_eq!(after('3', "-\na"), None);
		assert_eq!(after('l', "-\nKnown"), None);
		assert_eq!(after('l', "- known"), None, "no line end");
		assert_eq!(after('l', "-known"), None);
		assert_eq!(after('l', "\nknown"), None, "no hyphen");
		assert_eq!(after('l', "-\n"), None);
		assert_eq!(split_word_break(None, "-\nknown".chars()), None);
	}

	#[test]
	fn a_search_takes_a_curly_quote_for_a_straight_one_and_two_names_stay_two() {
		assert_eq!(searched("Newton\u{2019}s \u{201c}First\u{201d} Re\u{301}sume\u{301}"), "newton's \"first\" r\u{e9}sum\u{e9}");
		assert!(!same_name("Newton's.pdf", "Newton\u{2019}s.pdf"), "one of two files would take the other's place");
	}

	#[test]
	fn utf8_output_replaces_lone_halves() {
		let half = slice16("😀", 0, Some(1));
		assert_eq!(&*utf8_bytes(&half), "\u{FFFD}".as_bytes());
		assert_eq!(from_utf8_lossy(b"\xEF\xBB\xBFok\xFF"), "\u{feff}ok\u{FFFD}");
	}
}
