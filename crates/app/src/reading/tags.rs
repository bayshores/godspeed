//! Tags in a reply's words that the Markdown view would draw nothing for: a raised or lowered
//! number, and a word in angle brackets that names no tag, such as the `<int>` of a C++ type.

use gs_base::raised::{Level, is_note, last_drawn};

use super::repair::in_web_address;
use super::spans::{ContentSpan, escaped, is_list_marker, read_content_spans};

/// The tags that shape text. Any other name in angle brackets is a word to read: replies say
/// `vector<int>`, `#include <map>` and `cd <folder>`. `lh-cite` is the app's own source mark.
const TEXT_TAGS: [&str; 66] = [
	"a", "abbr", "address", "b", "bdi", "bdo", "big", "blockquote", "br", "caption", "center", "cite", "code", "col", "colgroup", "dd", "del", "details", "dfn", "div", "dl", "dt", "em", "figcaption",
	"figure", "font", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins", "kbd", "lh-cite", "li", "mark", "ol", "p", "pre", "q", "rp", "rt", "ruby", "s", "samp", "small", "span", "strike",
	"strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "u", "ul", "var",
];

/// The tags that part a page or hold a film or a style. They are words in a sentence, such as
/// "put it in a <header>" or `cp <source> <dest>`, and tags on a line that a tag begins, as in a file.
const PAGE_TAGS: [&str; 16] = ["article", "aside", "audio", "footer", "header", "input", "main", "nav", "picture", "script", "section", "source", "style", "time", "video", "wbr"];

/// The attributes that stand without a value.
const BARE_ATTRIBUTES: [&str; 4] = ["border", "nowrap", "open", "reversed"];

/// Ends a bare web address, and draws nothing. The Markdown parser would take what stands for a
/// bracket, or a raised number, as more of the address.
const ENDS_ADDRESS: &str = "<!---->";

/// Whether `text` holds a tag that shapes its words, such as a raised part, or a sign written as an
/// entity among words, such as `&lt;`. A tag or an entity the text only names is a word to read, as
/// in "What does <br> do?" or the answer `<b>`.
pub(crate) fn has_tags(text: &str) -> bool {
	let shapes = |(at, _): (usize, &str)| tag_at(text, at).is_some_and(|tag| tag.name != "lh-cite" && tag.shapes_text(&text[..at]) && tag.has_words(&text[..at], &text[at + tag.text.len()..]));
	let whole = text.trim();
	let one_entity = whole.starts_with('&') && whole.find(';') == Some(whole.len() - 1);
	(text.match_indices('<').any(shapes) && !is_one_element(whole)) || (!one_entity && ["&lt;", "&gt;", "&amp;", "&quot;", "&nbsp;", "&#"].iter().any(|entity| text.contains(entity)))
}

/// Whether `text` is one line that is one HTML element from end to end, such as
/// `<a href="https://a.de">Site</a>`: an answer about HTML, to read with its tags. Code and a raised
/// or lowered part are drawn.
fn is_one_element(text: &str) -> bool {
	let first = Some(text).filter(|text| text.starts_with('<') && !text.contains('\n')).and_then(|text| tag_at(text, 0));
	let Some(first) = first.filter(|tag| !tag.closes && !["code", "pre", "sub", "sup"].contains(&tag.name)) else { return false };
	let mut open = 0;
	for (at, _) in text.match_indices('<') {
		let Some(tag) = tag_at(text, at).filter(|tag| tag.name == first.name) else { continue };
		open += if tag.closes { -1 } else { 1 };
		if open == 0 {
			return at + tag.text.len() == text.len();
		}
	}
	false
}

