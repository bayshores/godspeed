//! How far each part of a calculation reaches: where a value or the argument of a function ends, and
//! whether what stands beside a slash, a derivative or an integral may belong to it.

use super::calc_piece::FRACTION;
use super::calc_tokens::{Token, constant_latex, function_latex, is_diff_word, is_minus, is_times, proper_fraction, skip_spaces};

/// The top and bottom of a `\frac` of two whole numbers, and where it ends, as in `2\frac{3}{4}`.
pub(super) fn stacked_fraction(tokens: &[Token], mut i: usize) -> Option<(&str, &str, usize)> {
	skip_spaces(tokens, &mut i);
	let Token::Built(tex, parts) = tokens.get(i)? else { return None };
	let [top, bottom] = &parts[..] else { return None };
	if *tex != FRACTION {
		return None;
	}
	let ([Token::Num(top)], [Token::Num(bottom)]) = (&top[..], &bottom[..]) else { return None };
	Some((top.as_str(), bottom.as_str(), i + 1))
}

/// Where the next sign ends, after any spaces, when it is one of `marks`.
pub(super) fn mark_end(tokens: &[Token], mut i: usize, marks: &str) -> Option<usize> {
	skip_spaces(tokens, &mut i);
	matches!(tokens.get(i), Some(Token::Op(op)) if marks.contains(*op)).then_some(i + 1)
}

/// Whether a value starts at `i`, after any spaces.
pub(super) fn value_follows(tokens: &[Token], mut i: usize) -> bool {
	skip_spaces(tokens, &mut i);
	match tokens.get(i) {
		Some(Token::Num(_) | Token::Built(..) | Token::Op('(' | '√' | 'π' | '∞')) => true,
		Some(Token::Word(w)) => !is_diff_word(w),
		_ => false,
	}
}

/// Where the spaces and minus signs from `i` on end.
fn signs_end(tokens: &[Token], i: usize) -> usize {
	let is_sign = |tok: &&Token| matches!(tok, Token::Space) || matches!(tok, Token::Op(op) if is_minus(*op));
	i + tokens[i..].iter().take_while(is_sign).count()
}

/// Where the function `name` before `i` ends, with its base, its power and its argument, as in
/// `log2(8)`, `sin^2(x)` and `sin x`.
fn function_end(tokens: &[Token], mut i: usize, name: &str) -> Option<usize> {
	let has_base = match tokens.get(i)? {
		Token::Built(tex, _) => tex.first() == Some(&"_{"),
		Token::Num(_) => name == "log" && value_follows(tokens, i + 1),
		_ => false,
	};
	i += usize::from(has_base);
	if let Some(end) = mark_end(tokens, i, "²³") {
		i = end;
	} else if let Some(end) = mark_end(tokens, i, "^") {
		i = value_end(tokens, signs_end(tokens, end))?;
	}
	skip_spaces(tokens, &mut i);
	if matches!(tokens.get(i)?, Token::Op('(')) { group_end(tokens, i) } else { argument_end(tokens, i) }
}

/// Where the value that starts at `i` ends, with the signs before it and the marks and powers after
/// it. A function counts as one with its argument, as in `ln(2)`.
fn marked_value_end(tokens: &[Token], mut i: usize) -> Option<usize> {
	loop {
		i = signs_end(tokens, i);
		i = match tokens.get(i)? {
			Token::Word(name) if function_latex(name).is_some() => function_end(tokens, i + 1, name)?,
			_ => value_end(tokens, i)?,
		};
		while let Some(end) = mark_end(tokens, i, "!%°²³") {
			i = end;
		}
		let Some(end) = mark_end(tokens, i, "^") else { return Some(i) };
		i = end;
	}
}

