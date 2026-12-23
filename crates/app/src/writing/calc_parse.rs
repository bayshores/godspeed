//! Pure Rust parser for the writing boxes' inline `=` calculator:
//! finds a calculation at the caret (an expression ending in `=` or `solve <equation>`),
//! gathers prior-line variable definitions (`x = 3`), and computes the text edit applied when
//! keeping an answer.

use gs_json::{Json, json};

use super::calc_latex::{convert, typed_latex};
use super::calc_tokens::{Token, constant_latex, function_latex, is_calc_token, is_diff_word, is_minus, is_special, is_times, line_tokens, math_spans, skip_spaces};

/// A letter given a value on a line above (`x = 3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalcDefinition {
	pub(crate) name: String,
	/// None when the line has no clear reading. The letter's older value no longer holds then.
	pub(crate) latex: Option<String>,
}

/// Whether the line asks for a value (`... =`) or an equation solution (`solve ...`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalcKind {
	Value,
	Solve,
}

impl CalcKind {
	fn as_str(self) -> &'static str {
		match self {
			CalcKind::Value => "value",
			CalcKind::Solve => "solve",
		}
	}
}

/// A calculation found at the caret, ready to send to the compute engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Calculation {
	pub(crate) kind: CalcKind,
	pub(crate) latex: String,
	pub(crate) variable: Option<String>,
	pub(crate) defs: Vec<CalcDefinition>,
	/// UTF-8 byte offset where a kept answer is inserted.
	pub(crate) at: usize,
	/// Whether the `=` sits inside a `$...$` piece so the answer joins that piece.
	pub(crate) in_piece: bool,
}

impl Calculation {
	/// Serializes this calculation to the JSON shape `calc_bundle.ts` reads.
	pub(crate) fn to_engine_json(&self) -> Json {
		let defs: Vec<Json> = self.defs.iter().map(|d| json!({ "name": d.name, "latex": d.latex })).collect();
		json!({
			"kind": self.kind.as_str(),
			"latex": self.latex,
			"variable": self.variable,
			"defs": defs,
			"at": self.at,
			"inPiece": self.in_piece,
		})
	}
}

/// A worked-out answer from the compute engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalcAnswer {
	/// As LaTeX: shown in grey, and kept as math.
	pub(crate) latex: String,
	/// A plain number (`"42"`), kept as plain text outside math.
	pub(crate) plain: Option<String>,
}

/// Text edit applied when the learner keeps a calculator answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnswerEdit {
	pub(crate) from: usize,
	pub(crate) insert: String,
}

/// Whether a calculation cannot start with `tok`.
fn bad_start(tok: &Token) -> bool {
	match tok {
		Token::Space => true,
		Token::Op(op) => is_times(*op) || "/÷^)!%°²³".contains(*op),
		_ => false,
	}
}

/// Whether a bracket closes in `tokens` that did not open there, as after a list's mark (`a) 2+2`).
fn closes_an_unopened_bracket(tokens: &[Token]) -> bool {
	let mut open = 0_i32;
	tokens.iter().any(|tok| {
		match tok {
			Token::Op('(') => open += 1,
			Token::Op(')') => open -= 1,
			_ => {}
		}
		open < 0
	})
}

/// Whether `tok` is a word such as "do" in a sentence, not the `dx` of an integral or a `d/dx`.
fn is_word_like_dx(before: &[Token], tok: &Token) -> bool {
	matches!(tok, Token::Word(w) if is_diff_word(w))
		&& !matches!(before, [.., Token::Word(d), Token::Op('/')] if d == "d")
		&& !before.iter().any(|tok| matches!(tok, Token::Word(w) if w == "int"))
}

/// Whether `tok` joins what stands on its two sides into one calculation.
fn is_joining(tok: &Token) -> bool {
	matches!(tok, Token::Op(c) | Token::Other(c) if is_minus(*c) || is_times(*c) || "+＋－±∙•/÷^_".contains(*c))
}

/// Whether `word` takes the sum after it into a longer one, as in `3 times 4 + 1`. `before` is what
/// stands before the word: "of" also only names a sum, as in "the sum of 3 + 4".
fn is_joining_word(word: &str, before: Option<&Token>) -> bool {
	let word = word.to_ascii_lowercase();
	match word.as_str() {
		"times" | "plus" | "minus" | "over" | "mod" | "choose" | "twice" | "power" | "root" => true,
		"by" => matches!(before, Some(Token::Word(w)) if matches!(w.to_ascii_lowercase().as_str(), "divided" | "multiplied")),
		"of" | "off" => match before {
			Some(Token::Num(_) | Token::Math(_) | Token::Op('%' | ')')) => true,
			Some(Token::Other(c)) => is_value_sign(*c),
			Some(Token::Word(w)) => is_part_or_power(&w.to_ascii_lowercase()),
			_ => false,
		},
		_ => is_special(&word) || function_latex(&word).is_some(),
	}
}

/// Whether "of" after `word` works on the value that follows it, as in "half of 10 + 2".
fn is_part_or_power(word: &str) -> bool {
	let one = word.strip_suffix('s').unwrap_or(word);
	let is_part = matches!(one, "half" | "third" | "quarter" | "fourth" | "fifth" | "sixth" | "seventh" | "eighth" | "ninth" | "tenth" | "hundredth" | "thousandth" | "percent");
	is_part || matches!(one, "root" | "power" | "square" | "cube" | "sine" | "cosine" | "tangent" | "logarithm") || function_latex(word).is_some()
}

