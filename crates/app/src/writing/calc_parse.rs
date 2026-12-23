//! Pure Rust parser for the writing boxes' inline `=` calculator:
//! finds a calculation at the caret (an expression ending in `=` or `solve <equation>`),
//! gathers prior-line variable definitions (`x = 3`), and computes the text edit applied when
//! keeping an answer.

use gs_json::{Json, json};

use super::calc_joins::{after_list_mark, closes_an_unopened_bracket, cut_from_a_longer_sum, ends_open, goes_on_in_a_piece, is_joining, is_word_like_dx, may_go_on_above, starts_a_statement};
use super::calc_latex::{convert, typed_latex, with_pieces_read};
use super::calc_reach::{goes_on_a_sum_sign, has_loose_degrees, holds_only, is_plain_number, may_equal_plain_degrees, mixes_numbers_and_degrees, with_degrees_marked};
use super::calc_tokens::{Token, constant_latex, function_latex, is_calc_token, is_minus, is_special, is_times, line_tokens, math_spans, split_at_equals};

/// A letter given a value on a line above (`x = 3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalcDefinition {
	pub(crate) name: String,
	/// None when the line has no clear reading. The letter's older value no longer holds then.
	pub(crate) latex: Option<String>,
	/// `latex` is a rounded number (`x ≈ 4.36`). The letter keeps its older value when that rounds to it,
	/// and has none otherwise.
	pub(crate) is_rounded: bool,
	/// `latex` is an angle in degrees, which the engine works out in radians.
	pub(crate) is_in_degrees: bool,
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
		let defs: Vec<Json> = self.defs.iter().map(|d| json!({ "name": d.name, "latex": d.latex, "isRounded": d.is_rounded })).collect();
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

/// Where the signs, numbers and letters of a calculation that ends `tokens` start, after the first
/// `mark` tokens.
fn calc_start(tokens: &[Token], mark: usize) -> usize {
	let mut start = tokens.len();
	while start > mark && is_calc_token(&tokens[start - 1]) && !is_word_like_dx(&tokens[..start - 1], &tokens[start - 1]) {
		start -= 1;
	}
	start
}

