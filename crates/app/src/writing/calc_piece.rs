//! Cuts a `$...$` piece into the tokens of a line's plain text, so that both are read by the same
//! rules. It is cut as it is drawn, and into nothing when a part of it has no clear reading.

use super::calc_tokens::{Token, constant_latex, first_token, function_latex, is_diff_word, is_special, proper_fraction};
use super::typed_tex::as_tex;

pub(super) const FRACTION: &[&str] = &["\\frac{", "}{", "}"];

/// How deep the groups of a piece may nest.
const MAX_DEPTH: usize = 32;

/// The tokens of the piece `latex`.
pub(super) fn piece_tokens(latex: &str) -> Option<Vec<Token>> {
	read(&as_tex(latex), 0)
}

struct Piece<'a> {
	rest: &'a str,
	depth: usize,
	tokens: Vec<Token>,
	/// Whether an integral sign came before, so that `dx` ends it.
	integral: bool,
}

fn read(tex: &str, depth: usize) -> Option<Vec<Token>> {
	if depth > MAX_DEPTH {
		return None;
	}
	let mut piece = Piece { rest: tex, depth, tokens: Vec::new(), integral: false };
	while !piece.rest.is_empty() {
		piece.read_next()?;
	}
	let tokens = without_idle_spaces(piece.tokens);
	// TeX draws no space in `2 3/4`, which then shows as 23/4.
	let looks_joined = |i: usize| matches!(tokens[i], Token::Num(_)) && proper_fraction(&tokens[i + 1..]).is_some();
	(!(0..tokens.len()).any(looks_joined)).then_some(tokens)
}

/// `tokens` without the spaces that say nothing in TeX. A space between two numbers may set a group
/// of digits apart, one at a slash may end the argument of a function, and one after `log` parts it
/// from its argument.
fn without_idle_spaces(tokens: Vec<Token>) -> Vec<Token> {
	let is_idle = |i: usize| {
		let before = i.checked_sub(1).and_then(|before| tokens.get(before));
		let is_after_log = matches!(before, Some(Token::Word(w)) if w == "log");
		let is_kept = matches!((before, tokens.get(i + 1)), (Some(Token::Num(_)), Some(Token::Num(_))) | (Some(Token::Op('/')), _) | (_, Some(Token::Op('/'))));
		tokens[i] == Token::Space && !is_after_log && !is_kept
	};
	let kept: Vec<bool> = (0..tokens.len()).map(|i| !is_idle(i)).collect();
	tokens.into_iter().zip(kept).filter_map(|(tok, is_kept)| is_kept.then_some(tok)).collect()
}

/// A Greek letter the engine takes for a letter. The others are its own constants and functions.
fn greek_letter(name: &str) -> Option<&'static [&'static str]> {
	Some(match name {
		"alpha" => &["\\alpha "],
		"beta" => &["\\beta "],
		"theta" => &["\\theta "],
		"lambda" => &["\\lambda "],
		"mu" => &["\\mu "],
		"omega" => &["\\omega "],
		_ => return None,
	})
}

/// Whether letters typed without a backslash hold a name such as "sin", which TeX draws as a product.
fn holds_a_name(letters: &str) -> bool {
	const LONGEST: usize = "infinity".len();
	let is_name = |part: &str| function_latex(part).is_some() || constant_latex(part).is_some() || is_special(part);
	(0..letters.len()).any(|from| (from + 1..=letters.len().min(from + LONGEST)).any(|to| is_name(&letters[from..to])))
}

impl<'a> Piece<'a> {
	fn read_next(&mut self) -> Option<()> {
		if let Some(command) = self.rest.strip_prefix('\\') {
			return self.read_command(command);
		}
		if let Some(after) = self.rest.strip_prefix("{,}") {
			// The comma of `10{,}000` sets a group of digits apart.
			if !matches!(self.tokens.last(), Some(Token::Num(_))) || !after.starts_with(|c: char| c.is_ascii_digit()) {
				return None;
			}
			self.rest = after;
			self.tokens.push(Token::Space);
			return Some(());
		}
		if self.rest.starts_with('{') {
			// Braces draw nothing, so what is in them reads as if they were not there.
			let group = self.group()?;
			self.tokens.extend(read(group, self.depth + 1)?);
			return Some(());
		}
		if let Some(after) = self.rest.strip_prefix('^') {
			self.rest = after;
			return self.read_power();
		}
		let (token, after) = first_token(self.rest)?;
		self.rest = after;
		match token {
			Token::Word(letters) => self.push_letters(&letters)?,
			Token::Other(_) => return None,
			token => self.tokens.push(token),
		}
		Some(())
	}

	/// Adds letters, each of which is a value of its own in TeX.
	fn push_letters(&mut self, letters: &str) -> Option<()> {
		if holds_a_name(letters) {
			return None;
		}
		let mut at = 0;
		while at < letters.len() {
			let is_diff = self.integral && letters.get(at..at + 2).is_some_and(is_diff_word);
			let end = at + if is_diff { 2 } else { 1 };
			self.tokens.push(Token::Word(letters[at..end].to_owned()));
			at = end;
		}
		Some(())
	}

