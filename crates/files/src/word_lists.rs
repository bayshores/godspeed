//! The numbers of a Word document's automatic lists. A numbered paragraph names only its list and
//! its level; how the numbers look stands in the numbering part, and a style may number every
//! paragraph that uses it. The labels Word shows, such as "2." and "b)", are counted from these.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use gs_base::html_attr::attr;
use gs_base::re::Re;
use gs_base::text::trim;

static LEVELS_OF_LISTS: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:abstractNum\b([^>]*[^\/>])>([\s\S]*?)<\/w:abstractNum>", "g"));
static LIST: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:num\b([^>]*[^\/>])>([\s\S]*?)<\/w:num>", "g"));
static CHANGED_LEVEL: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:lvlOverride\b([^>]*[^\/>])>([\s\S]*?)<\/w:lvlOverride>", "g"));
static LEVEL: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:lvl\b([^>]*[^\/>])>([\s\S]*?)<\/w:lvl>", "g"));
static STYLE: LazyLock<Re> = LazyLock::new(|| Re::new(r"<w:style\b([^>]*[^\/>])>([\s\S]*?)<\/w:style>", "g"));

/// The elements that `pattern` finds, each with its attribute `id` and what it holds.
fn by_id(pattern: &Re, xml: &str, id: &str) -> Vec<(String, String)> {
	pattern.captures_iter(xml).iter().filter_map(|m| Some((attr(&m.get(1)?, id)?, m.get(2)?))).collect()
}

/// The tags in `xml` that open an element of this name, without their angle brackets.
pub(crate) fn tags<'a>(xml: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
	let all = xml.split('<').skip(1).filter_map(|piece| piece.split('>').next());
	all.filter(move |tag| tag.split(|c: char| c.is_whitespace() || c == '/').next() == Some(name))
}

/// The value of the first element of this name, such as "1" of `<w:start w:val="1"/>`.
fn value(xml: &str, name: &str) -> Option<String> {
	attr(tags(xml, name).next()?, "w:val")
}

pub(crate) fn number_in(xml: &str, name: &str) -> Option<u32> {
	value(xml, name)?.parse().ok()
}

/// One level of a list. The first level is 0.
struct Level {
	start: u32,
	/// The way its numbers are written, by Word's name for it.
	format: String,
	/// The label, with "%1" where the number of level 0 goes.
	pattern: String,
	/// Every number in the label is written in digits, whatever its level's own format.
	only_digits: bool,
	/// The level starts again after a paragraph at a level with a smaller number than this.
	restarts_below: usize,
}

fn levels_in(xml: &str) -> Vec<(usize, Level)> {
	let level = |(at, held): (String, String)| {
		let at = at.parse::<usize>().ok()?;
		let level = Level {
			start: number_in(&held, "w:start").unwrap_or_default(),
			format: value(&held, "w:numFmt").unwrap_or_default(),
			pattern: value(&held, "w:lvlText").unwrap_or_default(),
			only_digits: tags(&held, "w:isLgl").next().is_some_and(|tag| !matches!(attr(tag, "w:val").as_deref(), Some("0" | "false" | "off"))),
			restarts_below: value(&held, "w:lvlRestart").and_then(|below| below.parse().ok()).unwrap_or(at),
		};
		Some((at, level))
	};
	by_id(&LEVEL, xml, "w:ilvl").into_iter().filter_map(level).collect()
}

struct List {
	/// Lists with the same shared levels count on together.
	shared: String,
	levels: HashMap<usize, Level>,
	/// The levels that start again where this list begins.
	begins_again: Vec<usize>,
}

impl List {
	/// The label of a paragraph at level `at`, given the last number of each level. None for a bullet.
	fn label(&self, at: usize, last: &BTreeMap<usize, u32>) -> Option<String> {
		let level = self.levels.get(&at)?;
		if level.format == "bullet" {
			return None;
		}
		let number = |of: usize| {
			let Some(shown) = self.levels.get(&of) else { return String::new() };
			let format = if level.only_digits { "decimal" } else { shown.format.as_str() };
			written(last.get(&of).copied().unwrap_or(shown.start), format)
		};
		let mut pieces = level.pattern.split('%');
		let mut label = pieces.next().unwrap_or_default().to_owned();
		for piece in pieces {
			match piece.chars().next().and_then(|c| c.to_digit(10)).filter(|of| *of > 0) {
				Some(of) => {
					label.push_str(&number(of as usize - 1));
					label.push_str(&piece[1..]);
				}
				None => {
					label.push('%');
					label.push_str(piece);
				}
			}
		}
		let label = trim(&label);
		(!label.is_empty()).then(|| format!("{label} "))
	}
}

