//! Whether a typed answer is a formula or plain words. Words laid out as math lose their spaces
//! and lean as one long italic word, so they are shown as they were typed.

use gs_core::messages::content_reader::{ContentSpan, SpanKind, read_content_spans};

use super::calc_tokens::function_latex;

/// What may stand between the end of one word and the space after it.
const CLOSING: [char; 15] = [',', '.', ';', ':', '!', '?', ')', '，', '。', '、', '；', '：', '！', '？', '）'];
/// The marks a quoted word stands between.
const QUOTES: [char; 6] = ['"', '\'', '“', '”', '‘', '’'];

/// Whether `typed` reads as words: a price, code in backticks, a name from code ("left_child"), one
/// word of its own ("sorted"), two words side by side ("n log n", "3 apples"), or a word in letters
/// no formula uses ("有3个元素"). Letters side by side ("a b", "2x dx") and one or two letters ("mg")
/// stay a formula.
pub(super) fn reads_as_words(typed: &str) -> bool {
	let spans = read_content_spans(typed);
	let shows_as_words = |span: &ContentSpan| match span.kind {
		SpanKind::Prose => has_price(&span.raw),
		// A formula typed after four spaces is a code span too, with no backticks.
		SpanKind::Code => span.raw.contains('`'),
		SpanKind::Math => false,
	};
	if spans.iter().any(shows_as_words) {
		return true;
	}
	// Math between dollars counts as one letter, so only the words around it are judged.
	let text: String = spans.into_iter().map(|span| if span.kind == SpanKind::Math { "x".to_owned() } else { span.raw.replace('$', "") }).collect();
	let command = text.contains('\\');
	let marked = command || text.contains(['^', '_']);
	let text = if marked { without_groups(&text) } else { text };
	let tokens: Vec<&str> = text.split_whitespace().collect();
	// Beside a command an underscore is TeX's own.
	if !command && tokens.iter().any(|token| has_a_name(token)) {
		return true;
	}
	// Beside a command a longer word may name what the formula gives too.
	if !command && tokens.iter().any(|token| has_a_word_no_formula_holds(token, marked)) {
		return true;
	}
	match tokens.as_slice() {
		[one] => is_a_word(one.trim_start_matches(|c: char| c == '(' || QUOTES.contains(&c)).trim_end_matches(|c: char| CLOSING.contains(&c) || QUOTES.contains(&c))),
		_ => tokens.windows(2).any(|pair| words_side_by_side(pair[0], pair[1], marked, command)),
	}
}

/// `typed` as Markdown when it has math between dollars, so the math is drawn within its words.
/// The words keep their line breaks and the marks Markdown would take for its own, such as the
/// stars of `a*b*c`.
pub(super) fn words_with_math(typed: &str) -> Option<String> {
	let spans = read_content_spans(typed);
	let mut line = String::new();
	let as_typed = |span: ContentSpan| match span.kind {
		SpanKind::Prose => {
			let mut words = String::with_capacity(span.raw.len());
			for c in span.raw.chars() {
				match c {
					'*' | '_' | '<' | '>' | '~' | '#' | '[' => words.push('\\'),
					_ if opens_a_block(&line, c) => words.push('\\'),
					// Two spaces before a line break make Markdown keep it.
					'\n' => words.push_str("  "),
					_ => {}
				}
				words.push(c);
				if c == '\n' {
					line.clear();
				} else {
					line.push(c);
				}
			}
			words
		}
		SpanKind::Code | SpanKind::Math => {
			line.push_str(&span.raw);
			span.raw
		}
	};
	spans.iter().any(|span| span.kind == SpanKind::Math).then(|| spans.into_iter().map(as_typed).collect())
}

/// Whether Markdown may take `mark` for its own after `before` on its line: a list's sign or the dot
/// of its number, or the line of signs that makes a heading of the line above.
fn opens_a_block(before: &str, mark: char) -> bool {
	let before = before.trim_start();
	match mark {
		'-' | '+' | '=' => before.is_empty(),
		'.' | ')' => !before.is_empty() && before.chars().all(|c| c.is_ascii_digit()),
		_ => false,
	}
}

/// Whether a dollar in `prose` is a price's: a number follows it, and no more of a formula ("$5",
/// but not "$2x").
fn has_price(prose: &str) -> bool {
	prose.split('$').skip(1).any(|after| {
		let rest = after.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
		after.starts_with(|c: char| c.is_ascii_digit()) && !rest.starts_with(|c: char| c.is_alphanumeric() || "^_+*=\\({".contains(c))
	})
}