/// Whether a value goes on, with no sign between, what stands under the slash before `i`. In
/// `1/2 (4)` the 4 may stand under the slash too, or not. `bars` counts the bars before it.
pub(super) fn goes_on_under_a_slash(tokens: &[Token], i: usize, bars: usize) -> bool {
	let Some(i) = marked_value_end(tokens, i) else { return false };
	// Two numbers side by side are one, or have no reading, which `convert_number` tells.
	if matches!(&tokens[i - 1..], [Token::Num(_), Token::Space, Token::Num(_), ..]) {
		return false;
	}
	value_follows(tokens, i) || bars.is_multiple_of(2) && mark_end(tokens, i, "|").is_some()
}

/// Whether the division sign before `i` may divide by a whole fraction. `1/2 ÷ 3/4` and `1/2 / 3/4`
/// hardly ever mean one half divided by 3 and then by 4, where slashes written alike do.
pub(super) fn may_divide_by_a_fraction(tokens: &[Token], i: usize) -> bool {
	let Some(mut end) = marked_value_end(tokens, i) else { return false };
	// The groups of digits in `3 000/4`.
	while matches!(&tokens[end - 1..], [Token::Num(_), Token::Space, Token::Num(group), ..] if group.len() == 3) {
		end += 2;
	}
	let Some(slash) = mark_end(tokens, end, "/") else { return false };
	let is_spaced = |sign_end: usize| sign_end >= 2 && tokens[sign_end - 2] == Token::Space && tokens.get(sign_end) == Some(&Token::Space);
	tokens[i - 1] == Token::Op('÷') || is_spaced(i) && !is_spaced(slash)
}

/// Where the bracket that opens at `at` ends.
pub(super) fn group_end(tokens: &[Token], at: usize) -> Option<usize> {
	let mut level = 0_usize;
	for (j, tok) in tokens.iter().enumerate().skip(at) {
		if matches!(tok, Token::Op('(')) {
			level += 1;
		} else if matches!(tok, Token::Op(')')) {
			level = level.saturating_sub(1);
			if level == 0 {
				return Some(j + 1);
			}
		}
	}
	None
}

/// Whether the argument of a function without brackets, which starts at `start`, ends at `i`.
pub(super) fn ends_argument(tokens: &[Token], start: usize, mut i: usize) -> bool {
	skip_spaces(tokens, &mut i);
	match tokens.get(i) {
		None => true,
		// The bar closes one that opened before the function, as in `|sin x|`.
		Some(Token::Op('|')) => !tokens[..start].iter().filter(|tok| matches!(tok, Token::Op('|'))).count().is_multiple_of(2),
		Some(Token::Op(op)) => is_minus(*op) || is_times(*op) || "+=)".contains(*op),
		Some(Token::Word(w)) => function_latex(w).is_some() || is_diff_word(w),
		Some(_) => false,
	}
}

/// Whether `tokens` only add up angles, as in `180° - 120°`.
fn is_sum_of_angles(tokens: &[Token]) -> bool {
	let marks: Vec<&Token> = tokens.iter().filter(|tok| **tok != Token::Space).collect();
	marks.split(|tok| matches!(tok, Token::Op(op) if *op == '+' || is_minus(*op))).all(|term| match term {
		[Token::Num(_), Token::Op('°')] => true,
		[Token::Word(letter), Token::Op('°')] => letter.len() == 1,
		_ => false,
	})
}

/// Where the angle, or the angles in brackets, that start at `i` end, after any spaces.
fn angle_end(tokens: &[Token], mut i: usize) -> Option<usize> {
	skip_spaces(tokens, &mut i);
	if tokens.get(i) != Some(&Token::Op('(')) {
		return is_sum_of_angles(tokens.get(i..i + 2)?).then_some(i + 2);
	}
	let end = group_end(tokens, i)?;
	is_sum_of_angles(&tokens[i + 1..end - 1]).then_some(end)
}

