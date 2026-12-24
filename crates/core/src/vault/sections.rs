//! A note's body split into the sections godspeed writes: the recall callout, "In short", "My
//! words", "Mistakes to remember", "Related" and the "Check yourself" callout. Text outside
//! them (the learner's own headings, notes before the first section) is kept as it is.

use std::ops::Range;

use gs_base::hash::sha256_text;
use markdown::ParseOptions;
use markdown::mdast::Node;

use super::frontmatter::{line_text, normal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
	Recall,
	InShort,
	MyWords,
	Mistakes,
	Related,
	Check,
	Other,
}

impl Kind {
	/// The name a result gives for a section the learner owns.
	pub fn name(self) -> &'static str {
		match self {
			Kind::Recall => "recall",
			Kind::InShort => "in short",
			Kind::MyWords => "my words",
			Kind::Mistakes => "mistakes to remember",
			Kind::Related => "related",
			Kind::Check => "check yourself",
			Kind::Other => "other",
		}
	}

	/// The place in a note, so a missing section goes before the first one that comes later.
	fn rank(self) -> Option<u8> {
		match self {
			Kind::Recall => Some(0),
			Kind::InShort => Some(1),
			Kind::MyWords => Some(2),
			Kind::Mistakes => Some(3),
			Kind::Related => Some(4),
			Kind::Check => Some(5),
			Kind::Other => None,
		}
	}
}

#[derive(Debug, Clone)]
struct Chunk {
	kind: Kind,
	text: String,
}

#[derive(Debug, Clone)]
pub struct Sections {
	chunks: Vec<Chunk>,
	eol: &'static str,
}

/// The section a line starts, if any. A callout starts one only at the top of a quote block.
fn starts(line: &str, after_quote: bool) -> Option<Kind> {
	let text = line_text(line);
	if let Some(heading) = text.strip_prefix("## ") {
		return Some(match heading.trim().to_lowercase().as_str() {
			"in short" => Kind::InShort,
			"my words" => Kind::MyWords,
			"mistakes to remember" => Kind::Mistakes,
			"related" => Kind::Related,
			_ => Kind::Other,
		});
	}
	if text.starts_with("# ") {
		return Some(Kind::Other);
	}
	if !text.starts_with('>') || after_quote {
		return None;
	}
	let callout = text.trim_start_matches('>').trim_start().to_lowercase();
	if callout.starts_with("[!recall]") {
		Some(Kind::Recall)
	} else if callout.starts_with("[!example]") && callout.contains("check yourself") {
		Some(Kind::Check)
	} else {
		None
	}
}

/// Whether the last line of a fenced code block closes it: it holds the opening line's sign alone,
/// at least as many times.
pub(crate) fn is_closed(block: &str) -> bool {
	let (Some(sign), Some((_, rest))) = (block.chars().next(), block.split_once('\n')) else { return false };
	let opening = block.len() - block.trim_start_matches(sign).len();
	rest.lines().next_back().map(str::trim).is_some_and(|last| last.len() >= opening && last.trim_start_matches(sign).is_empty())
}

/// The byte ranges of the closed code blocks outside lists and quotes. A line that could start a
/// section ends a list or quote, so code in one never holds it. A block that is never closed runs to
/// the end of the note, and is left out so the sections after it are still found.
fn code_blocks(body: &str) -> Vec<Range<usize>> {
	// Only MDX can fail to parse, and it is off.
	let Ok(tree) = markdown::to_mdast(body, &ParseOptions::default()) else { return Vec::new() };
	let blocks = tree.children().into_iter().flatten().filter(|node| matches!(node, Node::Code(_)));
	blocks.filter_map(Node::position).map(|at| at.start.offset..at.end.offset).filter(|at| is_closed(&body[at.clone()])).collect()
}

/// Each line of `body` with the section it starts, if any. A line in a code block starts none.
fn lines_with_starts(body: &str) -> impl Iterator<Item = (&str, Option<Kind>)> {
	let code = code_blocks(body);
	let (mut at, mut after_quote) = (0, false);
	body.split_inclusive('\n').map(move |line| {
		let started = if code.iter().any(|block| block.contains(&at)) { None } else { starts(line, after_quote) };
		at += line.len();
		after_quote = line.starts_with('>');
		(line, started)
	})
}

/// A section is godspeed's only while this hash is the one it last wrote. Blank lines right under
/// its first line do not count: godspeed writes none, and a formatter may put them there.
pub(crate) fn hash(text: &str) -> String {
	let text = normal(text);
	let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
	sha256_text(format!("{first}\n{}", rest.trim_start_matches('\n')).trim_end())
}