/// `text` without what stands inside its braces, which belongs to a TeX command or a raised or
/// lowered part.
fn without_groups(text: &str) -> String {
	let mut depth = 0_usize;
	let mut out = String::with_capacity(text.len());
	for c in text.chars() {
		match c {
			'{' => depth += 1,
			'}' => depth = depth.saturating_sub(1),
			_ if depth == 0 => out.push(c),
			_ => {}
		}
	}
	out
}

/// Whether `token` holds a name from code: at least two letters on both sides of an underscore. A
/// formula's own letter stands alone before it, as in "x_max".
fn has_a_name(token: &str) -> bool {
	let long = |part: &&str| part.chars().filter(|c| c.is_alphabetic()).count() >= 2;
	token.split(|c: char| !c.is_alphanumeric() && c != '_').any(|name| {
		let parts: Vec<&str> = name.split('_').collect();
		parts.windows(2).any(|pair| pair.iter().all(long))
	})
}

/// Whether `token` has a word in letters no formula uses. Such a sentence may have no spaces, so its
/// marks and digits stand in the same token. In a formula with a raised or lowered part (`marked`)
/// a word of two letters names what it gives ("面积=πr^2"), and a longer one behind its last number
/// or letter is the unit ("9π平方厘米"), which is five letters long at most ("千米每小时").
fn has_a_word_no_formula_holds(token: &str, marked: bool) -> bool {
	let is_of_a_word = |c: char| c.is_alphabetic() && is_never_in_a_formula(c);
	let token = token.trim_end_matches(CLOSING);
	let before = token.trim_end_matches(is_of_a_word);
	let ends_in_a_unit = marked && before.ends_with(char::is_alphanumeric) && token[before.len()..].chars().count() <= 5;
	let judged = if ends_in_a_unit { before } else { token };
	judged.split(|c: char| !is_of_a_word(c)).any(|run| run.chars().count() >= if marked { 3 } else { 2 })
}

/// Whether `c` is from a script no formula uses, such as Chinese, Japanese, Korean, Thai, Hebrew,
/// Arabic or Hindi. Latin, Greek and Cyrillic letters may each stand for a number.
fn is_never_in_a_formula(c: char) -> bool {
	matches!(c,
		// Hebrew, Arabic, the scripts of India and Southeast Asia, Georgian, Ethiopic and Hangul's parts.
		'\u{0590}'..='\u{1C7F}'
		// Kana, Chinese characters and Yi, then whole Hangul syllables.
		| '\u{3005}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}'
		// The other forms of Chinese characters, Hebrew, Arabic, and half-width kana and Hangul.
		| '\u{F900}'..='\u{FAFF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' | '\u{FF66}'..='\u{FFDC}'
		// The rarer Chinese characters.
		| '\u{20000}'..='\u{3FFFF}')
}

/// Whether `token` alone is a word: letters only, at least three in a row, or "no".
fn is_a_word(token: &str) -> bool {
	let only_letters = token.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-' | '/'));
	only_letters && (token.eq_ignore_ascii_case("no") || token.split(|c: char| !c.is_alphabetic()).any(|run| run.chars().count() >= 3))
}

/// Whether `first` and `second`, with only a space between them, are words. A formula with TeX marks
/// in it (`marked`) needs longer ones, since it may hold a unit or a product of letters, and one
/// with a `command` in it needs two.
fn words_side_by_side(first: &str, second: &str, marked: bool, command: bool) -> bool {
	let (left, right) = (first.trim_end_matches(CLOSING), second.trim_start_matches('('));
	if !left.ends_with(char::is_alphanumeric) || !right.starts_with(char::is_alphanumeric) {
		return false;
	}
	// Two numbers would close up into one.
	if !marked && first.ends_with(|c: char| c.is_ascii_digit()) && second.starts_with(|c: char| c.is_ascii_digit()) {
		return true;
	}
	let before = left.trim_end_matches(|c: char| c.is_alphabetic() || matches!(c, '\'' | '’'));
	let after = right.trim_start_matches(char::is_alphabetic);
	let length = |word: &str| if is_a_differential(word) || (marked && function_latex(word).is_some()) { 0 } else { word.chars().count() };
	let last = &right[..right.len() - after.len()];
	// After a number these are units, such as deciliters, while "r dm" holds a differential.
	let is_a_unit = left.ends_with(|c: char| c.is_ascii_digit()) && matches!(last, "dL" | "dl" | "dm" | "dg");
	let right = if is_a_unit { last.len() } else { length(last) };
	let left = if before.ends_with('\\') { 0 } else { length(&left[before.len()..]) };
	let (short, long) = (left.min(right), left.max(right));
	if command { short >= 2 && long >= 3 } else { long >= if marked { 3 } else { 2 } }
}

