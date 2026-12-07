//! Kept-page Markdown checks: refuses empty, oversized, page-headed, or JSON-mangled LaTeX text
//! before a rendered PDF page is saved into a space's kept pages.

use gs_base::re::Re;
use gs_base::text::len16;

/// Longest kept page in UTF-16 units.
const KEPT_PAGE_MAX: usize = 6000;
/// JSON turns an unescaped \neq, \theta, \frac, \beta or \right into a control character and the rest.
pub(super) const CONTROL_REFUSAL: &str = r"markdown looks broken by JSON: it reads \n, \t, \f, \b and \r as a newline, tab, form feed, backspace and carriage return, so \neq, \theta, \frac, \beta and \right arrive broken. Write each backslash twice in the JSON string (\\frac) and save again.";
/// What follows the `\n` of the common `\n…` commands. The one-letter ones (\ne, \nu, \ni) count
/// only after a space or an opening mark, because a display line may well start with e, u or i.
const N_COMMAND_TAILS: [&str; 18] = ["eq", "e", "abla", "u", "ot", "eg", "i", "otin", "mid", "leq", "geq", "subseteq", "exists", "less", "gtr", "parallel", "earrow", "warrow"];

/// Why a page's Markdown cannot be kept, or None. It is stored as text and never run, but it must
/// read as one page: no page heads of its own and no control characters.
pub(super) fn page_text_refusal(markdown: &str) -> Option<String> {
	static HEAD: std::sync::LazyLock<Re> = std::sync::LazyLock::new(|| Re::new(r"^--- (Page|Slide|Section) \d+ ---$", "m"));
	if markdown.is_empty() {
		return Some("markdown is empty.".to_owned());
	}
	let length = len16(markdown);
	if length > KEPT_PAGE_MAX {
		return Some(format!("markdown is {length} characters long; the most is {KEPT_PAGE_MAX}."));
	}
	if markdown.chars().any(|c| c.is_control() && c != '\n') || math_spans(markdown).into_iter().any(|(math, inline)| has_broken_n_command(math, inline)) {
		return Some(CONTROL_REFUSAL.to_owned());
	}
	if HEAD.test(markdown) {
		return Some("markdown may not hold a line like \"--- Page 3 ---\".".to_owned());
	}
	None
}

/// Whether a math span shows an unescaped `\n…` command that JSON split into a newline and the
/// rest: inline math is one line, and in display math a line starts with what follows the `\n`.
fn has_broken_n_command(math: &str, inline: bool) -> bool {
	if inline {
		return math.contains('\n');
	}
	math.match_indices('\n').any(|(at, _)| {
		let (before, after) = (&math[..at], &math[at + 1..]);
		N_COMMAND_TAILS.iter().any(|tail| {
			let ends = after.strip_prefix(tail).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphabetic()));
			ends && (tail.len() > 1 || before.ends_with([' ', '{', '(', '[', '^', '_', ',']))
		})
	})
}

/// The math in Markdown, each span's inside and whether it is inline: `$$…$$`, and `$…$` that
/// opens on a non-space and closes after one, not before a digit (so "$5 and $10" is no math).
/// `\$` is a dollar sign.
fn math_spans(text: &str) -> Vec<(&str, bool)> {
	let bytes = text.as_bytes();
	let mut spans = Vec::new();
	let mut at = 0;
	while at < bytes.len() {
		match bytes[at] {
			b'\\' => at += 2,
			b'$' if bytes.get(at + 1) == Some(&b'$') => {
				let Some(len) = text[at + 2..].find("$$") else { break };
				spans.push((&text[at + 2..at + 2 + len], false));
				at += len + 4;
			}
			b'$' => {
				let opens = bytes.get(at + 1).is_some_and(|b| !matches!(b, b' ' | b'\t'));
				let close = text[at + 1..].find('$').map(|len| at + 1 + len);
				let closes = close.is_some_and(|c| !bytes[c - 1].is_ascii_whitespace() && !bytes.get(c + 1).is_some_and(|b| b.is_ascii_digit() || *b == b'$'));
				match close {
					Some(c) if opens && closes => {
						spans.push((&text[at + 1..c], true));
						at = c + 1;
					}
					_ => at += 1,
				}
			}
			_ => at += 1,
		}
	}
	spans
}