/// Where angles over angles end, as `60°/360°` in the area of a sector. Their degrees cancel.
fn angle_ratio_end(tokens: &[Token], i: usize) -> Option<usize> {
	if let Some(Token::Built(tex, parts)) = tokens.get(i) {
		return (*tex == FRACTION && parts.iter().all(|part| is_sum_of_angles(part))).then_some(i + 1);
	}
	// In `5/(60°)/360°` and `sqrt(45°)/90°` the first angle belongs to the mark before it.
	let before = tokens[..i].iter().rfind(|tok| **tok != Token::Space);
	if before.is_some_and(|tok| takes_a_value(tok) || matches!(tok, Token::Op('/' | '÷' | '^'))) {
		return None;
	}
	let end = angle_end(tokens, mark_end(tokens, angle_end(tokens, i)?, "/")?)?;
	mark_end(tokens, end, "^²³").is_none().then_some(end)
}

/// Where the function at `i` ends. A power of e is one too, since `e^(i*60°)` is `exp(i*60°)`.
fn call_end(tokens: &[Token], i: usize) -> Option<usize> {
	match tokens.get(i)? {
		Token::Word(name) if function_latex(name).is_some() => function_end(tokens, i + 1, name),
		Token::Word(name) if name == "e" => value_end(tokens, signs_end(tokens, mark_end(tokens, i + 1, "^")?)),
		_ => None,
	}
}

/// Whether a degree sign stands outside the argument of a function and does not cancel, as in `180° - 45°`.
pub(super) fn has_loose_degrees(tokens: &[Token]) -> bool {
	let mut i = 0;
	while let Some(tok) = tokens.get(i) {
		if let Some(end) = angle_ratio_end(tokens, i) {
			i = end;
			continue;
		}
		i = match tok {
			Token::Op('°') => return true,
			Token::Built(_, parts) if parts.iter().any(|part| has_loose_degrees(part)) => return true,
			_ => call_end(tokens, i).unwrap_or(i + 1),
		};
	}
	false
}

/// Whether `tokens` hold only numbers and the signs between them. π may stand for an angle in radians.
pub(super) fn is_plain_number(tokens: &[Token]) -> bool {
	let is_plain = |tok: &Token| match tok {
		Token::Num(_) | Token::Space => true,
		Token::Op(op) => !"°π∞".contains(*op),
		Token::Built(_, parts) => !parts.is_empty() && parts.iter().all(|part| is_plain_number(part)),
		_ => takes_a_value(tok),
	};
	tokens.iter().any(|tok| *tok != Token::Space) && tokens.iter().all(is_plain)
}

/// Whether `term` turns degrees into radians, as `35° * π/180` does. The engine has done so already.
fn converts_degrees(term: &[Token]) -> bool {
	let is_half_turn = |from: &[Token]| matches!(from, [Token::Num(number), after @ ..] if matches!(number.as_str(), "180" | "360") && after.first() != Some(&Token::Op('°')));
	has_loose_degrees(term) && holds(term, &is_half_turn) && holds(term, &|from: &[Token]| is_pi(&from[0]) || matches!(&from[0], Token::Num(number) if number.starts_with("3.14")))
}

/// Whether a plain number that `part` equals may be an angle in degrees, as in `180° - 40° = 140`. One angle
/// is hardly ever written again without its sign, and `60° * π/180°` has no degrees left.
pub(super) fn may_equal_plain_degrees(part: &[Token]) -> bool {
	let is_one_angle = matches!(part.iter().filter(|tok| **tok != Token::Space).collect::<Vec<_>>()[..], [Token::Num(_), Token::Op('°')]);
	let divides_by_an_angle = |from: &[Token]| match from {
		[Token::Op('/' | '÷'), after @ ..] => {
			let start = signs_end(after, 0);
			value_end(after, start).is_some_and(|end| has_loose_degrees(&after[start..end]) || mark_end(after, end, "°").is_some())
		}
		[Token::Built(tex, parts), ..] => *tex == FRACTION && has_loose_degrees(&parts[1]),
		_ => false,
	};
	has_loose_degrees(part) && !converts_degrees(part) && !is_one_angle && !holds(part, &divides_by_an_angle)
}

