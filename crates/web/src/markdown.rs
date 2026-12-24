//! A web page's readable part as markdown (htmlToMarkdown in web.ts): Readability, then Turndown's
//! rules with atx headings and fenced code.

use dom_smoothie::Readability;
use gs_base::raised::{Level, is_note, last_drawn, with_mixed_numbers};
use gs_base::table::{Cell, Table};
use gs_base::text;
use htmd::element_handler::{HandlerResult, Handlers};
use htmd::{Element, HtmlToMarkdown, Node};

use crate::dom::{attribute, find_in, name_of};
use crate::math::math;

/// Stand around raised and lowered text while a page is converted: what surrounds such text decides
/// how it is written, and an element is converted without its neighbors. No page holds them, since
/// Unicode keeps them for a program's own use.
const RAISED: char = '\u{FDD0}';
const LOWERED: char = '\u{FDD1}';
const LEVEL_END: char = '\u{FDD2}';

/// Shorter than this many characters is not worth returning.
pub(crate) const MIN_USEFUL_CONTENT: usize = 200;

pub(crate) struct Extracted {
	pub title: String,
	pub content: String,
}

pub(crate) fn html_to_markdown(html: &str) -> Option<Extracted> {
	let article = Readability::new(html, None, None).ok()?.parse().ok()?;
	if article.content.is_empty() {
		return None;
	}
	let content = with_level_marks(&turndown().convert(&article.content).ok()?);
	if text::len16(text::trim(&content)) < MIN_USEFUL_CONTENT {
		return None;
	}
	Some(Extracted { title: article.title, content })
}