	fn read_power(&mut self) -> Option<()> {
		let raised = self.rest.trim_start();
		if ["\\frac", "\\dfrac", "\\tfrac", "\\sqrt"].iter().any(|command| raised.starts_with(command)) {
			// Such a command takes its parts with it, so it needs no braces to be raised whole.
			self.rest = raised;
			self.tokens.extend([Token::Op('^'), Token::Op('(')]);
			self.read_next()?;
			self.tokens.push(Token::Op(')'));
			return Some(());
		}
		let part = self.part()?;
		if matches!(part.trim(), "\\circ" | "\\degree") {
			self.tokens.push(Token::Op('°'));
			return Some(());
		}
		self.push_group('^', part)?;
		// The mark in `2^{3}!` may belong to the 3 or to the whole power.
		let after = self.rest.trim_start();
		(!after.starts_with('!') && !after.starts_with("\\%")).then_some(())
	}

	/// Adds `sign` and the part it raises or lowers, in the brackets it has in plain text.
	fn push_group(&mut self, sign: char, part: &str) -> Option<()> {
		let part = read(part, self.depth + 1)?;
		self.tokens.extend([Token::Op(sign), Token::Op('(')]);
		self.tokens.extend(part);
		self.tokens.push(Token::Op(')'));
		Some(())
	}