/// Whether the sum that starts at `start`, up to the end of its bracket, adds a plain number to degrees or
/// turns degrees into radians. The `i*60°` of `e^(2 + i*60°)`, a power of e, is no angle to add to the 2.
fn is_mixed_sum(tokens: &[Token], start: usize, is_power_of_e: bool) -> bool {
	let (mut has_number, mut has_degrees) = (false, false);
	let mut at = start;
	loop {
		let term = rest_from(tokens, at, true);
		if converts_degrees(term) {
			return true;
		}
		has_number |= is_plain_number(term);
		has_degrees |= has_loose_degrees(term) && !(is_power_of_e && holds_letter(term, "i"));
		at += term.len();
		if !matches!(tokens.get(at), Some(Token::Op(op)) if *op == '+' || is_minus(*op)) {
			return has_number && has_degrees;
		}
		at += 1;
	}
}

/// Whether `is_mixed_sum` holds for a sum outside the functions of `tokens`, as in `(180 - 35°)/2`.
fn has_mixed_sum(tokens: &[Token], is_power_of_e: bool) -> bool {
	let mut i = 0;
	while let Some(tok) = tokens.get(i) {
		let is_mixed = match tok {
			Token::Op('(') => is_mixed_sum(tokens, i + 1, is_power_of_e),
			Token::Op('|') => is_in_bars(tokens, i + 1) && is_mixed_sum(tokens, i + 1, is_power_of_e),
			Token::Built(_, parts) => parts.iter().any(|part| has_mixed_sum(part, is_power_of_e)),
			_ => false,
		};
		if is_mixed {
			return true;
		}
		i = call_end(tokens, i).unwrap_or(i + 1);
	}
	is_mixed_sum(tokens, 0, is_power_of_e)
}

/// Whether a plain number is added to degrees, or degrees are turned into radians, in `tokens`, in the angle
/// of a sine and the like or in a power of e. The engine takes the 180 of `sin(180 - 35°)` for radians, and
/// turns the 35° of `A = 35°` and `sin(A°)` into radians twice.
pub(super) fn mixes_numbers_and_degrees(tokens: &[Token]) -> bool {
	let has_two_signs = |from: &[Token]| matches!(from, [Token::Op('°'), Token::Op('°'), ..] | [Token::Op('°'), Token::Space, Token::Op('°'), ..]);
	has_mixed_sum(tokens, false) || has_mixed_call(tokens) || holds(tokens, &has_two_signs)
}

fn has_mixed_call(tokens: &[Token]) -> bool {
	tokens.iter().enumerate().any(|(i, tok)| match tok {
		Token::Built(_, parts) => parts.iter().any(|part| has_mixed_call(part)),
		Token::Word(name) => {
			let is_power_of_e = matches!(name.as_str(), "e" | "exp");
			(is_power_of_e || matches!(name.as_str(), "sin" | "cos" | "tan" | "sec" | "csc" | "cot"))
				&& call_end(tokens, i).is_some_and(|end| has_mixed_sum(&tokens[i + 1..end], is_power_of_e))
		}
		_ => false,
	})
}

/// Whether `letter` is the own one of an integral, a derivative, a limit or a sum in `tokens`, where an
/// older value of it does not count.
fn is_worked_on(tokens: &[Token], letter: &str) -> bool {
	let has_integral = tokens.iter().any(|tok| matches!(tok, Token::Word(w) if w == "int"));
	holds(tokens, &|from: &[Token]| match from {
		// The `dx` on top of a fraction is cut into its letters.
		[Token::Word(d), Token::Word(own), ..] if has_integral && d == "d" => own == letter,
		[Token::Built(tex, parts), ..] if matches!(tex.first(), Some(&("\\lim_{" | "\\sum_{" | "\\prod_{"))) => holds_letter(&parts[0], letter),
		_ => differential(from).or_else(|| derivative_sign(from)).is_some_and(|(own, _)| own == letter),
	})
}