/// The words of a list line, as written, after any of the signs Markdown starts one with. A line of
/// such signs alone, as "* * *", is a rule and no list line.
pub(super) fn item_words(line: &str) -> Option<&str> {
	let line = line.trim_start();
	let words = ["- ", "* ", "+ "].iter().find_map(|sign| line.strip_prefix(sign))?;
	(!words.chars().all(|c| matches!(c, '-' | '*' | '+' | ' '))).then_some(words)
}

impl Sections {
	pub fn parse(body: &str, eol: &'static str) -> Sections {
		let mut chunks: Vec<Chunk> = Vec::new();
		for (line, started) in lines_with_starts(body) {
			match (started, chunks.last_mut()) {
				// The teacher's short text may hold a top heading of its own.
				(Some(_), Some(last)) if last.kind == Kind::InShort && line.starts_with("# ") => last.text.push_str(line),
				(Some(kind), _) => chunks.push(Chunk { kind, text: line.to_owned() }),
				(None, Some(last)) => last.text.push_str(line),
				(None, None) => chunks.push(Chunk { kind: Kind::Other, text: line.to_owned() }),
			}
		}
		let mut seen = Vec::new();
		for chunk in &mut chunks {
			if chunk.kind == Kind::Other {
				continue;
			}
			if seen.contains(&chunk.kind) {
				chunk.kind = Kind::Other;
			} else {
				seen.push(chunk.kind);
			}
		}
		Sections { chunks, eol }
	}

	fn at(&self, kind: Kind) -> Option<usize> {
		self.chunks.iter().position(|c| c.kind == kind)
	}

	pub fn has(&self, kind: Kind) -> bool {
		self.at(kind).is_some()
	}

	/// The hash of the section as it stands.
	pub fn hash_of(&self, kind: Kind) -> Option<String> {
		Some(hash(&self.chunks[self.at(kind)?].text))
	}

	/// The section as it stands, without the blank lines after it.
	pub fn text_of(&self, kind: Kind) -> Option<String> {
		Some(self.chunks[self.at(kind)?].text.trim_end().to_owned())
	}

	/// The list lines of a section, without its heading.
	pub fn list_lines(&self, kind: Kind) -> Vec<String> {
		let Some(at) = self.at(kind) else { return Vec::new() };
		self.chunks[at].text.lines().filter(|l| item_words(l).is_some()).map(str::to_owned).collect()
	}

	/// Puts new text in a section, keeping the blank lines that followed the old one.
	pub fn replace(&mut self, kind: Kind, content: &str) {
		let Some(at) = self.at(kind) else { return };
		let old = &self.chunks[at].text;
		let trailing = old[old.trim_end().len()..].to_owned();
		self.chunks[at].text = format!("{}{trailing}", content.replace('\n', self.eol));
	}

	/// Adds a section where it belongs: before the first section that comes later, else last.
	pub fn insert(&mut self, kind: Kind, content: &str) {
		let rank = kind.rank();
		let at = self.chunks.iter().position(|c| c.kind.rank() > rank).unwrap_or(self.chunks.len());
		if let Some(prev) = at.checked_sub(1) {
			self.end_with_blank_line(prev);
		}
		let mut text = content.replace('\n', self.eol);
		text.push_str(self.eol);
		if at < self.chunks.len() {
			text.push_str(self.eol);
		}
		self.chunks.insert(at, Chunk { kind, text });
	}

	/// Adds list lines at the end of a section, before the blank lines that follow it.
	pub fn append_lines(&mut self, kind: Kind, lines: &[String]) {
		let Some(at) = self.at(kind) else { return };
		let old = &self.chunks[at].text;
		let end = old.trim_end().len();
		let added: String = lines.iter().map(|l| format!("{}{l}", self.eol)).collect();
		self.chunks[at].text = format!("{}{added}{}", &old[..end], &old[end..]);
	}

	fn end_with_blank_line(&mut self, at: usize) {
		let text = &mut self.chunks[at].text;
		if !text.ends_with('\n') {
			text.push_str(self.eol);
		}
		if !(text.ends_with("\n\n") || text.ends_with("\n\r\n")) {
			text.push_str(self.eol);
		}
	}

	pub fn render(&self) -> String {
		self.chunks.iter().map(|c| c.text.as_str()).collect()
	}
}

/// The text godspeed writes for each section, with `\n` line ends and no trailing newline.
pub(crate) fn recall_text(question: &str) -> String {
	let lines: Vec<String> = question.trim().lines().map(|l| format!("> {l}")).collect();
	format!("> [!recall] Without looking at your notes\n{}", lines.join("\n"))
}

