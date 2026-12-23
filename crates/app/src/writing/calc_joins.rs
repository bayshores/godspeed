//! Whether the sum at the caret began earlier: on the line above, before a `$...$` piece, or before a
//! sign the calculator does not read. Its answer would then be wrong for what was typed.

use super::calc_tokens::{Token, function_latex, is_calc_token, is_diff_word, is_minus, is_special, is_times, line_tokens};

/// The signs that may mark a list's row instead of multiplying.
const LIST_MARKS: &str = "*•·∙⋅∗";

/// Whether a bracket closes in `tokens` that did not open there, as after a list's mark (`a) 2+2`).
pub(super) fn closes_an_unopened_bracket(tokens: &[Token]) -> bool {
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
pub(super) fn is_word_like_dx(before: &[Token], tok: &Token) -> bool {
	matches!(tok, Token::Word(w) if is_diff_word(w))
		&& !matches!(before, [.., Token::Word(d), Token::Op('/')] if d == "d")
		&& !before.iter().any(|tok| matches!(tok, Token::Word(w) if w == "int"))
}

/// Whether `tok` joins what stands on its two sides into one calculation.
pub(super) fn is_joining(tok: &Token) -> bool {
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
			// A colon with a space before it divides in `10 : 2 + 3`, and ends a title in `Problem 6 : 2+1`.
			let line = dropped[..last].rsplit(|tok| matches!(tok, Token::Op('=') | Token::Other(':'))).next().unwrap_or_default();
			let divides = c == ':' && line.last() == Some(&Token::Space) && is_only_a_sum(line) && !is_a_title(line);
			let goes_on = divides && before.is_some_and(ends_a_value) || is_unknown_sign && matches!(before, Some(Token::Num(_) | Token::Math(_) | Token::Op(')')));
			in_a_number || touching && ('Α'..='ω').contains(&c) || goes_on || is_value_sign(c) || before.is_some_and(is_joining)
		}
	}
}

/// Whether the calculation starting at `tokens[s]` is only the tail of a longer one, as `500` is in
/// `1,000 + 500`, or `3 + 4` in `rate * 3 + 4`. Its answer would be wrong for what was typed.
pub(super) fn cut_from_a_longer_sum(tokens: &[Token], s: usize) -> bool {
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
		tok if is_joining(tok) => before.is_some() || !matches!(tok, Token::Op(c) | Token::Other(c) if LIST_MARKS.contains(*c) && (!touching || !is_times(*c))),
		Token::Word(w) => touching || is_joining_word(w, before),
		Token::Math(latex) => touching || leaves_a_sum_open(latex),
		Token::Num(_) | Token::Op('²' | '³' | '°' | '%') => touching,
		// `(a) (3+4)` is a part's label and its sum, or a product.
		Token::Op(')') if matches!(&dropped[..last], [.., Token::Op('('), Token::Word(w)] if w.len() == 1) => touching || matches!(tokens[s], Token::Op('(' | '|')),
		Token::Op(')') => touching && after_a_group,
		Token::Op('√') => true,
		Token::Other(c) => joins_after_a_sign(dropped, *c, &tokens[s]),
		_ => false,
	};
	joined || open > 0
}