/// `text` as the Markdown view shows it whole: 10 with a raised 9 as 10^(9), and `<int>` as words.
/// Code and formulas stay as they are.
pub(super) fn show_tags(text: &str) -> String {
	if !text.match_indices('<').any(|(at, _)| tag_at(text, at).is_some_and(|tag| tag.name != "lh-cite")) {
		return text.to_owned();
	}
	let mut out = String::with_capacity(text.len() + 16);
	let mut open = Vec::new();
	for span in read_content_spans(text) {
		match span {
			ContentSpan::Prose(words) => show_in_words(&words, &mut out, &mut open),
			ContentSpan::Code { raw, .. } | ContentSpan::Math { raw, .. } => out.push_str(&raw),
		}
	}
	// A tag nothing closes, or not yet, stands as it was.
	for Opened { from, tag, .. } in open.into_iter().rev() {
		out.insert_str(from, &tag);
	}
	out
}

/// A raised or lowered part whose end was not read yet: it starts at `from`, where `tag` stood.
struct Opened {
	level: Level,
	from: usize,
	tag: String,
}

fn show_in_words(words: &str, out: &mut String, open: &mut Vec<Opened>) {
	let mut done = 0;
	for (at, _) in words.match_indices('<') {
		if at < done || escaped(words, at) {
			continue;
		}
		let Some(tag) = tag_at(words, at) else { continue };
		out.push_str(&words[done..at]);
		done = at + tag.text.len();
		let level = match tag.name {
			"sup" => Some(Level::Raised),
			"sub" => Some(Level::Lowered),
			_ => None,
		};
		if !tag.shapes_text(out) {
			if in_web_address(out) {
				out.push_str(ENDS_ADDRESS);
			}
			out.push_str("&lt;");
			out.push_str(&tag.text[1..]);
		} else if let Some(level) = level.filter(|_| !tag.closes) {
			open.push(Opened { level, from: out.len(), tag: tag.text.to_owned() });
		} else if let Some(opened) = open.pop_if(|opened| Some(opened.level) == level) {
			close(&opened, tag.text, &words[done..], out);
		} else {
			out.push_str(tag.text);
		}
	}
	out.push_str(&words[done..]);
}

/// Writes the part `opened` began, which `tag` ends before `after`.
fn close(opened: &Opened, tag: &str, after: &str, out: &mut String) {
	let run = out.split_off(opened.from);
	if run.contains("\n\n") {
		// Not one part of a line.
		out.extend([&opened.tag, &run, tag]);
	} else if is_note(&run, out, after) || run.contains("<lh-cite ") {
		out.push_str(&run);
	} else {
		let before = last_drawn(out);
		if in_web_address(out) {
			out.push_str(ENDS_ADDRESS);
		}
		opened.level.write(&run, (before, after.chars().next()), out);
		// Two underscores would set the words between them in italics.
		if opened.level == Level::Lowered
			&& let Some(mark) = out[opened.from..].find("_(")
		{
			out.replace_range(opened.from + mark..=opened.from + mark, "&#95;");
		}
	}
}

struct Tag<'a> {
	text: &'a str,
	closes: bool,
	name: &'a str,
	/// What stands between the name and the closing bracket.
	rest: &'a str,
}

impl Tag<'_> {
	/// Whether it is a tag that shapes text, and not `<b and c>`. `before` is what stands before it.
	fn shapes_text(&self, before: &str) -> bool {
		let known = TEXT_TAGS.contains(&self.name) || (PAGE_TAGS.contains(&self.name) && begins_with_a_tag(before));
		known && (self.rest.contains('=') || self.rest.split_whitespace().all(|word| BARE_ATTRIBUTES.contains(&word)))
	}

	/// Whether it stands right at the words it works on, between `before` and `after`: a line break
	/// at the end of some, any other tag around some.
	fn has_words(&self, before: &str, after: &str) -> bool {
		if self.name == "br" {
			let named = before.is_empty() || before.ends_with(|c: char| c.is_whitespace() || "\"'“‘([".contains(c));
			return !named && !after.starts_with(|c: char| ".,;:?!)".contains(c)) && !after.is_empty();
		}
		let held = after.find(&format!("</{}", self.name)).filter(|_| !self.closes).map_or("", |end| &after[..end]);
		!held.is_empty() && !held.starts_with(' ') && !held.ends_with(' ')
	}
}