/// Whether `c` is a fraction, a raised or lowered sign, a root or a sum sign that the calculator does
/// not read, but that works on what follows it (`½(6)`, `log₂(8)`, `∛(8 + 19)`).
fn is_value_sign(c: char) -> bool {
	matches!(c, '¹' | '¼'..='¾' | '⁰'..='₎' | '⅐'..='⅟' | '∛' | '∜' | '∂' | '∏' | '∑' | '∫')
}

/// Whether `dropped`, which ends in `c`, a sign the calculator does not read, goes on in the sum that
/// `next` starts.
fn joins_after_a_sign(dropped: &[Token], c: char, next: &Token) -> bool {
	let touching = !matches!(dropped.last(), Some(Token::Space));
	let last = dropped.iter().rposition(|tok| !matches!(tok, Token::Space)).unwrap_or(0);
	let before = dropped[..last].iter().rev().find(|tok| !matches!(tok, Token::Space));
	let next_opens = matches!(next, Token::Op('('));
	let in_a_number = touching && matches!(next, Token::Num(_)) && last > 0 && matches!(dropped[last - 1], Token::Num(_));
	match c {
		// The mark in `f'(2)` or `1'000`, not a quote before the sum.
		'\'' | '′' | '″' | '’' => in_a_number || touching && next_opens && matches!(dropped.iter().rev().find(|tok| !matches!(tok, Token::Other('\'' | '′' | '″' | '’'))), Some(Token::Word(_))),
		']' | '}' => touching || next_opens,
		// A Greek letter is a name in a formula, and a comma or a colon inside a number is part of it.
		_ => {
			// A long dash, or another sign that may work on the number before it.
			let is_unknown_sign = !c.is_ascii() && !c.is_alphabetic() && !"，。：；、！？…”»）】」』".contains(c);
			let goes_on = is_unknown_sign && matches!(before, Some(Token::Num(_) | Token::Math(_) | Token::Op(')')));
			in_a_number || touching && ('Α'..='ω').contains(&c) || goes_on || is_value_sign(c) || before.is_some_and(is_joining)
		}
	}
}

/// Whether the calculation starting at `tokens[s]` is only the tail of a longer one, as `500` is in
/// `1,000 + 500`, or `3 + 4` in `rate * 3 + 4`. Its answer would be wrong for what was typed.
fn cut_from_a_longer_sum(tokens: &[Token], s: usize) -> bool {
	let dropped = &tokens[..s];
	let has_spaced_minus = matches!(tokens[s], Token::Op(op) if is_minus(op)) && matches!(tokens.get(s + 1), Some(Token::Space));
	// At a line's start such a sign may mark a list's row, or go on the sum of the line above.
	let Some(last) = dropped.iter().rposition(|tok| !matches!(tok, Token::Space)) else { return has_spaced_minus || tokens[s] == Token::Op('+') };
	let touching = last + 1 == s;
	let mut open = 0_usize;
	// A bracket that closes nothing is a list's, as in `a) 2+2`.
	let mut closed_a_group = false;
	for tok in dropped {
		match tok {
			Token::Op('(') => open += 1,
			Token::Op(')') => {
				closed_a_group = open > 0;
				open = open.saturating_sub(1);
			}
			_ => {}
		}
	}
	let after_a_group = closed_a_group && matches!(dropped[last], Token::Op(')'));
	// A sign that adds to or takes from what stands before it, not one that belongs to its number.
	let adds_on = match tokens[s] {
		Token::Op('+') => true,
		Token::Op(op) if is_minus(op) => touching || after_a_group || has_spaced_minus,
		_ => false,
	};
	let before = dropped[..last].iter().rev().find(|tok| !matches!(tok, Token::Space));
	let joined = match &dropped[last] {
		Token::Op('=') => false,
		_ if adds_on => true,
		// A line may start with a star or a dot that only marks a list's row, a star with a space
		// after it. No other sign does.
		tok if is_joining(tok) => before.is_some() || !matches!(tok, Token::Op(c) | Token::Other(c) if "*•·∙⋅∗".contains(*c) && (!touching || !is_times(*c))),
		Token::Word(w) => touching || is_joining_word(w, before),
		Token::Num(_) | Token::Math(_) | Token::Op('²' | '³' | '°' | '%') => touching,
		// `(a) (3+4)` is a part's label and its sum, or a product.
		Token::Op(')') if matches!(&dropped[..last], [.., Token::Op('('), Token::Word(w)] if w.len() == 1) => touching || matches!(tokens[s], Token::Op('(' | '|')),
		Token::Op(')') => touching && after_a_group,
		Token::Op('√') => true,
		Token::Other(c) => joins_after_a_sign(dropped, *c, &tokens[s]),
		_ => false,
	};
	joined || open > 0
}

/// Where the signs, numbers and letters of a calculation that ends `tokens` start, after the first
/// `mark` tokens.
fn calc_start(tokens: &[Token], mark: usize) -> usize {
	let mut start = tokens.len();
	while start > mark && is_calc_token(&tokens[start - 1]) && !is_word_like_dx(&tokens[..start - 1], &tokens[start - 1]) {
		start -= 1;
	}
	start
}

/// The last of `tokens` that is no space.
fn last_mark(tokens: &[Token]) -> Option<&Token> {
	tokens.iter().rev().find(|tok| !matches!(tok, Token::Space))
}