/// A heading or callout in the text that would start a section becomes one that does not, or the
/// next read would end this section there and take it for the learner's own edit.
pub(crate) fn in_short_text(text: &str) -> String {
	let text: String = lines_with_starts(text.trim())
		.map(|(line, started)| match started {
			Some(_) if line.starts_with("## ") => format!("#{line}"),
			Some(_) if line.starts_with('>') => line.replacen("[!", "\\[!", 1),
			_ => line.to_owned(),
		})
		.collect();
	format!("## In short\n{text}")
}

pub(crate) fn my_words_text(words: &str) -> String {
	format!("## My words\n{}", words.trim())
}

pub(crate) fn mistakes_text(lines: &[String]) -> String {
	format!("## Mistakes to remember\n{}", lines.join("\n"))
}

pub(crate) fn related_text(names: &[String]) -> String {
	let items: Vec<String> = names.iter().map(|n| format!("- [[{n}]]")).collect();
	format!("## Related\n{}", items.join("\n"))
}

pub(crate) fn check_text(title: &str, line: &str) -> String {
	format!("> [!example]- Check yourself: {title}\n> {line}")
}

#[cfg(test)]
mod tests {
	use super::*;

	const BODY: &str = "> [!recall] Without looking at your notes\n> What does C(n,k) count?\n\n## My words\n*1-2 sentences.*\n\n\n## Mistakes to remember\n\n\n> [!example]- Check yourself: class slide\n> ![[a.pdf#page=14]]\n";

	#[test]
	fn the_owners_body_splits_into_its_sections_and_joins_back_exactly() {
		let s = Sections::parse(BODY, "\n");
		for kind in [Kind::Recall, Kind::MyWords, Kind::Mistakes, Kind::Check] {
			assert!(s.has(kind), "{kind:?}");
		}
		assert!(!s.has(Kind::InShort));
		assert_eq!(s.render(), BODY);
	}

	#[test]
	fn a_section_hash_ignores_line_endings_and_trailing_blank_lines() {
		let a = Sections::parse("## In short\nText\n\n", "\n");
		let b = Sections::parse("## In short\r\nText\r\n", "\r\n");
		assert_eq!(a.hash_of(Kind::InShort), b.hash_of(Kind::InShort));
		let edited = Sections::parse("## In short\nText!\n", "\n");
		assert_ne!(a.hash_of(Kind::InShort), edited.hash_of(Kind::InShort));
	}

	#[test]
	fn a_section_hash_ignores_only_the_blank_lines_under_the_heading() {
		let hash_of = |body: &str| Sections::parse(body, "\n").hash_of(Kind::InShort).unwrap();
		let written = hash_of("## In short\nOne.\n\nTwo.\n");
		assert_eq!(written, sha256_text("## In short\nOne.\n\nTwo."), "the hashes in saved records still hold");
		for same in ["## In short\n\nOne.\n\nTwo.\n", "## In short\r\n\r\n\r\nOne.\r\n\r\nTwo.\r\n"] {
			assert_eq!(hash_of(same), written, "{same:?}");
		}
		for edited in ["## In short\nOne.\nTwo.\n", "## In short\n\nOne!\n\nTwo.\n", "## In short\n"] {
			assert_ne!(hash_of(edited), written, "{edited:?}");
		}
		assert_eq!(hash_of("## In short\n\n"), sha256_text("## In short"));
	}

	#[test]
	fn a_list_line_starts_with_any_of_markdowns_signs() {
		for line in ["- Bar count: x", "* Bar count: x", "+ Bar count: x", "\t* Bar count: x"] {
			assert_eq!(item_words(line), Some("Bar count: x"), "{line}");
		}
		for line in ["* * *", "- - -", "*Bar count*: x", "-1 is even", "Bar count: x", "---"] {
			assert_eq!(item_words(line), None, "{line}");
		}
	}

	#[test]
	fn the_learners_own_heading_is_not_part_of_the_section_above() {
		let s = Sections::parse("## In short\nText\n\n## My ideas\nMine\n\n## Related\n- [[A]]\n", "\n");
		assert_eq!(s.hash_of(Kind::InShort), Some(hash("## In short\nText")));
		assert_eq!(s.list_lines(Kind::Related), ["- [[A]]"]);
		assert_eq!(s.render(), "## In short\nText\n\n## My ideas\nMine\n\n## Related\n- [[A]]\n");
	}