/// Whether a tag at the end of `before` stands on a line that a tag begins.
fn begins_with_a_tag(before: &str) -> bool {
	let line = before[before.rfind('\n').map_or(0, |at| at + 1)..].trim_start();
	line.is_empty() || line.starts_with('<')
}

/// The tag, or the words that read as one, at the `<` at `at`.
fn tag_at(text: &str, at: usize) -> Option<Tag<'_>> {
	let inner = &text[at + 1..];
	let named = inner.strip_prefix('/').unwrap_or(inner);
	let end = named.find(|c: char| !c.is_ascii_alphanumeric() && c != '-')?;
	let (name, after) = named.split_at(end);
	if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || !after.starts_with(['>', '/', ' ', '\t', '\n', '\r']) {
		return None;
	}
	// A link's address may stand in angle brackets, also on the line that gives a link its address.
	let before = text[..at].trim_end_matches([' ', '\t']);
	let names_a_link = before.ends_with("]:") && before.rsplit('\n').next().is_some_and(|line| line.trim_start().starts_with('['));
	if text[..at].ends_with("](") || names_a_link {
		return None;
	}
	// Another tag may start first, as in "a<b so 2<sup>10</sup>".
	let rest = &after[..after.find(['<', '>']).filter(|&end| after[end..].starts_with('>'))?];
	// A tag ends in the block it starts in. One read past it would change a paragraph already shown,
	// and all below it would be written out again.
	let next_block = |line: &str| line.is_empty() || line.starts_with(['#', '|']) || is_list_marker(line);
	if rest.split('\n').skip(1).any(|line| next_block(line.trim())) {
		return None;
	}
	let len = 1 + (inner.len() - after.len()) + rest.len() + 1;
	Some(Tag { text: &text[at..at + len], closes: inner.starts_with('/'), name, rest: rest.trim_end_matches('/').trim() })
}

#[cfg(test)]
mod tests {
	use markdown::mdast::Node;

	use super::super::spans::{markdown_math_options, parse_mdast};
	use super::*;

	/// The words the Markdown view draws for `source`, with its tags left out.
	fn drawn(source: &str) -> String {
		let root = parse_mdast(&show_tags(source), &markdown_math_options()).expect("the text parses");
		let mut out = String::new();
		let mut pending = vec![&root];
		while let Some(node) = pending.pop() {
			match node {
				Node::Text(text) => out.push_str(&text.value),
				Node::InlineCode(code) => out.push_str(&code.value),
				Node::InlineMath(math) => out.push_str(&math.value),
				_ => pending.extend(node.children().into_iter().flatten().rev()),
			}
		}
		out
	}

	#[test]
	fn one_whole_element_reads_as_written_and_tags_among_words_are_drawn() {
		for whole in [r#"<a href="https://a.de">Site</a>"#, "<ul><li>A</li></ul>", "<b>x <b>y</b> z</b>", " <b>x</b> "] {
			assert!(!has_tags(whole), "{whole}");
		}
		for drawn in ["<pre>\nint x;\n</pre>", "<code>x</code>", "<b>A</b> and <b>B</b>", "<b>Note:</b> the answer is <i>x</i>", "2<sup>10</sup> bytes", "<sup>2</sup>", "é<b>x</b>", "f(x)<br>g(x)"] {
			assert!(has_tags(drawn), "{drawn}");
		}
	}