fn ends_a_value(tok: &Token) -> bool {
	match tok {
		Token::Num(_) => true,
		Token::Word(_) | Token::Math(_) => is_calc_token(tok),
		Token::Op(c) | Token::Other(c) => ")]}|²³°%!π".contains(*c),
		_ => false,
	}
}

/// Whether `line` ends in a sign or a word that joins the next line to its sum, as in `12 +` or
/// `12 times`. A sign may also end a heading or a name, as in `Problem 1 -`, `*Part 1*`, `A+` or `C++`, or be one of a rule of dashes.
fn leaves_a_sum_open(line: &str) -> bool {
	// The sum may stand in a piece, as in `$12+3+$`.
	let line = line.trim_end();
	let tokens = line_tokens(after_list_mark(line.strip_suffix('$').unwrap_or(line)));
	let Some((sign, rest)) = tokens.split_last() else { return false };
	let mut start = calc_start(rest, 0);
	// Also past the sign in `Problem #3 -` and `Ex. 3 -`.
	let after_a_word = matches!(&rest[..start], [.., Token::Word(_)] | [.., Token::Word(_), Token::Other('.')] | [.., Token::Word(_), Token::Space, Token::Other('#')]);
	skip_spaces(rest, &mut start);
	let len = rest[start..].iter().rposition(|tok| !matches!(tok, Token::Space)).map_or(0, |last| last + 1);
	let sum = &rest[start..start + len];
	if let Token::Word(word) = sign {
		let value = rest.strip_suffix(&[Token::Other('\\')]).unwrap_or(rest);
		return matches!(word.as_str(), "times" | "plus" | "minus" | "over" | "mod" | "choose" | "cdot" | "div") && last_mark(value).is_some_and(ends_a_value);
	}
	if !last_mark(rest).is_some_and(ends_a_value) || !is_joining(sign) || *sign == Token::Op('_') {
		return false;
	}
	let may_be_a_name = match sum {
		// A heading in brackets, as in `[Part 1] -`.
		[] => last_mark(rest) == Some(&Token::Other(']')),
		_ if last_mark(&rest[..start]) == Some(&Token::Op('=')) => false,
		[Token::Word(letter)] | [Token::Word(letter), Token::Num(_)] if letter.bytes().all(|b| b.is_ascii_uppercase()) => true,
		_ if *sign == Token::Op('*') && rest.first() == Some(sign) => true,
		[star, ..] if *star == Token::Op('*') => star == sign,
		_ => after_a_word && !sum.iter().any(is_joining),
	};
	let is_spaced = rest.last() == Some(&Token::Space);
	let may_end_a_name = match sign {
		Token::Op(op) => is_minus(*op) || "+*".contains(*op) && !is_spaced,
		_ => false,
	};
	!(may_be_a_name && may_end_a_name)
}

fn line_at(text: &str, pos: usize) -> (usize, usize) {
	let start = text[..pos].rfind('\n').map_or(0, |idx| idx + 1);
	let end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
	(start, end)
}

/// What a line says after the number of a list's row (`2. 3+4`) and the label of a part (`(a) 3+4`).
/// Only a space after the dot makes it a row's number, since `2.5` and `2.+3` are parts of a sum.
fn after_list_mark(line: &str) -> &str {
	let row = line.trim_start();
	let rest = row.trim_start_matches(|c: char| c.is_ascii_digit());
	let text = match rest.strip_prefix('.') {
		Some(after) if rest.len() < row.len() && after.starts_with(char::is_whitespace) => after.trim_start(),
		_ => line,
	};
	after_part_label(text).unwrap_or(text)
}

/// What stands after the label of a part, when a space and the start of a sum follow it. The engine
/// would multiply by the label. `(2) (3+4)` and `(2) - 3` stay a sum of their own.
fn after_part_label(text: &str) -> Option<&str> {
	let (label, after) = text.trim_start().strip_prefix('(')?.split_once(')')?;
	let is_number = matches!(label.len(), 1 | 2) && label.bytes().all(|b| b.is_ascii_digit());
	let is_letter = label.len() == 1 && label.bytes().all(|b| b.is_ascii_alphabetic());
	let is_roman = matches!(label.len(), 2..=4) && label.bytes().all(|b| b"ivx".contains(&b));
	if !(is_number || is_letter || is_roman) || !after.starts_with(char::is_whitespace) {
		return None;
	}
	let sum = after.trim_start();
	let mut signs = sum.chars();
	let starts_a_sum = match signs.next()? {
		'(' | '|' => !is_number,
		c if is_minus(c) => signs.next().is_some_and(|next| !next.is_whitespace()),
		c => c.is_ascii_alphanumeric() || "√π.$".contains(c),
	};
	starts_a_sum.then_some(sum)
}

/// Whether the `=` after `before_eq` belongs to a comparison (`<=`, `!=`, `==`).
fn ends_in_comparison(before_eq: &str) -> bool {
	before_eq.ends_with(['<', '>', '!', '='])
}

/// The letter a line gives a value, and everything after its first `=`.
fn parse_single_letter_assign(line: &str) -> Option<(char, &str)> {
	let (lhs, rhs) = line.split_once('=')?;
	let lhs = lhs.trim();
	let rhs = rhs.trim();
	if lhs.len() != 1 || rhs.is_empty() || rhs.starts_with('=') {
		return None;
	}
	let name = lhs.chars().next()?;
	name.is_ascii_alphabetic().then_some((name, rhs))
}

