//! Finding the words a source mark quotes in its passage or on its page. Matching ignores what a
//! reader can't see: spacing and line ends, a word split at a line end, hidden hyphenation points,
//! how an accent is stored, ligatures, look-alike Chinese characters and curly quotes. Offsets are
//! UTF-16 units, as the window counts them.

use gs_base::text::{composed, is_hyphen, is_js_space, is_unspaced, len16, letter_length, ordinary_character, split_word_break};
use gs_json::lone::to_utf16;

/// The longest quote, in UTF-16 units.
const QUOTE_MAX: usize = 80;

/// The fewest characters of a quote in a script that puts no space between words.
const UNSPACED_MIN: usize = 4;

/// Why a quote is not marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuoteMiss {
	/// It holds a bracket, backtick or `$`, which break the mark or open code or math.
	Unsafe,
	/// One plain word, too few characters of a script without spaces, or longer than `QUOTE_MAX`.
	Shape,
	Absent,
	Twice,
}

impl QuoteMiss {
	/// The end of the note the agent reads about a dropped quote.
	pub fn reason(self) -> &'static str {
		match self {
			QuoteMiss::Unsafe => "no [ ] backtick or $ in a quote; quote nearby plain words.",
			QuoteMiss::Shape => "a quote is 2 or more words (4 or more characters in a language with no space between words, such as Chinese or Thai), or one code expression, at most 80 characters.",
			QuoteMiss::Absent => "not in that passage. Copy the words exactly.",
			QuoteMiss::Twice => "found twice in that passage; quote a few more words.",
		}
	}
}