/// Whether a letter after `before` starts a statement of its own there, as in `- x = 5`, `now let x = 5`
/// and `y = 3, x = 5`. In `2x = 6`, `y + x = 5` and `F = m a = 10` it is only a part of an equation.
pub(super) fn starts_a_statement(before: &[Token]) -> bool {
	let Some(last) = before.iter().rposition(|tok| *tok != Token::Space) else { return true };
	let is_spaced = last + 1 < before.len();
	match &before[last] {
		Token::Op('=') | Token::Other('≈') => true,
		// `a) x = 5`, not `(y+1) x = 5`.
		Token::Op(')') => closes_an_unopened_bracket(before),
		Token::Word(word) if before[..last].last() == Some(&Token::Other('\\')) => {
			matches!(word.as_str(), "quad" | "qquad" | "implies" | "iff" | "to" | "therefore" | "because" | "rightarrow" | "Rightarrow" | "Longrightarrow" | "Leftrightarrow")
		}
		// The space `\,` in `2\, x = 6`, and the space `\ `. In `y = 3 \; x = 5` it may end a statement.
		// Two backslashes end a row.
		Token::Op('!') | Token::Other(',' | ';' | ':') if before[..last].last() == Some(&Token::Other('\\')) => {
			let rest = &before[..last - 1];
			starts_a_statement(rest) || rest.contains(&Token::Op('=')) && matches!(last_mark(rest), Some(Token::Num(_)))
		}
		Token::Other('\\') => before[..last].last() == Some(&Token::Other('\\')) || is_spaced && starts_a_statement(&before[..last]),
		// `Got it! x = 5`, not the factorial of `3! x = 12`.
		Token::Op('!') => is_spaced && !last_mark(&before[..last]).is_some_and(ends_a_value),
		Token::Other('}') => closes_words(&before[..last]),
		Token::Other('{') => matches!(&before[..last], [.., Token::Other('\\'), Token::Word(name)] if name == "boxed"),
		// `solve F = m*a for a` gives F no value.
		Token::Word(word) => !is_calc_token(&before[last]) && !is_joining_word(word, last_mark(&before[..last])) && !word.eq_ignore_ascii_case("solve"),
		Token::Op(c) | Token::Other(c) if is_minus(*c) || LIST_MARKS.contains(*c) => last == 0 && is_spaced,
		Token::Other(c) => ",;:.?&>→⇒⟶⟹⇔⟺∴∵，。：；、！？".contains(*c) || c.is_alphabetic() && !('Α'..='ω').contains(c),
		_ => false,
	}
}

/// Whether the brace after `tokens` closes words, as in `\text{so }`, or the name of `\begin{aligned}`.
/// The words of `v_\text{avg}` belong to a letter.
fn closes_words(tokens: &[Token]) -> bool {
	let Some(open) = tokens.iter().rposition(|tok| matches!(tok, Token::Other('{' | '}'))) else { return false };
	let is_named = matches!(&tokens[..=open], [.., Token::Other('\\'), Token::Word(name), Token::Other('{')] if matches!(name.as_str(), "text" | "begin"));
	is_named && !tokens[..open - 2].last().is_some_and(is_joining)
}

/// The last of `tokens` that is no space.
fn last_mark(tokens: &[Token]) -> Option<&Token> {
	tokens.iter().rev().find(|tok| !matches!(tok, Token::Space))
}

fn ends_a_value(tok: &Token) -> bool {
	match tok {
		Token::Num(_) => true,
		Token::Word(_) | Token::Math(_) => is_calc_token(tok),
		Token::Op(c) | Token::Other(c) => ")]}|²³°%!π€".contains(*c) || is_value_sign(*c) || matches!(c, 'Α'..='ω'),
		_ => false,
	}
}

/// The signs, numbers and letters of a line above, after its label (`1.`, `(a)`, `a)`, `Total:`) and
/// any `x =`. It may stand in a piece, as `$12+3+$` does.
fn sum_tokens(line: &str) -> Vec<Token> {
	let line = line.trim_end();
	let mut tokens = line_tokens(after_list_mark(line.strip_suffix('$').unwrap_or(line)));
	if let Some(end) = tokens.iter().position(|tok| *tok == Token::Op(')')).filter(|at| closes_an_unopened_bracket(&tokens[..=*at]))
		&& tokens[end + 1..].iter().find(|tok| **tok != Token::Space).is_some_and(|next| !is_joining(next))
	{
		tokens.drain(..=end);
	}
	let ends_a_label = |at: &usize| tokens[*at] == Token::Op('=') || tokens[*at] == Token::Other(':') && (tokens.get(at + 1) == Some(&Token::Space) || matches!(tokens[..*at], [.., Token::Word(_)]));
	let start = (0..tokens.len()).rev().find(ends_a_label).map_or(0, |at| at + 1);
	tokens.split_off(start)
}

/// Whether no word, letter of another language, `#` or `&` makes `tokens` a heading or a sentence. A sign
/// the calculator does not read, as in `£12`, still leaves a sum: no answer beats a wrong one.
fn is_only_a_sum(tokens: &[Token]) -> bool {
	tokens.iter().enumerate().all(|(at, tok)| match tok {
		// The `p.` of a page's number, the `Sec.` of a section's, and "do".
		Token::Word(word) if matches!(word.to_ascii_lowercase().as_str(), "p" | "sec") && tokens.get(at + 1) == Some(&Token::Other('.')) || is_word_like_dx(&tokens[..at], tok) => false,
		Token::Word(word) => {
			let (before, word) = (last_mark(&tokens[..at]), word.to_ascii_lowercase());
			let is_call = tokens.get(at + 1) == Some(&Token::Op('('));
			is_calc_token(tok) || is_call || is_joining_word(&word, before) || is_part_or_power(&word) || matches!(word.as_str(), "divided" | "multiplied") || before == Some(&Token::Other('\\'))
		}
		Token::Other(c) => !"#&".contains(*c) && (!c.is_alphabetic() || matches!(c, 'Α'..='ω')),
		_ => is_calc_token(tok),
	})
}

