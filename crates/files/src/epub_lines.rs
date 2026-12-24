//! The lines of an EPUB section as its tags and text are read: white space as HTML shows it, and
//! raised or lowered text, formulas and table rows in a form that reads right on a plain line.

use gs_base::mathml::Formula;
use gs_base::raised::{Level, RunText, with_mixed_numbers};
use gs_base::text::{trim, trim_end};

use crate::table_rows::BookTables;

/// A `sup`, `sub` or `a` element that is still open.
struct Inline {
	name: String,
	text: RunText,
	/// It holds a link with text.
	has_link: bool,
	/// It holds letters or digits outside a link.
	has_words: bool,
}

/// One section's lines as they are read.
#[derive(Default)]
pub(crate) struct Lines {
	lines: Vec<String>,
	line: RunText,
	/// The open elements of this line, the innermost last.
	open: Vec<Inline>,
	formula: Option<Formula>,
	tables: BookTables,
	pre: usize,
}

impl Lines {
	/// Text as HTML shows it: runs of white space are one space, except inside <pre>. Control
	/// characters (`&#0;`) and hyphenation points are dropped.
	pub(crate) fn push(&mut self, text: &str) {
		if let Some(formula) = &mut self.formula {
			formula.push(text);
			return;
		}
		let text: String = text.chars().filter(|&c| (!c.is_control() || c.is_whitespace()) && c != '\u{ad}').collect();
		if self.pre > 0 {
			let mut rows = text.split('\n');
			self.write(rows.next().unwrap_or_default());
			for row in rows {
				self.end_line();
				self.tables.end_paragraph();
				self.write(row);
			}
			return;
		}
		let mut last = self.open.iter().rev().map(|inline| &inline.text).chain([&self.line]).find_map(RunText::last);
		let mut shown = String::with_capacity(text.len());
		for c in text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }) {
			if c != ' ' || last != Some(' ') {
				shown.push(c);
			}
			last = Some(c);
		}
		self.write(&shown);
	}

	/// Adds text to the innermost open element, or to the line.
	fn write(&mut self, text: &str) {
		match self.open.last_mut() {
			Some(inline) => {
				inline.has_words |= text.chars().any(char::is_alphanumeric);
				inline.text.push(None, text);
			}
			None => self.line.push(None, text),
		}
	}

	/// A tag inside a line, without its angle brackets.
	pub(crate) fn inline_tag(&mut self, name: &str, tag: &str) {
		if self.formula.is_some() || name == "math" {
			let formula = self.formula.get_or_insert_default();
			formula.tag(name, tag);
			if formula.is_over() {
				self.end_formula();
			}
			return;
		}
		if !matches!(name, "sup" | "sub" | "a") || tag.ends_with('/') {
			return;
		}
		if !tag.starts_with('/') {
			self.open.push(Inline { name: name.to_owned(), text: RunText::default(), has_link: false, has_words: false });
		} else if let Some(at) = self.open.iter().rposition(|inline| inline.name == name) {
			self.close_to(at);
		}
	}

	fn end_formula(&mut self) {
		if let Some(formula) = self.formula.take() {
			self.push(&formula.finish());
		}
	}

	/// Ends every open element deeper than `depth`. The number of a note is a raised link and no
	/// power, whichever of the two holds the other, so it gets no mark.
	fn close_to(&mut self, depth: usize) {
		while self.open.len() > depth
			&& let Some(mut inline) = self.open.pop()
		{
			let is_link = inline.name == "a";
			let note = inline.text.only_raised().filter(|_| is_link).map(str::to_owned);
			let text = note.unwrap_or_else(|| inline.text.finish());
			let level = match inline.name.as_str() {
				"a" => None,
				_ if inline.has_link && !inline.has_words => None,
				"sup" => Some(Level::Raised),
				_ => Some(Level::Lowered),
			};
			let Some(outer) = self.open.last_mut() else {
				self.line.push(level, &text);
				continue;
			};
			let has_words = text.chars().any(char::is_alphanumeric);
			if is_link {
				outer.has_link |= has_words;
			} else {
				outer.has_words |= has_words;
			}
			outer.text.push(level, &text);
		}
	}

	/// A tag that starts and ends a line, without its angle brackets.
	pub(crate) fn block_tag(&mut self, name: &str, tag: &str) {
		self.end_line();
		if name != "br" {
			self.tables.end_paragraph();
		}
		self.tables.tag(name, tag, &mut self.lines);
		if name == "pre" {
			self.pre_tag(tag);
		}
	}

	fn end_line(&mut self) {
		self.end_formula();
		self.close_to(0);
		let line = with_mixed_numbers(&self.line.finish());
		let line = if self.pre > 0 { trim_end(&line) } else { trim(&line) };
		if !line.is_empty() {
			self.lines.push(line.to_owned());
			self.tables.words();
		}
	}

	/// A <pre> tag, whose text keeps its white space.
	fn pre_tag(&mut self, tag: &str) {
		if tag.starts_with('/') {
			self.pre = self.pre.saturating_sub(1);
		} else if !tag.ends_with('/') {
			self.pre += 1;
		}
	}

	/// The section's text.
	pub(crate) fn finish(mut self) -> String {
		self.end_line();
		self.lines.join("\n")
	}
}
