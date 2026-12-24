//! The one rule for writing raised and lowered text on a plain line, for Word, slides, EPUB, web pages and replies:
//! 2 with a raised 10 is "2^(10)", so it never reads as 210. Text everybody reads right without
//! the mark stays as it is: 1st, nth, H2O. A mixed number is written the way people type it, 2 1/2.

use std::sync::LazyLock;

use crate::re::Re;

/// Stands before a fraction the formula writer wrote, so brackets a person typed are never read as
/// one. No text holds it: Unicode keeps it for a program's own use. `with_mixed_numbers` takes it out.
pub(crate) const FRACTION_MARK: char = '\u{FDD3}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
	Raised,
	Lowered,
}

impl Level {
	pub fn mark(self, text: &str) -> String {
		match self {
			Level::Raised => format!("^({text})"),
			Level::Lowered => format!("_({text})"),
		}
	}

	/// Writes `run`, raised or lowered text, at the end of `line`, between the characters a reader
	/// sees before and after it.
	pub fn write(self, run: &str, (before, next): (Option<char>, Option<char>), line: &mut String) {
		let text = run.trim();
		if text.is_empty() {
			line.push_str(run);
			return;
		}
		// A space at the run's edge stays outside the brackets.
		let (lead, tail) = (&run[..run.len() - run.trim_start().len()], &run[run.trim_end().len()..]);
		line.push_str(lead);
		if self.needs_no_mark(text, lead.chars().next().or(before), tail.chars().next().or(next)) {
			line.push_str(text);
		} else {
			line.push_str(&self.mark(text));
		}
		line.push_str(tail);
	}

	/// Whether `text` reads right without the mark, standing between these characters.
	fn needs_no_mark(self, text: &str, before: Option<char>, after: Option<char>) -> bool {
		let Some(before) = before else { return false };
		match self {
			Level::Raised => match text {
				"th" => before.is_alphanumeric(),
				"st" | "nd" | "rd" => before.is_ascii_digit(),
				_ => false,
			},
			// H2O and x1, which are also searched for that way. In "log_(2)8" the mark keeps the 2 from the 8.
			Level::Lowered => text.chars().all(|c| c.is_ascii_digit()) && before.is_alphabetic() && !after.is_some_and(|c| c.is_ascii_digit()),
		}
	}
}

/// The last character a reader sees of `line`, written in Markdown: the signs of italics, bold, code
/// and formulas and the tags that end there are not drawn.
pub fn last_drawn(line: &str) -> Option<char> {
	let mut line = line;
	loop {
		line = line.trim_end_matches(['*', '_', '$', '`']);
		match line.rfind('<') {
			Some(at) if line.ends_with('>') && line[at..].starts_with("</") => line = &line[..at],
			_ => return line.chars().next_back(),
		}
	}
}

/// Whether `run`, a raised part between `before` and `after` in Markdown, is the number of a source
/// or a note, which gets no mark: a number in brackets, or a link, whichever of the two holds the other.
pub fn is_note(run: &str, before: &str, after: &str) -> bool {
	let link_opens = before.ends_with('>') && before.rfind('<').is_some_and(|at| before[at..].starts_with("<a "));
	run.trim_start_matches([' ', '\\']).starts_with('[') || run.contains("<a ") || (before.ends_with('[') && after.starts_with("](")) || (link_opens && after.starts_with("</a>"))
}

/// Text put together from runs, each on the line, raised or lowered.
#[derive(Default)]
pub struct RunText {
	done: String,
	/// The raised or lowered text at the end: more of it may come, and what follows decides its mark.
	last_run: Option<(Level, String)>,
}

impl RunText {
	pub fn push(&mut self, level: Option<Level>, text: &str) {
		if text.is_empty() {
			return;
		}
		if let (Some((open, run)), Some(level)) = (&mut self.last_run, level)
			&& *open == level
		{
			run.push_str(text);
			return;
		}
		// A space after raised or lowered text joins it: what comes next may be more of the same.
		if let (Some((_, run)), None, " ") = (&mut self.last_run, level, text) {
			run.push_str(text);
			return;
		}
		self.end_run(text.chars().next().filter(|_| level.is_none()));
		match level {
			Some(level) => self.last_run = Some((level, text.to_owned())),
			None => self.done.push_str(text),
		}
	}