	#[test]
	fn a_power_and_an_index_in_tags_keep_their_place() {
		for (source, shown) in [
			("A gigahertz is 10<sup>9</sup> cycles.", "A gigahertz is 10^(9) cycles."),
			("H<sub>2</sub>O and SO<sub>4</sub><sup>2-</sup>", "H2O and SO4^(2-)"),
			("the 1<sup>st</sup> and n<sup>th</sup>", "the 1st and nth"),
			("a<sub>n+1</sub> = (a)<sub>n</sub> + *b*<sub>n</sub>", "a_(n+1) = (a)_(n) + b_(n)"),
			("x<sup>y<sub>2</sub></sup> and e<sup>$x$</sup>", "x^(y2) and e^(x)"),
			("the $n$<sup>th</sup> and *n*<sup>th</sup> of <b>H</b><sub>2</sub>O", "the nth and nth of H2O"),
			("a<b so we get 2<sup>10</sup>", "a<b so we get 2^(10)"),
			("https://a.de/x<sup>2</sup>", "https://a.de/x^(2)"),
			("shown<a href=\"#1\"><sup>1</sup></a> and[<sup>2</sup>](#2)", "shown1 and2"),
			("as shown<sup>[2](https://a.de)</sup> and<sup>[3]</sup>", "as shown2 and[3]"),
			("`2<sup>10</sup>` stays and $2<sup>3$ too", "2<sup>10</sup> stays and 2<sup>3 too"),
		] {
			assert_eq!(drawn(source), shown, "{source}");
		}
	}

	#[test]
	fn a_part_nothing_closes_stays_as_it_was() {
		for source in ["10<sup>9", "a<sub>1<sup>2", "x</sup> y", "x<sup>2\n\n3</sup>"] {
			assert_eq!(show_tags(source), source);
		}
	}

	#[test]
	fn words_in_angle_brackets_are_shown() {
		for source in [
			"Declare vector<int> v and add #include <iostream> at the top.",
			"Use List<String> names, Map<K, List<Button>> and cd <path> here",
			"true when a <b and c> d",
			"class Box<T extends Comparable<T>> and if i <n use vector<int>",
			"GET https://a.de/users/<id>/posts and www.a.de/<name>.",
			"put the title in a <header>, then cp <source> <dest>",
			"</closing> and <Component /> and <my-file name>",
			"<int>",
			"Use <path to\nfile> here",
		] {
			assert_eq!(drawn(source), source);
		}
	}

	/// A reply is shown as it grows, and a change in a paragraph shown before would write all below
	/// it out again.
	#[test]
	fn a_greater_than_sign_in_a_later_block_leaves_the_words_before_it() {
		for source in [
			"Go on while i <n holds.\n\nNext words.\n\nThen x > 3.",
			"Go on while i <n holds.\n\n> [!IMPORTANT]\n> Read this.",
			"if x<y then stop.\n\nNext -> end",
			"- while i <n go on\n- next item\n- a -> b",
			"while i <n go on\n## Next\na -> b",
			"| i <n | 1 |\n| --- | --- |\n| a -> b | 2 |",
		] {
			for cut in (0..=source.len()).filter(|&at| source.is_char_boundary(at)) {
				assert_eq!(show_tags(&source[..cut]), source[..cut]);
			}
		}
	}

	#[test]
	fn tags_that_shape_text_comments_links_and_code_stay_as_they_are() {
		for source in [
			"a<br>b<br/>c <!-- note --> <strong>unclosed",
			"<details open><summary>More</summary>text</details> <a href=\"https://a.de\">a</a>",
			"mark <lh-cite n=\"1\"/><!----> end",
			"<picture><source media=\"(a: b)\" srcset=\"d.png\"><img src=\"l.png\"></picture>",
			"<section>\n\n<ol reversed><li>a</li></ol>\n\n</section>\n<style>\np { margin: 0 }\n</style>",
			"[n]: <my notes.md>",
			"see [notes](<my notes.md>) and <https://a.de> and <me@a.de>",
			"`vector<int>` and $a<b>c$ and \\<int>",
			"```cpp\nvector<int> v;\n```",
			"1 < 2 and a <= b",
		] {
			assert_eq!(show_tags(source), source);
		}
	}
}