	#[test]
	fn a_top_heading_ends_every_section_but_the_short_text() {
		let s = Sections::parse("## Mistakes to remember\n- Bar count: x\n\n# Week 3\n- Stars: units\n", "\n");
		assert_eq!(s.list_lines(Kind::Mistakes), ["- Bar count: x"]);
		let written = in_short_text("A.\n\n# Example\nB.");
		assert_eq!(written, "## In short\nA.\n\n# Example\nB.");
		assert_eq!(Sections::parse(&format!("{written}\n\n## Related\n- [[A]]\n"), "\n").hash_of(Kind::InShort), Some(hash(&written)));
	}

	#[test]
	fn headings_inside_a_code_fence_do_not_split() {
		for code in ["```\n## Related\n```", "~~~\n## Related\n~~~", "````\n```\n## Related\n````", "```\r\n## Related\r\n```\r"] {
			let body = format!("## In short\nCaf\u{e9}.\n\n{code}\n\n## My words\nMine\n");
			let s = Sections::parse(&body, "\n");
			assert!(!s.has(Kind::Related) && s.has(Kind::MyWords), "{code}");
			assert_eq!(s.render(), body);
		}
	}

	#[test]
	fn code_on_one_line_in_a_list_or_never_closed_hides_no_later_heading() {
		for code in ["```O(log n)```", "- ```python\n  x = 1\n  ```", "```\nnever closed", "````\nclosed by too few signs\n```"] {
			let body = format!("## My words\n{code}\n\n## Related\n- [[A]]\n");
			let s = Sections::parse(&body, "\n");
			assert_eq!(s.list_lines(Kind::Related), ["- [[A]]"], "{code}");
			assert_eq!(s.render(), body);
		}
	}

	#[test]
	fn the_short_text_stays_one_section_and_a_plain_one_is_kept_as_it_is() {
		let written = in_short_text("A.\n\n## Related\nB.\n\n> [!recall] C?\n> [!recall] D?\n\n```\n## In code\n```\n### Deeper");
		assert_eq!(written, "## In short\nA.\n\n### Related\nB.\n\n> \\[!recall] C?\n> [!recall] D?\n\n```\n## In code\n```\n### Deeper");
		assert_eq!(Sections::parse(&written, "\n").hash_of(Kind::InShort), Some(hash(&written)));
		let plain = "A.\n\n- one\n- two\n\n> [!note] Text\n\n#tag";
		assert_eq!(in_short_text(plain), format!("## In short\n{plain}"));
	}

	#[test]
	fn replace_keeps_the_blank_lines_after_the_section() {
		let mut s = Sections::parse(BODY, "\n");
		s.replace(Kind::Recall, &recall_text("New question?"));
		assert!(s.render().starts_with("> [!recall] Without looking at your notes\n> New question?\n\n## My words"));
	}

	#[test]
	fn a_missing_section_goes_in_its_place() {
		let mut s = Sections::parse(BODY, "\n");
		s.insert(Kind::InShort, &in_short_text("Short."));
		s.insert(Kind::Related, &related_text(&["A".to_owned()]));
		assert_eq!(
			s.render(),
			"> [!recall] Without looking at your notes\n> What does C(n,k) count?\n\n## In short\nShort.\n\n## My words\n*1-2 sentences.*\n\n\n## Mistakes to remember\n\n\n## Related\n- [[A]]\n\n> [!example]- Check yourself: class slide\n> ![[a.pdf#page=14]]\n"
		);
	}

	#[test]
	fn a_section_appended_to_a_body_that_lacks_a_final_newline_stays_apart() {
		let mut s = Sections::parse("## In short\nText", "\n");
		s.insert(Kind::Related, &related_text(&["A".to_owned()]));
		assert_eq!(s.render(), "## In short\nText\n\n## Related\n- [[A]]\n");
	}

	#[test]
	fn lines_are_added_before_the_blank_lines_that_follow() {
		let mut s = Sections::parse(BODY, "\n");
		s.append_lines(Kind::Mistakes, &["- Bar count (Nov 20): x".to_owned()]);
		assert!(s.render().contains("## Mistakes to remember\n- Bar count (Nov 20): x\n\n\n> [!example]-"));
	}

	#[test]
	fn crlf_sections_are_written_with_crlf() {
		let mut s = Sections::parse("## In short\r\nText\r\n", "\r\n");
		s.insert(Kind::Related, &related_text(&["A".to_owned()]));
		assert_eq!(s.render(), "## In short\r\nText\r\n\r\n## Related\r\n- [[A]]\r\n");
	}

	#[test]
	fn a_repeated_heading_is_kept_but_only_the_first_is_managed() {
		let s = Sections::parse("## In short\nA\n\n## In short\nB\n", "\n");
		assert_eq!(s.hash_of(Kind::InShort), Some(hash("## In short\nA")));
		assert_eq!(s.render(), "## In short\nA\n\n## In short\nB\n");
	}
}
