//! A web page's readable part as markdown (htmlToMarkdown in web.ts): Readability, then Turndown's
//! rules with atx headings and fenced code.

use dom_smoothie::Readability;
use gs_base::raised::{Level, is_note, last_drawn};
use gs_base::text;
use htmd::element_handler::{HandlerResult, Handlers};
use htmd::{Element, HtmlToMarkdown};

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
/// paragraphs and Turndown's other block tags without spaces at their ends, the table family as
/// plain blocks (Turndown has no table rule without its GFM plugin), `details` and `summary`
/// as plain text, and raised and lowered text between the signs `with_level_marks` reads.
fn turndown() -> HtmlToMarkdown {
	HtmlToMarkdown::builder()
		.add_handler(vec!["i", "em"], emphasis)
		.add_handler(vec!["code"], code)
		.add_handler(vec!["p", "table", "caption", "thead", "tbody", "tfoot", "tr", "th", "td", "audio", "canvas", "hgroup", "noscript", "output", "address", "article", "aside", "center", "dd", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frameset", "header", "main", "menu", "nav", "noframes", "section"], block)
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

fn inline(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	Some(handlers.walk_children(element.node))
}

fn leveled(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
	let open = if element.tag == "sup" { RAISED } else { LOWERED };
	Some(format!("{open}{}{LEVEL_END}", handlers.walk_children(element.node).content).into())
}

/// `text` with its raised and lowered parts marked, so 10 with a raised 9 never reads as 109.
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
	out
}

#[cfg(test)]
mod tests {
	use super::*;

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
			assert_eq!(with_level_marks(&turndown().convert(html).unwrap()), text, "{html}");
		}
	}
}
