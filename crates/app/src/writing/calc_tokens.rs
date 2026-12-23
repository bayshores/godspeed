//! Cuts a line of the writing boxes' calculator into numbers, words, signs and `$...$` pieces.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MathSpan<'a> {
	pub(super) from: usize,
	pub(super) to: usize,
	pub(super) latex: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Token {
	Num(String),
	Word(String),
	Op(char),
	Space,
	/// A `$...$` piece of a line as it was typed, which `calc_piece.rs` cuts into tokens of its own.
	Math(String),
	/// A sign of a piece that is made of parts, such as a fraction: the TeX around its parts, and them.
	Built(&'static [&'static str], Vec<Vec<Token>>),
	Other(char),
}

/// The `$...$` pieces, left to right (one line, never starting or ending with whitespace, closing
/// `$` not followed by an ASCII digit, `\$` treated as a literal dollar).
pub(super) fn math_spans(text: &str) -> Vec<MathSpan<'_>> {
	let mut spans = Vec::new();
	let mut open: Option<usize> = None;
	let bytes = text.as_bytes();
	for (i, ch) in text.char_indices() {
		if ch == '\n' {
			open = None;
		}
		if ch != '$' || (i > 0 && bytes[i - 1] == b'\\') {
			continue;
		}
		let next = text[i + 1..].chars().next();
		let can_open = next.is_some_and(|c| !c.is_whitespace() && c != '$');
		let Some(start) = open else {
			if can_open {
				open = Some(i);
			}
			continue;
		};
		let latex = &text[start + 1..i];
		if latex.chars().next_back().is_some_and(char::is_whitespace) || next.is_some_and(|c| c.is_ascii_digit()) {
			open = can_open.then_some(i);
			continue;
		}
		spans.push(MathSpan { from: start, to: i + 1, latex });
		open = None;
	}
	spans
}

/// How TeX writes the function named `word`, such as "sin", if it is one.
pub(super) fn function_latex(word: &str) -> Option<&'static str> {
	Some(match word {
		"sin" => "\\sin",
		"cos" => "\\cos",
		"tan" => "\\tan",
		"sec" => "\\sec",
		"csc" => "\\csc",
		"cot" => "\\cot",
		"arcsin" | "asin" => "\\arcsin",
		"arccos" | "acos" => "\\arccos",
		"arctan" | "atan" => "\\arctan",
		"sinh" => "\\sinh",
		"cosh" => "\\cosh",
		"tanh" => "\\tanh",
		"ln" => "\\ln",
		"log" => "\\log",
		"exp" => "\\exp",
		_ => return None,
	})
}

pub(super) fn constant_latex(word: &str) -> Option<&'static str> {
	Some(match word {
		"pi" => "\\pi",
		"inf" | "infinity" => "\\infty",
		_ => return None,
	})
}

pub(super) fn is_special(word: &str) -> bool {
	matches!(word, "sqrt" | "abs" | "int")
}

pub(super) fn is_diff_word(word: &str) -> bool {
	let bytes = word.as_bytes();
	bytes.len() == 2 && bytes[0] == b'd' && bytes[1].is_ascii_alphabetic()
}

/// Whether `ch` takes away: a minus sign, or one of the hyphens and dashes that stand for it in copied text.
pub(super) fn is_minus(ch: char) -> bool {
	matches!(ch, '-' | '−' | '–' | '‐' | '‑' | '‒')
}

pub(super) fn is_times(ch: char) -> bool {
	"*·⋅×∗✕⨯".contains(ch)
}

fn is_op_char(ch: char) -> bool {
	is_minus(ch) || is_times(ch) || "+/÷^_()|!%°²³√π∞=".contains(ch)
}

/// Scans a number with an optional scientific exponent (`1e3`, `2.5E-4`) at the start of `s`.
fn scan_number(s: &str) -> Option<&str> {
	let bytes = s.as_bytes();
	let mut i = 0;
	if i < bytes.len() && bytes[i].is_ascii_digit() {
		while i < bytes.len() && bytes[i].is_ascii_digit() {
			i += 1;
		}
		if i < bytes.len() && bytes[i] == b'.' {
			i += 1;
			while i < bytes.len() && bytes[i].is_ascii_digit() {
				i += 1;
			}
		}
	} else if bytes.len() >= 2 && bytes[0] == b'.' && bytes[1].is_ascii_digit() {
		i = 2;
		while i < bytes.len() && bytes[i].is_ascii_digit() {
			i += 1;
		}
	} else {
		return None;
	}
	if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
		let after = &s[i + 1..];
		let exponent = after.strip_prefix(|c: char| c == '+' || is_minus(c)).unwrap_or(after);
		let digits = exponent.bytes().take_while(u8::is_ascii_digit).count();
		// `2e+3x` is 2e plus 3x, while the point and the two digits of `1.6e-19x` tell a power of ten.
		// Nobody writes 1e for e.
		let is_a_sum = exponent.len() < after.len() && digits < 2 && &s[..i] != "1" && !s[..i].contains('.') && exponent[digits..].starts_with(char::is_alphabetic);
		if digits > 0 && !is_a_sum {
			i = s.len() - exponent.len() + digits;
		}
	}
	Some(&s[..i])
}