	/// Writes the run at the end; `next` is what follows it on the line.
	fn end_run(&mut self, next: Option<char>) {
		if let Some((level, run)) = self.last_run.take() {
			level.write(&run, (self.done.chars().next_back(), next), &mut self.done);
		}
	}

	/// The last character so far.
	pub fn last(&self) -> Option<char> {
		self.last_run.as_ref().map_or(&self.done, |(_, run)| run).chars().next_back()
	}

	/// The text when all of it is raised, without the mark.
	pub fn only_raised(&self) -> Option<&str> {
		match &self.last_run {
			Some((Level::Raised, run)) if self.done.trim().is_empty() => Some(run),
			_ => None,
		}
	}

	/// The whole text; the next one starts empty.
	pub fn finish(&mut self) -> String {
		self.end_run(None);
		std::mem::take(&mut self.done)
	}
}

/// A formula's fraction right after a whole number, told by its `FRACTION_MARK`; one of raised and
/// lowered digits, with the whole number before it; and the brackets and line ends that tell what
/// stands inside a power. Digits after a letter, a decimal point or the sign of a power are no whole number.
static FRACTION: LazyLock<Re> = LazyLock::new(|| {
	Re::new(
		r"(?<![\p{L}\d.,^_\/])(?<whole>\d+)\uFDD3\((?<top>\d+)\)\/\((?<bottom>\d+)\)(?![\p{L}\d^_(\uFDD3])|(?<![\p{L}\d.,^_\/)])(?<before>\d+)?\^\((?<raised>\d+)\)[\/\u2044]_\((?<lowered>\d+)\)(?![\d^_(\uFDD3])|[\^_]?\(|\)|\n",
		"gu",
	)
});

/// `text` with its mixed numbers as people type them, "2 1/2", so a formula's 2(1)/(2) does not read
/// as a product and 2^(1)/_(2) not as a power. A product such as 2(5)/(3) stays, and so do brackets
/// a person typed.
pub fn with_mixed_numbers(text: &str) -> String {
	// For each open bracket, whether what follows it stands inside raised or lowered text.
	let mut open: Vec<bool> = Vec::new();
	let written = FRACTION.replace_with(text, |m| {
		let found = m.as_string();
		let in_level = open.last() == Some(&true);
		match found.as_str() {
			"(" | "^(" | "_(" => open.push(in_level || found != "("),
			")" => {
				open.pop();
			}
			"\n" => open.clear(),
			_ => {
				let is_proper = |top: &str, bottom: &str| matches!((top.parse::<u64>(), bottom.parse::<u64>()), (Ok(top), Ok(bottom)) if 0 < top && top < bottom);
				let whole = m.name("whole").or_else(|| m.name("before"));
				let parts = m.name("top").or_else(|| m.name("raised")).zip(m.name("bottom").or_else(|| m.name("lowered")));
				return match (whole, parts) {
					(Some(whole), Some((top, bottom))) if !in_level && is_proper(&top, &bottom) => format!("{whole} {top}/{bottom}"),
					(None, Some((top, bottom))) => format!("{top}/{bottom}"),
					_ => found,
				};
			}
		}
		found
	});
	written.replace(FRACTION_MARK, "")
}

#[cfg(test)]
mod tests {
	use super::Level::{Lowered, Raised};
	use super::*;

	fn written(runs: &[(Option<Level>, &str)]) -> String {
		let mut out = RunText::default();
		for (level, text) in runs {
			out.push(*level, text);
		}
		out.finish()
	}

	#[test]
	fn a_power_is_marked_and_split_runs_are_one() {
		assert_eq!(written(&[(None, "2"), (Some(Raised), "10")]), "2^(10)");
		assert_eq!(written(&[(None, "10"), (Some(Raised), "-"), (Some(Raised), "3 "), (None, "m")]), "10^(-3) m");
		assert_eq!(written(&[(None, "a"), (Some(Raised), " "), (Some(Raised), ""), (None, "b")]), "a b");
	}

	#[test]
	fn ordinals_and_formulas_stay_plain() {
		assert_eq!(written(&[(None, "the 1"), (Some(Raised), "st"), (None, " and n"), (Some(Raised), "th")]), "the 1st and nth");
		assert_eq!(written(&[(None, "e"), (Some(Raised), "st")]), "e^(st)");
		assert_eq!(written(&[(None, "H"), (Some(Lowered), "2"), (None, "O")]), "H2O");
		assert_eq!(written(&[(None, "SO"), (Some(Lowered), "4"), (Some(Raised), "2-")]), "SO4^(2-)");
	}

