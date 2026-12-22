//! Pure Rust parser for the writing boxes' inline `=` calculator:
//! finds a calculation at the caret (an expression ending in `=` or `solve <equation>`),
//! gathers prior-line variable definitions (`x = 3`), converts plain typing into LaTeX for
//! the compute engine, and computes the text edit applied when keeping an answer.

use gs_json::{Json, json};

/// A letter given a value on a line above (`x = 3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalcDefinition {
	pub(crate) name: String,
	pub(crate) latex: String,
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct MathSpan<'a> {
	from: usize,
	to: usize,
	latex: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
	Num(String),
	Word(String),
	Op(char),
	Space,
	Math(String),
	Other(char),
}

/// The `$...$` pieces, left to right (one line, never starting or ending with whitespace, closing
/// `$` not followed by an ASCII digit, `\$` treated as a literal dollar).
fn math_spans(text: &str) -> Vec<MathSpan<'_>> {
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

fn constant_latex(word: &str) -> Option<&'static str> {
	Some(match word {
		"pi" => "\\pi",
		"inf" | "infinity" => "\\infty",
		_ => return None,
	})
}

fn is_special(word: &str) -> bool {
	matches!(word, "sqrt" | "abs" | "int")
}

fn is_diff_word(word: &str) -> bool {
	let bytes = word.as_bytes();
	bytes.len() == 2 && bytes[0] == b'd' && bytes[1].is_ascii_alphabetic()
}

fn is_op_char(ch: char) -> bool {
	"+-−*×·⋅/÷^_()|!%°²³√π∞=".contains(ch)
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
		let mut j = i + 1;
		if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
			j += 1;
		}
		let digit_start = j;
		while j < bytes.len() && bytes[j].is_ascii_digit() {
			j += 1;
		}
		if j > digit_start && !bytes.get(j).is_some_and(u8::is_ascii_alphabetic) {
			i = j;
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
			tokens.push(if is_op_char(ch) { Token::Op(ch) } else { Token::Other(ch) });
			i += ch.len_utf8();
		}
	}
	tokens
}

fn line_tokens(line: &str) -> Vec<Token> {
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

fn is_calc_token(tok: &Token) -> bool {
	match tok {
		Token::Other(_) => false,
		Token::Op(op) => *op != '=',
		Token::Word(w) => w.len() == 1 || function_latex(w).is_some() || constant_latex(w).is_some() || is_special(w) || is_diff_word(w),
		Token::Math(latex) => !latex.contains('='),
		Token::Num(_) | Token::Space => true,
	}
}

fn number_latex(v: &str) -> String {
	if let Some(idx) = v.find(['e', 'E']) {
		format!("{}\\times10^{{{}}}", &v[..idx], &v[idx + 1..])
	} else {
		v.to_owned()
	}
}

fn skip_spaces(tokens: &[Token], i: &mut usize) {
	while matches!(tokens.get(*i), Some(Token::Space)) {
		*i += 1;
	}
}

/// Maximum nested group / argument recursion depth allowed in `convert`.
const MAX_PARSE_DEPTH: usize = 32;

fn parse_group(tokens: &[Token], i: &mut usize, nest: usize) -> Option<String> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let mut level = 0_usize;
	for (j, tok) in tokens.iter().enumerate().skip(*i) {
		if matches!(tok, Token::Op('(')) {
			level += 1;
		} else if matches!(tok, Token::Op(')')) {
			level = level.saturating_sub(1);
			if level == 0 {
				let inner = convert_inner(&tokens[*i + 1..j], false, nest + 1)?;
				*i = j + 1;
				return Some(inner);
			}
		}
	}
	None
}

fn parse_argument(tokens: &[Token], i: &mut usize, nest: usize) -> Option<String> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let mut signs = String::new();
	loop {
		skip_spaces(tokens, i);
		match tokens.get(*i) {
			Some(Token::Op('-' | '−')) => {
				signs.push('-');
				*i += 1;
			}
			Some(Token::Op('+')) => {
				*i += 1;
			}
			_ => break,
		}
	}
	let tok = tokens.get(*i)?;
	let body = if matches!(tok, Token::Op('(')) {
		parse_group(tokens, i, nest + 1)?
	} else {
		*i += 1;
		match tok {
			Token::Num(v) => number_latex(v),
			Token::Math(latex) => latex.clone(),
			Token::Op('π') => "\\pi".to_owned(),
			Token::Word(w) => constant_latex(w).map(str::to_owned).or_else(|| (w.len() == 1).then(|| w.clone()))?,
			_ => return None,
		}
	};
	Some(format!("{signs}{body}"))
}