/// Whether what follows a piece could be read as part of the sum or product in it. The engine puts the 2 of
/// `$\prod_{k=1}^{3} k$ * 2` under the sign. Only a sum times or over a number stays the same.
pub(super) fn goes_on_a_sum_sign(tokens: &[Token]) -> bool {
	tokens.iter().enumerate().any(|(i, tok)| {
		let Token::Math(latex) = tok else { return false };
		let has_product = latex.contains("\\prod");
		if !has_product && !latex.contains("\\sum") {
			return false;
		}
		let mut next = i + 1;
		skip_spaces(tokens, &mut next);
		match tokens.get(next) {
			None => false,
			Some(Token::Op(op)) if is_minus(*op) || "+=)".contains(*op) => false,
			Some(Token::Op(op)) if is_times(*op) || "/÷".contains(*op) => has_product || !is_plain_number(rest_from(tokens, next, true)),
			Some(_) => true,
		}
	})
}

/// `tokens`, whose pieces are read, with a degree sign after each letter that holds an angle in degrees. It
/// only shows the units: the engine gets the letters as they were typed.
pub(super) fn with_degrees_marked(tokens: &[Token], holds_degrees: &dyn Fn(&str) -> bool) -> Vec<Token> {
	mark_degrees(tokens, &|letter: &str| holds_degrees(letter) && !is_worked_on(tokens, letter))
}

fn mark_degrees(tokens: &[Token], is_angle: &dyn Fn(&str) -> bool) -> Vec<Token> {
	let mut marked = Vec::with_capacity(tokens.len());
	for tok in tokens {
		marked.push(match tok {
			Token::Built(tex, parts) => Token::Built(tex, parts.iter().map(|part| mark_degrees(part, is_angle)).collect()),
			tok => tok.clone(),
		});
		if matches!(tok, Token::Word(letter) if letter.len() == 1 && is_angle(letter)) {
			marked.push(Token::Op('°'));
		}
	}
	marked
}

fn is_pi(tok: &Token) -> bool {
	matches!(tok, Token::Op('π')) || matches!(tok, Token::Word(w) if w == "pi")
}

fn is_constant(tok: &Token) -> bool {
	matches!(tok, Token::Op('π' | '∞')) || matches!(tok, Token::Word(w) if constant_latex(w).is_some())
}

/// Whether `tok` is written before the value it works on, as in `√2` and `abs(x)`.
pub(super) fn takes_a_value(tok: &Token) -> bool {
	matches!(tok, Token::Op('√')) || matches!(tok, Token::Word(w) if matches!(w.as_str(), "sqrt" | "abs"))
}

/// Where the one value that starts at `i` ends.
pub(super) fn value_end(tokens: &[Token], i: usize) -> Option<usize> {
	match tokens.get(i)? {
		Token::Num(_) | Token::Built(..) => Some(i + 1),
		Token::Word(w) if w.len() == 1 => Some(i + 1),
		tok if is_constant(tok) => Some(i + 1),
		Token::Op('(') => group_end(tokens, i),
		Token::Op('|') => tokens[i + 1..].iter().position(|tok| matches!(tok, Token::Op('|'))).map(|len| i + len + 2),
		tok if takes_a_value(tok) => {
			let mut at = i + 1;
			skip_spaces(tokens, &mut at);
			if matches!(tokens.get(at)?, Token::Op('(')) { group_end(tokens, at) } else { Some(at + 1) }
		}
		_ => None,
	}
}