fn line_at(text: &str, pos: usize) -> (usize, usize) {
	let start = text[..pos].rfind('\n').map_or(0, |idx| idx + 1);
	let end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
	(start, end)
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

/// What LaTeX and raised digits are written as in a plain line, in the order they are replaced.
const AS_TYPED_PLAINLY: [(&str, &str); 21] = [
	("$", ""),
	("}{", ")/("),
	("{", "("),
	("}", ")"),
	("\\frac", ""),
	("\\dfrac", ""),
	("\\tfrac", ""),
	("\\left", ""),
	("\\right", ""),
	("\\,", " "),
	("\\;", " "),
	("\\:", " "),
	("\\ ", " "),
	("~", " "),
	("\\cdot", "*"),
	("\\times", "*"),
	("\\circ", "°"),
	("^(°)", "°"),
	("^°", "°"),
	("²", "^2"),
	("³", "^3"),
];

fn is_unit(name: &str) -> bool {
	matches!(name, "m" | "s" | "g" | "h" | "l" | "L" | "N" | "J" | "W" | "V" | "A" | "C" | "K" | "T" | "F" | "M")
}

/// Whether a value is a number, a space or degree sign, and letters that also stand for units (`9.8 s`,
/// `9.8 m/s^2`, `20°C`), which may not be the letters of those names. `9.8s` and `9.8*s` multiply.
fn may_end_in_a_unit(value: &str) -> bool {
	let plain = AS_TYPED_PLAINLY.iter().fold(value.to_owned(), |text, (latex, typed)| text.replace(latex, typed));
	let tokens = line_tokens(plain.trim());
	let Some(at) = tokens.iter().position(|tok| matches!(tok, Token::Word(_))) else { return false };
	let (mut number, units) = tokens.split_at(at);
	// The brackets of `9.8 (m/s)` are the units' own.
	while let [rest @ .., Token::Op('(')] = number {
		number = rest;
	}
	let count = |bracket: char| number.iter().filter(|tok| **tok == Token::Op(bracket)).count();
	// The letter of `100/(2 g)` belongs to the number.
	let is_whole = count('(') == count(')');
	let units: Vec<&Token> = units.iter().filter(|tok| !matches!(tok, Token::Op('(' | ')'))).collect();
	let is_number = number.iter().enumerate().all(|(i, tok)| match tok {
		Token::Num(_) | Token::Space => true,
		Token::Op(sign) if is_minus(*sign) => i == 0 || matches!(number[i - 1], Token::Op('^' | '(')),
		Token::Op(op) => is_times(*op) || "^/()°".contains(*op),
		_ => false,
	});
	let stands_apart = matches!(number, [.., Token::Op('°')] | [.., Token::Num(_) | Token::Op(')' | '°'), Token::Space]);
	let is_below = |part: &[&Token]| matches!(part, [Token::Word(name), Token::Op('^'), Token::Op(sign), Token::Num(_)] if is_unit(name) && is_minus(*sign));
	// `2 m g` multiplies, while the power in `9.8 m s^-2` tells a unit. Nothing is measured in s^2 or A^3 alone.
	let are_units = units.split(|tok| **tok == Token::Op('/')).enumerate().all(|(i, product)| {
		let mut parts = product.split(|tok| **tok == Token::Space).filter(|part| !part.is_empty());
		let is_first = parts.next().is_some_and(|part| match part {
			[Token::Word(name)] => is_unit(name),
			[Token::Word(name), Token::Op('^'), Token::Num(_)] => name == "m" || i > 0 && is_unit(name),
			_ => is_below(part),
		});
		is_first && parts.all(is_below)
	});
	is_number && is_whole && stands_apart && are_units
}

/// `tokens` after the sum or product sign they start with and its limits. The letter of `\sum_{n=1}^{4} n`
/// starts no second statement.
fn after_a_sum_sign(tokens: &[Token]) -> &[Token] {
	let [Token::Other('\\'), Token::Word(name), after @ ..] = tokens else { return tokens };
	if !matches!(name.as_str(), "sum" | "prod") {
		return tokens;
	}
	let mut rest = after;
	while let [Token::Op('_' | '^'), limit @ ..] = rest {
		let mut open = 0_i32;
		let end = limit.iter().position(|tok| {
			match tok {
				Token::Other('{') => open += 1,
				Token::Other('}') => open -= 1,
				_ => {}
			}
			open == 0
		});
		let Some(end) = end else { return tokens };
		rest = &limit[end + 1..];
	}
	rest
}

/// The LaTeX of `tokens` of a line, which may hold pieces.
fn line_latex(tokens: &[Token], allow_equals: bool) -> Option<String> {
	if goes_on_a_sum_sign(tokens) { None } else { convert(tokens, allow_equals) }
}

/// Whether the newest exact value of `letter` is an angle in degrees. A rounded value after it does not change that.
fn holds_degrees(defs: &[CalcDefinition], letter: &str) -> bool {
	defs.iter().rfind(|def| def.name == letter && !def.is_rounded).is_some_and(|def| def.is_in_degrees)
}

/// Whether the answer of `marked` would be wrong or in radians, though its angles are in degrees.
fn has_unclear_degrees(marked: &[Token]) -> bool {
	has_loose_degrees(marked) || mixes_numbers_and_degrees(marked)
}

/// The value a line gives its letter, as LaTeX, and whether that is an angle in degrees. A kept answer stands
/// after a second `=` (`x = 3 + 4 = 7`), so the last value counts. None when a part cannot be read, or the
/// line can be read in two ways, as `C = 180° - 40° = 140`, whose 140 is one of degrees. `defs` are the values of the lines above.
fn assigned_value(rhs: &str, is_latex: bool, defs: &[CalcDefinition]) -> Option<(String, bool)> {
	let mut parts: Vec<&str> = split_at_equals(rhs).collect();
	let (last, before_equals) = parts.split_last()?;
	if before_equals.iter().any(|part| part.trim().is_empty() || ends_in_comparison(part)) {
		return None;
	}
	if last.trim().is_empty() {
		parts.pop();
	}
	let is_chain = parts.len() > 1;
	let mut value: Option<(String, Vec<Token>)> = None;
	for part in parts {
		let tokens = line_tokens(part.trim());
		let stated = after_a_sum_sign(&tokens);
		if may_end_in_a_unit(part) || is_chain && (may_name_another_letter(stated) || is_latex && !is_one_latex_value(stated)) {
			return None;
		}
		// An exact answer is kept beside its decimal, and the sum before it has the same value.
		if !part.contains("\\approx") {
			let (latex, tokens) = if is_latex { (typed_latex(part)?, vec![Token::Math(part.to_owned())]) } else { (line_latex(&tokens, false)?, tokens) };
			let marked = with_degrees_marked(&with_pieces_read(&tokens)?, &|letter: &str| holds_degrees(defs, letter));
			let was_in_degrees = value.is_some_and(|(_, before)| may_equal_plain_degrees(&before));
			if was_in_degrees && is_plain_number(&marked) {
				return None;
			}
			value = Some((latex, marked));
		}
	}
	let (latex, marked) = value?;
	(!mixes_numbers_and_degrees(&marked)).then(|| (latex, has_loose_degrees(&marked)))
}

/// How a row gives a letter its value.
enum Given {
	Alone,
	/// Right after another `=`, as y in `x = y = 5`.
	Chained,
	/// As a rounded number, `x ≈ 4.36`.
	Rounded(String),
}

/// The signs for "about" that stand for `≈`. The first is TeX's space before the sign.
const ABOUT: [&str; 7] = ["~\\approx", "\\approx", "\\simeq", "\\cong", "~=", "≅", "≃"];

/// The number at the start of `tokens`, a minus sign before it or not, when nothing after it changes it:
/// a mark that ends the statement (`x ≈ 4.33, y ≈ 2.67`) or a note in brackets (`x ≈ 4.33 (2 d.p.)`).
fn rounded_number(tokens: &[Token]) -> Option<String> {
	let (sign, tokens) = match tokens {
		[Token::Op(c) | Token::Other(c), Token::Space, rest @ ..] | [Token::Op(c) | Token::Other(c), rest @ ..] if is_minus(*c) => ("-", rest),
		_ => ("", tokens),
	};
	let [Token::Num(number), rest @ ..] = tokens else { return None };
	// The `$` of `$x \approx 4.33$.` is a space here.
	let after = &rest[rest.iter().take_while(|tok| **tok == Token::Space).count()..];
	let is_whole = match after {
		[] => true,
		// `4,360` is one number.
		[Token::Other('.' | ',' | ';'), next @ ..] => !matches!(next, [Token::Num(_), ..]),
		[Token::Op('('), ..] => after.len() < rest.len(),
		_ => false,
	};
	is_whole.then(|| format!("{sign}{}", number.replace(is_minus, "-")))
}

/// The letters `row` gives a value, wherever they stand in it, as x and y in `x = 3, y = 5`.
fn letters_given(row: &str) -> Vec<(String, Given)> {
	// Bold stars, the colon of `:=`, and the `&` before an aligned `=` stand between a letter and its value.
	let row = ABOUT.iter().fold(row.to_owned(), |row, sign| row.replace(sign, "≈"));
	let tokens = line_tokens(&row.replace('$', " ").replace("**", " ").replace(":=", "="));
	let mut given = Vec::new();
	for (at, tok) in tokens.iter().enumerate() {
		let Token::Word(letter) = tok else { continue };
		let is_gap = |tok: &Token| matches!(tok, Token::Space | Token::Other('&'));
		let Some(sign) = (at + 1..tokens.len()).find(|i| !is_gap(&tokens[*i])) else { continue };
		let value = tokens[sign + 1..].iter().position(|tok| !is_gap(tok)).map_or(&[][..], |i| &tokens[sign + 1 + i..]);
		let is_exact = tokens[sign] == Token::Op('=');
		let is_given = letter.len() == 1
			&& match (&tokens[sign], value) {
				(_, [] | [Token::Op('='), ..]) => false,
				(Token::Op('=') | Token::Other('≈'), _) => true,
				// `X ~ N(0, 1)` tells how X is spread.
				(Token::Other('~'), [Token::Num(_), ..]) => true,
				(Token::Other('~'), [Token::Op(c) | Token::Other(c), ..]) => is_minus(*c),
				_ => false,
			};
		if is_given && starts_a_statement(&tokens[..at]) {
			let before = tokens[..at].iter().rev().find(|tok| **tok != Token::Space);
			let how = if !is_exact {
				rounded_number(value).map_or(Given::Alone, Given::Rounded)
			} else if before == Some(&Token::Op('=')) {
				Given::Chained
			} else {
				Given::Alone
			};
			given.push((letter.clone(), how));
		}
	}
	given
}

/// Letters given a value on the lines above (`x = 3`, `$r = \frac{1}{2}$`), in the lines' order, since
/// a letter's newer value may use its older one.
fn definitions(text: &str) -> Vec<CalcDefinition> {
	let mut defs: Vec<CalcDefinition> = Vec::new();
	for line in text.split('\n') {
		let row = after_list_mark(line.trim());
		let piece = row.strip_prefix('$').and_then(|s| s.strip_suffix('$'));
		let own = parse_single_letter_assign(piece.unwrap_or(row));
		let (value, is_in_degrees) = own.and_then(|(_, rhs)| assigned_value(rhs, piece.is_some(), &defs)).unzip();
		let is_in_degrees = is_in_degrees.unwrap_or(false);
		defs.extend(own.map(|(letter, _)| CalcDefinition { name: letter.to_string(), latex: value.clone(), is_rounded: false, is_in_degrees }));
		// The older value of another letter no longer holds. A letter without one stays out, since the engine
		// takes e and i for its constants until they are given.
		for (name, how) in letters_given(row).into_iter().skip(usize::from(own.is_some())) {
			if defs.iter().any(|def| def.name == name) {
				let (latex, is_rounded, is_in_degrees) = match how {
					Given::Alone => (None, false, false),
					Given::Chained => (value.clone(), false, is_in_degrees),
					Given::Rounded(number) => (Some(number), true, false),
				};
				defs.push(CalcDefinition { name, latex, is_rounded, is_in_degrees });
			}
		}
	}
	defs
}

fn value_at(line: &str, line_start: usize, caret: usize, defs: &[CalcDefinition]) -> Option<Calculation> {
	let is_unclear = |tokens: &[Token]| with_pieces_read(tokens).is_none_or(|read| has_unclear_degrees(&with_degrees_marked(&read, &|letter: &str| holds_degrees(defs, letter))));
	let trimmed = line.trim_end();
	if let Some(last) = math_spans(line).last()
		&& last.to == trimmed.len()
		&& let Some(before_eq) = last.latex.trim_end().strip_suffix('=')
	{
		let latex = split_at_equals(before_eq).last()?;
		let typed = typed_latex(latex)?;
		if is_unclear(&[Token::Math(latex.to_owned())]) {
			return None;
		}
		if latex.len() == before_eq.len() && goes_on_in_a_piece(&line[line.len() - after_list_mark(line).len()..last.from], latex) {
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
		if let Some(latex) = line_latex(&tokens[s..], false) {
			let whole = !cut_from_a_longer_sum(&tokens, s) && !is_unclear(&tokens[s..]);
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
			Token::Math(latex) => split_at_equals(latex).count() - 1,
			_ => 0,
		})
		.sum();
	let last_tok = rest.iter().rev().find(|tok| !matches!(tok, Token::Space))?;
	if equals != 1 || matches!(last_tok, Token::Op('=')) {
		return None;
	}
	let latex = line_latex(rest, true)?;
	let read = with_pieces_read(rest)?;
	// An older value does not belong to the letter to solve for.
	let is_solved_for = |letter: &str| variable.as_deref().map_or_else(|| holds_only(&read, letter), |named| named == letter);
	let marked = with_degrees_marked(&read, &|letter: &str| holds_degrees(defs, letter) && !is_solved_for(letter));
	if latex.starts_with('=') || latex.ends_with('=') || has_unclear_degrees(&marked) {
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
		if ends_open(above) || may_go_on_above(above, line) { None } else { value_at(line, start, caret, &defs) }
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
	fn a_spaced_colon_divides_a_sum_and_ends_a_title() {
		for divided in ["10 : 2 + 3 =", "(4 + 6) : 2 + 3 =", "x = 10 : 2 + 3 =", "2. 10 : 2 + 3 =", "Total: 10 : 2 + 3 =", "20 : 2 : 5 + 1 =", "10 : (1 + 1) =", "$10$ : 2 + 3 =", "10 : $2+3=$", "5² : 2 + 1 =", "x : 2 + 1 =", "4! : 2 + 1 =", "50% : 2 + 1 =", "2π : 2 + 1 ="] {
			assert_eq!(at(divided), None, "{divided}");
		}
		for title in ["Problem 6:", "Problem 6 :", "Exercice 3 :", "Q1 :", "(2) :", "a) :", "x = 3 so :"] {
			assert_eq!(at(&format!("{title} 2+1 =")).map(|c| c.latex).as_deref(), Some("2+1"), "{title}");
		}
	}

	#[test]
	fn a_sum_of_angles_in_degrees_gets_no_answer_in_radians() {
		for typed in ["180° - 45° - 60° =", "360°/5 =", "20°C + 5 =", "$180^\\circ - 45^\\circ=$", "$90^\\circ$ - 30.5° =", "solve x + 45° + 60° = 180°"] {
			assert_eq!(at(typed), None, "{typed}");
		}
		for typed in ["sin(30°) * 2 =", "tan(90° - 30°) =", "$\\cos 60^\\circ \\cdot 10=$", "solve x/sin(30°) = 8", "it is 30°, so 2+2 ="] {
			assert!(at(typed).is_some(), "{typed}");
		}
		let sine = at("x = 30°\nsin(x) =").unwrap();
		assert_eq!((sine.latex.as_str(), sine.defs[0].latex.as_deref()), ("\\sin(x)", Some("30^{\\circ}")));
	}

	#[test]
	fn a_letter_that_holds_degrees_gets_no_answer_in_radians_outside_a_function() {
		for typed in [
			"A = 35°\nB = 65°\n180 - A - B =",
			"A = 35°\n2A =",
			"A = 35°\n90 - A =",
			"A = 35°\n(180° - A)/2 =",
			"r = 5\nt = 60°\nt/360*pi*r^2 =",
			"$A = 35^\\circ$\n$180 - A$ =",
			"$A = 35^\\circ$\n$180 - A=$",
			"$A = 35^\\circ$\n$\\frac{180 - A}{2}=$",
			"A = 180° - 145°\nB = 2A\n180 - B =",
			"A = 35°\nA ≈ 35\n2A =",
			"A = 35°\nsolve x + A = 180",
			"A = 35°\nsolve x + A = 180 for x",
		] {
			assert_eq!(at(typed), None, "{typed}");
		}
		for typed in [
			"A = 35°\nA = 35\n180 - A =",
			"A = 35°\nB = sin(A)\n2B =",
			"A = 35°\nB = 65°\nA/B =",
			"A = 35°\nsolve 2A = 90",
			"A = 35°\nsolve A + b = 90 for A",
			"x = 30°\nd/dx (x^2) =",
			"x = 30°\n$\\int \\frac{dx}{x}=$",
		] {
			assert!(at(typed).is_some(), "{typed}");
		}
	}

	#[test]
	fn a_plain_number_beside_degrees_is_not_taken_for_radians() {
		for sum in ["sin(180 - A) =", "tan(90 - A) =", "10*sin(180 - A - B)/sin(A) =", "sin(180 - 35°) =", "sin((180 - A)/2) =", "cos(|90 - A|) =", "$\\sin\\frac{180 - A}{2}$ =", "$\\sin\\left(180 - A\\right)=$", "ln(sin(180 - A)) =", "$|\\sin\\frac{180-A}{2}|=$", "e^(i*(180 - 60°)) =", "exp(i*(180 - A)) =", "$e^{i(180-60^\\circ)}=$", "solve z = e^(i*(180 - 60°))"] {
			assert_eq!(at(&format!("A = 35°\nB = 65°\n{sum}")), None, "{sum}");
		}
		for sum in ["sin(180° - A) =", "sin(π - A) =", "sin(π/2 - A) =", "sin(A/2) =", "sin(2A) =", "sin(x + 30°) =", "sin(w*t + A) =", "sin(2 + A/B) =", "2 + sin(A) =", "e^(2 + i*A) =", "e^(i*(π - A)) =", "e^(i*60°) =", "|sin A| ="] {
			assert!(at(&format!("A = 35°\nB = 65°\n{sum}")).is_some(), "{sum}");
		}
		let value_of_b = |line: &str| at(&format!("A = 30°\n{line}\nsin(B) =")).unwrap().defs.pop().unwrap().latex;
		assert_eq!(value_of_b("B = 90 - A"), None);
		assert_eq!(value_of_b("$B = 90 - A$"), None);
		assert_eq!(value_of_b("B = 90° - A").as_deref(), Some("90^{\\circ} - A"));
		assert_eq!(value_of_b("B = 90° - A = 60"), None);
		assert_eq!(value_of_b("B = 90 - A = 60"), None);
		assert_eq!(value_of_b("B = 90° - A = 60°").as_deref(), Some("60^{\\circ}"));
		for given in ["B = A*pi/180 = 0.52", "B = 30° * pi/180° = 0.52", "$B = 30^\\circ \\cdot \\frac{\\pi}{180^\\circ} = 0.52$", "B = 30° = 0.52", "B = 30°*2*pi*5/360° = 0.52"] {
			assert_eq!(value_of_b(given).as_deref().map(str::trim), Some("0.52"), "{given}");
		}
	}

	#[test]
	fn degrees_are_not_turned_into_radians_twice() {
		for sum in ["sin(A*pi/180) =", "sin(A*π/180) =", "cos(π/180*A) =", "sin(2π*A/360) =", "sin((A + B)*π/180) =", "sin(35° * pi/180) =", "$\\sin\\left(\\frac{A\\pi}{180}\\right)=$", "$\\sin\\left(A \\cdot \\frac{\\pi}{180}\\right)$ =", "|sin πA/180| =", "e^(i*A*pi/180) =", "e^(i*60°*pi/180) =", "sin(A*3.14/180) =", "sin(A°) =", "sin(A °) ="] {
			assert_eq!(at(&format!("A = 35°\nB = 65°\n{sum}")), None, "{sum}");
		}
		for sum in ["sin((π - A)/2) =", "sin(π - A) =", "sin(180° - A) =", "π*sin(A) =", "A/360° * 2π =", "sin(180*π/180) ="] {
			assert!(at(&format!("A = 35°\n{sum}")).is_some(), "{sum}");
		}
		assert!(at("A = 35\nsin(A*pi/180) =").is_some());
		assert_eq!(at("A = 35°\nB = A*pi/180\nsin(B) =").unwrap().defs.pop().unwrap().latex, None);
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
			"3($16+9=$",
			"sqrt($16+9=$",
			"12\n* 5 + 1 =",
			"100\n-25 - 5 =",
			"12\n- $5+3=$",
			"12 divided by\n5+3 =",
			"12 Times\n5+3 =",
			"20% of\n50+10 =",
			"half of\n10+2 =",
			"1,000 -\n500+1 =",
			"1) 12 -\n5+3 =",
			"a) 12+\n5+3 =",
			"A + B -\n5+3 =",
			"R1 + R2 -\n5+3 =",
			"N mod\n5+3 =",
			"£12 -\n5+3 =",
			"θ + 3 -\n5+3 =",
			"• 12 -\n5+3 =",
			"12 divided by 4 -\n5+3 =",
			"20% of 50 -\n5+3 =",
			"1) 100\n-25 - 5 =",
			"100\n-25\n-5 + 1 =",
			"100\n- 25\n- 5 + 1 =",
			"100\n* 2\n* 3 + 1 =",
			"-100\n-25 - 5 =",
			"12 + ($5+3=$",
			"sqrt ($16+9=$",
			"Total: 12 -\n5+3 =",
			"Problem 1: 12 * 3 -\n5+3 =",
			"Total: 100\n-25 - 5 =",
			"a. 12 * 3 -\n5+3 =",
			"a. 12 times\n5+3 =",
			"b. 100\n-25 - 5 =",
			"Total:12 -\n5+3 =",
			"**Total:** 12 -\n5+3 =",
			"2½ +\n5+3 =",
			"12 € +\n5+3 =",
			"max(3, 4) -\n5+3 =",
			"P(2) -\n5+3 =",
			"the square root of\n16+9 =",
			"What is 20% of\n50+10 =",
			"so 12 divided by\n5+3 =",
			"20% of ($50+10=$",
			"12 divided by ($5+3=$",
			"$12+$ $5+3=$",
			"12\n+\n5+3 =",
			"12\n-\n5+3 =",
			"12 cm +\n5+3 =",
			"5 apples +\n5+3 =",
			"12 + (\n5+3 =",
			"sqrt(\n16+9 =",
			"3 ($16+9=$",
			"2 *3*\n5+3 =",
			"12\n· 5 + 1 =",
		] {
			assert_eq!(at(tail), None, "{tail}");
		}
	}

	#[test]
	fn a_line_above_that_only_ends_in_a_sign_leaves_the_sum_below_it_whole() {
		for above in ["---", "***", "+---+", "**Work**", "**5**", "*Part 1*", "_note_", "_Part 1_", "C++", "A+", "Grade: B-", "ages 18+", "Problem 1 -", "[Part 1] -", "Part 1 of 2", "Two times", "Problem 1 –", "Problem #3 -", "Ex. 3 -", "*Answer: 5*", "$5$", "Q1 -", "Use $F=ma$ -", "He runs 3 times", "Sam runs 4 miles, 3 times", "Grade: A minus", "Problems 1-3 -", "Quiz 3/4 -", "Chapters 1 & 2 -", "HW#3 -", "(a) -", "a) -", "Lección 3 -", "- *5*", "- *Answer: 5*", "- item 2 -", "(see above", "5 * 4 = 20", "12 +\n", "[Q1] -", "[1] -", "• Q1 -", "- Q1 -", "Q1) -", "1a) -", "Q1a -", "Q1 (a) -", "p. 3 -", "Sec. 3 -", "Grade:B-", "Q&A -", "A & B -", "do 5 -", "Use $\\times$", "Notes\n-", "3 apples -"] {
			assert_eq!(at(&format!("{above}\n2+2 =")).map(|c| c.latex).as_deref(), Some("2+2"), "{above}");
		}
	}

	#[test]
	fn a_piece_after_words_a_label_or_a_list_mark_is_a_sum_of_its_own() {
		for before in ["so ", "- ", "* ", "2. ", "(a) ", "2. (a) ", "a) ", "-  ", "(check: ", "(see page 4) ", "$x=2$, ", "I had 12, ", "- (", "I had 12 ("] {
			assert_eq!(at(&format!("{before}$5+3=$")).map(|c| c.latex).as_deref(), Some("5+3"), "{before}");
		}
		for (line, latex) in [("(a) $(3+4)=$", "(3+4)"), ("(b) $(2+3)^2=$", "(2+3)^{2}"), ("2 + 2 = 4\n- $5+3=$", "5+3"), ("- 12\n- $5+3=$", "5+3"), ("12\n\n- $5+3=$", "5+3"), ("Q1\n- $5+3=$", "5+3"), ("100\n- milk\n- $5+3=$", "5+3"), ("Q1\n-3 + 4 =", "-3 + 4"), ("[1]\n-3 + 4 =", "-3 + 4"), ("1a)\n-3 + 4 =", "-3 + 4"), ("p. 3\n-3 + 4 =", "-3 + 4"), ("1.\n-3 + 4 =", "-3 + 4"), ("(1)\n-3 + 4 =", "-3 + 4"), ("20% off\n50*2 =", "50\\cdot 2")] {
			assert_eq!(at(line).map(|c| c.latex).as_deref(), Some(latex), "{line}");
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
			Some(vec![CalcDefinition { name: "x".into(), latex: Some("3".into()), is_rounded: false, is_in_degrees: false }, CalcDefinition { name: "r".into(), latex: Some("1/2".into()), is_rounded: false, is_in_degrees: false }])
		);
		assert_eq!(
			at("$r = \\frac{1}{2}$\nr + 1 =").map(|c| c.defs),
			Some(vec![CalcDefinition { name: "r".into(), latex: Some("\\frac{1}{2}".into()), is_rounded: false, is_in_degrees: false }])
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
	fn a_number_with_a_unit_after_it_is_no_clear_value() {
		for unit in ["9.8 s", "-3 m", "- 3 m", "1 000 m", "6.02e23 g", "20 C", "9.8 s =", "6.4*10^6 m", "2.5·10^-3 m", "$9.8 s$", "0.1 M", "2 l", "4 m^2", "4 m²", "20°C", "20 °C", "9.8 m/s", "9.8 m / s^2", "9.8 m s^-2", "9.8 m s^(-2)", "9.8 (m/s)", "(1/2) m"] {
			assert_eq!(x_after(&format!("x = 2\nx = {unit}")), None, "{unit}");
		}
		for unit in ["9.8 s", "9.8\\,s", "9.8\\ s", "9.8\\;s", "6.4\\times10^{6}\\,m", "\\frac{1}{2}\\,m", "9.8\\,\\frac{m}{s^2}", "9.8\\,m\\,s^{-2}", "20^\\circ C", "20^{\\circ}C", "\\dfrac{1}{2}\\,m", "\\left(\\frac{1}{2}\\right) m"] {
			assert_eq!(x_after(&format!("x = 2\n$x = {unit}$")), None, "{unit}");
		}
		for (product, value) in [("9.8s", "9.8s"), ("2 y", "2 y"), ("2*m", "2\\cdot m"), ("5 - 3 m", "5 - 3 m"), ("m", "m"), ("2 m g", "2 m g"), ("3 m/2", "3 m/2"), ("2 * m", "2 \\cdot  m"), ("6 s^2", "6 s^{2}"), ("100/(2 g)", "100/(2 g)")] {
			assert_eq!(x_after(&format!("x = {product}")).as_deref(), Some(value), "{product}");
		}
	}

	#[test]
	fn a_newer_value_anywhere_in_a_line_ends_the_older_one() {
		for line in [
			"- x = 5",
			"* x = 5",
			"• $x = 5$",
			"a) x = 5",
			"now let x = 5",
			"so $x = 5$",
			"$x$ = 5",
			"$x = 5$, as given",
			"New value: x = 5",
			"所以x = 5",
			"y = 3, x = 5",
			"y = 3; x = 5",
			"y=3,x=5",
			"y = 3 and x = 5",
			"$y = 3$ and $x = 5$",
			"$y = 3 \\quad x = 5$",
			"y = 1,000 = x = 5",
			"solve 2x = 10 → $x=5$",
			"$2x = 10 \\implies x = 5$",
			"$2x = 10 \\Rightarrow x = 5$",
			"$2x = 10 \\\\ x = 5$",
			"$2x = 10, \\text{so } x = 5$",
			"$\\begin{aligned} x &= 5 \\end{aligned}$",
			"y = 3,\\; x = 5",
			"$y = 3 \\; x = 5$",
			"$x & = 5$",
			"$\\boxed{x = 5}$",
			"∴ x = 5",
			"2x = 10 ⟹ x = 5",
			"Got it! x = 5",
			"**x = 5**",
			"so **x** = 5",
			"x &= 5",
			"x := 5",
		] {
			assert_eq!(x_after(&format!("x = 2\n{line}")), None, "{line}");
		}
		assert_eq!(x_after("x = 2\ny = x = 5").as_deref(), Some("5"));
		assert_eq!(x_after("x = 2\n- x = 5\nx = 7").as_deref(), Some("7"));
	}

	#[test]
	fn a_rounded_value_is_sent_as_a_rounded_number_and_anything_else_after_the_sign_as_none() {
		let newest = |line: &str| at(&format!("x = 2\n{line}\nx + 1 =")).unwrap().defs.pop().unwrap();
		for (line, number) in [
			("x ≈ 4.36", "4.36"),
			("$x \\approx 4.36$", "4.36"),
			("$x\\approx4.36$", "4.36"),
			("$x &\\approx -4.36$", "-4.36"),
			("x ~ 4.36", "4.36"),
			("x ~ -4.36", "-4.36"),
			("so x ≈ 4.36", "4.36"),
			("2x = 8.72, x ≈ 4.36", "4.36"),
			("x ~= 4.36", "4.36"),
			("$x \\simeq 4.36$", "4.36"),
			("$x~\\approx 4.36$", "4.36"),
			("x ≅ 4.36", "4.36"),
			("so x ≈ 4.36.", "4.36"),
			("$x \\approx 4.36$.", "4.36"),
			("x ≈ 4.36...", "4.36"),
			("x ≈ 4.36 (2 d.p.)", "4.36"),
			("x ≈ 4.36, y ≈ 2.67", "4.36"),
			("y ≈ x ≈ 4.36", "4.36"),
			("x ≈ 1.6e−19", "1.6e-19"),
		] {
			assert_eq!(newest(line), CalcDefinition { name: "x".into(), latex: Some(number.into()), is_rounded: true, is_in_degrees: false }, "{line}");
		}
		for line in ["x ≈ 3 + 4", "x ≈ 4.36 m", "x ≈ 4,360", "x ≈ 4.36*10^5", "x ≈ 4.36(10^5)", "x ≈ 4.36 million", "x ≈ y"] {
			assert_eq!(newest(line).latex, None, "{line}");
		}
	}

	#[test]
	fn an_equation_or_a_question_leaves_the_older_value() {
		for line in ["2x = 6", "2 x = 6", "y + x = 5", "y - x = 5", "(y+1) x = 5", "F = m x = 10", "f(x) = 3", "sin x = 1", "2 times x = 6", "$2 \\cdot x = 6$", "Δx = 5", "so x == 5", "so x <= 5", "what is x =", "solve x = 2y for y", "P(x = 5) = 0.3", "$2\\, x = 6$", "$2\\ x = 6$", "$F = m\\, x = 10$", "3! x = 12", "2**x = 8", "$v_\\text{avg} x = 10$", "$v_{\\text{avg}} x = 10$", "$\\sum_{x=1}^{5} x = 15$", "x_1 = 5", "2x ≈ 8", "sin x ≈ 1", "x ~ N(0,1)", "x ≈"] {
			assert_eq!(x_after(&format!("x = 2\n{line}")).as_deref(), Some("2"), "{line}");
		}
		assert_eq!(at("- x = 5\nx + 1 =").map(|c| c.defs), Some(vec![]), "a letter with no value on a line above");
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
				defs: vec![CalcDefinition { name: "x".into(), latex: Some("2".into()), is_rounded: false, is_in_degrees: false }],
				at: 20,
				in_piece: true,
			})
		);
	}

	#[test]
	fn an_equals_sign_in_the_limits_of_a_sum_does_not_end_a_part() {
		assert_eq!(at("$\\sum_{n=1}^{10} n=$").map(|c| c.latex).as_deref(), Some("\\sum_{n=1}^{10}n"));
		assert_eq!(at("$s = \\sum_{n=1}^{10} n=$").map(|c| c.latex).as_deref(), Some("\\sum_{n=1}^{10}n"));
		for (typed, whole) in [("$\\sum_{n=1}^{10} n$ =", "\\sum_{n=1}^{10}n"), ("$\\prod_{k=1}^{5} k$ =", "\\prod_{k=1}^{5}k"), ("solve x = $\\sum_{n=1}^{4} n$", "x = \\sum_{n=1}^{4}n")] {
			assert_eq!(at(typed).map(|c| c.latex.trim().to_owned()).as_deref(), Some(whole), "{typed}");
		}
		for typed in ["$x = 3$ =", "$3+4=$ =", "$P_{X=1}$ 2+2 =", "$\\sum_{n=1}^{3} n$ -\n5+3 ="] {
			assert_eq!(at(typed), None, "{typed}");
		}
		assert_eq!(x_after("$x = \\sum_{n=1}^{4} n=10$").as_deref(), Some("10"));
		assert_eq!(x_after("$x = \\sum_{n=1}^{4} n^2 = 30$").as_deref(), Some("30"));
		assert_eq!(x_after("$x = \\sum_{n=1}^{4} n$").as_deref(), Some("\\sum_{n=1}^{4}n"));
		assert_eq!(x_after("$x = \\frac{1}{2} y = 5$"), None);
	}

	#[test]
	fn nothing_after_a_piece_goes_under_its_sum_sign() {
		for typed in ["$\\prod_{k=1}^{3} k$ * 2 =", "$\\prod_{k=1}^{3} k$ / 2 =", "$\\prod_{k=1}^{3} k$ $\\cdot 2$ =", "$\\sum_{n=1}^{4} n$^2 =", "n = 4\n$\\sum_{n=1}^{4} n$ / n =", "solve $\\prod_{k=1}^{3} k$ * x = 12"] {
			assert_eq!(at(typed), None, "{typed}");
		}
		for typed in ["2 * $\\prod_{k=1}^{3} k$ =", "($\\prod_{k=1}^{3} k$) * 2 =", "$\\prod_{k=1}^{3} k$ + 2 =", "$\\sum_{n=1}^{4} n$ / 4 ="] {
			assert!(at(typed).is_some(), "{typed}");
		}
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