/// Whether a letter stands after a space with nothing joining it to what comes before. It may then
/// start a second statement, as in `x = 3 y = 5`.
fn may_name_another_letter(tokens: &[Token]) -> bool {
	tokens.windows(3).any(|three| {
		let [before, Token::Space, name] = three else { return false };
		let is_name = matches!(name, Token::Math(_)) || matches!(name, Token::Word(w) if w.len() == 1);
		let goes_on = match before {
			Token::Op('(') => true,
			Token::Word(w) => function_latex(w).is_some() || is_special(w) || matches!(w.as_str(), "cdot" | "times" | "div"),
			tok => is_joining(tok),
		};
		is_name && !goes_on
	})
}

/// Whether LaTeX holds only what one value is written with. Words, a comma or a wide space may
/// lead to a second statement, as in `x = 3 \quad y = 5`.
fn is_one_latex_value(tokens: &[Token]) -> bool {
	tokens.iter().enumerate().all(|(i, tok)| match tok {
		Token::Word(w) if i > 0 && tokens[i - 1] == Token::Other('\\') => {
			function_latex(w).is_some()
				|| constant_latex(w).is_some()
				|| matches!(w.as_str(), "frac" | "sqrt" | "cdot" | "times" | "div" | "left" | "right" | "circ" | "approx")
		}
		Token::Word(w) => w.len() == 1,
		Token::Other(c) => "\\{}".contains(*c),
		Token::Math(_) | Token::Built(..) => false,
		Token::Num(_) | Token::Op(_) | Token::Space => true,
	})
}

/// The value a line gives its letter, as LaTeX. A kept answer stands after a second `=`
/// (`x = 3 + 4 = 7`), so the last value counts. None when a part cannot be read, or the line can be
/// read in two ways.
fn assigned_value(rhs: &str, is_latex: bool) -> Option<String> {
	let mut parts: Vec<&str> = rhs.split('=').collect();
	let (last, before_equals) = parts.split_last()?;
	if before_equals.iter().any(|part| part.trim().is_empty() || ends_in_comparison(part)) {
		return None;
	}
	if last.trim().is_empty() {
		parts.pop();
	}
	let is_chain = parts.len() > 1;
	let mut value = None;
	for part in parts {
		let tokens = line_tokens(part);
		if is_chain && (may_name_another_letter(&tokens) || is_latex && !is_one_latex_value(&tokens)) {
			return None;
		}
		// An exact answer is kept beside its decimal, and the sum before it has the same value.
		if !part.contains("\\approx") {
			value = Some(if is_latex { typed_latex(part)? } else { convert(&tokens, false)? });
		}
	}
	value
}

/// Letters given a value on whole lines above (`x = 3`, `$r = \frac{1}{2}$`), in the lines' order, since
/// a letter's newer value may use its older one.
fn definitions(text: &str) -> Vec<CalcDefinition> {
	let mut defs: Vec<CalcDefinition> = Vec::new();
	for line in text.split('\n') {
		let row = after_list_mark(line.trim());
		let piece = row.strip_prefix('$').and_then(|s| s.strip_suffix('$'));
		let Some((letter, rhs)) = parse_single_letter_assign(piece.unwrap_or(row)) else { continue };
		defs.push(CalcDefinition { name: letter.to_string(), latex: assigned_value(rhs, piece.is_some()) });
	}
	defs
}

/// What stands after the last `=` of a piece that is not in braces, as the one in `\sum_{n=1}` is.
fn after_last_equals(latex: &str) -> &str {
	let mut open = 0_i32;
	let mut start = 0;
	for (i, c) in latex.char_indices() {
		match c {
			'{' => open += 1,
			'}' => open -= 1,
			'=' if open == 0 => start = i + 1,
			_ => {}
		}
	}
	&latex[start..]
}

/// Whether the sum that a piece holds began `before` it on its line, as in `12 + $5+3=$`. A bracket
/// may open a remark, and a dash with a space may mark a list's row.
fn goes_on_in_a_piece(before: &str, latex: &str) -> bool {
	let mut open = Vec::new();
	for (i, c) in before.char_indices() {
		match c {
			'(' => open.push(i + 1),
			')' => drop(open.pop()),
			_ => {}
		}
	}
	let before = &before[open.pop().unwrap_or(0)..];
	let mut tokens = if before.trim_start() == "- " { Vec::new() } else { line_tokens(before) };
	let start = tokens.len();
	tokens.extend(line_tokens(latex.trim_start()));
	start < tokens.len() && cut_from_a_longer_sum(&tokens, start)
}