/// Where the argument of a function without brackets ends, which starts at `start`. None when it is
/// unclear what the function takes in, as in `sin 30° / 2`, `ln 2/0.05` or `ln 2(3)`.
pub(super) fn argument_end(tokens: &[Token], start: usize) -> Option<usize> {
	let mut i = start;
	// Whether the next value is a power or stands under a slash.
	let mut is_joined = false;
	loop {
		while matches!(tokens.get(i)?, Token::Space) || matches!(tokens[i], Token::Op(op) if is_minus(op)) {
			i += 1;
		}
		// Only what stands first in a product takes in a letter after it: `ln 2x`, but not `ln x/2 y`.
		let mut takes_a_letter = !is_joined && (matches!(tokens[i], Token::Num(_)) || is_constant(&tokens[i]));
		i = value_end(tokens, i)?;
		while let Some(end) = mark_end(tokens, i, "!%°²³") {
			i = end;
			takes_a_letter = false;
		}
		if ends_argument(tokens, start, i) {
			return Some(i);
		}
		let mut next = i;
		skip_spaces(tokens, &mut next);
		let is_touching = next == i;
		let is_letter = |tok: &Token| is_constant(tok) || matches!(tok, Token::Word(w) if w.len() == 1);
		let joins = match &tokens[next] {
			Token::Op('^') => true,
			Token::Op('/') => {
				let is_of_a_letter = tokens[start..i].iter().any(|tok| is_constant(tok) || matches!(tok, Token::Word(_)));
				// The slash of `ln 1 1/2` is the number's own.
				let is_in_a_number = i >= start + 3 && matches!(tokens[i - 3], Token::Num(_)) && proper_fraction(&tokens[i - 2..]).is_some();
				if !is_touching || !is_of_a_letter && !is_in_a_number || matches!(tokens.get(next + 1), Some(Token::Space)) {
					return None;
				}
				true
			}
			// Two numbers side by side are one, or have no reading, which `convert_number` tells.
			Token::Num(_) if matches!(tokens[i - 1], Token::Num(_)) => false,
			tok if takes_a_letter && (is_letter(tok) || is_touching && (matches!(tok, Token::Built(..)) || takes_a_value(tok))) => false,
			_ => return None,
		};
		is_joined |= joins;
		i = next + usize::from(joins);
	}
}

/// Whether a bar that opened in the same bracket is still open before `at`, as in `|d/dx (x^2)|`.
fn is_in_bars(tokens: &[Token], at: usize) -> bool {
	let mut open = vec![false];
	for tok in &tokens[..at] {
		match (tok, open.last_mut()) {
			(Token::Op('('), _) => open.push(false),
			(Token::Op(')'), _) => drop(open.pop()),
			(Token::Op('|'), Some(in_bars)) => *in_bars = !*in_bars,
			_ => {}
		}
	}
	open.last() == Some(&true)
}

/// What stands from `start` on in the same bracket, between the same bars and on the same side of an
/// equation. With `only_product` it ends before a `+` or `-` that goes on the sum, too.
fn rest_from(tokens: &[Token], start: usize, only_product: bool) -> &[Token] {
	let starts_in_bars = is_in_bars(tokens, start);
	let (mut open, mut in_bars) = (0_usize, false);
	// Whether a sign here belongs to the value after it, as in `x * -2`.
	let mut before_a_value = false;
	for (len, tok) in tokens[start..].iter().enumerate() {
		let ends = match tok {
			Token::Op(')' | '=') => open == 0,
			Token::Op('|') => starts_in_bars && open == 0 && !in_bars && !before_a_value,
			Token::Op(op) if *op == '+' || is_minus(*op) => only_product && open == 0 && !in_bars && !before_a_value,
			_ => false,
		};
		if ends {
			return &tokens[start..start + len];
		}
		match tok {
			Token::Op('(') => open += 1,
			Token::Op(')') => open -= 1,
			Token::Op('|') => in_bars = !in_bars,
			_ => {}
		}
		if *tok != Token::Space {
			before_a_value = takes_a_value(tok)
				|| matches!(tok, Token::Op(op) if is_times(*op) || "/÷^".contains(*op))
				|| matches!(tok, Token::Word(w) if function_latex(w).is_some());
		}
	}
	&tokens[start..]
}