	#[test]
	fn the_last_drawn_character_stands_before_the_signs_of_markdown() {
		for (line, last) in [("the $n$", Some('n')), ("**1**", Some('1')), ("_`x`_", Some('x')), ("<b><i>H</i></b>", Some('H')), ("a<br>", Some('>')), ("5 ", Some(' ')), ("**", None)] {
			assert_eq!(last_drawn(line), last, "{line}");
		}
	}

	#[test]
	fn the_number_of_a_note_is_told_from_a_power() {
		for (run, before, after) in [("[2](https://a.de)", "shown", ""), ("\\[1\\]", "shown", ""), ("<a href=\"#1\">1</a>", "shown", ""), ("1", "shown[", "](#1)"), ("1", "shown<a href=\"#1\">", "</a>")] {
			assert!(is_note(run, before, after), "{before}{run}{after}");
		}
		for (run, before, after) in [("9", "10", " cycles"), ("2", "a[", "]"), ("2", "<b>", "</b>")] {
			assert!(!is_note(run, before, after), "{before}{run}{after}");
		}
	}

	/// `text` finished, with `~` before each fraction a formula wrote.
	fn finished(text: &str) -> String {
		with_mixed_numbers(&text.replace('~', &FRACTION_MARK.to_string()))
	}

	#[test]
	fn a_mixed_number_reads_as_people_type_it() {
		for (text, want) in [
			("Add 2~(1)/(2) cups.", "Add 2 1/2 cups."),
			("-1~(3)/(4)=x; 3\u{d7}2~(1)/(2)", "-1 3/4=x; 3\u{d7}2 1/2"),
			("2^(1)/_(2) cups, ^(3)/_(4) cup", "2 1/2 cups, 3/4 cup"),
			("1^(1)\u{2044}_(2)", "1 1/2"),
			("10^(^(1)/_(2))", "10^(1/2)"),
			("x^(2) and 2~(1)/(2)", "x^(2) and 2 1/2"),
			("x^(a\n2~(1)/(2)", "x^(a\n2 1/2"),
		] {
			assert_eq!(finished(text), want, "{text}");
		}
	}

	#[test]
	fn brackets_a_person_typed_stay() {
		for text in ["3(1)/(4)", "s 5(1)/(2)", "2^(5)/_(3)", "2(1)/(2) = 1"] {
			assert_eq!(with_mixed_numbers(text), text);
		}
	}

	#[test]
	fn a_product_and_a_power_stay_as_they_are() {
		for text in ["2~(5)/(3)", "2~(0)/(3)", "x~(1)/(2)", "x2~(1)/(2)", "log2~(1)/(2)", "2.5~(1)/(2)", "1,000~(1)/(2)", "~(1)/(2)", "2^(10)", "x^2~(1)/(2)", "2~(x)/(2)"] {
			assert_eq!(finished(text), text.replace('~', ""));
		}
		for text in ["2~(1)/(2)x", "2~(1)/(2)^(3)", "2~(1)/(2)_(n)", "2~(1)/(2)(x+1)", "2~(1)/(2)~(x)/(3)", "2~(1)/(2)3", "x^(2~(1)/(2))", "x^(a+(2~(1)/(2)))"] {
			assert_eq!(finished(text), text.replace('~', ""));
		}
		for text in ["x^(2)/_(3)", "(a+b)^(2)/_(3)", "x2^(1)/_(2)", "2.5^(1)/_(2)", "e^(2^(1)/_(2))", "2^(1)/_(2)3"] {
			assert_eq!(with_mixed_numbers(text), text);
		}
	}

	#[test]
	fn a_lowered_run_is_marked_where_it_would_read_wrong() {
		assert_eq!(written(&[(None, "log"), (Some(Lowered), "2"), (None, "8")]), "log_(2)8");
		assert_eq!(written(&[(None, "101"), (Some(Lowered), "2")]), "101_(2)");
		assert_eq!(written(&[(None, "a"), (Some(Lowered), "n+1")]), "a_(n+1)");
	}
}