/// The character a unit is; half of a character that takes two is no letter, space or mark.
fn char_of(unit: u16) -> char {
	char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

fn is_word(unit: u16) -> bool {
	unit == u16::from(b'_') || char_of(unit).is_alphanumeric()
}

/// Whether a word runs on from one unit to the next. In a script without spaces no edge shows, so
/// a quote may start or end beside any of its characters.
fn word_runs_on(before: u16, after: u16) -> bool {
	[before, after].into_iter().all(|unit| is_word(unit) && !is_unspaced(char_of(unit)))
}

/// Whether a line end beside this character hides no space: a script without spaces and its marks.
fn needs_no_space(c: char) -> bool {
	is_unspaced(c) || (matches!(c, '\u{3001}'..='\u{303f}' | '\u{ff01}'..='\u{ff64}') && !c.is_alphanumeric())
}

/// What a letter reads as when matching: accents joined, ligatures spelled out, a radical as the
/// ordinary character, curly quotes straight.
fn plain(letter: &str) -> String {
	let mut out = String::new();
	for c in composed(letter).chars() {
		let spelled = match c {
			'\u{fb00}' => "ff",
			'\u{fb01}' => "fi",
			'\u{fb02}' => "fl",
			'\u{fb03}' => "ffi",
			'\u{fb04}' => "ffl",
			'\u{fb05}' | '\u{fb06}' => "st",
			'\u{2018}'..='\u{201b}' | '\u{2032}' => "'",
			'\u{201c}'..='\u{201f}' | '\u{2033}' => "\"",
			_ => {
				out.push(ordinary_character(c).unwrap_or(c));
				continue;
			}
		};
		out.push_str(spelled);
	}
	out
}

/// The text as it is matched, for each of its units where in `text` the whole letter it came from
/// starts and ends, and whether a hyphen was dropped right before it. A run of spaces and line ends
/// is one space, none at either end or between two characters or marks of a script without spaces;
/// a hyphen that splits a word at a line end is dropped with the line end, and so is every soft hyphen.
fn fold_for_match(text: &str) -> (Vec<u16>, Vec<(usize, usize)>, Vec<bool>) {
	let chars: Vec<char> = text.chars().collect();
	let (mut folded, mut spans) = (Vec::with_capacity(chars.len()), Vec::with_capacity(chars.len()));
	let mut soft = Vec::with_capacity(chars.len());
	let mut dropped_hyphen = false;
	// The last character kept, and where in `text` the next one starts.
	let (mut before, mut start) = (None, 0);
	let mut rest = chars.as_slice();
	while let Some(&first) = rest.first() {
		let (length, kept) = if is_js_space(first) {
			let length = rest.iter().take_while(|&&c| is_js_space(c) || c == '\u{ad}').count();
			let kept = before.zip(rest.get(length)).is_some_and(|(before, &after)| !(needs_no_space(before) && needs_no_space(after)));
			(length, if kept { " ".to_owned() } else { String::new() })
		} else if let Some(length) = split_word_break(before, rest.iter().copied()) {
			dropped_hyphen = true;
			(length, String::new())
		} else if first == '\u{ad}' {
			(1, String::new())
		} else {
			let length = letter_length(rest.iter().copied());
			(length, plain(&rest[..length].iter().collect::<String>()))
		};
		let end = start + len16(&rest[..length].iter().collect::<String>());
		for unit in to_utf16(&kept) {
			folded.push(unit);
			spans.push((start, end));
			soft.push(std::mem::take(&mut dropped_hyphen));
		}
		before = kept.chars().next_back().or(before);
		(rest, start) = (&rest[length..], end);
	}
	(folded, spans, soft)
}

/// Where `needle` ends in `hay` when it matches from `at`. Where the text dropped a line-end
/// hyphen, the quote may keep it, with a space after it or not (`regu-larization`, `well-known`).
fn match_end(hay: &[u16], soft: &[bool], needle: &[u16], at: usize) -> Option<usize> {
	let (mut h, mut n) = (at, 0);
	let mut skipped = false;
	while n < needle.len() {
		if !skipped && h > at && soft.get(h) == Some(&true) && is_hyphen(char_of(needle[n])) {
			n += 1 + usize::from(needle.get(n + 1) == Some(&u16::from(b' ')));
			skipped = true;
			continue;
		}
		if hay.get(h) != Some(&needle[n]) {
			return None;
		}
		(h, n, skipped) = (h + 1, n + 1, false);
	}
	Some(h)
}

fn unsafe_quote(quote: &str) -> bool {
	quote.contains(['[', ']', '`', '$'])
}

/// Where `quote` sits in `text` as UTF-16 offsets `(start, end)`, when it is there exactly once.
/// A quote that starts or ends with a letter or digit matches only where a word starts or ends,
/// except beside a character of a script without spaces.
fn find_once(text: &str, quote: &str) -> Result<(usize, usize), QuoteMiss> {
	if unsafe_quote(quote) {
		return Err(QuoteMiss::Unsafe);
	}
	let (needle, ..) = fold_for_match(quote);
	let (Some(&first), Some(&last)) = (needle.first(), needle.last()) else { return Err(QuoteMiss::Absent) };
	let (hay, spans, soft) = fold_for_match(text);
	let bounded = |at: usize, end: usize| (at == 0 || !word_runs_on(hay[at - 1], first)) && hay.get(end).is_none_or(|&u| !word_runs_on(last, u));
	let mut found = (0..hay.len()).filter_map(|at| match_end(&hay, &soft, &needle, at).filter(|&end| end > at && bounded(at, end)).map(|end| (at, end)));
	match (found.next(), found.next()) {
		(None, _) => Err(QuoteMiss::Absent),
		(Some(_), Some(_)) => Err(QuoteMiss::Twice),
		(Some((at, end)), None) => Ok((spans[at].0, spans[end - 1].1)),
	}
}

/// Every place `words` sit in a page's `text`, as UTF-16 offsets, each with whether they start a
/// line there. Unlike a quote in a mark, the words may hold any character.
fn places(text: &str, words: &str) -> Vec<((usize, usize), bool)> {
	let (needle, ..) = fold_for_match(words);
	if needle.is_empty() {
		return Vec::new();
	}
	let (hay, spans, soft) = fold_for_match(text);
	let units = to_utf16(text);
	let starts_line = |at: usize| units[..spans[at].0].iter().rev().find(|&&u| !is_js_space(char_of(u)) || u == 0x0a).is_none_or(|&u| u == 0x0a);
	let ends = |at: usize| match_end(&hay, &soft, &needle, at).filter(|&end| end > at);
	(0..hay.len()).filter_map(|at| ends(at).map(|end| ((spans[at].0, spans[end - 1].1), starts_line(at)))).collect()
}

/// Where the first words of something printed may sit in a page's `text`, as UTF-16 offsets: the
/// places they start a line, or else every place they are. More than one means the words do not
/// say which.
pub fn find_starts(text: &str, words: &str) -> Vec<(usize, usize)> {
	let found = places(text, words);
	let at_line_start = found.iter().any(|&(_, starts_line)| starts_line);
	found.into_iter().filter(|&(_, starts_line)| starts_line == at_line_start).map(|(place, _)| place).collect()
}

/// Where the words that follow something printed sit in a page's `text` from the offset `after`
/// on: the first place they start a line, however often they come again further down. Words that
/// start no line count only when they are there once, since they may be part of a sentence.
pub fn find_end(text: &str, words: &str, after: usize) -> Option<(usize, usize)> {
	let found: Vec<_> = places(text, words).into_iter().filter(|&((start, _), _)| start >= after).collect();
	match (found.iter().find(|&&(_, starts_line)| starts_line), found.as_slice()) {
		(Some(&(place, _)), _) | (None, &[(place, _)]) => Some(place),
		_ => None,
	}
}

/// `find_once` for a quote the agent wrote, which must also be 2 or more words, or one code
/// expression (a word holding something other than letters and digits), or `UNSPACED_MIN` characters
/// of a script without spaces, at most `QUOTE_MAX` long.
pub fn check_quote(passage: &str, quote: &str) -> Result<(usize, usize), QuoteMiss> {
	if unsafe_quote(quote) {
		return Err(QuoteMiss::Unsafe);
	}
	let words: Vec<&str> = quote.split_whitespace().collect();
	let expression = words.len() == 1 && words[0].chars().any(|c| !c.is_alphanumeric());
	let unspaced = composed(quote).chars().filter(|&c| is_unspaced(c)).count();
	if len16(quote) > QUOTE_MAX || !(words.len() >= 2 || expression || unspaced >= UNSPACED_MIN) {
		return Err(QuoteMiss::Shape);
	}
	find_once(passage, quote)
}

#[cfg(test)]
mod tests {
	use gs_json::lone::from_utf16;

	use super::*;

	fn folded(text: &str) -> String {
		from_utf16(&fold_for_match(text).0)
	}

	#[test]
	fn folding_ignores_spacing_split_words_ligatures_and_curly_quotes() {
		assert_eq!(folded("  a\n\n b\t c  "), "a b c");
		assert_eq!(folded("the regu-\nlarization term"), "the regularization term");
		assert_eq!(folded("regu- \n  larization"), "regularization");
		assert_eq!(folded("Figure 3-\nA"), "Figure 3- A");
		assert_eq!(folded("well-\nKnown"), "well- Known");
		assert_eq!(folded("e\u{fb03}cient \u{201c}fit\u{201d} isn\u{2019}t"), "efficient \"fit\" isn't");
		assert_eq!(folded("algo\u{ad}rithm \u{ad} regu\u{ad}\nlarization"), "algorithm regularization");
		assert_eq!(folded("合外\n力 F 与 质量"), "合外力 F 与质量", "no space inside Chinese, one beside a Latin word");
	}

	#[test]
	fn a_quote_is_found_once_with_offsets_in_the_original_text() {
		let page = "Degree 12 fit\non 15 training points,\nthe e\u{fb03}cient regu-\nlarization";
		assert_eq!(find_once(page, "15  training\npoints"), Ok((17, 35)));
		assert_eq!(&to_utf16(page)[17..35], to_utf16("15 training points"));
		let (start, end) = find_once(page, "efficient regularization").unwrap();
		assert_eq!(from_utf16(&to_utf16(page)[start..end]), "e\u{fb03}cient regu-\nlarization");
		assert_eq!(find_once("I said \u{201c}hi\u{201d} twice", "\"hi\" twice"), Ok((7, 17)));
		// Offsets count UTF-16 units, so an emoji before the words moves them by 2.
		assert_eq!(find_once("\u{1f600} a b", "a b"), Ok((3, 6)));
	}

	#[test]
	fn first_words_are_found_where_they_start_a_line() {
		let page = "3. v = (hi + lo)/2\nsee step 3. Then\n  3. (12 points) For each $x$";
		let starts = |text: &str, words: &str| find_starts(text, words).into_iter().map(|(start, _)| start).collect::<Vec<_>>();
		assert_eq!(starts(page, "3. (12 points) For each $x$"), [38]);
		assert_eq!(starts(page, "Then"), [31], "found once, though not at a line start");
		assert_eq!(starts("a 3. b\n3. b", "3. b"), [7], "the line start wins");
		assert_eq!(starts(page, "3."), [0, 38], "two line starts");
		assert_eq!(starts(page, "4. Next"), [0; 0]);
		assert_eq!(starts(page, "  "), [0; 0]);
	}

	#[test]
	fn a_problem_ends_at_the_first_line_its_end_words_start() {
		let page = "1. Sort it. Solution below\n2. hi = n\nSolution\nMerge sort.\n2. Search it.\nSolution\nHalve it.";
		let end = |words: &str, after: usize| find_end(page, words, after).map(|(start, _)| start);
		let second = page.find("2. Search").unwrap();
		assert_eq!(end("Solution", 12), Some(page.find("Solution\nMerge").unwrap()), "the first line start after the first words, not the words beside them");
		assert_eq!(end("Solution", second), page.rfind("Solution"), "one above the problem does not count");
		assert_eq!(end("2. Search it", 0), Some(second), "a numbered step is not the next problem");
		assert_eq!(end("below", 0), page.find("below"), "found once, though not at a line start");
		assert_eq!(end("it", 0), None, "in several sentences");
		assert_eq!(end("3. Next", 0), None);
	}

	#[test]
	fn found_twice_or_not_at_all_gives_none() {
		assert_eq!(find_once("p + 1 and p + 1", "p + 1"), Err(QuoteMiss::Twice));
		assert_eq!(find_once("1 + 1 + 1", "1 + 1"), Err(QuoteMiss::Twice), "overlapping");
		assert_eq!(find_once("degree 12", "degree 13"), Err(QuoteMiss::Absent));
		assert_eq!(find_once("degree 12", "  \n "), Err(QuoteMiss::Absent));
	}

	#[test]
	fn a_quote_may_keep_the_hyphen_of_a_word_split_at_a_line_end() {
		let page = "the regu-\nlarization term, a well-\nknown result";
		for quote in ["regularization term", "regu-larization term", "regu- larization term"] {
			assert_eq!(find_once(page, quote), Ok((4, 25)), "{quote}");
		}
		assert_eq!(check_quote(page, "well-known result"), Ok((29, 47)));
		// Only where the page split a word: elsewhere a hyphen is a hyphen.
		assert_eq!(find_once(page, "regu--larization"), Err(QuoteMiss::Absent));
		assert_eq!(find_once("x-y and xy z", "xy z"), Ok((8, 12)));
		assert_eq!(find_once("x-y and xy z", "x-y and"), Ok((0, 7)));
	}

	#[test]
	fn a_quote_matches_whole_words_only() {
		assert_eq!(find_once("Use degree 12 here", "degree 1"), Err(QuoteMiss::Absent));
		assert_eq!(find_once("the model and the models", "the model"), Ok((0, 9)));
		assert_eq!(find_once("my_p + 1 and p + 1", "p + 1"), Ok((13, 18)));
		assert_eq!(find_once("the e\u{fb01}t is \u{fb01}ne", "is fine"), Ok((8, 14)));
		// A quote that starts or ends with a mark other than a letter or digit may sit against a word.
		assert_eq!(find_once("q = p->next;", "->next"), Ok((5, 11)));
		assert_eq!(find_once("call f(x) now", "f("), Ok((5, 7)));
	}

	#[test]
	fn an_accent_matches_however_it_is_stored() {
		assert_eq!(find_once("le cafe\u{301} noir est", "caf\u{e9} noir"), Ok((3, 13)));
		assert_eq!(find_once("le caf\u{e9} noir est", "cafe\u{301} noir"), Ok((3, 12)));
		assert_eq!(find_once("un cafe\u{301}!", "un caf\u{e9}"), Ok((0, 8)), "the end takes in the last accent");
		assert_eq!(find_once("un cafe\u{301}!", "un cafe"), Err(QuoteMiss::Absent), "another word");
		assert_eq!(find_once("le cafe\u{301}-\nterie ouvre", "caf\u{e9}terie ouvre"), Ok((3, 21)), "split at a line end");
		let vietnamese = "Tru\u{31b}\u{1a1}\u{300}ng ho\u{323}c mo\u{31b}\u{301}i";
		assert_eq!(find_once(vietnamese, "h\u{1ecd}c m\u{1edb}i"), Ok((9, 19)));
		// Two Korean syllables kept as their parts, then a word that runs on past the quote.
		let korean = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af} 책이";
		assert_eq!(find_once(korean, "한글 책이"), Ok((0, 9)));
		assert_eq!(find_once(korean, "한글 책"), Err(QuoteMiss::Absent));
	}

	#[test]
	fn a_hidden_hyphenation_point_is_not_part_of_a_word() {
		assert_eq!(check_quote("the algo\u{ad}rithm design", "algorithm design"), Ok((4, 21)));
		assert_eq!(check_quote("the algorithm design", "algo\u{ad}rithm design"), Ok((4, 20)));
	}

	#[test]
	fn a_phrase_in_a_script_without_spaces_is_found_inside_its_sentence() {
		assert_eq!(check_quote("物体的加速度与合外力成正比。", "加速度与合外力成正比"), Ok((3, 13)));
		assert_eq!(check_quote("物体的加速度与合外\n力成正比。", "加速度与合外力成正比"), Ok((3, 14)), "over a line end");
		assert_eq!(check_quote("物体受合外，\n力成正比。", "合外，力成正比"), Ok((3, 11)), "after a mark at a line end");
		assert_eq!(check_quote("これは運動の第二法則である。", "運動の第二法則"), Ok((3, 10)));
		assert_eq!(find_once("今日は日本語を学ぶ。", "\u{2f47}本語"), Ok((3, 6)), "a quote saved with the radical for 日");
		assert_eq!(check_quote("物体受合外\n力成正比。", "合外 \u{2f12}成正比"), Ok((3, 10)), "a line end before the radical for 力");
		assert_eq!(check_quote("物体受合外力。", "受合外\u{2f12}"), Ok((2, 6)), "a radical counts as a character of a short quote");
		assert_eq!(check_quote("แรงเท่ากับมวลคูณความเร่ง", "มวลคูณ"), Ok((10, 16)));
		// A few letters out of the middle of a Lao, a Burmese and a Khmer word.
		for word in ["\u{ea7}\u{eb4}\u{e97}\u{eb0}\u{e8d}\u{eb2}\u{eaa}\u{eb2}\u{e94}", "\u{101e}\u{102d}\u{1015}\u{1039}\u{1015}\u{1036}", "\u{179c}\u{17b7}\u{1791}\u{17d2}\u{1799}\u{17b6}"] {
			let inside: String = word.chars().skip(1).take(4).collect();
			assert_eq!(check_quote(word, &inside).map(|(from, _)| from), Ok(1), "{word}");
		}
		assert_eq!(check_quote("物体的加速度", "力"), Err(QuoteMiss::Shape));
		assert_eq!(check_quote("物体的加速度", "加速度"), Err(QuoteMiss::Shape));
		// A digit or a Latin word still ends where it ends.
		assert_eq!(find_once("学习第12章", "学习第1"), Err(QuoteMiss::Absent));
		assert_eq!(find_once("用degree 12表示", "degree 1"), Err(QuoteMiss::Absent));
		assert_eq!(find_once("用degree 12表示", "degree 12"), Ok((1, 10)));
		let page = "1. 求加速\n度的大小。\n2. 求力。";
		assert_eq!(find_starts(page, "1. 求加速度的大小"), [(0, 11)]);
		assert_eq!(find_end(page, "2. 求力", 11), Some((13, 18)));
	}

	#[test]
	fn brackets_backticks_and_dollars_are_refused() {
		for quote in ["a[i] = 0", "x]", "`free`", "costs $5"] {
			assert_eq!(find_once(&format!("so {quote} here"), quote), Err(QuoteMiss::Unsafe), "{quote}");
			assert_eq!(check_quote(&format!("so {quote} here"), quote), Err(QuoteMiss::Unsafe), "{quote}");
		}
	}

	#[test]
	fn a_written_quote_is_two_words_or_one_expression_and_short() {
		let text = format!("degree 12 and (void *)(p + 1) and p->next and {}", "w ".repeat(50));
		assert_eq!(check_quote(&text, "degree"), Err(QuoteMiss::Shape));
		assert_eq!(check_quote(&text, "degree 12"), Ok((0, 9)));
		assert!(check_quote(&text, "p->next").is_ok());
		assert!(check_quote(&text, "(void *)(p + 1)").is_ok());
		assert_eq!(check_quote(&text, &"w ".repeat(41)), Err(QuoteMiss::Shape));
	}
}