/// Whether `tokens` are a name or a label and no value: `A`, `Q1`, `- Q1a`, `[1]`, `(a)`, `1a)` or
/// `1.`, not `P(2)`.
fn is_a_title(tokens: &[Token]) -> bool {
	let row = match tokens {
		[Token::Op(c) | Token::Other(c), Token::Space, row @ ..] if is_minus(*c) || LIST_MARKS.contains(*c) => row,
		_ => tokens,
	};
	let is_bracket = |tok: &&Token| matches!(tok, Token::Op(c) | Token::Other(c) if "()[]".contains(*c));
	let has_bracket = row.iter().any(|tok| is_bracket(&tok));
	let is_call = row.windows(2).any(|two| matches!(two, [Token::Word(_), Token::Op('(')]));
	let is_name = |word: &str| word.bytes().all(|b| b.is_ascii_uppercase());
	let marks: Vec<&Token> = row.iter().filter(|tok| **tok != Token::Space && !is_bracket(tok)).collect();
	!is_call
		&& match marks[..] {
			[Token::Word(name)] => has_bracket || is_name(name),
			[Token::Word(name), Token::Num(_)] => is_name(name),
			[Token::Word(name), Token::Num(_), Token::Word(part)] => is_name(name) && part.len() == 1 && !is_name(part),
			[Token::Num(number)] => has_bracket || number.ends_with('.'),
			[Token::Num(_), Token::Word(part)] => part.len() == 1 && closes_an_unopened_bracket(row),
			_ => false,
		}
}

/// Whether `line` ends in a sign or a word that joins the next line to its sum, as in `12 +` or
/// `12 times`. A dash, and a star or a plus with no space before it, also end a heading or a name
/// (`Problem 1 -`, `*Part 1*`, `A+`), so before them only a line that is all a sum counts.
fn leaves_a_sum_open(line: &str) -> bool {
	let tokens = sum_tokens(line);
	let Some((sign, rest)) = tokens.split_last() else { return false };
	let Some(last) = last_mark(rest) else { return false };
	// A grade or a question, as in `A -` or `Q1 -`, not the letter of `x = A -`.
	let is_name = !line.contains('=') && is_a_title(rest);
	if let Token::Word(word) = sign {
		// Not the sign named by itself in `Use $\times$`.
		let has_value = last_mark(&rest[..rest.len() - 1]).is_some_and(|tok| *tok != Token::Other('$'));
		let is_command = *last == Token::Other('\\') && has_value && matches!(word.as_str(), "cdot" | "times" | "div");
		let word = word.to_ascii_lowercase();
		let is_grade = is_name && matches!(word.as_str(), "plus" | "minus");
		// "20% of" and "divided by" work on a value, whatever the words before them say.
		let works_on = matches!(word.as_str(), "by" | "of");
		let ends_open = works_on || word != "off" && ends_a_value(last) && is_only_a_sum(rest);
		return is_command || !is_grade && is_joining_word(&word, Some(last)) && ends_open;
	}
	if *sign == Token::Op('(') {
		return opens_a_part(rest);
	}
	let is_spaced = rest.last() == Some(&Token::Space);
	// `12 cm +`. A dash after a word also ends a heading, as in `3 apples -`.
	let has_unit = is_spaced && matches!(rest, [.., Token::Num(_), Token::Word(_), Token::Space] | [.., Token::Num(_), Token::Space, Token::Word(_), Token::Space]);
	if !(ends_a_value(last) || has_unit) || !is_joining(sign) || *sign == Token::Op('_') {
		return false;
	}
	// `*5*`, also after a label.
	let whole = line_tokens(line.trim_end());
	let opens_emphasis = |at: usize| (at == 0 || whole[at - 1] == Token::Space) && !matches!(whole[at + 1], Token::Space) && !last_mark(&whole[..at]).is_some_and(ends_a_value);
	let is_emphasis = *sign == Token::Op('*') && (0..whole.len() - 1).any(|at| whole[at] == *sign && opens_emphasis(at));
	match sign {
		Token::Op(op) if is_minus(*op) => !is_name && is_only_a_sum(rest),
		Token::Op('+' | '*') if !is_spaced => !is_name && !is_emphasis && is_only_a_sum(rest),
		_ => true,
	}
}