/// htmd with Turndown's differences: `_` for emphasis, inline code with its outer spaces moved out,
/// paragraphs and Turndown's other block tags without spaces at their ends, `details` and `summary`
/// as plain text, and raised and lowered text between the signs `with_level_marks` reads. Unlike
/// Turndown's, a table row is one line and a formula keeps its structure.
fn turndown() -> HtmlToMarkdown {
	HtmlToMarkdown::builder()
		.add_handler(vec!["i", "em"], emphasis)
		.add_handler(vec!["code"], code)
		.add_handler(vec!["p", "table", "caption", "audio", "canvas", "hgroup", "noscript", "output", "address", "article", "aside", "center", "dd", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frameset", "header", "main", "menu", "nav", "noframes", "section"], block)
		.add_handler(vec!["thead", "tbody", "tfoot"], rows)
		.add_handler(vec!["math"], math)
		.add_handler(vec!["details", "summary"], inline)
		.add_handler(vec!["sup", "sub"], leveled)
		.build()
}

fn emphasis(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let inner = handlers.walk_children(element.node).content;
	let content = inner.trim();
	if content.is_empty() {
		return None;
	}
	let lead = &inner[..inner.len() - inner.trim_start().len()];
	let tail = &inner[inner.trim_end().len()..];
	Some(format!("{lead}_{content}_{tail}").into())
}

/// Turndown's inline code: whitespace runs collapsed, the spaces at the ends moved outside the
/// backticks (so `<code>name </code>word` keeps its word break), and the shortest run of
/// backticks the code does not hold as the delimiter. Code blocks stay with htmd.
fn code(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let inner = handlers.walk_children(element.node).content;
	let printed = handlers.fallback(element)?;
	// Only a block's closing fence sits on a line of its own.
	if printed.content.trim_end_matches('`').ends_with('\n') {
		return Some(printed);
	}
	let mut collapsed = String::with_capacity(inner.len());
	for c in inner.chars() {
		if matches!(c, ' ' | '\t' | '\r' | '\n') {
			if !collapsed.ends_with(' ') {
				collapsed.push(' ');
			}
		} else {
			collapsed.push(c);
		}
	}
	let content = text::trim(&collapsed);
	let lead = &collapsed[..collapsed.len() - text::trim_start(&collapsed).len()];
	let tail = &collapsed[text::trim_end(&collapsed).len()..];
	if content.is_empty() {
		return Some(lead.to_owned().into());
	}
	let runs: Vec<&str> = content.split(|c| c != '`').filter(|run| !run.is_empty()).collect();
	let mut delimiter = "`".to_owned();
	while runs.contains(&delimiter.as_str()) {
		delimiter.push('`');
	}
	let pad = if content.starts_with('`') || content.ends_with('`') { " " } else { "" };
	Some(format!("{lead}{delimiter}{pad}{content}{pad}{delimiter}{tail}").into())
}

fn block(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let content = handlers.walk_children(element.node).content;
	Some(format!("\n\n{}\n\n", content.trim_matches(['\n', ' '])).into())
}

/// The rows in a part of a table. One that keeps its lines has a paragraph for each cell. The parser
/// puts every row in such a part and moves other text out of the table.
fn rows(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let mut table = Table::default();
	let mut rows = Vec::new();
	for row in element.node.children.borrow().iter().filter(|node| name_of(node) == Some("tr")) {
		let cells: Vec<Cell> = row.children.borrow().iter().filter(|node| matches!(name_of(node), Some("td" | "th"))).map(|node| cell(node, handlers.walk_children(node).content)).collect();
		match table.row(&cells) {
			Some(line) => rows.push(line),
			None => rows.extend(cells.into_iter().map(|cell| cell.text)),
		}
	}
	rows.retain(|text| !text.is_empty());
	Some(format!("\n\n{}\n\n", rows.join("\n\n")).into())
}

/// A cell with this markdown in it.
fn cell(node: &Node, markdown: String) -> Cell {
	let text = markdown.trim_matches(['\n', ' ']).to_owned();
	// Two spaces before a line end are a `<br>`, which starts no paragraph.
	let is_long = text.replace("  \n", "").contains('\n');
	let holds_table = || find_in(node, &|inner| (name_of(inner) == Some("table")).then_some(())).is_some();
	let covers = |name: &str| attribute(node, name).and_then(|count| count.trim().parse().ok()).unwrap_or(1);
	Cell { holds_more: is_long || holds_table(), columns: covers("colspan"), rows: covers("rowspan"), text }
}

fn inline(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	Some(handlers.walk_children(element.node))
}

fn leveled(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let open = if element.tag == "sup" { RAISED } else { LOWERED };
	Some(format!("{open}{}{LEVEL_END}", handlers.walk_children(element.node).content).into())
}

/// `text` with its raised and lowered parts marked, so 10 with a raised 9 never reads as 109, and
/// its mixed numbers as people type them.
fn with_level_marks(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut open = Vec::new();
	for (at, c) in text.char_indices() {
		match c {
			RAISED => open.push((Level::Raised, out.len())),
			LOWERED => open.push((Level::Lowered, out.len())),
			LEVEL_END => {
				let Some((level, from)) = open.pop() else { continue };
				let run = out.split_off(from);
				let after = &text[at + c.len_utf8()..];
				if is_note(&run, &out, after) {
					out.push_str(&run);
				} else {
					level.write(&run, (last_drawn(&out), after.chars().next()), &mut out);
				}
			}
			_ => out.push(c),
		}
	}
	with_mixed_numbers(&out)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn markdown(html: &str) -> String {
		with_level_marks(&turndown().convert(html).unwrap())
	}

	/// The markdown of this page after Readability, which wants a page with enough text.
	fn page(body: &str) -> String {
		let filler = "<p>A long enough paragraph, with commas, so that the page counts as an article worth reading.</p>".repeat(8);
		let content = html_to_markdown(&format!("<html><body><article><h1>Notes</h1>{filler}{body}{filler}</article></body></html>")).unwrap().content;
		content.split("\n\n").filter(|part| !part.starts_with("A long enough") && !part.starts_with('#')).collect::<Vec<_>>().join("\n")
	}

	#[test]
	fn a_table_row_is_one_line_with_its_empty_cells() {
		let table = "<table><caption>Trials</caption><thead><tr><th>Time</th><th>Trial 1</th><th>Trial 2</th></tr></thead><tbody>\
			<tr><td>10 s</td><td></td><td>4.2</td></tr><tr><td colspan=\"2\">20<sup>2</sup> s</td><td>4<br>5</td></tr>\
			<tr><td rowspan=\"2\"><p>30 s</p></td><td>1</td><td> </td></tr><tr><td>2</td><td>3</td></tr><tr><td></td><td></td><td></td></tr></tbody></table>";
		let text = "Trials\nTime | Trial 1 | Trial 2\n10 s | | 4.2\n20^(2) s | | 4 5\n30 s | 1 |\n| 2 | 3";
		assert_eq!(markdown(table).replace("\n\n", "\n"), text);
		assert_eq!(page(table), text);
	}

	#[test]
	fn a_table_for_the_layout_of_a_page_keeps_its_paragraphs() {
		for (cells, text) in [
			("<td>One</td>", "One"),
			("<td><p>One</p><p>Two</p></td><td>Three</td>", "One\n\nTwo\n\nThree"),
			("<td></td><td>Side</td><td><ul><li>a</li><li>b</li></ul></td>", "Side\n\n*   a\n*   b"),
			("<td>Side</td><td><table><tr><td>a</td><td>b</td></tr></table></td>", "Side\n\na | b"),
		] {
			assert_eq!(markdown(&format!("<table><tr>{cells}</tr></table>")), text);
		}
	}

	#[test]
	fn a_formula_keeps_its_structure() {
		for (formula, text) in [
			("<math><msup><mn>10</mn><mn>9</mn></msup></math>", "10^(9)"),
			("<math><mfrac>\n <mn>1</mn>\n <mn>2</mn>\n</mfrac></math>", "(1)/(2)"),
			("<math><mn>2</mn><mfrac><mn>1</mn><mn>2</mn></mfrac></math>", "2 1/2"),
			("<math><mfenced open=\"[\" close=\"]\"><mi>a</mi><mi>b</mi></mfenced></math>", "[a,b]"),
			("<math><semantics><msup><mi>x</mi><mn>2</mn></msup><annotation encoding=\"application/x-tex\"> x^{2} </annotation></semantics></math>", "$x^{2}$"),
			("<math display=\"block\" alttext=\"x_{1}\"><msub><mi>x</mi><mn>1</mn></msub></math>", "$$x_{1}$$"),
			("<math alttext=\"x squared\"><msup><mi>x</mi><mn>2</mn></msup></math>", "x^(2)"),
			("<math alttext=\"x + 1\"></math>", "x + 1"),
			("<math><semantics><msub><mi>x</mi><mn>1</mn></msub><annotation encoding=\"application/x-tex\"> </annotation><annotation-xml><ci>x</ci></annotation-xml></semantics></math>", "x_(1)"),
		] {
			assert_eq!(markdown(&format!("<p>So {formula} holds.</p>")), format!("So {text} holds."));
			assert_eq!(page(&format!("<p>So {formula} holds.</p>")), format!("So {text} holds."));
		}
	}

	#[test]
	fn code_that_looks_like_a_mixed_number_stays() {
		assert_eq!(markdown("<p>Run <code>f 3(1)/(4)</code> now.</p>"), "Run `f 3(1)/(4)` now.");
	}

	#[test]
	fn a_mixed_number_is_no_power() {
		assert_eq!(markdown("<p>Add 2<sup>1</sup>/<sub>2</sub> cups, <sup>3</sup>&frasl;<sub>4</sub> cup.</p>"), "Add 2 1/2 cups, 3/4 cup.");
	}

	#[test]
	fn raised_and_lowered_text_keeps_its_place() {
		for (html, text) in [
			("<p>10<sup>9</sup> and x<sup>2</sup></p>", "10^(9) and x^(2)"),
			("<p>10<sup>-3</sup> m<sup>n+1</sup></p>", "10^(-3) m^(n+1)"),
			("<p>H<sub>2</sub>O on the 1<sup>st</sup></p>", "H2O on the 1st"),
			("<p>As shown.<sup><a href=\"#r1\">[1]</a></sup></p>", "As shown.[\\[1\\]](#r1)"),
			("<p>As shown<a href=\"#r1\"><sup>1</sup></a></p>", "As shown[1](#r1)"),
			("<p>the <i>n</i><sup>th</sup> of <b>H</b><sub>2</sub>O</p>", "the _n_th of **H**2O"),
			("<p>x<sub>i</sub><sup>2</sup></p>", "x_(i)^(2)"),
		] {
			assert_eq!(markdown(html), text, "{html}");
		}
	}
}