fn value_at(line: &str, line_start: usize, caret: usize, defs: &[CalcDefinition]) -> Option<Calculation> {
	let trimmed = line.trim_end();
	if let Some(last) = math_spans(line).last()
		&& last.to == trimmed.len()
		&& let Some(before_eq) = last.latex.trim_end().strip_suffix('=')
	{
		let latex = after_last_equals(before_eq);
		let typed = typed_latex(latex)?;
		if latex.len() == before_eq.len() && goes_on_in_a_piece(&line[..last.from], latex) {
			return None;
		}
		return Some(Calculation {
			kind: CalcKind::Value,
			latex: typed,
			variable: None,
			defs: defs.to_vec(),
			at: line_start + last.to - 1,
			in_piece: true,
		});
	}
	let before_eq = trimmed.strip_suffix('=')?;
	if ends_in_comparison(before_eq) {
		return None;
	}
	let tokens = line_tokens(before_eq);
	// The mark stays among the tokens, so that `2. + 3` still counts as cut from a longer sum.
	let mark = &before_eq[..before_eq.len() - after_list_mark(before_eq).len()];
	let first = line_tokens(mark).len();
	for s in calc_start(&tokens, first)..tokens.len() {
		if bad_start(&tokens[s]) {
			continue;
		}
		if let Some(latex) = convert(&tokens[s..], false) {
			let whole = !cut_from_a_longer_sum(&tokens, s);
			return whole.then(|| Calculation { kind: CalcKind::Value, latex, variable: None, defs: defs.to_vec(), at: caret, in_piece: false });
		}
		// What follows is only the tail of a sum that has no clear reading.
		if matches!(tokens[s], Token::Op('(' | '|')) || !closes_an_unopened_bracket(&tokens[s..]) {
			return None;
		}
	}
	None
}

fn solve_at(line: &str, caret: usize, defs: &[CalcDefinition]) -> Option<Calculation> {
	let tokens = line_tokens(line.trim_end());
	let at = tokens.iter().position(|tok| matches!(tok, Token::Word(w) if w.eq_ignore_ascii_case("solve")))?;
	let mut rest = &tokens[at + 1..];
	let mut variable = None;
	let n = rest.len();
	if n >= 4
		&& let Token::Word(v) = &rest[n - 1]
		&& matches!(rest[n - 2], Token::Space)
		&& matches!(&rest[n - 3], Token::Word(w) if w == "for")
	{
		if v.len() != 1 {
			return None;
		}
		variable = Some(v.clone());
		rest = &rest[..n - 3];
	}
	let equals: usize = rest
		.iter()
		.map(|tok| match tok {
			Token::Op('=') => 1,
			Token::Math(latex) => latex.bytes().filter(|&b| b == b'=').count(),
			_ => 0,
		})
		.sum();
	let last_tok = rest.iter().rev().find(|tok| !matches!(tok, Token::Space))?;
	if equals != 1 || matches!(last_tok, Token::Op('=')) {
		return None;
	}
	let latex = convert(rest, true)?;
	if latex.starts_with('=') || latex.ends_with('=') {
		return None;
	}
	Some(Calculation { kind: CalcKind::Solve, latex, variable, defs: defs.to_vec(), at: caret, in_piece: false })
}

/// The calculation at `caret` (a UTF-8 byte offset): the caret ends its line, and the line ends
/// in `=` after an expression to work out, or reads `solve <equation>`.
pub(crate) fn find_calculation(text: &str, caret: usize) -> Option<Calculation> {
	if caret > text.len() || !text.is_char_boundary(caret) {
		return None;
	}
	let (start, end) = line_at(text, caret);
	if !text[caret..end].trim().is_empty() {
		return None;
	}
	let line = &text[start..caret];
	let above = &text[..start];
	let defs = definitions(above);
	solve_at(line, caret, &defs).or_else(|| {
		let is_only_a_tail = above.lines().next_back().is_some_and(leaves_a_sum_open);
		if is_only_a_tail { None } else { value_at(line, start, caret, &defs) }
	})
}

