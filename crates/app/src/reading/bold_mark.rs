//! Byte-range projection for bold (`**strong**`) runs in Markdown prose so `TeacherText` can paint
//! the `v0.6.83` highlighter block (`tokens.surface.highlight`, `#5a5332` in Graphite) behind bold
//! words outside headings (`globals.css:449`).

use std::ops::Range;

use markdown::mdast::Node;

use super::spans::{markdown_math_options, parse_mdast};

/// Returns byte ranges in `rendered` for every Markdown `**bold**` (`Strong`) span that is not
/// inside a heading (`h1`..`h6`). Keeps selection, wrapping and Find highlights intact.
pub(super) fn bold_ranges(markdown_source: &str, rendered: &str) -> Vec<Range<usize>> {
	if markdown_source.is_empty() || rendered.is_empty() || (!markdown_source.contains("**") && !markdown_source.contains("__")) {
		return Vec::new();
	}
	let Some(root) = parse_mdast(markdown_source, &markdown_math_options()) else {
		return Vec::new();
	};
	let mut cursor = 0usize;
	let mut ranges = Vec::new();
	walk(&root, rendered, false, &mut cursor, &mut ranges);
	ranges
}

fn walk(node: &Node, rendered: &str, in_heading: bool, cursor: &mut usize, ranges: &mut Vec<Range<usize>>) {
	match node {
		Node::Heading(heading) => {
			for child in &heading.children {
				walk(child, rendered, true, cursor, ranges);
			}
		}
		Node::Strong(strong) if !in_heading => {
			let mut span_start: Option<usize> = None;
			let mut span_end: Option<usize> = None;
			for child in &strong.children {
				collect_strong(child, rendered, cursor, &mut span_start, &mut span_end);
			}
			if let (Some(start), Some(end)) = (span_start, span_end)
				&& start < end
			{
				ranges.push(start..end);
			}
		}
		Node::Text(text) => {
			advance(rendered, cursor, &text.value);
		}
		Node::InlineCode(code) => {
			advance(rendered, cursor, &code.value);
		}
		Node::Code(code) => {
			advance(rendered, cursor, &code.value);
		}
		Node::InlineMath(math) => {
			advance_math(rendered, cursor, &math.value, false);
		}
		Node::Math(math) => {
			advance_math(rendered, cursor, &math.value, true);
		}
		Node::Html(html) => {
			if let Some(num) = html.value.strip_prefix("<lh-cite n=\"").and_then(|s| s.strip_suffix("\"/>")) {
				advance(rendered, cursor, &format!("[{num}]"));
			}
		}
		_ => {
			if let Some(children) = node.children() {
				for child in children {
					walk(child, rendered, in_heading, cursor, ranges);
				}
			}
		}
	}
}

fn collect_strong(node: &Node, rendered: &str, cursor: &mut usize, start: &mut Option<usize>, end: &mut Option<usize>) {
	let matched = match node {
		Node::Text(text) => advance(rendered, cursor, &text.value),
		Node::InlineCode(code) => advance(rendered, cursor, &code.value),
		Node::InlineMath(math) => advance_math(rendered, cursor, &math.value, false),
		Node::Html(html) => html
			.value
			.strip_prefix("<lh-cite n=\"")
			.and_then(|s| s.strip_suffix("\"/>"))
			.and_then(|num| advance(rendered, cursor, &format!("[{num}]"))),
		_ => {
			if let Some(children) = node.children() {
				for child in children {
					collect_strong(child, rendered, cursor, start, end);
				}
			}
			None
		}
	};
	if let Some(range) = matched {
		if start.is_none() {
			*start = Some(range.start);
		}
		*end = Some(range.end);
	}
}

fn advance(rendered: &str, cursor: &mut usize, needle: &str) -> Option<Range<usize>> {
	if needle.is_empty() || *cursor >= rendered.len() {
		return None;
	}
	let tail = &rendered[*cursor..];
	if let Some(offset) = tail.find(needle) {
		let start = *cursor + offset;
		let end = start + needle.len();
		*cursor = end;
		return Some(start..end);
	}
	let trimmed = needle.trim();
	if !trimmed.is_empty()
		&& trimmed.len() != needle.len()
		&& let Some(offset) = tail.find(trimmed)
	{
		let start = *cursor + offset;
		let end = start + trimmed.len();
		*cursor = end;
		return Some(start..end);
	}
	None
}

fn advance_math(rendered: &str, cursor: &mut usize, body: &str, display: bool) -> Option<Range<usize>> {
	let wrapped = if display { format!("$${body}$$") } else { format!("${body}$") };
	advance(rendered, cursor, &wrapped).or_else(|| advance(rendered, cursor, body))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn highlights_bold_in_prose_and_skips_headings_and_code() {
		let md = "## A **Heading** Bold\n\nIn probability, **Bayes' rule** relates the **posterior** to `**code**` and **prior**.\n";
		let rendered = "A Heading Bold\nIn probability, Bayes' rule relates the posterior to **code** and prior.\n";
		let got: Vec<&str> = bold_ranges(md, rendered).into_iter().map(|r| &rendered[r]).collect();
		assert_eq!(got, vec!["Bayes' rule", "posterior", "prior"]);
	}

	#[test]
	fn handles_repeated_words_and_nested_emphasis() {
		let md = "The base rate matters because the **base rate** shifts the ***posterior odds***.";
		let rendered = "The base rate matters because the base rate shifts the posterior odds.";
		let ranges = bold_ranges(md, rendered);
		assert_eq!(ranges.len(), 2);
		assert_eq!(&rendered[ranges[0].clone()], "base rate");
		assert!(ranges[0].start > 20, "must highlight the second occurrence, not the plain first one");
		assert_eq!(&rendered[ranges[1].clone()], "posterior odds");
	}
}