fn convert_word(tokens: &[Token], i: &mut usize, integral: &mut bool, nest: usize, out: &mut String) -> Option<()> {
	let Token::Word(w) = &tokens[*i] else { return None };
	if w == "d"
		&& matches!(tokens.get(*i + 1), Some(Token::Op('/')))
		&& let Some(Token::Word(after)) = tokens.get(*i + 2)
		&& is_diff_word(after)
	{
		out.push_str(&format!("\\frac{{d}}{{{after}}}"));
		*i += 3;
		return Some(());
	}
	*i += 1;
	if let Some(f) = function_latex(w) {
		out.push_str(f);
		out.push(' ');
	} else if let Some(c) = constant_latex(w) {
		out.push_str(c);
		out.push(' ');
	} else if w == "sqrt" {
		let arg = parse_argument(tokens, i, nest + 1)?;
		out.push_str(&format!("\\sqrt{{{arg}}}"));
	} else if w == "abs" {
		skip_spaces(tokens, i);
		if !matches!(tokens.get(*i), Some(Token::Op('('))) {
			return None;
		}
		let inner = parse_group(tokens, i, nest + 1)?;
		out.push_str(&format!("\\left|{inner}\\right|"));
	} else if w == "int" {
		*integral = true;
		if matches!(tokens.get(*i), Some(Token::Op('_'))) {
			*i += 1;
			let lower = parse_argument(tokens, i, nest + 1)?;
			if !matches!(tokens.get(*i), Some(Token::Op('^'))) {
				return None;
			}
			*i += 1;
			let upper = parse_argument(tokens, i, nest + 1)?;
			out.push_str(&format!("\\int_{{{lower}}}^{{{upper}}} "));
		} else {
			out.push_str("\\int ");
		}
	} else if *integral && is_diff_word(w) {
		out.push_str(&format!("\\,{w}"));
	} else if w.len() == 1 {
		out.push_str(w);
	} else {
		return None;
	}
	Some(())
}

struct OpState<'a> {
	allow_equals: bool,
	depth: i32,
	bars: usize,
	nest: usize,
	out: &'a mut String,
}

fn convert_op(tokens: &[Token], i: &mut usize, state: &mut OpState<'_>) -> Option<()> {
	let Token::Op(op) = tokens[*i] else { return None };
	*i += 1;
	match op {
		'+' | '-' | '!' => state.out.push(op),
		'−' => state.out.push('-'),
		'*' | '×' | '·' | '⋅' => state.out.push_str("\\cdot "),
		'/' | '÷' => state.out.push('/'),
		'(' => {
			state.depth += 1;
			if state.depth as usize + state.nest > MAX_PARSE_DEPTH {
				return None;
			}
			state.out.push('(');
		}
		')' => {
			state.depth -= 1;
			if state.depth < 0 {
				return None;
			}
			state.out.push(')');
		}
		'|' => {
			state.bars += 1;
			state.out.push('|');
		}
		'%' => state.out.push_str("\\%"),
		'°' => state.out.push_str("^{\\circ}"),
		'²' => state.out.push_str("^{2}"),
		'³' => state.out.push_str("^{3}"),
		'π' => state.out.push_str("\\pi "),
		'∞' => state.out.push_str("\\infty "),
		'√' => {
			let arg = parse_argument(tokens, i, state.nest + 1)?;
			state.out.push_str(&format!("\\sqrt{{{arg}}}"));
		}
		'^' => {
			let arg = parse_argument(tokens, i, state.nest + 1)?;
			state.out.push_str(&format!("^{{{arg}}}"));
		}
		'=' => {
			if !state.allow_equals {
				return None;
			}
			state.out.push('=');
		}
		_ => return None,
	}
	Some(())
}

