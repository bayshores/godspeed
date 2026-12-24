//! A formula of an EPUB page (MathML) as text, in the forms Word's equations are written in.
//! MathML keeps fractions, powers and roots as elements around the characters, and which one is
//! the bottom or the power is told only by its place, so an empty element counts and the white
//! space between two does not.

use crate::html_attr::attr;
use crate::office_math::{is_brace, structure_text};

/// Signs that carry a line on. A table of equations keeps what stands before the sign in one cell
/// and the rest in the next.
const CARRIES_ON: [char; 8] = ['=', '<', '>', '≤', '≥', '≈', '≡', '≠'];

/// Whether a text over a sign says something, such as "heat", "def" or a limit, and is no accent.
/// Unicode counts some hats and bars as letters (U+02B0 to U+02FF), but not the signs of infinity
/// and of heat.
fn has_words(text: &str) -> bool {
	text.chars().any(|c| matches!(c, '\u{221e}' | '\u{2206}' | '\u{25b3}') || (c.is_alphanumeric() && !matches!(c, '\u{2b0}'..='\u{2ff}')))
}

fn is_arrow(text: &str) -> bool {
	!text.is_empty() && text.chars().all(|c| matches!(c, '\u{2190}'..='\u{21ff}' | '\u{27f0}'..='\u{27ff}' | '\u{2900}'..='\u{297f}'))
}

struct Element {
	name: String,
	/// The opening tag, which holds its settings.
	tag: String,
	/// The text of each thing in it, in order.
	parts: Vec<String>,
	/// In an `mmultiscripts`, how many parts come before the marks that stand before the letter.
	prescripts: Option<usize>,
}