/// Whether `line` starts with a star or a dash that may mark a list's row or go on with a sum that
/// `above` holds, as in `100`, `- 25` and then `- 5 + 1 =`.
pub(super) fn may_go_on_above(above: &str, line: &str) -> bool {
	let after_mark = |row: &'_ str| -> Option<String> { Some(row.trim_start().trim_start_matches('$').strip_prefix(|c| is_times(c) || is_minus(c))?.to_owned()) };
	let is_sum = |text: &str| is_only_a_sum(&line_tokens(text));
	if !after_mark(line).is_some_and(|sum| is_sum(sum.split('=').next().unwrap_or(""))) {
		return false;
	}
	// The rows with a mark and a space may be a list or the same sum; the row above them tells.
	let is_row = |row: &&str| after_mark(row).is_some_and(|sum| sum.starts_with(char::is_whitespace) && is_sum(&sum));
	let Some(first) = above.lines().rev().find(|row| !is_row(row)) else { return false };
	let tokens = sum_tokens(first);
	!first.contains('=') && last_mark(&tokens).is_some_and(ends_a_value) && !is_a_title(&tokens) && is_only_a_sum(&tokens)
}

/// Whether the last line `above` leaves its sum open, or is the lone sign of `12`, `+`, `5 + 3 =`.
pub(super) fn ends_open(above: &str) -> bool {
	let mut rows = above.lines().rev();
	let Some(last) = rows.next() else { return false };
	let is_lone_sign = matches!(&line_tokens(last.trim())[..], [sign] if is_joining(sign));
	leaves_a_sum_open(last) || is_lone_sign && rows.next().is_some_and(|row| leaves_a_sum_open(&format!("{row} {last}")))
}

/// What a line says after the number of a list's row (`2. 3+4`) and the label of a part (`(a) 3+4`).
/// Only a space after the dot makes it a row's number, since `2.5` and `2.+3` are parts of a sum.
pub(super) fn after_list_mark(line: &str) -> &str {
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

/// Whether a bracket after `tokens` opens a part of their sum: right after a value, with a space after
/// a line that is all a sum, or after a sign with something before it or a word such as `sqrt`.
fn opens_a_part(tokens: &[Token]) -> bool {
	let marks: Vec<&Token> = tokens.iter().filter(|tok| **tok != Token::Space).collect();
	let after_a_sign = match marks[..] {
		[.., before, Token::Word(word)] => is_joining_word(word, Some(before)),
		[Token::Word(word)] => is_joining_word(word, None),
		[.., _, sign] => is_joining(sign),
		_ => false,
	};
	let after_a_sum = last_mark(tokens).is_some_and(ends_a_value) && !is_a_title(tokens) && is_only_a_sum(tokens);
	after_a_sign || after_a_sum || tokens.last().is_some_and(ends_a_value)
}

/// Whether the sum that a piece holds began `before` it on its line, as in `12 + $5+3=$`. A bracket
/// may open a remark, and a dash with a space may mark a list's row.
pub(super) fn goes_on_in_a_piece(before: &str, latex: &str) -> bool {
	let mut open = Vec::new();
	for (i, c) in before.char_indices() {
		match c {
			'(' => open.push(i),
			')' => drop(open.pop()),
			_ => {}
		}
	}
	let before = match open.pop() {
		// The bracket of `3($5+3=$`, `12 + ($5+3=$` or `sqrt($5+3=$` opens a part of a sum.
		Some(at) if opens_a_part(&line_tokens(&before[..at])) => return true,
		Some(at) => &before[at + 1..],
		None => before,
	};
	let is_list_mark = before.ends_with(' ') && before.trim().chars().all(is_minus);
	let mut tokens = if is_list_mark { Vec::new() } else { line_tokens(before) };
	let start = tokens.len();
	tokens.extend(line_tokens(latex.trim_start()));
	start < tokens.len() && cut_from_a_longer_sum(&tokens, start)
}