fn convert(tokens: &[Token], allow_equals: bool) -> Option<String> {
	convert_inner(tokens, allow_equals, 0)
}

fn convert_inner(tokens: &[Token], allow_equals: bool, nest: usize) -> Option<String> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let mut out = String::new();
	let mut state = OpState { allow_equals, depth: 0, bars: 0, nest, out: &mut out };
	let mut integral = false;
	let mut i = 0_usize;

	while i < tokens.len() {
		match &tokens[i] {
			Token::Other(_) => return None,
			Token::Space => {
				state.out.push(' ');
				i += 1;
			}
			Token::Num(v) => {
				state.out.push_str(&number_latex(v));
				i += 1;
			}
			Token::Math(latex) => {
				state.out.push('{');
				state.out.push_str(latex);
				state.out.push('}');
				i += 1;
			}
			Token::Word(_) => convert_word(tokens, &mut i, &mut integral, state.nest, state.out)?,
			Token::Op(_) => convert_op(tokens, &mut i, &mut state)?,
		}
	}

	let (depth, bars) = (state.depth, state.bars);
	let latex = out.trim();
	(depth == 0 && bars.is_multiple_of(2) && !latex.is_empty()).then(|| latex.to_owned())
}

fn bad_start(tok: &Token) -> bool {
	matches!(tok, Token::Space) || matches!(tok, Token::Op(op) if "*×·⋅/÷^)!%°²³".contains(*op))
}

/// Whether `tok` joins what stands on its two sides into one calculation.
fn is_joining(tok: &Token) -> bool {
	matches!(tok, Token::Op(c) | Token::Other(c) if "+-−±*×·⋅/÷^_".contains(*c))
}

/// Whether the calculation starting at `tokens[s]` is only the tail of a longer one, as `500` is in
/// `1,000 + 500`, or `3 + 4` in `rate * 3 + 4`. Its answer would be wrong for what was typed.
fn cut_from_a_longer_sum(tokens: &[Token], s: usize) -> bool {
	let dropped = &tokens[..s];
	let Some(last) = dropped.iter().rposition(|tok| !matches!(tok, Token::Space)) else { return false };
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
		Token::Op('-' | '−') => touching || after_a_group || matches!(tokens.get(s + 1), Some(Token::Space)),
		_ => false,
	};
	let before = dropped[..last].iter().rev().find(|tok| !matches!(tok, Token::Space));
	let joined = match &dropped[last] {
		Token::Op('=') => false,
		_ if adds_on => true,
		// A line may start with a star or a dash that only marks a list's row.
		tok if is_joining(tok) => before.is_some(),
		Token::Word(w) => touching || is_special(w) || function_latex(w).is_some(),
		Token::Num(_) | Token::Math(_) | Token::Op('²' | '³' | '°' | '%') => touching,
		Token::Op(')') => touching && after_a_group,
		Token::Op('√') => true,
		// A Greek letter is a name in a formula, and a comma or a colon inside a number is part of it.
		Token::Other(c) => {
			let in_a_number = matches!(tokens[s], Token::Num(_)) && last > 0 && matches!(dropped[last - 1], Token::Num(_));
			touching && (in_a_number || ('Α'..='ω').contains(c)) || before.is_some_and(is_joining)
		}
		_ => false,
	};
	joined || open > 0
}

fn line_at(text: &str, pos: usize) -> (usize, usize) {
	let start = text[..pos].rfind('\n').map_or(0, |idx| idx + 1);
	let end = text[pos..].find('\n').map_or(text.len(), |rel| pos + rel);
	(start, end)
}

