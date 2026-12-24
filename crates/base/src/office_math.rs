//! An equation of Word or PowerPoint (Office Math) as one line of text. The file keeps fractions,
//! powers and brackets as elements around the characters, so without them 1/2 would read "12".
//! MathML is written in the same forms.

use std::sync::LazyLock;

use crate::raised::{FRACTION_MARK, Level};
use crate::re::Re;

static TOKEN: LazyLock<Re> = LazyLock::new(|| {
	Re::new(
		r"<[wam]:t(?:\s[^>]*)?>([^<]*)<\/[wam]:t>|<(\/?)m:(num|den|sup|sub|f|rad|deg|nary|d|e|func|fName|limUpp|lim|m|mr|eqArr|groupChr|acc|bar)(?:\s[^>]*?)?(\/?)>|<m:(begChr|endChr|sepChr|chr|pos|type)\b([^>]*)>|<[wa]:br\b[^>]*>",
		"g",
	)
});
static VALUE: LazyLock<Re> = LazyLock::new(|| Re::new(r#"\bm:val="([^"]*)""#, ""));

/// An element that is still open, with the text of what it holds so far.
#[derive(Default)]
struct Part {
	name: String,
	text: String,
	/// The signs and the kind the element names itself, such as the brackets of an `m:d`.
	set: Vec<(String, String)>,
	/// It holds an element already, so the next one of a list comes after a separator.
	started: bool,
}

impl Part {
	fn value<'a>(&'a self, name: &str, default: &'a str) -> &'a str {
		self.set.iter().find(|(key, _)| key == name).map_or(default, |(_, value)| value.as_str())
	}

	/// This element with `inner`, which just ended inside it.
	fn with(mut self, mut inner: Part) -> Part {
		if self.name == "eqArr" && inner.name == "e" {
			inner.text = without_alignment(&inner.text);
		}
		let text = &inner.text;
		let written = match (self.name.as_str(), inner.name.as_str()) {
			(_, "sup" | "sub" | "deg" | "lim") if text.is_empty() => String::new(),
			(_, "num") => format!("{FRACTION_MARK}({text})"),
			("rad", "e") => format!("({text})"),
			// A fraction with no bar is a binomial coefficient.
			(_, "den") if self.value("type", "bar") == "noBar" => format!(" choose ({text})"),
			(_, "den") => format!("/({text})"),
			(_, "sup") | ("limUpp", "lim") => Level::Raised.mark(text),
			(_, "sub" | "lim") => Level::Lowered.mark(text),
			(_, "deg") => format!("[{text}]"),
			(_, "rad") => format!("√{text}"),
			(_, "nary") => format!("{}{text}", inner.value("chr", "∫")),
			(_, "d") => format!("{}{text}{}", inner.value("begChr", "("), inner.value("endChr", ")")),
			(_, "acc") => marked(text, inner.value("chr", "\u{302}")),
			(_, "bar") => marked(text, if inner.value("pos", "bot") == "top" { "\u{305}" } else { "\u{332}" }),
			(_, "groupChr") => inner.with_group_sign(),
			("nary" | "func", "e") => format!(" {text}"),
			("d", "e") if self.started => format!("{}{text}", self.value("sepChr", "|")),
			("mr", "e") if self.started => format!(", {text}"),
			("m", "mr") | ("eqArr", "e") if self.started => format!("; {text}"),
			_ => inner.text,
		};
		self.text.push_str(&written);
		self.started = true;
		self
	}

	/// The text of a group with the sign over or under it. The sign of an arrow says which side
	/// becomes which, with the text above or below it: " →^(heat) ". A brace only holds its text
	/// together: it stands right after it, so the words at the brace read as no index or power.
	fn with_group_sign(&self) -> String {
		let sign = self.value("chr", "\u{23df}");
		if matches!(sign, "" | "\u{23dc}" | "\u{23dd}") || is_brace(sign) {
			return format!("{}{sign}", self.text);
		}
		// `pos` is where the sign stands, so the text is on its other side.
		let level = if self.value("pos", "bot") == "top" { Level::Lowered } else { Level::Raised };
		let words = if self.text.trim().is_empty() { String::new() } else { level.mark(&self.text) };
		format!(" {sign}{words} ")
	}
}

/// Whether a sign over or under a group is a brace or a bracket, which only holds the group
/// together. The last two are the older characters for a curly brace.
pub(crate) fn is_brace(sign: &str) -> bool {
	matches!(sign, "\u{23b4}" | "\u{23b5}" | "\u{23de}" | "\u{23df}" | "\u{23e0}" | "\u{23e1}" | "\u{fe37}" | "\u{fe38}")
}

/// A row of lined-up equations without the signs that line it up. By turns an `&` marks a place
/// that stands under the same place of the other rows, which no reader sees, and one that takes
/// the free room, a gap. The `#` before the equation's number is such a gap. Word writes a real
/// `&` the same way, so that one is lost.
fn without_alignment(row: &str) -> String {
	let mut text = String::new();
	for (at, piece) in row.split('&').enumerate() {
		let gap = at > 0 && at % 2 == 0 && !text.ends_with(' ') && !piece.starts_with(' ');
		text.push_str(if gap { " " } else { "" });
		text.push_str(piece);
	}
	// "(3)", "(2-1)", or "(A.3)" in an appendix, and nothing after it.
	let is_number = |text: &str| {
		text.trim_end().strip_suffix(')').is_some_and(|number| {
			let is_part = |(at, part): (usize, &str)| part.starts_with(|first: char| first.is_ascii_digit()) || (at == 0 && !part.is_empty() && number.contains('.'));
			number.split(['.', '-', '\u{2013}']).enumerate().all(|(at, part)| part.chars().all(char::is_alphanumeric) && is_part((at, part)))
		})
	};
	match text.rsplit_once("#(") {
		Some((equation, number)) if is_number(number) => format!("{} ({number}", equation.trim_end()),
		_ => text,
	}
	.trim()
	.to_owned()
}

/// The accent goes on every letter it stands over. A letter's own accent gets none.
fn marked(text: &str, accent: &str) -> String {
	let stands_alone = |c| matches!(c, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}' | FRACTION_MARK);
	text.chars().map(|c| if stands_alone(c) { c.to_string() } else { format!("{c}{accent}") }).collect()
}

/// A structure that another format names, written the same way. `name` and `set` are the element
/// and its settings as Office Math calls them, `held` the elements in it with their text, in the
/// order Office Math keeps them.
pub(crate) fn structure_text(name: &str, set: Vec<(String, String)>, held: impl IntoIterator<Item = (&'static str, String)>) -> String {
	let empty = Part { name: name.to_owned(), set, ..Part::default() };
	let whole = held.into_iter().fold(empty, |part, (name, text)| part.with(Part { name: name.to_owned(), text, ..Part::default() }));
	Part::default().with(whole).text
}

/// The text of what is inside an `m:oMath` element, its character references read by `decode`, for
/// `with_mixed_numbers` to finish. One
/// with no characters, such as an empty fraction or one whose characters were deleted, has none.
pub fn equation_text(xml: &str, decode: impl Fn(&str) -> String) -> String {
	let mut current = Part::default();
	let mut outer: Vec<Part> = Vec::new();
	let mut has_characters = false;
	for token in TOKEN.captures_iter(xml) {
		if let Some(text) = token.get(1) {
			has_characters = true;
			current.text.push_str(&decode(&text));
		} else if let Some(name) = token.get(3) {
			let closes = token.get(2).is_some_and(|slash| !slash.is_empty());
			let is_empty = token.get(4).is_some_and(|slash| !slash.is_empty());
			if !closes {
				outer.push(std::mem::replace(&mut current, Part { name: name.clone(), ..Part::default() }));
			}
			if (closes || is_empty)
				&& current.name == name
				&& let Some(parent) = outer.pop()
			{
				current = parent.with(current);
			}
		} else if let Some(name) = token.get(5) {
			let value = token.get(6).and_then(|attributes| VALUE.captures(&attributes)?.get(1)).unwrap_or_default();
			current.set.push((name, decode(&value)));
		} else {
			current.text.push('\n');
		}
	}
	// Nothing is left open in a whole file. In a damaged one the text read so far is kept.
	while let Some(parent) = outer.pop() {
		current = parent.with(current);
	}
	if has_characters { current.text } else { String::new() }
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::raised::with_mixed_numbers;

	fn read(xml: &str) -> String {
		with_mixed_numbers(&equation_text(xml, str::to_owned))
	}

	/// A run of characters.
	fn run(text: &str) -> String {
		format!("<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>{text}</m:t></m:r>")
	}

	#[test]
	fn fractions_powers_and_roots_keep_their_structure() {
		let (one, two, x) = (run("1"), run("2"), run("x"));
		assert_eq!(read(&format!("<m:f><m:fPr><m:ctrlPr/></m:fPr><m:num>{one}</m:num><m:den>{two}</m:den></m:f>")), "(1)/(2)");
		assert_eq!(read(&format!("<m:sSup><m:sSupPr/><m:e>{x}</m:e><m:sup>{two}</m:sup></m:sSup>{}", run("+1"))), "x^(2)+1");
		assert_eq!(read(&format!("<m:sSubSup><m:e>{x}</m:e><m:sub>{one}</m:sub><m:sup>{two}</m:sup></m:sSubSup>")), "x_(1)^(2)");
		assert_eq!(read(&format!("<m:sPre><m:sPrePr/><m:sub>{one}</m:sub><m:sup>{two}</m:sup><m:e>{x}</m:e></m:sPre>")), "_(1)^(2)x");
		assert_eq!(read(&format!("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{x}</m:e></m:rad>")), "√(x)");
		assert_eq!(read(&format!("<m:rad><m:deg>{}</m:deg><m:e>{x}</m:e></m:rad>", run("3"))), "√[3](x)");
	}

	#[test]
	fn signs_that_line_equations_up_are_not_written() {
		let rows = |rows: &[&str]| {
			let rows: String = rows.iter().map(|row| format!("<m:e>{}</m:e>", run(row))).collect();
			read(&format!("<m:eqArr><m:eqArrPr/>{rows}</m:eqArr>"))
		};
		assert_eq!(rows(&["x&=1", "y&=2"]), "x=1; y=2");
		assert_eq!(rows(&["&-x, &x≤0", "&x, &x≥0"]), "-x, x≤0; x, x≥0");
		assert_eq!(rows(&["&x=1&&y=2"]), "x=1 y=2", "the second sign is a gap");
		assert_eq!(rows(&["E=mc#(1)", "a=b#(2.1)"]), "E=mc (1); a=b (2.1)", "the sign before a number");
		assert_eq!(rows(&["E=mc#(A.1)", "n=#(A1)"]), "E=mc (A.1); n=#(A1)", "an appendix numbers with a letter and a dot");
		assert_eq!(rows(&["#(A)=3"]), "#(A)=3", "a count of a set");
		assert_eq!(rows(&["E=mc#(2-1)", "n=#(2-cycles)", "#(3,4)=1"]), "E=mc (2-1); n=#(2-cycles); #(3,4)=1", "a count that starts with a digit");
		assert_eq!(read(&run("p & q")), "p & q", "one outside such rows is a character");
	}

	#[test]
	fn brackets_are_written_as_the_file_names_them() {
		let (one, x) = (run("1"), run("x"));
		assert_eq!(read(&format!("{}<m:d><m:dPr><m:ctrlPr/></m:dPr><m:e>{x}</m:e></m:d>", run("2"))), "2(x)");
		assert_eq!(read(&format!("<m:d><m:dPr><m:begChr m:val=\"[\"/><m:endChr m:val=\"\"/></m:dPr><m:e>{x}</m:e><m:e>{one}</m:e></m:d>")), "[x|1");
		let choose = format!("<m:d><m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr><m:num>{x}</m:num><m:den>{one}</m:den></m:f></m:e></m:d>");
		assert_eq!(read(&choose), "((x) choose (1))");
	}

	#[test]
	fn sums_limits_matrices_and_accents_are_read() {
		let (one, n, x) = (run("i=1"), run("n"), run("x"));
		assert_eq!(read(&format!("<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{one}</m:sub><m:sup>{n}</m:sup><m:e>{x}</m:e></m:nary>")), "∑_(i=1)^(n) x");
		assert_eq!(read(&format!("<m:nary><m:sub/><m:sup/><m:e>{x}</m:e></m:nary>")), "∫ x");
		assert_eq!(read(&format!("<m:func><m:fName><m:limLow><m:e>{}</m:e><m:lim>{n}</m:lim></m:limLow></m:fName><m:e>{x}</m:e></m:func>", run("lim"))), "lim_(n) x");
		assert_eq!(read(&format!("<m:m><m:mPr/><m:mr><m:e>{x}</m:e><m:e/></m:mr><m:mr><m:e>{n}</m:e><m:e>{x}</m:e></m:mr></m:m>")), "x, ; n, x");
		assert_eq!(read(&format!("<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>{x}</m:e></m:bar>")), "x\u{305}");
	}

	#[test]
	fn an_arrow_with_words_stands_between_the_two_sides() {
		let group = |set: &str, words: &str| format!("<m:box><m:e><m:groupChr><m:groupChrPr>{set}<m:ctrlPr/></m:groupChrPr><m:e>{words}</m:e></m:groupChr></m:e></m:box>");
		let between = |set: &str, words: &str| read(&format!("{}{}{}", run("A"), group(set, words), run("B")));
		let heat = run("heat");
		assert_eq!(between("<m:chr m:val=\"→\"/>", &heat), "A →^(heat) B");
		assert_eq!(between("<m:chr m:val=\"\u{21cc}\"/><m:pos m:val=\"top\"/>", &heat), "A \u{21cc}_(heat) B");
		assert_eq!(between("<m:chr m:val=\"→\"/>", ""), "A → B");
		// A brace, the sign when the file names none, only holds its text together.
		assert_eq!(between("", &heat), "Aheat\u{23df}B");
		assert_eq!(between("<m:chr m:val=\"\u{23de}\"/><m:pos m:val=\"top\"/>", &heat), "Aheat\u{23de}B");
	}

	#[test]
	fn a_line_under_a_line_marks_each_letter_twice() {
		let under = |inner: &str| format!("<m:bar><m:e>{inner}</m:e></m:bar>");
		assert_eq!(read(&under(&under(&run("ab")))), "a\u{332}\u{332}b\u{332}\u{332}");
		let deep = (0..60).fold(run("x"), |inner, _| under(&inner));
		assert_eq!(read(&deep).chars().count(), 61);
	}

	#[test]
	fn a_damaged_equation_keeps_its_text() {
		assert_eq!(read(&format!("</m:e><m:f><m:num>{}", run("1"))), "(1)");
	}
}