/// Whether the number at `i` ends in a signed power of ten that may be the letter e in a sum, since a
/// letter touches it: `2e-10x` may also be 2e minus 10x. A decimal point and an exponent of two digits
/// together tell a power of ten.
pub(super) fn is_unclear_power(tokens: &[Token], i: usize) -> bool {
	let (Some(Token::Num(number)), Some(Token::Word(_) | Token::Op('π'))) = (tokens.get(i), tokens.get(i + 1)) else { return false };
	let Some((front, power)) = number.split_once(['e', 'E']) else { return false };
	let digits = power.trim_start_matches(|c: char| c == '+' || is_minus(c));
	digits.len() < power.len() && !(front.contains('.') && digits.len() > 1)
}

/// The token `text` starts with, and what stands after it.
pub(super) fn first_token(text: &str) -> Option<(Token, &str)> {
	if let Some(num) = scan_number(text) {
		return Some((Token::Num(num.to_owned()), &text[num.len()..]));
	}
	let ch = text.chars().next()?;
	if ch.is_ascii_alphabetic() {
		let len = text.bytes().take_while(u8::is_ascii_alphabetic).count();
		return Some((Token::Word(text[..len].to_owned()), &text[len..]));
	}
	let token = match ch {
		_ if ch.is_whitespace() => return Some((Token::Space, text.trim_start())),
		'∕' | '⁄' => Token::Op('/'),
		_ if is_op_char(ch) => Token::Op(ch),
		_ => Token::Other(ch),
	};
	Some((token, &text[ch.len_utf8()..]))
}

fn tokenize(mut text: &str) -> Vec<Token> {
	let mut tokens = Vec::new();
	while let Some((token, rest)) = first_token(text) {
		tokens.push(token);
		text = rest;
	}
	tokens
}

pub(super) fn line_tokens(line: &str) -> Vec<Token> {
	let mut tokens = Vec::new();
	let mut last = 0;
	for span in math_spans(line) {
		tokens.extend(tokenize(&line[last..span.from]));
		tokens.push(Token::Math(span.latex.to_owned()));
		last = span.to;
	}
	tokens.extend(tokenize(&line[last..]));
	tokens
}

/// The sides of the `=` signs of `latex` that are not in braces, as the one in `\sum_{n=1}` is.
pub(super) fn split_at_equals(latex: &str) -> impl Iterator<Item = &str> {
	let mut open = 0_i32;
	latex.split(move |c: char| {
		match c {
			'{' => open += 1,
			'}' => open -= 1,
			_ => {}
		}
		c == '=' && open == 0
	})
}

pub(super) fn is_calc_token(tok: &Token) -> bool {
	match tok {
		Token::Other(_) => false,
		Token::Op(op) => *op != '=',
		Token::Word(w) => w.len() == 1 || function_latex(w).is_some() || constant_latex(w).is_some() || is_special(w) || is_diff_word(w),
		Token::Math(latex) => split_at_equals(latex).count() == 1,
		Token::Num(_) | Token::Space | Token::Built(..) => true,
	}
}

pub(super) fn is_proper(top: &str, bottom: &str) -> bool {
	matches!((top.parse::<u64>(), bottom.parse::<u64>()), (Ok(top), Ok(bottom)) if 0 < top && top < bottom)
}

/// The top and bottom of a fraction below one that stands after a space, as in `2 3/4`.
pub(super) fn proper_fraction(tokens: &[Token]) -> Option<(&str, &str)> {
	let [Token::Space, Token::Num(top), Token::Op('/'), Token::Num(bottom), ..] = tokens else { return None };
	is_proper(top, bottom).then_some((top.as_str(), bottom.as_str()))
}

pub(super) fn skip_spaces(tokens: &[Token], i: &mut usize) {
	while matches!(tokens.get(*i), Some(Token::Space)) {
		*i += 1;
	}
}
