//! Cuts a line of the writing boxes' calculator into numbers, words, signs and `$...$` pieces.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MathSpan<'a> {
	from: usize,
	pub(super) to: usize,
	pub(super) latex: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Token {
	Num(String),
	Word(String),
	Op(char),
	Space,
	Math(String),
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
		if digits > 0 && !exponent.as_bytes().get(digits).is_some_and(u8::is_ascii_alphabetic) {
			i = s.len() - exponent.len() + digits;
		}
	}
	Some(&s[..i])
}

fn tokenize(text: &str) -> Vec<Token> {
	let mut tokens = Vec::new();
	let mut i = 0;
	while i < text.len() {
		let rest = &text[i..];
		if let Some(num) = scan_number(rest) {
			tokens.push(Token::Num(num.to_owned()));
			i += num.len();
			continue;
		}
		let Some(ch) = rest.chars().next() else { break };
		if ch.is_ascii_alphabetic() {
			let len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
			tokens.push(Token::Word(rest[..len].to_owned()));
			i += len;
		} else if ch.is_whitespace() {
			if !matches!(tokens.last(), Some(Token::Space)) {
				tokens.push(Token::Space);
			}
			i += ch.len_utf8();
		} else {
			tokens.push(match ch {
				'∕' | '⁄' => Token::Op('/'),
				_ if is_op_char(ch) => Token::Op(ch),
				_ => Token::Other(ch),
			});
			i += ch.len_utf8();
		}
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

pub(super) fn is_calc_token(tok: &Token) -> bool {
	match tok {
		Token::Other(_) => false,
		Token::Op(op) => *op != '=',
		Token::Word(w) => w.len() == 1 || function_latex(w).is_some() || constant_latex(w).is_some() || is_special(w) || is_diff_word(w),
		Token::Math(latex) => !latex.contains('='),
		Token::Num(_) | Token::Space => true,
	}
}

pub(super) fn skip_spaces(tokens: &[Token], i: &mut usize) {
	while matches!(tokens.get(*i), Some(Token::Space)) {
		*i += 1;
	}
}