impl Element {
	/// What each thing in this element is, as Office Math names it. None when the element only
	/// holds its things side by side.
	fn places(&self) -> Option<&'static [&'static str]> {
		let places: &'static [&'static str] = match self.name.as_str() {
			"mfrac" => &["num", "den"],
			"msup" | "mover" => &["e", "sup"],
			"msub" | "munder" => &["e", "sub"],
			"msubsup" | "munderover" => &["e", "sub", "sup"],
			"mroot" => &["e", "deg"],
			_ => return None,
		};
		Some(places)
	}

	/// Whether the white space between the things in it means nothing.
	fn holds_things(&self) -> bool {
		self.places().is_some() || matches!(self.name.as_str(), "mfenced" | "mtable" | "mtr" | "mlabeledtr" | "mmultiscripts")
	}

	/// The things between brackets, with the signs its tag names: "(" and ")" and commas without.
	fn fenced(&self) -> String {
		let sign = |name: &str, usual: &str| attr(&self.tag, name).unwrap_or_else(|| usual.to_owned());
		let separators: Vec<char> = sign("separators", ",").chars().filter(|c| !c.is_whitespace()).collect();
		let mut text = sign("open", "(");
		for (at, part) in self.parts.iter().enumerate() {
			if at > 0 {
				// The last sign is used for all the things after it.
				text.extend(separators.get(at - 1).or(separators.last()));
			}
			text.push_str(part.trim());
		}
		text + &sign("close", ")")
	}

	/// A row's cells. One that carries an equation on is part of the cell before it.
	fn cells(&self) -> Vec<(&'static str, String)> {
		let mut cells: Vec<(&'static str, String)> = Vec::new();
		for part in self.parts.iter().map(|part| part.trim()) {
			match cells.last_mut() {
				Some((_, before)) if part.starts_with(CARRIES_ON) => before.push_str(part),
				_ => cells.push(("e", part.to_owned())),
			}
		}
		cells
	}

	/// The letter of an `mmultiscripts` between its marks, in the order they are read. The marks come
	/// in pairs, the lowered one first.
	fn between_marks(&self) -> Vec<(&'static str, String)> {
		let (after, before) = self.parts.split_at(self.prescripts.unwrap_or(self.parts.len()));
		let (letter, after) = after.split_at(after.len().min(1));
		let marks = |parts: &[String]| -> Vec<(&'static str, String)> { ["sub", "sup"].into_iter().cycle().zip(parts.iter().map(|part| part.trim().to_owned())).collect() };
		let mut held = marks(before);
		held.push(("e", letter.concat().trim().to_owned()));
		held.extend(marks(after));
		held
	}

	/// The text of a base with one thing over or under it that is no plain raised or lowered mark.
	fn with_sign(&self) -> Option<String> {
		let [base, other] = self.parts.as_slice() else { return None };
		let (base, other) = (base.trim(), other.trim());
		match self.name.as_str() {
			// An accent stays beside its letter.
			"mover" if !has_words(other) || attr(&self.tag, "accent").as_deref() == Some("true") => Some(self.parts.concat()),
			"mover" if is_arrow(base) => Some(structure_text("groupChr", vec![("chr".to_owned(), base.to_owned())], [("e", other.to_owned())])),
			// A line under nothing is a blank to fill in.
			"munder" if matches!(other, "_" | "\u{af}" | "\u{203e}" | "\u{332}") => Some(if base.is_empty() { "_".to_owned() } else { structure_text("bar", Vec::new(), [("e", base.to_owned())]) }),
			_ => None,
		}
	}

	fn text(mut self) -> String {
		if matches!(self.name.as_str(), "munder" | "mover" | "munderover") {
			// A brace belongs to the group it holds together, not to the words beside it.
			if let [base, marks @ ..] = self.parts.as_mut_slice() {
				for brace in marks.iter_mut().filter(|part| is_brace(part.trim())) {
					base.truncate(base.trim_end().len());
					base.push_str(std::mem::take(brace).trim());
				}
			}
		}
		if let Some(text) = self.with_sign() {
			return text;
		}
		match self.name.as_str() {
			"msqrt" => return structure_text("rad", Vec::new(), [("e", self.parts.concat().trim().to_owned())]),
			"mfenced" => return self.fenced(),
			"mtable" => return structure_text("m", Vec::new(), self.parts.into_iter().map(|row| ("mr", row))),
			"mtr" | "mlabeledtr" => return structure_text("mr", Vec::new(), self.cells()),
			"mmultiscripts" => return structure_text("mmultiscripts", Vec::new(), self.between_marks()),
			_ => {}
		}
		// A damaged element with too few or too many things keeps their text.
		let Some(places) = self.places().filter(|places| places.len() == self.parts.len()) else { return self.parts.concat() };
		let mut held: Vec<(&'static str, String)> = places.iter().copied().zip(self.parts.iter().map(|text| text.trim().to_owned())).collect();
		if self.name == "mroot" {
			held.reverse();
			return structure_text("rad", Vec::new(), held);
		}
		// A bar with no thickness is not drawn.
		let no_bar = attr(&self.tag, "linethickness").is_some_and(|thick| thick.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%') == "0");
		let set = if no_bar { vec![("type".to_owned(), "noBar".to_owned())] } else { Vec::new() };
		structure_text(&self.name, set, held)
	}
}

/// A formula as its page is read.
#[derive(Default)]
pub(crate) struct Formula {
	open: Vec<Element>,
	done: String,
}

impl Formula {
	pub(crate) fn push(&mut self, text: &str) {
		match self.open.last_mut() {
			Some(element) if element.holds_things() && text.trim().is_empty() => {}
			Some(element) => element.parts.push(text.to_owned()),
			None => self.done.push_str(text),
		}
	}

	/// A tag with this name, without its angle brackets.
	pub(crate) fn tag(&mut self, name: &str, tag: &str) {
		if tag.starts_with('/') {
			if let Some(at) = self.open.iter().rposition(|element| element.name == name) {
				self.close_to(at);
			}
			return;
		}
		// This element is only a sign between the marks of its `mmultiscripts`, so it is no part itself.
		if name == "mprescripts"
			&& let Some(outer) = self.open.last_mut()
		{
			outer.prescripts = Some(outer.parts.len());
			return;
		}
		let depth = self.open.len();
		self.open.push(Element { name: name.to_owned(), tag: tag.to_owned(), parts: Vec::new(), prescripts: None });
		if tag.ends_with('/') {
			self.close_to(depth);
		}
	}

	/// Ends every element deeper than `depth`.
	fn close_to(&mut self, depth: usize) {
		while self.open.len() > depth
			&& let Some(element) = self.open.pop()
		{
			let text = element.text();
			match self.open.last_mut() {
				Some(outer) => outer.parts.push(text),
				None => self.done.push_str(&text),
			}
		}
	}

	pub(crate) fn is_over(&self) -> bool {
		self.open.is_empty()
	}

	/// The formula's text. One that is cut off keeps what was read so far.
	pub(crate) fn finish(mut self) -> String {
		self.close_to(0);
		self.done
	}
}