/// Whether `starts` holds at some place in `tokens`, or in a part of a sign there.
fn holds<F: Fn(&[Token]) -> bool>(tokens: &[Token], starts: &F) -> bool {
	(0..tokens.len()).any(|i| starts(&tokens[i..]) || matches!(&tokens[i], Token::Built(_, parts) if parts.iter().any(|part| holds(part, starts))))
}

/// The letter `tok` is, with a Greek one as TeX writes it.
fn letter_of(tok: &Token) -> Option<&str> {
	match tok {
		Token::Word(w) if w.len() == 1 => Some(w.as_str()),
		Token::Built(tex, parts) if parts.is_empty() => tex.first().copied(),
		_ => None,
	}
}

/// Whether a number touches the letter before it at `i`. `x2` and `T2` are names of their own then,
/// which the engine would take for the letter times 2.
pub(super) fn numbers_a_letter(tokens: &[Token], i: usize) -> bool {
	matches!(tokens.get(i), Some(Token::Num(_))) && letter_of(&tokens[i - 1]).is_some()
}

fn holds_letter(tokens: &[Token], letter: &str) -> bool {
	holds(tokens, &|from: &[Token]| letter_of(&from[0]) == Some(letter))
}

/// Whether `tokens` hold no other letter than `letter`, the constants e and i aside.
pub(super) fn holds_only(tokens: &[Token], letter: &str) -> bool {
	!holds(tokens, &|from: &[Token]| letter_of(&from[0]).is_some_and(|other| other != letter && !matches!(other, "e" | "i")))
}

/// The letter of the derivative sign `tokens` starts with, and how many tokens the sign has.
pub(super) fn derivative_sign(tokens: &[Token]) -> Option<(&str, usize)> {
	match tokens {
		[Token::Word(d), Token::Op('/'), Token::Word(below), ..] if d == "d" && is_diff_word(below) => Some((&below[1..], 3)),
		[Token::Built(tex, parts), ..] if *tex == FRACTION => {
			let [top, bottom] = &parts[..] else { return None };
			let ([Token::Word(d), power @ ..], [Token::Word(below), letter, ..]) = (&top[..], &bottom[..]) else { return None };
			let is_sign = d == "d" && below == "d" && matches!(power, [] | [Token::Op('^'), ..]);
			letter_of(letter).filter(|_| is_sign).map(|letter| (letter, 1))
		}
		_ => None,
	}
}

/// Whether `at` stands before a times sign and a derivative sign, as in `d/dx (x^2) * d/dx (x^3)`.
fn is_times_a_derivative(tokens: &[Token], mut at: usize) -> bool {
	skip_spaces(tokens, &mut at);
	let Some(Token::Op(op)) = tokens.get(at) else { return false };
	at += 1;
	skip_spaces(tokens, &mut at);
	is_times(*op) && derivative_sign(&tokens[at..]).is_some()
}