/// A number as this format writes it. The formats of other scripts are written in digits, and so
/// is a number too high for letters, which only a damaged file has.
fn written(number: u32, format: &str) -> String {
	match format {
		"bullet" | "none" => String::new(),
		"decimalZero" => format!("{number:02}"),
		"lowerLetter" if (1..=780).contains(&number) => letters(number),
		"upperLetter" if (1..=780).contains(&number) => letters(number).to_uppercase(),
		"lowerRoman" if (1..4000).contains(&number) => roman(number),
		"upperRoman" if (1..4000).contains(&number) => roman(number).to_uppercase(),
		_ => number.to_string(),
	}
}

/// a to z, then aa, bb, cc.
fn letters(number: u32) -> String {
	let letter = char::from(b'a' + ((number - 1) % 26) as u8);
	letter.to_string().repeat(number.div_ceil(26) as usize)
}

fn roman(mut number: u32) -> String {
	const SIGNS: [(u32, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
	let mut out = String::new();
	for (worth, sign) in SIGNS {
		while number >= worth {
			out.push_str(sign);
			number -= worth;
		}
	}
	out
}

/// What a paragraph or a style says about its list. What it leaves out comes from the style it
/// uses or is based on.
struct Look {
	/// The list's id, "0" for no list.
	list: Option<String>,
	level: Option<usize>,
	style: Option<String>,
}

impl Look {
	fn read(xml: &str, style: &str) -> Look {
		let now = without_old_look(xml);
		Look { list: value(now, "w:numId"), level: value(now, "w:ilvl").and_then(|level| level.parse().ok()), style: value(now, style) }
	}
}

/// With tracked changes a paragraph, a table row and a cell also keep the look they had before,
/// always as the last thing.
pub(crate) fn without_old_look(xml: &str) -> &str {
	["<w:pPrChange", "<w:trPrChange", "<w:tcPrChange"].iter().fold(xml, |now, old| now.split(old).next().unwrap_or_default())
}

/// The lists and styles of a Word document. The default has none, so nothing is numbered.
#[derive(Default)]
pub(crate) struct WordLists {
	lists: HashMap<String, List>,
	styles: HashMap<String, Look>,
}

impl WordLists {
	/// `numbering` and `styles` are the document's parts of that kind, "" where it has none.
	pub(crate) fn read(numbering: &str, styles: &str) -> WordLists {
		let shared: HashMap<String, String> = by_id(&LEVELS_OF_LISTS, numbering, "w:abstractNumId").into_iter().collect();
		let list = |(id, held): (String, String)| {
			let shared_id = value(&held, "w:abstractNumId")?;
			let mut source = shared.get(&shared_id)?;
			// A list made with a list style has its levels where that style is defined.
			if let Some(style) = value(source, "w:numStyleLink") {
				source = shared.values().find(|other| value(other, "w:styleLink").as_ref() == Some(&style)).unwrap_or(source);
			}
			let mut levels: HashMap<usize, Level> = levels_in(source).into_iter().collect();
			let mut begins_again = Vec::new();
			for (at, change) in by_id(&CHANGED_LEVEL, &held, "w:ilvl") {
				levels.extend(levels_in(&change));
				let Ok(at) = at.parse::<usize>() else { continue };
				if let (Some(start), Some(level)) = (number_in(&change, "w:startOverride"), levels.get_mut(&at)) {
					level.start = start;
					begins_again.push(at);
				}
			}
			Some((id, List { shared: shared_id, levels, begins_again }))
		};
		WordLists {
			lists: by_id(&LIST, numbering, "w:numId").into_iter().filter(|(id, _)| id != "0").filter_map(list).collect(),
			styles: by_id(&STYLE, styles, "w:styleId").into_iter().map(|(id, held)| (id, Look::read(&held, "w:basedOn"))).collect(),
		}
	}

	/// The list a paragraph with this look stands in, with its id, and the paragraph's level.
	fn place_of(&self, paragraph: &Look) -> Option<(&str, &List, usize)> {
		let (mut look, mut level) = (paragraph, None);
		// No more steps than there are styles: a damaged file may base a style on itself.
		for _ in 0..=self.styles.len() {
			level = level.or(look.level);
			if let Some(id) = &look.list {
				let (id, list) = self.lists.get_key_value(id)?;
				return Some((id.as_str(), list, level.unwrap_or_default()));
			}
			look = self.styles.get(look.style.as_ref()?)?;
		}
		None
	}
}

/// Counts the numbered paragraphs of one text, in reading order.
pub(crate) struct ListNumbers<'a> {
	lists: &'a WordLists,
	/// The ids of the lists that had a paragraph.
	begun: HashSet<&'a str>,
	/// The last number of each level, by the shared levels it belongs to.
	last: HashMap<&'a str, BTreeMap<usize, u32>>,
	/// The label each open paragraph still has to write. A text box's paragraphs stand inside
	/// another one, so the innermost is the last.
	open: Vec<Option<String>>,
}

impl<'a> ListNumbers<'a> {
	pub(crate) fn new(lists: &'a WordLists) -> ListNumbers<'a> {
		ListNumbers { lists, begun: HashSet::new(), last: HashMap::new(), open: Vec::new() }
	}

	pub(crate) fn start_paragraph(&mut self) {
		self.open.push(None);
	}

	pub(crate) fn end_paragraph(&mut self) {
		self.open.pop();
	}

	/// Counts the open paragraph when its look, a `w:pPr` element, puts it in a list.
	pub(crate) fn look(&mut self, xml: &str) {
		let label = self.next_label(xml);
		if let Some(open) = self.open.last_mut() {
			*open = label;
		}
	}

	/// The open paragraph's label with a space after it, once: it belongs before the first text. A
	/// paragraph without text is counted, as Word does, but writes nothing.
	pub(crate) fn take_label(&mut self) -> Option<String> {
		self.open.last_mut()?.take()
	}

	fn next_label(&mut self, xml: &str) -> Option<String> {
		let (id, list, at) = self.lists.place_of(&Look::read(xml, "w:pStyle"))?;
		// A paragraph whose end was deleted or moved away is part of the next one, which has the number.
		let now = without_old_look(xml);
		if ["w:del", "w:moveFrom"].iter().any(|mark| tags(now, mark).next().is_some()) {
			return None;
		}
		let level = list.levels.get(&at)?;
		let last = self.last.entry(&list.shared).or_default();
		if self.begun.insert(id) {
			last.retain(|other, _| !list.begins_again.contains(other));
		}
		last.retain(|other, _| *other <= at || list.levels.get(other).is_some_and(|deeper| at >= deeper.restarts_below));
		let number = last.get(&at).map_or(level.start, |number| number.saturating_add(1));
		last.insert(at, number);
		list.label(at, last)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The labels of paragraphs at these levels of a list whose levels hold this XML.
	fn labels(levels: &[&str], paragraphs: &[usize]) -> Vec<String> {
		let levels: String = levels.iter().enumerate().map(|(at, held)| format!(r#"<w:lvl w:ilvl="{at}">{held}</w:lvl>"#)).collect();
		let numbering = format!(r#"<w:abstractNum w:abstractNumId="7">{levels}</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="7"/></w:num>"#);
		let lists = WordLists::read(&numbering, "");
		let mut numbers = ListNumbers::new(&lists);
		let mut label = |at: &usize| {
			numbers.start_paragraph();
			numbers.look(&format!(r#"<w:pPr><w:numPr><w:ilvl w:val="{at}"/><w:numId w:val="1"/></w:numPr></w:pPr>"#));
			let label = numbers.take_label().unwrap_or_default();
			numbers.end_paragraph();
			label
		};
		paragraphs.iter().map(&mut label).collect()
	}

	#[test]
	fn numbers_are_written_in_the_lists_format() {
		assert_eq!([1, 26, 27, 54].map(|number| written(number, "lowerLetter")), ["a", "z", "aa", "bbb"]);
		assert_eq!([4, 9, 14, 1990].map(|number| written(number, "upperRoman")), ["IV", "IX", "XIV", "MCMXC"]);
		assert_eq!(["decimalZero", "chineseCounting", "none"].map(|format| written(3, format)), ["03", "3", ""]);
		assert_eq!([0, 5000].map(|number| written(number, "lowerRoman")), ["0", "5000"]);
	}

	#[test]
	fn a_level_can_start_late_and_count_on_past_its_heading() {
		let part = r#"<w:start w:val="1"/><w:numFmt w:val="upperLetter"/><w:lvlText w:val="Part %1:"/>"#;
		let question = r#"<w:start w:val="3"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%2."/>"#;
		assert_eq!(labels(&[part, question], &[0, 1, 1, 0, 1]), ["Part A: ", "3. ", "4. ", "Part B: ", "3. "]);
		let counts_on = format!(r#"{question}<w:lvlRestart w:val="0"/>"#);
		assert_eq!(labels(&[part, &counts_on], &[0, 1, 1, 0, 1]), ["Part A: ", "3. ", "4. ", "Part B: ", "5. "]);
	}

	#[test]
	fn a_bullet_is_no_number() {
		let bullet = r#"<w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/>"#;
		assert_eq!(labels(&[bullet], &[0, 0]), ["", ""]);
	}

	#[test]
	fn a_label_of_words_alone_is_written() {
		let level = |label: &str| format!(r#"<w:start w:val="1"/><w:numFmt w:val="none"/><w:lvlText w:val="{label}"/>"#);
		assert_eq!(labels(&[&level("Solution:")], &[0, 0]), ["Solution: ", "Solution: "]);
		for nothing in ["", "%1"] {
			assert_eq!(labels(&[&level(nothing)], &[0]), [""], "{nothing}");
		}
	}
}