	/// The group in braces that comes next.
	fn group(&mut self) -> Option<&'a str> {
		let inside = self.rest.strip_prefix('{')?;
		let mut open = 1_usize;
		for (at, c) in inside.char_indices() {
			match c {
				'{' => open += 1,
				'}' => open -= 1,
				_ => {}
			}
			if open == 0 {
				self.rest = &inside[at + 1..];
				return Some(&inside[..at]);
			}
		}
		None
	}

	/// What TeX takes for a sign or a command that comes before it: a group in braces or one sign.
	fn group_or_sign(&mut self) -> Option<&'a str> {
		self.rest = self.rest.trim_start();
		if self.rest.starts_with('{') {
			return self.group();
		}
		let len = match self.rest.strip_prefix('\\') {
			Some(command) => 1 + command.bytes().take_while(u8::is_ascii_alphabetic).count(),
			None => usize::from(self.rest.starts_with(|c: char| c.is_ascii_alphanumeric())),
		};
		let (part, after) = self.rest.split_at(len);
		self.rest = after;
		(!part.is_empty()).then_some(part)
	}

	/// The same, but None when what follows may have been meant to belong to it, as in `2^10`.
	fn part(&mut self) -> Option<&'a str> {
		let is_group = self.rest.trim_start().starts_with('{');
		let part = self.group_or_sign()?;
		let goes_on = match part.as_bytes() {
			_ if is_group => false,
			[b] if b.is_ascii_digit() => self.rest.starts_with(|c: char| c.is_ascii_digit() || c == '.'),
			[b] if b.is_ascii_alphabetic() => self.rest.starts_with(|c: char| c.is_ascii_alphabetic()),
			_ => false,
		};
		(!goes_on).then_some(part)
	}

	/// The parts under and over the sign before them, in any order.
	fn limits(&mut self) -> Option<(Option<&'a str>, Option<&'a str>)> {
		let (mut low, mut high) = (None, None);
		loop {
			let next = self.rest.trim_start();
			let side = match next.chars().next() {
				Some('_') if low.is_none() => &mut low,
				Some('^') if high.is_none() => &mut high,
				_ => return Some((low, high)),
			};
			self.rest = &next[1..];
			*side = Some(self.part()?);
		}
	}

	fn push_built(&mut self, tex: &'static [&'static str], parts: &[&str]) -> Option<()> {
		let parts = parts.iter().map(|part| read(part, self.depth + 1)).collect::<Option<Vec<_>>>()?;
		self.tokens.push(Token::Built(tex, parts));
		Some(())
	}

	/// Reads the command `command` starts with, which stands after a backslash.
	fn read_command(&mut self, command: &'a str) -> Option<()> {
		let letters = command.bytes().take_while(u8::is_ascii_alphabetic).count();
		let len = if letters > 0 { letters } else { command.chars().next()?.len_utf8() };
		let (name, after) = command.split_at(len);
		self.rest = after;
		let token = match name {
			"cdot" | "times" | "ast" => Token::Op('*'),
			"div" => Token::Op('÷'),
			"pi" => Token::Op('π'),
			"infty" => Token::Op('∞'),
			"degree" => Token::Op('°'),
			"%" => Token::Op('%'),
			"vert" | "lvert" | "rvert" => Token::Op('|'),
			"," | ";" | ":" | "!" | " " => Token::Space,
			"left" | "right" | "big" | "bigl" | "bigr" | "Big" | "Bigl" | "Bigr" => return after.trim_start().starts_with(['(', ')', '|']).then_some(()),
			"frac" | "dfrac" | "tfrac" | "cfrac" | "binom" => {
				let parts = [self.group_or_sign()?, self.part()?];
				return self.push_built(if name == "binom" { &["\\binom{", "}{", "}"] } else { FRACTION }, &parts);
			}
			"sqrt" => return self.read_root(),
			"log" => {
				self.tokens.push(Token::Word(name.to_owned()));
				let Some(after) = self.rest.trim_start().strip_prefix('_') else {
					// Without a space the number after it would be its base, as in plain `log2(8)`.
					self.tokens.push(Token::Space);
					return Some(());
				};
				self.rest = after;
				let base = self.part()?;
				return self.push_built(&["_{", "}"], &[base]);
			}
			"int" | "sum" | "prod" | "lim" => return self.read_limits_of(name),
			_ if function_latex(name).is_some() => Token::Word(name.to_owned()),
			_ => Token::Built(greek_letter(name)?, Vec::new()),
		};
		self.tokens.push(token);
		Some(())
	}

	fn read_root(&mut self) -> Option<()> {
		let Some(after) = self.rest.trim_start().strip_prefix('[') else {
			let part = self.part()?;
			return self.push_built(&["\\sqrt{", "}"], &[part]);
		};
		let (index, after) = after.split_once(']')?;
		self.rest = after;
		let part = self.part()?;
		self.push_built(&["\\sqrt[", "]{", "}"], &[index, part])
	}

	/// Reads the limits of an integral, a sum, a product or a limit.
	fn read_limits_of(&mut self, name: &str) -> Option<()> {
		match (name, self.limits()?) {
			("int", (low, high)) => {
				self.integral = true;
				self.tokens.push(Token::Word(name.to_owned()));
				match (low, high) {
					(None, None) => Some(()),
					(Some(low), Some(high)) => {
						self.push_group('_', low)?;
						self.push_group('^', high)
					}
					_ => None,
				}
			}
			("lim", (Some(low), None)) => {
				let (letter, end) = low.split_once("\\to")?;
				self.push_built(&["\\lim_{", "\\to ", "}"], &[letter, end])
			}
			("sum" | "prod", (Some(low), Some(high))) => {
				let (letter, start) = low.split_once('=')?;
				self.push_built(if name == "sum" { &["\\sum_{", "=", "}^{", "}"] } else { &["\\prod_{", "=", "}^{", "}"] }, &[letter, start, high])
			}
			_ => None,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::super::calc_tokens::line_tokens;
	use super::*;

	#[test]
	fn a_piece_gives_the_tokens_of_the_same_plain_text() {
		for (piece, plain) in [
			("2^10", "2^(10)"),
			("50% * 2", "50%*2"),
			("3 \\times 4 \\div 2", "3*4÷2"),
			("30^\\circ", "30°"),
			("30^{\\circ}", "30°"),
			("2\\pi", "2π"),
			("\\left(1+2\\right)", "(1+2)"),
			("\\bigl(1+2\\bigr)", "(1+2)"),
			("\\,{1+2}", "1+2"),
			("10{,}000 + 1", "10 000+1"),
			("1\\,000", "1 000"),
			("\\sin x / 2", "sin x / 2"),
			("\\int_0^1 x dx", "int_(0)^(1)x dx"),
			("\\lvert x \\rvert", "|x|"),
		] {
			assert_eq!(piece_tokens(piece), Some(without_idle_spaces(line_tokens(plain))), "{piece}");
		}
	}

	#[test]
	fn a_part_of_a_sign_is_cut_too() {
		let num = |digits: &str| vec![Token::Num(digits.into())];
		assert_eq!(piece_tokens("\\frac12"), Some(vec![Token::Built(FRACTION, vec![num("1"), num("2")])]));
		assert_eq!(piece_tokens("\\sqrt[3]{8}"), Some(vec![Token::Built(&["\\sqrt[", "]{", "}"], vec![num("3"), num("8")])]));
		assert_eq!(
			piece_tokens("\\sum_{n=1}^{10}"),
			Some(vec![Token::Built(&["\\sum_{", "=", "}^{", "}"], vec![vec![Token::Word("n".into())], num("1"), num("10")])])
		);
	}

	#[test]
	fn a_piece_with_no_clear_reading_gives_nothing() {
		for unclear in [
			"2 3/4",
			"2pi",
			"sin 30",
			"1,000 + 5",
			"2^10 \\cdot 3",
			"2^{3}!",
			"2^{3}\\%",
			"\\frac{1}{2",
			"1}",
			"\\frac123",
			"\\gamma",
			"\\text{a}",
			"3 \\quad 4",
			"\\sqrt(16)",
			"\\int_0 x",
			"\\left[1",
			"\\",
		] {
			assert_eq!(piece_tokens(unclear), None, "{unclear}");
		}
		assert_eq!(piece_tokens(&format!("\\,{}1{}", "{".repeat(9000), "}".repeat(9000))), None, "deep braces");
	}
}