/// Whether `word` is d and one letter, as in "x dx" and "r dθ". "do" is a word and "dB" a unit.
fn is_a_differential(word: &str) -> bool {
	let mut rest = word.chars();
	rest.next() == Some('d') && rest.next().is_some_and(char::is_alphabetic) && rest.next().is_none() && !matches!(word, "do" | "dB")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn formulas_are_not_read_as_words() {
		for typed in [
			"x",
			"mg",
			"42",
			"50%",
			"1/3",
			"1/3 + 1/6",
			"x = 3",
			"x = 3, y = 4",
			"2x+1",
			"3 x",
			"O(n)",
			"P(A|B)",
			"P(A|B) = P(B|A) P(A) / P(B)",
			"PV = nRT",
			"x^2",
			"x^2 log x",
			"5 kg m^2",
			"x^{n and more}",
			"    x^2",
			"x_1",
			"x_n",
			"a_ij",
			"T_max",
			r"\log_ab",
			"(x)",
			"\"x\"",
			"~p v q",
			"{1, 2, 3}",
			"x = 3\ny = 4",
			r"\frac{1}{3}",
			r"\frac{1}{",
			r"n \log n",
			"x dx",
			"2x dx",
			"dx dy",
			"r dθ",
			"P dV",
			"r dm",
			"B dl",
			"x dL",
			r"\int x dx dy",
			r"\text{the area is} 5",
			r"1/3 + 1/6 = $\frac{1}{2}\approx 0.5$",
			"$x$",
			"$5$",
			"$2x+1",
			"$n$ $k$",
			"α + β",
			"я + б",
			"ℝ",
			"面积=πr^2",
			r"面积=\pi r^2",
			r"圆的面积=\pi r^2",
			"S=πr^2=9π平方厘米",
			"v=3.2×10^5米每秒。",
		] {
			assert!(!reads_as_words(typed), "{typed}");
		}
	}

	#[test]
	fn words_are_read_as_words() {
		for typed in [
			"sorted",
			"Yes.",
			"no",
			"don't",
			"\"hello\"",
			"“hello”.",
			"(sorted)",
			"left_child",
			"is_empty()",
			"hash_map",
			"node_count = 0",
			"`malloc`",
			"n log n",
			"sin x",
			"O(n log n)",
			"O(n) time",
			"3 apples",
			"3 4",
			"I do",
			"5 dB",
			"5 dL",
			"2.5 dL",
			"5 dl",
			"5 dm",
			"5 dg",
			"dx is small",
			"x_1 and x_2",
			"because the list is sorted",
			"it is $x^2$",
			"so $x$",
			"it doubles, $x^2$ grows faster",
			r"\frac{1}{2} because of the coin",
			"$5",
			"$5 and then $10",
			"因为它是排好的，所以更快。",
			"有3个元素",
			"正确。",
			"はい、そうです。",
			"요소가 3개",
			"เพราะเรียงแล้ว",
			"כן, 3 איברים",
			"نعم، 3 عناصر",
			"हाँ, 3 तत्व",
			"圆的面积=πr^2",
			"x^2是一个偶函数",
			"sorted。",
			"yes， no",
		] {
			assert!(reads_as_words(typed), "{typed}");
		}
	}

	#[test]
	fn only_words_with_math_become_markdown() {
		assert_eq!(words_with_math("because a*b*c is sorted"), None);
		assert_eq!(words_with_math("$5 and then $10"), None);
		assert_eq!(words_with_math("a*b is $x^2$ too").as_deref(), Some(r"a\*b is $x^2$ too"));
		assert_eq!(words_with_math("$x$ is 3\nso $y$ is 4").as_deref(), Some("$x$ is 3  \nso $y$ is 4"));
	}

	#[test]
	fn a_typed_sign_or_number_never_starts_a_list() {
		for (typed, markdown) in [
			("- $x$ because the sign flips", r"\- $x$ because the sign flips"),
			("$x$ is\n- 3\n  + 3\n=\n2. y\n3) z", "$x$ is  \n\\- 3  \n  \\+ 3  \n\\=  \n2\\. y  \n3\\) z"),
			("$x$ - 3 + y = 2.5 (see 4)", "$x$ - 3 + y = 2.5 (see 4)"),
		] {
			assert_eq!(words_with_math(typed).as_deref(), Some(markdown));
		}
	}
}