/// What a line says after the number of a list's row (`2. 3+4`). Only a space after the dot makes it
/// one, since `2.5` and `2.+3` are parts of a sum.
fn after_list_mark(line: &str) -> &str {
	let row = line.trim_start();
	let rest = row.trim_start_matches(|c: char| c.is_ascii_digit());
	match rest.strip_prefix('.') {
		Some(after) if rest.len() < row.len() && after.starts_with(char::is_whitespace) => after.trim_start(),
		_ => line,
	}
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
	(name.is_ascii_alphabetic() && name != 'e' && name != 'i').then_some((name, rhs))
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
		Token::Math(_) => false,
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
	let mut values = Vec::new();
	for part in parts {
		let tokens = line_tokens(part);
		if is_chain && (may_name_another_letter(&tokens) || is_latex && !is_one_latex_value(&tokens)) {
			return None;
		}
		values.push(if is_latex { part.trim().to_owned() } else { convert(&tokens, false)? });
	}
	let value = values.pop()?;
	// An exact answer is kept beside its decimal, which the engine cannot take as one value.
	if value.contains("\\approx") { values.pop() } else { Some(value) }
}

/// Letters given a value on whole lines above (`x = 3`, `$r = \frac{1}{2}$`), in the lines' order, since
/// a letter's newer value may use its older one; `e` and `i` stay constants.
fn definitions(text: &str) -> Vec<CalcDefinition> {
	let mut defs: Vec<CalcDefinition> = Vec::new();
	for line in text.split('\n') {
		let row = after_list_mark(line.trim());
		let piece = row.strip_prefix('$').and_then(|s| s.strip_suffix('$'));
		let Some((letter, rhs)) = parse_single_letter_assign(piece.unwrap_or(row)) else { continue };
		let name = letter.to_string();
		match assigned_value(rhs, piece.is_some()) {
			Some(latex) => defs.push(CalcDefinition { name, latex }),
			// The older value no longer holds, and no answer is better than a wrong one.
			None => defs.retain(|def| def.name != name),
		}
	}
	defs
}

fn value_at(line: &str, line_start: usize, caret: usize, defs: &[CalcDefinition]) -> Option<Calculation> {
	let trimmed = line.trim_end();
	if let Some(last) = math_spans(line).last()
		&& last.to == trimmed.len()
		&& let Some(before_eq) = last.latex.trim_end().strip_suffix('=')
	{
		let latex = before_eq.rsplit('=').next().unwrap_or("").trim();
		if latex.is_empty() {
			return None;
		}
		return Some(Calculation {
			kind: CalcKind::Value,
			latex: latex.to_owned(),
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
	let mut from = tokens.len();
	while from > first && is_calc_token(&tokens[from - 1]) {
		from -= 1;
	}
	for s in from..tokens.len() {
		if bad_start(&tokens[s]) {
			continue;
		}
		if let Some(latex) = convert(&tokens[s..], false) {
			let whole = !cut_from_a_longer_sum(&tokens, s);
			return whole.then(|| Calculation { kind: CalcKind::Value, latex, variable: None, defs: defs.to_vec(), at: caret, in_piece: false });
		}
		if matches!(tokens[s], Token::Op('(' | '|')) {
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
	let defs = definitions(&text[..start]);
	solve_at(line, caret, &defs).or_else(|| value_at(line, start, caret, &defs))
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
		] {
			assert_eq!(at(line).map(|c| c.latex).as_deref(), Some(latex), "{line}");
		}
	}

	#[test]
	fn gathers_prior_line_definitions_skipping_constants() {
		assert_eq!(
			at("x = 3\nr = 1/2\nx^2 + r =").map(|c| c.defs),
			Some(vec![CalcDefinition { name: "x".into(), latex: "3".into() }, CalcDefinition { name: "r".into(), latex: "1/2".into() }])
		);
		assert_eq!(at("e = 5\ni = 2\ne^2 =").map(|c| c.defs), Some(vec![]));
		assert_eq!(
			at("$r = \\frac{1}{2}$\nr + 1 =").map(|c| c.defs),
			Some(vec![CalcDefinition { name: "r".into(), latex: "\\frac{1}{2}".into() }])
		);
	}

	/// The value `x` has after the given lines, which is the last one the engine is sent.
	fn x_after(lines: &str) -> Option<String> {
		let defs = at(&format!("{lines}\nx + 1 =")).unwrap().defs;
		defs.into_iter().rfind(|def| def.name == "x").map(|def| def.latex)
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
				defs: vec![CalcDefinition { name: "x".into(), latex: "2".into() }],
				at: 20,
				in_piece: true,
			})
		);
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
