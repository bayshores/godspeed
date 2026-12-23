//! Turns the tokens of a calculation into the LaTeX the compute engine reads, or into nothing when
//! what was typed has no clear reading, since a wrong answer is worse than none.

use super::calc_piece::piece_tokens;
use super::calc_reach::{argument_end, derivative_sign, ends_argument, goes_on_a_limit, goes_on_under_a_slash, group_end, has_loose_degrees, is_unclear_derivative, is_unclear_differential, mark_end, may_divide_by_a_fraction, numbers_a_letter, stacked_fraction, takes_a_value, value_end, value_follows};
use super::calc_tokens::{Token, constant_latex, function_latex, is_diff_word, is_minus, is_proper, is_times, is_unclear_power, proper_fraction, skip_spaces};

fn number_latex(v: &str) -> String {
	if let Some(idx) = v.find(['e', 'E']) {
		format!("{}\\times10^{{{}}}", &v[..idx], v[idx + 1..].replace(is_minus, "-"))
	} else {
		v.to_owned()
	}
}

/// Whether `number` goes on a number written in groups of three digits (`1 000`, `12 345.67`).
fn is_digit_group(number: &str) -> bool {
	number.split_once('.').map_or(number, |(whole, _)| whole).len() == 3 && number.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// Writes the number at `i` with the digit groups that go on it, and a mixed number (`2 3/4`) as the
/// sum it stands for.
fn convert_number(tokens: &[Token], i: &mut usize, out: &mut String) -> Option<()> {
	let Token::Num(first) = &tokens[*i] else { return None };
	if is_unclear_power(tokens, *i) {
		return None;
	}
	let is_whole = first.bytes().all(|b| b.is_ascii_digit());
	let mut may_go_on = is_whole && first.len() <= 3 && !first.starts_with('0');
	let is_bottom = matches!(&tokens[..*i], [.., Token::Num(_), Token::Op('/')]);
	let before = tokens[..*i].iter().rev().find(|tok| !matches!(tok, Token::Space) && !matches!(tok, Token::Op(op) if is_minus(*op)));
	let is_divisor = matches!(before, Some(Token::Op('/' | '÷')));
	*i += 1;
	if let Some((top, bottom)) = proper_fraction(&tokens[*i..]) {
		let after = *i + 4;
		// In `2 3/4^2` and `2 3/4x` what follows may go on the 4 alone.
		let is_held = mark_end(tokens, after, "^²³!%°").is_some() || !matches!(tokens.get(after), Some(Token::Space)) && value_follows(tokens, after);
		// In `1 500/1000` the 500 may also go on the 1.
		if !is_whole || is_bottom || is_held || may_go_on && top.len() == 3 {
			return None;
		}
		out.push_str(&format!("({first}+{top}/{bottom})"));
		*i = after;
		return Some(());
	}
	let mut number = number_latex(first);
	while may_go_on
		&& let [Token::Space, Token::Num(next), ..] = &tokens[*i..]
		&& is_digit_group(next)
		&& proper_fraction(&tokens[*i..]).is_none()
	{
		number.push_str(next);
		*i += 2;
		may_go_on = next.len() == 3;
	}
	if let Some((top, bottom, after)) = stacked_fraction(tokens, *i) {
		// With a decimal among them they can only be a product.
		if [&number, top, bottom].iter().all(|part| part.bytes().all(|b| b.is_ascii_digit())) {
			if !is_proper(top, bottom) || mark_end(tokens, after, "^²³!%°").is_some() {
				return None;
			}
			number = format!("({number}+\\frac{{{top}}}{{{bottom}}})");
			*i = after;
		}
	} else if is_divisor && matches!(tokens[*i..].iter().find(|tok| !matches!(tok, Token::Space)), Some(Token::Op(op)) if is_times(*op)) {
		// The engine reads `2 \cdot 10^{3}` as one number, which would put the power under the slash too.
		number = format!("{{{number}}}");
	}
	out.push_str(&number);
	Some(())
}

/// Whether a number ends at `i` and another one follows it. The engine would join their digits, and
/// after a power (`2^3 4`) the second one may belong to it.
fn splits_a_number(tokens: &[Token], i: usize) -> bool {
	matches!(tokens[i - 1], Token::Num(_)) && matches!(&tokens[i..], [Token::Num(_), ..] | [Token::Space, Token::Num(_), ..])
}

/// The LaTeX of a `$...$` piece, read by the rules of plain text.
pub(super) fn typed_latex(latex: &str) -> Option<String> {
	convert_inner(&piece_tokens(latex)?, false, 0)
}

/// A line's tokens with those of its `$...$` pieces in place, so that `$1+2$ * 3` is read as it is
/// drawn. None when a function or a root may take in all of a piece or only its start.
fn with_pieces_read(tokens: &[Token]) -> Option<Vec<Token>> {
	let mut out: Vec<Token> = Vec::new();
	for tok in tokens {
		let Token::Math(latex) = tok else {
			out.push(tok.clone());
			continue;
		};
		let piece = piece_tokens(latex)?;
		let taken = match out.iter().rfind(|tok| !matches!(tok, Token::Space)) {
			Some(before) if takes_a_value(before) || matches!(before, Token::Op('^')) => value_end(&piece, 0),
			Some(Token::Word(w)) if function_latex(w).is_some() => argument_end(&piece, 0),
			_ => Some(piece.len()),
		};
		if taken != Some(piece.len()) {
			return None;
		}
		out.extend(piece);
	}
	Some(out)
}

/// Whether the engine would answer `tokens` in radians, though they add or multiply angles in degrees.
pub(super) fn is_of_angles_in_degrees(tokens: &[Token]) -> bool {
	with_pieces_read(tokens).is_some_and(|tokens| has_loose_degrees(&tokens))
}

/// Maximum nested group / argument recursion depth allowed in `convert`.
const MAX_PARSE_DEPTH: usize = 32;

/// The engine reads `2 \cdot 10^{3}` as one number, and a fraction beside it as added to that number.
fn ends_in_a_power_of_ten(latex: &str) -> bool {
	let power = latex.trim_end().strip_suffix('}').and_then(|latex| latex.rsplit_once("10^{"));
	power.is_some_and(|(_, power)| power.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
}

/// The LaTeX of a sign that is made of parts, such as a fraction.
fn built_latex(tex: &[&str], parts: &[Vec<Token>], nest: usize) -> Option<String> {
	let (first, after_parts) = tex.split_first()?;
	let mut out = (*first).to_owned();
	for (part, after) in parts.iter().zip(after_parts) {
		out.push_str(&convert_inner(part, false, nest + 1)?);
		out.push_str(after);
	}
	Some(out)
}

fn parse_group(tokens: &[Token], i: &mut usize, nest: usize) -> Option<String> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let end = group_end(tokens, *i)?;
	let inner = convert_inner(&tokens[*i + 1..end - 1], false, nest + 1)?;
	*i = end;
	Some(inner)
}

fn parse_argument(tokens: &[Token], i: &mut usize, nest: usize) -> Option<String> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let mut signs = String::new();
	loop {
		skip_spaces(tokens, i);
		match tokens.get(*i) {
			Some(Token::Op(op)) if is_minus(*op) => {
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
	if is_unclear_power(tokens, *i) {
		return None;
	}
	let body = if matches!(tok, Token::Op('(')) {
		let inner = parse_group(tokens, i, nest + 1)?;
		// A sign takes away the whole bracket, not only what stands first in it.
		if signs.is_empty() { inner } else { format!("({inner})") }
	} else {
		*i += 1;
		match tok {
			Token::Num(v) => number_latex(v),
			Token::Built(tex, parts) => built_latex(tex, parts, nest)?,
			Token::Op('π') => "\\pi".to_owned(),
			Token::Word(w) => constant_latex(w).map(str::to_owned).or_else(|| (w.len() == 1).then(|| w.clone()))?,
			_ => return None,
		}
	};
	Some(format!("{signs}{body}"))
}

/// The power after a `^`, with the `!` and `%` that belong to it: `2^3!` is 2 to the power of 3!.
fn parse_exponent(tokens: &[Token], i: &mut usize, nest: usize) -> Option<String> {
	skip_spaces(tokens, i);
	let is_group = matches!(tokens.get(*i), Some(Token::Op('(') | Token::Built(..)));
	let mut power = parse_argument(tokens, i, nest)?;
	if is_group && mark_end(tokens, *i, "!%").is_some() {
		power = format!("({power})");
	}
	while let Some(end) = mark_end(tokens, *i, "!%") {
		*i = end - 1;
		let mut state = OpState { allow_equals: false, depth: 0, bars: 0, nest, out: &mut power };
		convert_op(tokens, i, &mut state)?;
	}
	Some(power)
}

/// Writes the function at `i` with its argument in brackets, since the engine lets a function without
/// them take in the multiplication after it (`cos 60° * 10`).
fn convert_function(tokens: &[Token], i: &mut usize, nest: usize, out: &mut String) -> Option<()> {
	if nest >= MAX_PARSE_DEPTH {
		return None;
	}
	let Token::Word(w) = &tokens[*i] else { return None };
	out.push_str(function_latex(w)?);
	*i += 1;
	if w == "log"
		&& let Some(Token::Built(tex, parts)) = tokens.get(*i)
		&& tex.first() == Some(&"_{")
	{
		out.push_str(&built_latex(tex, parts, nest)?);
		*i += 1;
	} else if w == "log"
		&& let Some(Token::Num(base)) = tokens.get(*i)
		&& base.bytes().all(|b| b.is_ascii_digit())
		&& value_follows(tokens, *i + 1)
	{
		// A number that touches `log` is its base when a value follows it, and in `log2x` it may be either.
		if !matches!(tokens[*i + 1], Token::Space | Token::Op('(')) {
			return None;
		}
		out.push_str(&format!("_{{{base}}}"));
		*i += 1;
	}
	skip_spaces(tokens, i);
	if matches!(tokens.get(*i), Some(Token::Op('^' | '²' | '³'))) {
		convert_op(tokens, i, &mut OpState { allow_equals: false, depth: 0, bars: 0, nest, out })?;
		skip_spaces(tokens, i);
	}
	let start = *i;
	let argument = match tokens.get(start)? {
		Token::Op('(') => parse_group(tokens, i, nest)?,
		Token::Word(inner) if function_latex(inner).is_some() => {
			let mut argument = String::new();
			convert_function(tokens, i, nest + 1, &mut argument)?;
			if !ends_argument(tokens, start, *i) {
				return None;
			}
			argument
		}
		_ => {
			*i = argument_end(tokens, start)?;
			convert_inner(&tokens[start..*i], false, nest + 1)?
		}
	};
	out.push_str(&format!("({argument})"));
	Some(())
}

fn convert_word(tokens: &[Token], i: &mut usize, integral: &mut bool, nest: usize, out: &mut String) -> Option<()> {
	let Token::Word(w) = &tokens[*i] else { return None };
	if let Some((letter, len)) = derivative_sign(&tokens[*i..]) {
		out.push_str(&format!("\\frac{{d}}{{d{letter}}}"));
		*i += len;
		return Some(());
	}
	if function_latex(w).is_some() {
		return convert_function(tokens, i, nest, out);
	}
	*i += 1;
	if let Some(c) = constant_latex(w) {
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
			if goes_on_a_limit(tokens, *i) {
				return None;
			}
			out.push_str(&format!("\\int_{{{lower}}}^{{{upper}}} "));
			// The number after the limits is not the end of the upper one.
			skip_spaces(tokens, i);
		} else {
			out.push_str("\\int ");
		}
	} else if *integral && is_unclear_differential(tokens, *i - 1) {
		return None;
	} else if *integral && is_diff_word(w) {
		out.push_str(&format!("\\,{w}"));
	} else if matches!(w.as_str(), "e" | "E") {
		// The engine reads `2e + 3` as a power of ten.
		out.push_str(&format!("{{{w}}}"));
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
		'+' | '!' => state.out.push(op),
		_ if is_minus(op) => state.out.push('-'),
		_ if is_times(op) => state.out.push_str("\\cdot "),
		'/' | '÷' if goes_on_under_a_slash(tokens, *i, state.bars) || may_divide_by_a_fraction(tokens, *i) => return None,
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
		// Between two values the sign asks for a remainder, which the engine reads as a percentage.
		'%' if value_follows(tokens, *i) => return None,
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
			let arg = parse_exponent(tokens, i, state.nest + 1)?;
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
	// A power of a power has two readings, and the engine takes `2 \cdot 10^{3}^{2}` for a third one.
	if "^²³".contains(op) && mark_end(tokens, *i, "^²³").is_some() {
		return None;
	}
	Some(())
}

pub(super) fn convert(tokens: &[Token], allow_equals: bool) -> Option<String> {
	convert_inner(&with_pieces_read(tokens)?, allow_equals, 0)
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
		if is_unclear_derivative(tokens, i) {
			return None;
		}
		match &tokens[i] {
			Token::Other(_) | Token::Math(_) => return None,
			Token::Space => {
				state.out.push(' ');
				i += 1;
			}
			Token::Num(_) => convert_number(tokens, &mut i, state.out)?,
			Token::Built(tex, parts) => {
				if ends_in_a_power_of_ten(state.out) {
					state.out.push_str("\\cdot ");
				}
				state.out.push_str(&built_latex(tex, parts, state.nest)?);
				i += 1;
			}
			Token::Word(_) => convert_word(tokens, &mut i, &mut integral, state.nest, state.out)?,
			Token::Op(_) => convert_op(tokens, &mut i, &mut state)?,
		}
		if splits_a_number(tokens, i) || numbers_a_letter(tokens, i) {
			return None;
		}
	}

	let (depth, bars) = (state.depth, state.bars);
	let latex = out.trim();
	(depth == 0 && bars.is_multiple_of(2) && !latex.is_empty()).then(|| latex.to_owned())
}

#[cfg(test)]
mod tests {
	use super::super::calc_tokens::line_tokens;
	use super::*;

	fn latex(typed: &str) -> Option<String> {
		convert(&line_tokens(typed), false)
	}

	fn assert_reads(cases: &[(&str, &str)]) {
		for (typed, expected) in cases {
			assert_eq!(latex(typed).as_deref(), Some(*expected), "{typed}");
		}
	}

	fn assert_unclear(cases: &[&str]) {
		for typed in cases {
			assert_eq!(latex(typed), None, "{typed}");
		}
	}

	#[test]
	fn numbers_beside_each_other_are_one_mixed_number_or_unclear() {
		assert_reads(&[
			("2 3/4", "(2+3/4)"),
			("1 1/2 + 2 1/4", "(1+1/2) + (2+1/4)"),
			("-2 3/4", "-(2+3/4)"),
			("a/2 3/4", "a/(2+3/4)"),
			("4 * 2 3/4", "4 \\cdot  (2+3/4)"),
			("1 000 + 2", "1000 + 2"),
			("1 000 000", "1000000"),
			("12 345.67", "12345.67"),
			("int_0^1 2x dx", "\\int_{0}^{1} 2x \\,dx"),
		]);
		assert_unclear(&["2 3", "2 3 + 1", "1/2 3/4", "2 4/3", "1 0000", "1 500/1000", "2 3/4^2", "2 3/4x", "2^3 4", "sqrt 2 3"]);
	}

	#[test]
	fn a_function_without_brackets_takes_in_only_its_own_argument() {
		assert_reads(&[
			("cos 60° * 10", "\\cos(60^{\\circ}) \\cdot  10"),
			("ln 2 × 3", "\\ln(2) \\cdot  3"),
			("sin -x + 1", "\\sin(-x) + 1"),
			("sin 90 – 1", "\\sin(90) - 1"),
			("sin pi/3", "\\sin(\\pi /3)"),
			("sin x^2/3 - 1", "\\sin(x^{2}/3) - 1"),
			("sin^2 30°", "\\sin^{2}(30^{\\circ})"),
			("sin² 30°", "\\sin^{2}(30^{\\circ})"),
			("ln 2x", "\\ln(2x)"),
			("ln 1 1/2", "\\ln((1+1/2))"),
			("sin x cos x", "\\sin(x) \\cos(x)"),
			("sin cos x", "\\sin(\\cos(x))"),
			("|sin x|", "|\\sin(x)|"),
			("int sin x dx", "\\int  \\sin(x) \\,dx"),
			("sin(30°) * 2", "\\sin(30^{\\circ}) \\cdot  2"),
			("sin(30°) / 2", "\\sin(30^{\\circ}) / 2"),
		]);
		assert_unclear(&[
			"sin 30° / 2",
			"ln 2/0.05",
			"sin 30°/ 2",
			"sin² 30° / 2",
			"log 100 / 2",
			"3 + sin 30° / 2",
			"sin 90 ÷ 3",
			"sin cos(x) / 2",
			"sin 30° (10)",
			"sin 30° 2",
			"ln 2(3)",
			"sin x y",
			"sin",
		]);
	}

	#[test]
	fn a_degree_sign_belongs_to_a_function_or_stands_alone() {
		for alone in ["180° - 45°", "360°/5", "20°C + 5", "sin(30°) + 45°", "sin 30° + 45°", "(90° - 30°)", "sqrt(45°)", "sin(30)°", "$180^\\circ - 45^\\circ$", "$\\frac{360^\\circ}{5}$", "2 * $30^{\\circ}$", "60°/360° + 5°", "60°/360°^2", "60°/360", "(180° - 120)/360°", "(180° - 120°)/360", "(180° - 120°)^2/360°", "60°/(360°)²", "60°/360°²", "5/(180° - 120°)/360°", "5/60°/360°", "sqrt(45°)/90°"] {
			assert!(is_of_angles_in_degrees(&line_tokens(alone)), "{alone}");
		}
		for inside in ["sin(30°) * 2", "tan(90° - 30°)", "cos 60° * 10", "sin² 30° + cos^2 30°", "sin 30° cos 60°", "sin cos 60°", "|sin -30°|", "2^sin(30°)", "sin $30^\\circ$ * 2", "$\\frac{\\sin 30^\\circ}{2}$", "180 - 45", "60°/360° * π * 5^2", "45° / 180°", "(180° - 120°)/360° * π * 5^2", "60° / (180° + 180°)", "$\\frac{180^\\circ - 120^\\circ}{360^\\circ}$", "$\\frac{60^\\circ}{360^\\circ} \\cdot 25$"] {
			assert!(!is_of_angles_in_degrees(&line_tokens(inside)), "{inside}");
		}
	}

	#[test]
	fn a_number_touching_log_is_its_base_when_a_value_follows() {
		assert_reads(&[
			("log2(8)", "\\log_{2}(8)"),
			("log2 (8)", "\\log_{2}(8)"),
			("log2 8 + 1", "\\log_{2}(8) + 1"),
			("log10 100", "\\log_{10}(100)"),
			("log(100)", "\\log(100)"),
			("log100", "\\log(100)"),
			("log2 + 3", "\\log(2) + 3"),
		]);
		assert_unclear(&["log2x", "log_2(8)", "ln2(8)", "log2.5(8)"]);
	}

	#[test]
	fn marks_and_signs_of_a_power_stay_in_it() {
		assert_reads(&[
			("2^3!", "2^{3!}"),
			("(2^3)!", "(2^{3})!"),
			("2^(1+2)!", "2^{(1+2)!}"),
			("4^50%", "4^{50\\%}"),
			("2^-(1+2)", "2^{-(1+2)}"),
			("2^(1+2)", "2^{1+2}"),
			("sqrt(1+2)", "\\sqrt{1+2}"),
		]);
		assert_unclear(&["10 % 3", "2^10 % 3", "2^3^2", "2 * 10^3²", "x²^3"]);
	}

	#[test]
	fn the_letter_e_is_no_power_of_ten() {
		assert_reads(&[("2e + 3", "2{e} + 3"), ("2E - 3", "2{E} - 3"), ("2e3 + 1", "2\\times10^{3} + 1"), ("2e3x", "2\\times10^{3}x"), ("1.6e-19x", "1.6\\times10^{-19}x"), ("2e+3x", "2{e}+3x"), ("2E-3x", "2{E}-3x"), ("2e-3π", "2{e}-3\\pi"), ("2e-10 x", "2\\times10^{-10} x"), ("e^2", "{e}^{2}")]);
		assert_unclear(&["1/2e3x", "2e-10x", "2e-10π", "1.5e-3x", "1e-3m", "x^2e-10x"]);
	}

	#[test]
	fn a_piece_in_a_line_is_read_as_it_is_drawn() {
		assert_reads(&[
			("$1+2$ * 3", "1+2 \\cdot  3"),
			("$2^10$ * 3", "2^{10} \\cdot  3"),
			("$1/2$ * 10^3", "1/{2} \\cdot  10^{3}"),
			("2 $\\frac{3}{4}$", "(2+\\frac{3}{4})"),
			("sin $30^\\circ$ * 2", "\\sin(30^{\\circ}) \\cdot  2"),
			("sqrt $16$ + 1", "\\sqrt{16} + 1"),
			("2^$10$", "2^{10}"),
		]);
		assert_unclear(&["$1/2$ (4)", "1/$2$x", "sqrt $16+9$", "2^$3+1$", "sin $30^\\circ$ / 2", "sin $x+1$", "$x_1$ + 2"]);
	}

	#[test]
	fn a_piece_follows_the_rules_of_plain_text() {
		for (typed, expected) in [
			("\\cos 60^\\circ \\cdot 10", "\\cos(60^{\\circ})\\cdot 10"),
			("\\log_2 8 + 1", "\\log_{2}(8)+1"),
			("\\log 100", "\\log(100)"),
			("2\\frac{3}{4}", "(2+\\frac{3}{4})"),
			("5\\frac{9.8}{2}", "5\\frac{9.8}{2}"),
			("2.5\\frac{1}{2}", "2.5\\frac{1}{2}"),
			("2 \\cdot 10^3\\frac{1}{2}", "2\\cdot 10^{3}\\cdot \\frac{1}{2}"),
			("4^\\frac12", "4^{\\frac{1}{2}}"),
			("2^\\sqrt{4} + 1", "2^{\\sqrt{4}}+1"),
			("1/2 \\cdot 10^3", "1/{2}\\cdot 10^{3}"),
			("2e + 3", "2{e}+3"),
			("\\int_0^1 x^2 \\,dx", "\\int_{0}^{1} x^{2}\\,dx"),
			("\\sum_{n=1}^{10} n", "\\sum_{n=1}^{10}n"),
		] {
			assert_eq!(typed_latex(typed).as_deref(), Some(expected), "{typed}");
		}
		for unclear in ["2\\frac{4}{3}", "2\\frac{3}{4}^2", "\\sin 30^\\circ / 2", "\\ln{2}/0.05", "1/2.5\\frac{1}{2}", "\\cos 60^\\circ (10)", "1/2(4)", "50\\%(20)", "10^{2}^{3}"] {
			assert_eq!(typed_latex(unclear), None, "{unclear}");
		}
	}

	#[test]
	fn a_product_that_may_stand_under_a_slash_is_unclear() {
		assert_reads(&[
			("1/2 * 4", "1/{2} \\cdot  4"),
			("1/-2 * 10^3", "1/-{2} \\cdot  10^{3}"),
			("2e-5/4e-8 + 1", "2\\times10^{-5}/4\\times10^{-8} + 1"),
			("(1/2)(4)", "(1/2)(4)"),
			("4(1/2)", "4(1/2)"),
			("10/1 000", "10/1000"),
			("1/x^2 + 3", "1/x^{2} + 3"),
			("|1/2| + 3", "|1/2| + 3"),
			("int 1/x dx", "\\int  1/x \\,dx"),
			("d/dx x^2", "\\frac{d}{dx} x^{2}"),
		]);
		assert_unclear(&["1/2 (9.8)(3)^2", "10/2(4)", "10 ÷ 2(4)", "1/2x", "1/2 pi", "1/2 sin(x)", "1/x^2 y", "1/(2)(3)", "1/2 |3-5|", "1/√2 (3)", "6/ln(2) (3)", "1/sin(30) 2", "1/sin(x) cos(x)", "1/sin x cos x", "1/sin^2(x) cos(x)", "$1/\\sin^2(x)\\cos(x)$", "6/log2(8)(3)", "$6/\\log(100)(3)$"]);
	}

	#[test]
	fn a_letter_with_a_number_right_after_it_is_a_name_and_no_product() {
		assert_reads(&[("2x + 1", "2x + 1"), ("x^2", "x^{2}"), ("sqrt16", "\\sqrt{16}"), ("pi2", "\\pi 2"), ("$\\lim_{x\\to 0}2x$", "\\lim_{x\\to 0}2x"), ("$\\frac{d}{dx}2x$", "\\frac{d}{dx}2x"), ("$\\int_0^x 2t dt$", "\\int_{0}^{x} 2t\\,dt")]);
		assert_unclear(&["x2", "x2 - x1", "5C2", "R1*R2/(R1+R2)", "sqrt x2", "2^x2", "$x2 - x1$", "$\\theta 2-\\theta 1$"]);
	}

	#[test]
	fn a_division_by_what_may_be_a_whole_fraction_is_unclear() {
		assert_reads(&[
			("3/4 ÷ 2", "3/4 / 2"),
			("12 ÷ 4 × 3", "12 / {4} \\cdot  3"),
			("1/2 ÷ (3/4)", "1/2 / (3/4)"),
			("5 ÷ 1 3/4", "5 / (1+3/4)"),
			("100/4/5", "100/4/5"),
			("100 / 4 / 5", "100 / 4 / 5"),
			("1/2 * 3/4", "1/{2} \\cdot  3/4"),
		]);
		assert_unclear(&["1/2 ÷ 3/4", "1 / 2 ÷ 3 / 4", "5 ÷ 3/4", "2 1/2 ÷ 1/4", "5 ÷ x/2", "6 000 ÷ 3 000/4", "1/2 / 3/4", "$1/2 \\div 3/4$"]);
	}

	#[test]
	fn a_derivative_whose_reach_is_unclear_gives_nothing() {
		assert_reads(&[
			("d/dx (x+1)/2", "\\frac{d}{dx} (x+1)/2"),
			("d/dx (x+1)*3", "\\frac{d}{dx} (x+1)\\cdot 3"),
			("|d/dx (x^2)| + x", "|\\frac{d}{dx} (x^{2})| + x"),
			("d/dx (x+1)^2 + 3x", "\\frac{d}{dx} (x+1)^{2} + 3x"),
			("d/dx x(x+1)", "\\frac{d}{dx} x(x+1)"),
			("(d/dx (x+1))(x+2)", "(\\frac{d}{dx} (x+1))(x+2)"),
			("d/dx d/dx x^3", "\\frac{d}{dx} \\frac{d}{dx} x^{3}"),
			("d/dx (d/dx x^3)", "\\frac{d}{dx} (\\frac{d}{dx} x^{3})"),
			("d/dx 2 1/2", "\\frac{d}{dx} (2+1/2)"),
			("d/dx (x^2) * d/dx (x^3)", "\\frac{d}{dx} (x^{2}) \\cdot  \\frac{d}{dx} (x^{3})"),
			("$\\frac{d}{dx}(x^2)+\\frac{d}{dx}(x^3)$", "\\frac{d}{dx}(x^{2})+\\frac{d}{dx}(x^{3})"),
		]);
		assert_unclear(&[
			"d/dx (x+1)(x+2)",
			"d/dx (x^2) * d/dx (x^3) * x",
			"d/dx int x^2 dx",
			"d/dx (x+1)^2(x+2)",
			"d/dx (x^2+1)/(x-1)",
			"d/dx (sin x)/x",
			"d/dx (x+1) * 2^-x",
			"d/dx (x+1)|2 - x|",
			"d/dx (3)(x+1)",
			"d/dx 2 1/2 * x",
			"d/dx d/dx (x^2) + 3x",
			"d/dx x^2 + d/dx x^3",
			"d/dx x^2 + (d/dx x^3)",
			"d/dx x^2 * d/dx x^3",
			"$\\frac{d}{dx}(x^2+1)(x^3+2)$",
			"$\\frac{d}{dx}(x+1)\\frac{x}{2}$",
			"$\\frac{d}{d\\theta}(\\theta+1)(\\theta+2)$",
			"$\\frac{d^2}{dx^2}(x+1)(x+2)$",
			"$\\frac{d}{dx} \\sin x+\\frac{d}{dx} \\cos x$",
			"$\\frac{d}{dx} x^2+\\frac{\\frac{d}{dx} x^3}{2}$",
		]);
	}

	#[test]
	fn an_integral_whose_reach_is_unclear_gives_nothing() {
		assert_reads(&[
			("int x dx/2", "\\int  x \\,dx/2"),
			("int_0^1 x dx + x", "\\int_{0}^{1} x \\,dx + x"),
			("|int_0^2 x dx| + x", "|\\int_{0}^{2} x \\,dx| + x"),
			("int_0^1 x dx / int_0^1 x^2 dx", "\\int_{0}^{1} x \\,dx / \\int_{0}^{1} x^{2} \\,dx"),
			("$\\int \\frac{dx}{x}$", "\\int \\frac{dx}{x}"),
			("int_0^2 pi x dx", "\\int_{0}^{2} \\pi  x \\,dx"),
			("int_0^(2pi) sin x dx", "\\int_{0}^{2\\pi} \\sin(x) \\,dx"),
			("int_0^1x^2 dx", "\\int_{0}^{1} x^{2} \\,dx"),
			("int_0^2e^x dx", "\\int_{0}^{2} {e}^{x} \\,dx"),
			("int_0^2sin(x) dx", "\\int_{0}^{2} \\sin(x) \\,dx"),
			("int_0^2pi dx", "\\int_{0}^{2} \\pi  \\,dx"),
			("int_0^1 int_0^2 x y dx dy", "\\int_{0}^{1} \\int_{0}^{2} x y \\,dx \\,dy"),
			("$\\int_0^2\\pi x\\,dx$", "\\int_{0}^{2} \\pi x\\,dx"),
		]);
		assert_unclear(&["int dx/x", "int_0^1 dx/(1+x^2)", "int_1^2 dx/sin(x)", "int dx x^2", "$\\int dx/x$", "int_0^2pi sin x dx", "int_0^2π x dx", "int_1^2 (dx/x) x"]);
		assert_unclear(&["int_0^2a x dx", "int_0^2x t dt", "int_0^2sqrt(2) x dx", "int_0^2√2 x dx", "int_0^2e x dx"]);
		assert_unclear(&["int x dx dy", "int x dx^2", "int_0^1 x^2 dx/dt", "$\\int_1^2 d\\theta/\\theta$", "$\\int_0^1 d\\theta/(1+\\theta^2)$"]);
	}

	#[test]
	fn dashes_and_signs_from_copied_text_are_read() {
		assert_reads(&[("10 ‐ 3 ‑ 2 ‒ 1", "10 - 3 - 2 - 1"), ("3 ∗ 4 ✕ 5 ⨯ 6", "3 \\cdot  4 \\cdot  5 \\cdot  6"), ("10 ∕ 2 + 1⁄4", "10 / 2 + 1/4"), ("10 – 3 + 2", "10 - 3 + 2"), ("2^–3", "2^{-3}"), ("1e–3 + 1", "1\\times10^{-3} + 1")]);
	}
}