/// The text edit keeping `answer` applies: inside the `$...$` piece when `in_piece` is true, or
/// after the `=` (plain numbers as plain text, anything else as `$...$`, solutions after `→`).
pub(crate) fn answer_edit(text: &str, calc: &Calculation, answer: &CalcAnswer) -> AnswerEdit {
	if calc.in_piece {
		return AnswerEdit { from: calc.at, insert: answer.latex.clone() };
	}
	let mut at = calc.at.min(text.len());
	while at > 0 && !text.is_char_boundary(at) {
		at -= 1;
	}
	let space = if text[..at].chars().next_back().is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
	let insert = match calc.kind {
		CalcKind::Solve => format!("{space}→ ${}$", answer.latex),
		CalcKind::Value => match &answer.plain {
			Some(plain) => format!("{space}{plain}"),
			None => format!("{space}${}$", answer.latex),
		},
	};
	AnswerEdit { from: at, insert }
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(text: &str) -> Option<Calculation> {
		find_calculation(text, text.len())
	}

	#[test]
	fn finds_expression_before_closing_equals() {
		assert_eq!(
			at("2+3 ="),
			Some(Calculation { kind: CalcKind::Value, latex: "2+3".into(), variable: None, defs: vec![], at: 5, in_piece: false })
		);
		assert_eq!(at("so 3 * 4 =").map(|c| c.latex), Some("3 \\cdot  4".into()));
		assert_eq!(at("5! =").map(|c| c.latex), Some("5!".into()));
		assert_eq!(at("price is $5 and 2+2 =").map(|c| c.latex), Some("2+2".into()));
	}

	#[test]
	fn only_triggers_when_caret_ends_line() {
		assert_eq!(find_calculation("2+3 = ", 3), None);
		assert_eq!(find_calculation("2+3 =\nmore", 5).map(|c| c.latex), Some("2+3".into()));
	}

	#[test]
	fn skips_unclosed_brackets_comparisons_and_no_equals() {
		assert_eq!(at("(1+2 ="), None);
		assert_eq!(at("2+3"), None);
		assert_eq!(at("the answer to 7*6 is ="), None);
		assert_eq!(at("x <="), None);
		assert_eq!(at("x !="), None);
		assert_eq!(at("x =="), None);
	}

	#[test]
	fn offers_nothing_for_the_tail_of_a_longer_calculation() {
		for tail in [
			"1,000 + 500 =",
			"$1,000 + 500 =",
			"x = 1,000 * 2 =",
			"2,5 * 4 =",
			"log_2(8) =",
			"x_1 + 2 =",
			"foo(2) + 1 =",
			"rate * 3 + 4 =",
			"rate + 3 * 2 =",
			"rate - 3 + 4 =",
			"rate-3 + 4 =",
			"max(3, 4) + 2 =",
			"max(3, 4) -2 =",
			"max(3, 4)(2 + 1) =",
			"max(3, 4 + 2 =",
			"$5 + $2 * 3 =",
			"5 ± 2 + 3 =",
			"λ(2 + 3) =",
			"sqrt sqrt(16) =",
			"√sqrt(16) + 2 =",
			"abs 3 + 4 =",
			"2^sin(0) + 1 =",
			"2. + 3 =",
			"2. - 3 =",
			"2. * 3 =",
		] {
			assert_eq!(at(tail), None, "{tail}");
		}
	}

	#[test]
	fn offers_nothing_after_a_word_or_a_sign_that_goes_on_the_sum() {
		for tail in [
			"20% of 50 * 2 =",
			"20% of 50 + 10 =",
			"half of 10 + 2 =",
			"½ of 10 + 2 =",
			"square root of 16 + 9 =",
			"3 times 4 + 1 =",
			"3 Plus 4 * 2 =",
			"3 minus 4 * 2 =",
			"3 over 4 + 2 =",
			"9 mod 4 + 2 =",
			"8 divided by 2 + 2 =",
			"Sin 30 * 2 =",
			"½(6)(4) =",
			"½ * 4 =",
			"∛(8 + 19) =",
			"3 ∙ 4 + 1 =",
			"rate – 3 + 4 =",
			"wait – 3 + 4 =",
			"– 3 + 4 =",
			"- 2+2 =",
			"log₂(8 + 8) =",
			"log₂ 8 + 1 =",
			"x₁(3+4) =",
			"f'(2) + 1 =",
			"f''(2) + 1 =",
			"f’(2) + 1 =",
			"1'000 + 5 =",
			"1’000 + 5 =",
			"[2 + 3] (4 + 1) =",
			"[2 + 3]4 + 1 =",
			"{2 + 3}(4) + 1 =",
			"∑(3+4) =",
			"10 \u{2014} 3 + 2 =",
			"3 ＋ 4 + 1 =",
			"3 ⊗ 4 + 1 =",
			"one sixth of 12 + 1 =",
			"cosine of 0 + 1 =",
			"10% off 50 * 2 =",
			"5 choose 2 + 1 =",
			"twice 3 + 4 =",
		] {
			assert_eq!(at(tail), None, "{tail}");
		}
	}

	#[test]
	fn offers_nothing_for_the_tail_of_a_sum_with_no_clear_reading() {
		for tail in ["2 3 + 1 =", "10 % 3 + 1 =", "sin 30° / 2 + 1 =", "3 + log 100 / 2 =", "1) sin 30° / 2 =", "1/2 (9.8)(3)^2 =", "x = 1/2 (4) =", "$1/2(9.8)(3)^2=$", "$1/2\\left(4\\right)=$", "$1/2$ (4) =", "$2pi=$"] {
			assert_eq!(at(tail), None, "{tail}");
		}
	}

	#[test]
	fn offers_nothing_for_the_last_line_of_a_sum_over_more_lines() {
		for tail in [
			"12\n+ 5 =",
			"12\n+5 + 3 =",
			"12\n*5 + 1 =",
			"12\n$+5+3=$",
			"12 + $5+3=$",
			"$12+3+$\n$4+5=$",
			"12.50\n+ 3.75\n+ 4.20 =",
			"100\n/ 4 + 1 =",
			"100\n÷ 4 + 1 =",
			"12\n× 5 + 1 =",
			"12 +\n5 + 3 =",
			"12 +\n$5+3=$",
			"1. 12+\n5 + 3 =",
			"x = 12 -\n5 + 3 =",
			"so 12 +\n5 + 3 =",
			"so 12 * 3 -\n5 + 3 =",
			"(1 + 2) *\n5 + 3 =",
			"$1+2$ -\n5 + 3 =",
			"\\frac{1}{2} +\n5+3 =",
			"$\\frac{1}{2} +$\n$5+3=$",
			"x^{2} -\n5+3 =",
			"|x| +\n5+3 =",
			"[1 + 2] +\n5+3 =",
			"x = A -\n5+3 =",
			"12 times\n5+3 =",
			"12 mod\n5+3 =",
			"$12\\cdot$\n$5+3=$",
			"$12 \\div$\n$5+3=$",
			"(1+2)$(3+4)=$",
			"$(1+2)$$(3+4)=$",
			"f(2)$(3+4)=$",
		] {
			assert_eq!(at(tail), None, "{tail}");
		}
	}

	#[test]
	fn a_line_above_that_only_ends_in_a_sign_leaves_the_sum_below_it_whole() {
		for above in ["---", "***", "+---+", "**Work**", "**5**", "*Part 1*", "_note_", "_Part 1_", "C++", "A+", "Grade: B-", "ages 18+", "Problem 1 -", "[Part 1] -", "Part 1 of 2", "Two times", "Problem 1 –", "Problem #3 -", "Ex. 3 -", "*Answer: 5*", "$5$", "Q1 -", "Use $F=ma$ -", "- item 2 -", "(see above", "5 * 4 = 20", "12 +\n"] {
			assert_eq!(at(&format!("{above}\n2+2 =")).map(|c| c.latex).as_deref(), Some("2+2"), "{above}");
		}
	}

	#[test]
	fn a_piece_after_words_a_label_or_a_list_mark_is_a_sum_of_its_own() {
		for before in ["so ", "- ", "* ", "2. ", "(a) ", "a) ", "(check: ", "(see page 4) ", "$x=2$, ", "I had 12, "] {
			assert_eq!(at(&format!("{before}$5+3=$")).map(|c| c.latex).as_deref(), Some("5+3"), "{before}");
		}
		assert_eq!(at("$=$"), None);
	}

	#[test]
	fn a_part_label_is_not_counted_in_the_sum() {
		for (line, latex) in [
			("(a) 2+2 =", "2+2"),
			("(i) 2+2 =", "2+2"),
			("(2) 3+4 =", "3+4"),
			("3. (b) √9 + 1 =", "\\sqrt{9} + 1"),
			("(ii) (3+4) =", "(3+4)"),
			("(2) (3+4) =", "(2) (3+4)"),
			("(2)(3+4) =", "(2)(3+4)"),
			("(2) - 3 =", "(2) - 3"),
			("(2) + 3 =", "(2) + 3"),
			("(a)(3+4) =", "(a)(3+4)"),
		] {
			assert_eq!(at(line).map(|c| c.latex).as_deref(), Some(latex), "{line}");
		}
		for unclear in ["(a) (3+4)*2 =", "(a) -3 + 4 =", "(a) |2-5| + 1 ="] {
			assert_eq!(at(unclear), None, "{unclear}");
		}
		assert_eq!(x_after("(a) x = 3").as_deref(), Some("3"));
	}

	#[test]
	fn words_and_list_marks_before_a_whole_calculation_are_left_out() {
		for (line, latex) in [
			("a) 2+2 =", "2+2"),
			("1) 2+2 =", "2+2"),
			("(ii) 2+2 =", "2+2"),
			("* 2+2 =", "2+2"),
			("wait! 2+2 =", "2+2"),
			("x, 2+2 =", "2+2"),
			("x = 3 + 4 =", "3 + 4"),
			("x = - 3 + 4 =", "- 3 + 4"),
			("f(x, y) = 3 + 4 =", "3 + 4"),
			("so -3 + 4 =", "-3 + 4"),
			("答案是2+2 =", "2+2"),
			("2. 3+4 =", "3+4"),
			("2. -3 + 4 =", "-3 + 4"),
			(" 10. (3+4)*2 =", "(3+4)\\cdot 2"),
			("2.5 + 1 =", "2.5 + 1"),
			("2.+3 =", "2.+3"),
			("• 2+2 =", "2+2"),
			("do 3+4 =", "3+4"),
			("if I do 2^10 =", "2^{10}"),
			("I do d/dx x^2 =", "\\frac{d}{dx} x^{2}"),
			("so int 2x dx =", "\\int  2x \\,dx"),
			("'(2+2)*3 =", "(2+2)\\cdot 3"),
			("wait \u{2014} 2+2 =", "2+2"),
			("第3题：2+2 =", "2+2"),
			("(ii) |3-5| =", "|3-5|"),
			("the sum of 3 + 4 =", "3 + 4"),
			("the value of 3 + 4 =", "3 + 4"),
			("the product of 3 * 4 =", "3 \\cdot  4"),
		] {
			assert_eq!(at(line).map(|c| c.latex).as_deref(), Some(latex), "{line}");
		}
	}

	#[test]
	fn gathers_the_values_given_on_earlier_lines() {
		assert_eq!(
			at("x = 3\nr = 1/2\nx^2 + r =").map(|c| c.defs),
			Some(vec![CalcDefinition { name: "x".into(), latex: Some("3".into()) }, CalcDefinition { name: "r".into(), latex: Some("1/2".into()) }])
		);
		assert_eq!(
			at("$r = \\frac{1}{2}$\nr + 1 =").map(|c| c.defs),
			Some(vec![CalcDefinition { name: "r".into(), latex: Some("\\frac{1}{2}".into()) }])
		);
	}

	/// The value `x` has after the given lines, which is the last one the engine is sent.
	fn x_after(lines: &str) -> Option<String> {
		let defs = at(&format!("{lines}\nx + 1 =")).unwrap().defs;
		defs.into_iter().rfind(|def| def.name == "x")?.latex
	}

	#[test]
	fn a_letter_has_the_last_value_its_newest_line_gives() {
		for (lines, value) in [
			("x = 3\nx = 3 + 4 = 7", "7"),
			("x = 3\nx = 3 + 4 =", "3 + 4"),
			("x = 3\nx = x + 1 = 4", "4"),
			("x = 3\nx = 5! = 120", "120"),
			("x = 3\nx = 1/3 + 1/6 = $\\frac{1}{2}\\approx 0.5$", "1/3 + 1/6"),
			("x = 3\nx = 2^100 = $\\approx 1.2676506\\times10^{30}$", "2^{100}"),
			("$x = 3$\n$x = 3+4=7$", "7"),
			("$x = 3$\n$x = 3 \\cdot 4=12$", "12"),
			("$x = 3$\n$x = \\frac{1}{3}+\\frac{1}{6}=\\frac{1}{2}\\approx 0.5$", "\\frac{1}{3}+\\frac{1}{6}"),
			("1. x = 3", "3"),
			("1. x = 3\n2. $x = 4$", "4"),
			("x = 3\nx == 5", "3"),
			("x = 3\nx = 2 1/2", "(2+1/2)"),
		] {
			assert_eq!(x_after(lines).as_deref(), Some(value), "{lines}");
		}
		assert_eq!(at("x = 3\nx = x + 1\nx =").map(|c| c.defs.len()), Some(2), "the newer value uses the older one");
	}

	#[test]
	fn a_letter_has_no_value_when_its_newest_line_is_unclear() {
		for line in [
			"x = 1,000",
			"x = 3 or x = 5",
			"x = 3, y = 5",
			"x = 3 y = 5",
			"x = 3 $y$ = 5",
			"x = 3 f(2) = 5",
			"x = 3 != 5",
			"x=3!=5",
			"x = 3 == 3",
			"$x = 3$ and $y = 5$",
			"$x = 3, y = 5$",
			"$x = 3 y = 5$",
			"$x = 3 \\quad y = 5$",
			"$x = 3 \\text{ or } x = 5$",
			"$x = 3 \\ne 4 = 4$",
		] {
			assert_eq!(x_after(&format!("x = 2\n{line}")), None, "{line}");
		}
	}

	#[test]
	fn parses_solve_and_in_piece_dollar_calculations() {
		assert_eq!(
			at("solve 2x + 3 = 11"),
			Some(Calculation { kind: CalcKind::Solve, latex: "2x + 3 = 11".into(), variable: None, defs: vec![], at: 17, in_piece: false })
		);
		assert_eq!(at("solve x + y = 3 for y").and_then(|c| c.variable), Some("y".into()));
		assert_eq!(
			at("x = 2\n$a = x\\cdot 4=$"),
			Some(Calculation {
				kind: CalcKind::Value,
				latex: "x\\cdot 4".into(),
				variable: None,
				defs: vec![CalcDefinition { name: "x".into(), latex: Some("2".into()) }],
				at: 20,
				in_piece: true,
			})
		);
	}

	#[test]
	fn an_equals_sign_in_the_limits_of_a_sum_does_not_end_a_part() {
		assert_eq!(at("$\\sum_{n=1}^{10} n=$").map(|c| c.latex).as_deref(), Some("\\sum_{n=1}^{10}n"));
		assert_eq!(at("$s = \\sum_{n=1}^{10} n=$").map(|c| c.latex).as_deref(), Some("\\sum_{n=1}^{10}n"));
	}

	#[test]
	fn formats_answer_edits_for_plain_math_solve_and_in_piece() {
		let plain = CalcAnswer { latex: "5".into(), plain: Some("5".into()) };
		assert_eq!(answer_edit("2+3 =", &at("2+3 =").unwrap(), &plain), AnswerEdit { from: 5, insert: " 5".into() });
		assert_eq!(answer_edit("2+3 = ", &find_calculation("2+3 = ", 6).unwrap(), &plain), AnswerEdit { from: 6, insert: "5".into() });

		let exact = CalcAnswer { latex: "\\sqrt{2}\\approx 1.414213562".into(), plain: None };
		assert_eq!(answer_edit("sqrt(2) =", &at("sqrt(2) =").unwrap(), &exact), AnswerEdit { from: 9, insert: " $\\sqrt{2}\\approx 1.414213562$".into() });

		let sol = CalcAnswer { latex: "x=4".into(), plain: None };
		assert_eq!(answer_edit("solve 2x = 8", &at("solve 2x = 8").unwrap(), &sol), AnswerEdit { from: 12, insert: " → $x=4$".into() });

		let piece = at("$3+4=$").unwrap();
		assert_eq!(answer_edit("$3+4=$", &piece, &CalcAnswer { latex: "7".into(), plain: Some("7".into()) }), AnswerEdit { from: 5, insert: "7".into() });
	}

	#[test]
	fn answer_edit_guards_mid_utf8_char_boundary() {
		// "π→あ" has multibyte chars at bytes 0..2, 2..5, 5..8; stale offset 1 or 4 must not panic.
		let text = "π→あ";
		let stale = Calculation { kind: CalcKind::Value, latex: "1".into(), variable: None, defs: vec![], at: 4, in_piece: false };
		let edit = answer_edit(text, &stale, &CalcAnswer { latex: "1".into(), plain: Some("1".into()) });
		assert!(text.is_char_boundary(edit.from));
		assert_eq!(edit.from, 2);
	}

	#[test]
	fn caps_nesting_depth_and_parses_long_unary_chains_iteratively() {
		let deep_parens = format!("{}{}{}", "(".repeat(40), "1+1", ")".repeat(40)) + " =";
		assert_eq!(at(&deep_parens), None);
		let deep_sqrt = format!("{}{}{}", "sqrt(".repeat(40), "2", ")".repeat(40)) + " =";
		assert_eq!(at(&deep_sqrt), None);
		let many_signs = format!("2^{}1 =", "-".repeat(500));
		assert!(at(&many_signs).is_some());
	}
}