/// Whether a derivative sign stands at `i` that may work on more or less than the engine takes: only
/// the bracket right after it, as in `d/dx (x+1)(x+2)`, or else all the rest of the sum, as in
/// `d/dx x^2 + d/dx x^3`.
pub(super) fn is_unclear_derivative(tokens: &[Token], i: usize) -> bool {
	let Some((letter, len)) = derivative_sign(&tokens[i..]) else { return false };
	let mut at = i + len;
	skip_spaces(tokens, &mut at);
	let mut is_repeated = false;
	while let Some((_, len)) = derivative_sign(&tokens[at..]) {
		is_repeated = true;
		at += len;
		skip_spaces(tokens, &mut at);
	}
	let is_open_integral = |from: &[Token]| matches!(from, [Token::Word(w), after @ ..] if w == "int" && !matches!(after, [Token::Op('_'), ..]));
	// The engine would add a constant to `d/dx int x dx`.
	if holds(rest_from(tokens, at, true), &is_open_integral) {
		return true;
	}
	match tokens.get(at) {
		// The first sign of `d/dx d/dx (x^2) + x` takes the rest of the sum, and the second only the bracket.
		Some(Token::Op('(')) => marked_value_end(tokens, at).is_none_or(|end| {
			let is_times_another = !is_repeated && is_times_a_derivative(tokens, end);
			!is_times_another && holds_letter(rest_from(tokens, end, !is_repeated), letter)
		}),
		// The engine gets a mixed number in a bracket that was not typed.
		Some(Token::Num(_)) if proper_fraction(&tokens[at + 1..]).is_some() || stacked_fraction(tokens, at + 1).is_some() => holds_letter(rest_from(tokens, at, false), letter),
		_ => holds(rest_from(tokens, at, false), &|from: &[Token]| derivative_sign(from).is_some()),
	}
}

/// The letter of the `dx` that `tokens` starts with, and how many tokens it has.
fn differential(tokens: &[Token]) -> Option<(&str, usize)> {
	match tokens {
		[Token::Word(w), ..] if is_diff_word(w) => Some((&w[1..], 1)),
		[Token::Word(d), letter @ Token::Built(..), ..] if d == "d" => letter_of(letter).map(|letter| (letter, 2)),
		_ => None,
	}
}

/// Whether a `dx` of an integral stands at `i` and may not end it. The engine ends it there, but in
/// `int dx/x` what follows belongs to it, and `int x dx^2` and `int x dx dy` are no whole integrals.
/// The bracket of `int (dx/x)` holds the integral together.
pub(super) fn is_unclear_differential(tokens: &[Token], i: usize) -> bool {
	let Some((letter, len)) = differential(&tokens[i..]) else { return false };
	let is_integral = |tok: &Token| matches!(tok, Token::Word(w) if w == "int");
	let own_group_end = |at: usize| group_end(tokens, at).filter(|end| matches!(tokens[at], Token::Op('(')) && *end > i);
	let end = tokens[..i].iter().rposition(is_integral).and_then(|int| (int..i).find_map(own_group_end)).unwrap_or(i + len);
	let mut next = i + len;
	skip_spaces(tokens, &mut next);
	let is_alone = tokens[..i].iter().filter(|tok| is_integral(tok)).count() < 2;
	let is_cut_off = mark_end(tokens, i + len, "^²³").is_some()
		|| matches!(&tokens[next..], [Token::Op('/'), Token::Word(w), ..] if is_diff_word(w))
		|| is_alone && differential(&tokens[next..]).is_some();
	is_cut_off || rest_from(tokens, end, true).split(is_integral).next().is_some_and(|rest| holds_letter(rest, letter))
}

/// Whether the upper limit of an integral, which ends at `i`, may go on with the value that touches
/// it: the limit of `int_0^2pi sin x dx` is hardly ever the 2 alone. A bracket or a value with the
/// integral's own letter is no limit, and right before the `dx` both readings give the same.
pub(super) fn goes_on_a_limit(tokens: &[Token], i: usize) -> bool {
	let is_apart = matches!(tokens.get(i), Some(Token::Space | Token::Op('('))) || matches!(tokens.get(i), Some(Token::Op(op)) if is_minus(*op));
	if is_apart || !matches!(tokens[i - 1], Token::Num(_)) {
		return false;
	}
	let Some(end) = marked_value_end(tokens, i) else { return false };
	let mut next = end;
	skip_spaces(tokens, &mut next);
	let own = (i..tokens.len()).find_map(|at| differential(&tokens[at..]));
	differential(&tokens[next..]).is_none() && own.is_none_or(|(letter, _)| !holds_letter(&tokens[i..end], letter))
}
