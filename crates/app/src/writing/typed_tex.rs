//! A formula as the learner types it, written as TeX that draws every sign of it. A source with a
//! command in it is TeX already, so its signs keep the meaning TeX gives them.

/// `typed` as TeX, the dollar signs left out and the ends trimmed.
pub(super) fn as_tex(typed: &str) -> String {
	let typed: String = typed.chars().filter(|c| *c != '$').collect();
	let mut rest = typed.trim();
	let plain = !rest.contains('\\');
	let mut tex = String::with_capacity(rest.len() + 1);
	// Whether each brace still open is drawn, so the one that closes it is too.
	let mut open = Vec::new();
	// How much of `rest` is left where each raised or lowered part ends. A part is written like the
	// rest, so a sign or a power inside it is drawn too.
	let mut part_ends: Vec<usize> = Vec::new();
	while let Some(c) = rest.chars().next() {
		if part_ends.last() == Some(&rest.len()) {
			part_ends.pop();
			tex.push('}');
		}
		rest = &rest[c.len_utf8()..];
		match c {
			// TeX reads a bare percent sign as the start of a comment, which would drop it from "50%".
			'%' if !tex.ends_with('\\') => tex.push_str(r"\%"),
			// TeX reads a bare tilde as a space.
			'~' if plain => tex.push_str(r"\sim "),
			'{' if plain => {
				let drawn = !only_groups(&tex, rest);
				open.push(drawn);
				tex.push_str(if drawn { r"\{" } else { "{" });
			}
			'}' if plain => tex.push_str(if open.pop().unwrap_or(true) { r"\}" } else { "}" }),
			// TeX raises or lowers only the one sign that follows, so a longer part needs braces.
			'^' | '_' if plain => {
				let part = part_len(rest);
				tex.push(c);
				if part > 1 {
					tex.push('{');
					part_ends.push(rest.len() - part);
				}
			}
			_ => tex.push(c),
		}
	}
	tex.extend(part_ends.iter().map(|_| '}'));
	tex
}

/// `tex` with each of its lines on a row of its own, when it has more than one: TeX reads a line
/// break as a space. None too for a source that says itself where its rows and columns end.
pub(super) fn as_rows(tex: &str) -> Option<String> {
	if [r"\begin", r"\\", "&"].iter().any(|own| tex.contains(own)) {
		return None;
	}
	let lines: Vec<&str> = tex.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
	(lines.len() > 1).then(|| format!(r"\begin{{aligned}} &{} \end{{aligned}}", lines.join(r" \\ &")))
}

/// Whether a brace that opens between `before` and `after` only groups, as in TeX: around a raised
/// or lowered part, in `{}^n` and in `10{,}000`. Any other is a set's.
fn only_groups(before: &str, after: &str) -> bool {
	before.trim_end().ends_with(['^', '_']) || ["}^", "}_", ",}"].iter().any(|own| after.starts_with(own))
}

/// How much of `after`, which follows a raising or lowering sign, that sign means: a number with
/// its sign ("10", "-3", "0.5"), a group in round brackets with its sign ("(n+1)", "-(x+1)"), or a
/// minus and one letter ("-x"). 0 for anything else.
fn part_len(after: &str) -> usize {
	let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
	let unsigned = after.strip_prefix(['-', '+']).unwrap_or(after);
	let sign = after.len() - unsigned.len();
	let whole = digits(unsigned);
	let decimals = unsigned[whole..].strip_prefix('.').map_or(0, digits);
	let number = if decimals > 0 { whole + 1 + decimals } else { whole };
	if number > 0 {
		return sign + number;
	}
	let group = group_len(unsigned);
	if group > 0 {
		return sign + group;
	}
	let letter = unsigned.chars().next().filter(|c| after.starts_with('-') && c.is_alphabetic());
	letter.map_or(0, |c| sign + c.len_utf8())
}

/// The length of the group in round brackets `text` starts with. 0 when it starts with none, or
/// when the group does not close on its line or cuts a pair of braces in two.
fn group_len(text: &str) -> usize {
	if !text.starts_with('(') {
		return 0;
	}
	let (mut round, mut braces) = (0_usize, 0_usize);
	for (at, c) in text.char_indices() {
		match c {
			'(' => round += 1,
			')' if round == 1 => return if braces == 0 { at + 1 } else { 0 },
			')' => round -= 1,
			'{' => braces += 1,
			'}' if braces == 0 => return 0,
			'}' => braces -= 1,
			'\n' => return 0,
			_ => {}
		}
	}
	0
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn plain_signs_are_written_as_tex_that_draws_them() {
		for (typed, tex) in [
			(" $x$ ", "x"),
			("50%", r"50\%"),
			("~p", r"\sim p"),
			("{1, 2}", r"\{1, 2\}"),
			("{{1}, {2}}", r"\{\{1\}, \{2\}\}"),
			("{x^{10}}", r"\{x^{10}\}"),
			("x^10", "x^{10}"),
			("10^-3", "10^{-3}"),
			("2^0.5x", "2^{0.5}x"),
			("a_12 + 3", "a_{12} + 3"),
			("e^-x", "e^{-x}"),
			("2^(n+1)", "2^{(n+1)}"),
			("e^(2x) + 1", "e^{(2x)} + 1"),
			("a_(ij)^2", "a_{(ij)}^2"),
			("e^-(x+1)", "e^{-(x+1)}"),
			("f^(n)(x)", "f^{(n)}(x)"),
			("x^(2(n+1))+1", "x^{(2(n+1))}+1"),
			("2^(x^10)", "2^{(x^{10})}"),
			("2^(x^(1/2))", "2^{(x^{(1/2)})}"),
			("e^(50%)", r"e^{(50\%)}"),
			("2^({1})", r"2^{(\{1\})}"),
		] {
			assert_eq!(as_tex(typed), tex, "{typed}");
		}
	}

	#[test]
	fn tex_keeps_its_own_signs() {
		for tex in [
			r"\frac{1}{2}",
			r"\sqrt[3]{x}",
			r"{n \choose k}",
			r"3~\text{cm}",
			r"\{1, 2\}",
			r"50\%",
			r"\int_0^12x\,dx",
			"x^{10}",
			"x^ {10}",
			"a_{ij}",
			"x_1^2",
			"x^2.",
			"{}^nC_r",
			"10{,}000",
			"f(0^-)",
			"x^{(n+1)}",
			"f^{(n)}(x)",
			r"2^(n+1) \cdot 3",
			r"e^(-\lambda t)",
		] {
			assert_eq!(as_tex(tex), tex);
		}
	}

	#[test]
	fn a_raised_bracket_that_does_not_close_on_its_line_stays_as_typed() {
		for typed in ["2^(n", "2^-(n", "2^(n\n+1)", "{x^(2}, 3)"] {
			assert!(!as_tex(typed).contains("^{"), "{typed}");
		}
	}

	#[test]
	fn lines_become_rows_unless_the_source_sets_its_own() {
		assert_eq!(as_rows("x = 3\n\n y = 4").as_deref(), Some(r"\begin{aligned} &x = 3 \\ &y = 4 \end{aligned}"));
		for one in ["x = 3", "x = 3\n", "\\begin{cases} x\n y \\end{cases}", "x \\\\\ny", "x &= 3\ny &= 4"] {
			assert_eq!(as_rows(one), None, "{one}");
		}
	}
}
