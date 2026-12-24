//! Source-preserving Markdown content boundaries: splits text into prose, native/escaped code
//! blocks and math spans (both native `$`/`$$` and legacy `\(`/`\[`), keeping exact byte offsets.

use std::ops::Range;

use gs_core::messages::content_reader::is_price;
use markdown::mdast::Node;
use markdown::{Constructs, ParseOptions};

#[derive(Clone, Debug)]
pub(super) enum ContentSpan {
	Prose(String),
	Code { raw: String, escaped_fence: bool },
	Math { raw: String, open: String, body: String, close: String, display: bool },
}

#[derive(Clone, Copy, Debug)]
struct LiteralRange {
	start: usize,
	end: usize,
	escaped_fence: bool,
}

/// Whether the byte at `i` is preceded by an odd number of backslashes.
pub(super) fn escaped(text: &str, mut i: usize) -> bool {
	let bytes = text.as_bytes();
	let mut count = 0;
	while i > 0 && bytes[i - 1] == b'\\' {
		count += 1;
		i -= 1;
	}
	count % 2 == 1
}

pub(super) fn leading_run(slice: &[u8], target: u8) -> usize {
	slice.iter().take_while(|&&b| b == target).count()
}

pub(super) fn next_char_step(text: &str, i: usize) -> usize {
	text[i..].chars().next().map_or(1, char::len_utf8)
}

fn starts_with_blank_line(s: &str) -> bool {
	let rest = if let Some(r) = s.strip_prefix("\r\n") {
		r
	} else if let Some(r) = s.strip_prefix('\n') {
		r
	} else {
		return false;
	};
	let rest = rest.trim_start_matches([' ', '\t']);
	rest.starts_with('\n') || rest.starts_with("\r\n")
}

pub(super) fn parse_mdast(source: &str, options: &ParseOptions) -> Option<Node> {
	std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| markdown::to_mdast(source, options)))
		.ok()
		.and_then(Result::ok)
}

pub(super) fn markdown_math_options() -> ParseOptions {
	ParseOptions {
		constructs: Constructs { math_flow: true, math_text: true, ..Constructs::gfm() },
		math_text_single_dollar: true,
		..ParseOptions::gfm()
	}
}

/// The renderer's grammar with every dollar as a plain sign. The parser takes a `$$` that shares its
/// line with the formula for a block that never closes, and a price for the start of a formula, and
/// either would hide what comes after it.
pub(super) fn options_without_math() -> ParseOptions {
	let mut options = markdown_math_options();
	options.constructs.math_flow = false;
	options.constructs.math_text = false;
	options
}

/// Every node of a parsed text, `root` first, in the order of the text.
pub(super) fn every_node(root: &Node) -> impl Iterator<Item = &Node> {
	let mut pending = vec![root];
	std::iter::from_fn(move || {
		let node = pending.pop()?;
		pending.extend(node.children().into_iter().flatten().rev());
		Some(node)
	})
}

/// Uses the renderer's CommonMark+math grammar for literal code ranges, keeping byte offsets intact.
fn native_literal_ranges(text: &str, offset: usize, options: &ParseOptions) -> Vec<LiteralRange> {
	let Some(root) = parse_mdast(text, options) else {
		return Vec::new();
	};
	let mut pending = vec![&root];
	let mut ranges = Vec::new();
	while let Some(node) = pending.pop() {
		match node {
			Node::Code(code) => {
				if let Some(pos) = &code.position {
					ranges.push(LiteralRange { start: pos.start.offset + offset, end: pos.end.offset + offset, escaped_fence: false });
				}
			}
			Node::InlineCode(code) => {
				if let Some(pos) = &code.position {
					ranges.push(LiteralRange { start: pos.start.offset + offset, end: pos.end.offset + offset, escaped_fence: false });
				}
			}
			_ => {
				if let Some(children) = node.children() {
					pending.extend(children.iter());
				}
			}
		}
	}
	ranges
}

pub(super) fn parse_fence_open(line: &str) -> Option<(u8, usize)> {
	let spaces = line.bytes().take(3).take_while(|&b| b == b' ').count();
	let rest = &line[spaces..];
	let ch = *rest.as_bytes().first()?;
	if ch != b'`' && ch != b'~' {
		return None;
	}
	let len = leading_run(rest.as_bytes(), ch);
	if len < 3 {
		return None;
	}
	if ch == b'`' && rest[len..].contains('`') {
		return None;
	}
	Some((ch, len))
}

pub(super) fn parse_fence_close(line: &str) -> Option<(u8, usize)> {
	let spaces = line.bytes().take(3).take_while(|&b| b == b' ').count();
	let rest = &line[spaces..];
	let ch = *rest.as_bytes().first()?;
	if ch != b'`' && ch != b'~' {
		return None;
	}
	let len = leading_run(rest.as_bytes(), ch);
	if len < 3 {
		return None;
	}
	if rest[len..].bytes().all(|b| b == b' ' || b == b'\t') { Some((ch, len)) } else { None }
}

pub(super) fn is_list_marker(line: &str) -> bool {
	let bytes = line.as_bytes();
	if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && matches!(bytes.get(1), Some(b' ' | b'\t')) {
		return true;
	}
	let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
	digits > 0 && digits <= 9 && matches!(bytes.get(digits), Some(b'.' | b')')) && matches!(bytes.get(digits + 1), Some(b' ' | b'\t'))
}

/// How many bytes of `line` stand before its content: the indent, and a list marker if it has one.
pub(super) fn block_lead(line: &str) -> usize {
	let mut content = line.trim_start_matches([' ', '\t']);
	if is_list_marker(content) {
		content = content.trim_start_matches(|c: char| c != ' ' && c != '\t').trim_start_matches([' ', '\t']);
	}
	line.len() - content.len()
}

/// How many bytes of `line` are the quote marks, indents and list markers before its content, and
/// how many quote marks are among them.
pub(super) fn container_lead(line: &str) -> (usize, usize) {
	let mut rest = line;
	let mut quotes = 0;
	loop {
		let mut inner = &rest[block_lead(rest)..];
		if let Some(quoted) = inner.strip_prefix('>') {
			quotes += 1;
			inner = quoted;
		}
		if inner.len() == rest.len() {
			return (line.len() - rest.len(), quotes);
		}
		rest = inner;
	}
}

/// How many quote marks start the line that `before`, the text ahead of a place, ends on.
pub(super) fn quotes_ahead(before: &str) -> usize {
	container_lead(before.rsplit('\n').next().unwrap_or(before)).1
}

/// Splits `text` into virtual lines at physical breaks or odd backslash runs before `n`/`r\n`.
fn virtual_lines(text: &str) -> Vec<(usize, usize)> {
	let bytes = text.as_bytes();
	let mut lines = Vec::new();
	let mut start = 0;
	let mut i = 0;
	while i < bytes.len() {
		if bytes[i] == b'\r' {
			lines.push((start, i));
			i += if i + 1 < bytes.len() && bytes[i + 1] == b'\n' { 2 } else { 1 };
			start = i;
		} else if bytes[i] == b'\n' {
			lines.push((start, i));
			i += 1;
			start = i;
		} else if bytes[i] == b'\\' {
			let slashes = leading_run(&bytes[i..], b'\\');
			let after = i + slashes;
			let suffix = if text[after..].starts_with("r\\n") {
				3
			} else if text[after..].starts_with('n') {
				1
			} else {
				0
			};
			if suffix > 0 && slashes % 2 == 1 {
				let boundary = i + slashes - 1;
				lines.push((start, boundary));
				i = after + suffix;
				start = i;
			} else {
				i = after + suffix;
			}
		} else {
			i += next_char_step(text, i);
		}
	}
	lines.push((start, text.len()));
	lines
}

fn escaped_fence_ranges(text: &str, options: &ParseOptions) -> (Vec<LiteralRange>, Vec<LiteralRange>) {
	let mut native = native_literal_ranges(text, 0, options);
	if !text.contains("\\n") || (!text.contains("```") && !text.contains("~~~")) {
		return (Vec::new(), native);
	}
	let lines = virtual_lines(text);
	let mut ranges = Vec::new();
	let mut protect = |start: usize, end: usize, complete: bool, native: &mut Vec<LiteralRange>| {
		let indent = text[start..text.len().min(start + 3)].bytes().take_while(|&b| b == b' ').count();
		let fence_start = start + indent;
		let enclosed = native.iter().any(|lit| lit.start <= fence_start && lit.end > start && (lit.start < start || lit.end > end));
		if !enclosed {
			ranges.push(LiteralRange { start, end, escaped_fence: complete });
			if native.iter().any(|lit| lit.start >= start && lit.start < end && lit.end > end) {
				native.retain(|lit| lit.start < start);
				native.extend(native_literal_ranges(&text[end..], end, options));
			}
		}
	};
	let mut opening: Option<(usize, u8, usize)> = None;
	for (line_start, line_end) in lines {
		let value = &text[line_start..line_end];
		if let Some((open_start, open_ch, open_len)) = opening {
			if let Some((close_ch, close_len)) = parse_fence_close(value)
				&& close_ch == open_ch
				&& close_len >= open_len
			{
				protect(open_start, line_end, true, &mut native);
				opening = None;
			}
		} else if let Some((ch, len)) = parse_fence_open(value)
			&& !native.iter().any(|r| r.start < line_start && r.end > line_start)
		{
			opening = Some((line_start, ch, len));
		}
	}
	if let Some((open_start, _, _)) = opening {
		protect(open_start, text.len(), false, &mut native);
	}
	(ranges, native)
}

fn literal_ranges(text: &str, options: &ParseOptions) -> Vec<LiteralRange> {
	let (fences, native) = escaped_fence_ranges(text, options);
	let mut out: Vec<LiteralRange> = native
		.into_iter()
		.filter(|r| !fences.iter().any(|f| f.start <= r.start && r.start < f.end))
		.collect();
	out.extend(fences);
	out.sort_by_key(|r| r.start);
	out
}

/// The byte ranges of code, read as if no dollar were math.
pub(super) fn code_ranges(text: &str) -> Vec<Range<usize>> {
	literal_ranges(text, &options_without_math()).into_iter().map(|r| r.start..r.end).collect()
}

/// The paragraphs of `text`, cut at its blank lines and trimmed. A blank line inside code cuts
/// nothing, and a piece set in under a list item is set out again, so each piece can be drawn alone.
pub(crate) fn paragraphs(text: &str) -> Vec<String> {
	let code = code_ranges(text);
	let in_code = |at: usize| code.iter().any(|range| range.start < at && at < range.end);
	let cuts = text.match_indices("\n\n").map(|(at, _)| at).filter(|&at| !in_code(at));
	let mut pieces = Vec::new();
	let mut start = 0;
	for end in cuts.chain([text.len()]) {
		let piece = text[start..end].trim_end();
		let words = piece.trim_start();
		if !words.is_empty() {
			let first = start + piece.len() - words.len();
			// Code set in by spaces starts at them, and is code only while it keeps them.
			pieces.push(if in_code(first) {
				piece.trim_start_matches(['\r', '\n']).to_owned()
			} else {
				set_out(words, first - text[..first].rfind('\n').map_or(0, |at| at + 1))
			});
		}
		start = end;
	}
	pieces
}

/// `text` with up to `by` spaces or tabs taken off the start of each line.
fn set_out(text: &str, by: usize) -> String {
	let lines = text.split('\n').map(|line| {
		let blank = line.len() - line.trim_start_matches([' ', '\t']).len();
		&line[blank.min(by)..]
	});
	lines.collect::<Vec<_>>().join("\n")
}

fn find_inline_dollar_close(text: &str, start: usize, count: usize, barrier: usize) -> Option<(usize, usize)> {
	let bytes = text.as_bytes();
	let mut j = start;
	while j < text.len() && j < barrier && !starts_with_blank_line(&text[j..]) {
		if bytes[j] == b'$' && !escaped(text, j) {
			let n = leading_run(&bytes[j..], b'$');
			if n == count {
				let price = count == 1 && is_price(text[start..].chars().next(), text[..j].chars().next_back(), text[j + n..].chars().next());
				return (!price).then_some((j, j + n));
			}
			j += n;
		} else {
			j += next_char_step(text, j);
		}
	}
	None
}

/// Splits `text` into prose, literal code and math spans (both native `$`/`$$` and legacy `\(`/`\[`).
pub(super) fn read_content_spans(text: &str) -> Vec<ContentSpan> {
	let bytes = text.as_bytes();
	let literals = literal_ranges(text, &markdown_math_options());
	let mut spans = Vec::new();
	let mut lit_ix = 0;
	let mut i = 0;
	let mut plain = 0;

	while i < text.len() {
		while lit_ix < literals.len() && literals[lit_ix].end <= i {
			lit_ix += 1;
		}
		let barrier = literals.get(lit_ix).map_or(usize::MAX, |r| r.start);
		if i >= barrier {
			let lit = literals[lit_ix];
			if plain < i {
				spans.push(ContentSpan::Prose(text[plain..i].to_owned()));
			}
			spans.push(ContentSpan::Code { raw: text[i..lit.end].to_owned(), escaped_fence: lit.escaped_fence });
			i = lit.end;
			plain = lit.end;
			continue;
		}

		let mut matched: Option<(String, String, bool, usize, usize)> = None;
		let mut step = next_char_step(text, i);

		if bytes[i] == b'\\' && !escaped(text, i) && i + 1 < bytes.len() && matches!(bytes[i + 1], b'(' | b'[') {
			let open = &text[i..i + 2];
			let close = if open == "\\(" { "\\)" } else { "\\]" };
			let display = open == "\\[";
			step = 2;
			let mut j = i + 2;
			while j + 1 < text.len() {
				if j >= barrier || (!display && starts_with_blank_line(&text[j..])) {
					break;
				}
				if text[j..].starts_with(close) && !escaped(text, j) {
					matched = Some((open.to_owned(), close.to_owned(), display, j, j + 2));
					break;
				}
				j += next_char_step(text, j);
			}
		} else if bytes[i] == b'$' && !escaped(text, i) {
			let count = leading_run(&bytes[i..], b'$');
			let open = "$".repeat(count);
			step = count;
			let eol = text[i + count..].find('\n').map(|o| i + count + o);
			let line_start = text[..i].rfind('\n').map_or(0, |o| o + 1);
			let before = &text[line_start..i];
			let line_tail = &text[i + count..eol.unwrap_or(text.len())];
			let display = count >= 2 && before.len() <= 3 && before.bytes().all(|b| b == b' ' || b == b'\t') && !line_tail.contains('$');
			if display {
				let mut start = eol;
				while let Some(lf) = start {
					let line_at = lf + 1;
					if line_at >= text.len() {
						break;
					}
					let next = text[line_at..].find('\n').map(|o| line_at + o);
					let line = text[line_at..next.unwrap_or(text.len())].trim_end_matches('\r');
					let lead = line.bytes().take(3).take_while(|&b| b == b' ' || b == b'\t').count();
					let dollars = leading_run(&line.as_bytes()[lead..], b'$');
					if dollars >= count && line[lead + dollars..].bytes().all(|b| b == b' ' || b == b'\t') {
						let at = line_at + lead;
						matched = Some((open.clone(), "$".repeat(dollars), true, at, at + dollars));
						break;
					}
					start = next;
				}
			} else if let Some((at, after)) = find_inline_dollar_close(text, i + count, count, barrier) {
				matched = Some((open.clone(), open, false, at, after));
			}
		}

		if let Some((open, close, display, at, after)) = matched {
			if plain < i {
				spans.push(ContentSpan::Prose(text[plain..i].to_owned()));
			}
			let body = text[i + open.len()..at].to_owned();
			spans.push(ContentSpan::Math { raw: text[i..after].to_owned(), open, body, close, display });
			i = after;
			plain = after;
		} else {
			i += step;
		}
	}
	if plain < text.len() {
		spans.push(ContentSpan::Prose(text[plain..].to_owned()));
	}
	spans
}

pub(super) fn map_math_content(text: &str, mut transform: impl FnMut(&str, bool) -> String) -> String {
	let mut out = String::with_capacity(text.len());
	for span in read_content_spans(text) {
		match span {
			ContentSpan::Math { open, body, close, display, .. } => {
				out.push_str(&open);
				out.push_str(&transform(&body, display));
				out.push_str(&close);
			}
			ContentSpan::Prose(raw) | ContentSpan::Code { raw, .. } => out.push_str(&raw),
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::paragraphs;

	#[test]
	fn a_blank_line_inside_code_does_not_cut_a_paragraph() {
		let fence = "```c\nint a;\n\nint b;\n```";
		assert_eq!(paragraphs(&format!("(a) Read this.\n\n{fence}\n\n(b) Fix it.\n")), ["(a) Read this.", fence, "(b) Fix it."]);
		let open = "```c\nint a;\n\nint b;";
		assert_eq!(paragraphs(&format!("Read this.\n\n{open}")), ["Read this.", open], "a fence that never closes is code to the end");
	}

	#[test]
	fn code_set_in_by_spaces_keeps_them_and_stays_whole() {
		assert_eq!(paragraphs("Read this.\n\n    int a;\n\n    int b;\n\nFix it."), ["Read this.", "    int a;\n\n    int b;", "Fix it."]);
	}

	#[test]
	fn a_piece_set_in_under_a_list_item_is_set_out() {
		assert_eq!(paragraphs("1. Look at this.\n\n    `malloc(4)` returns a pointer.\n    What is its type?"), ["1. Look at this.", "`malloc(4)` returns a pointer.\nWhat is its type?"]);
		assert_eq!(paragraphs("1. Write this.\n\n    ```c\n    int a;\n\n      int b;\n    ```\n\n2. Stop."), ["1. Write this.", "```c\nint a;\n\n  int b;\n```", "2. Stop."]);
	}

	#[test]
	fn every_other_blank_line_cuts_and_empty_pieces_go() {
		assert_eq!(paragraphs("\n\n1. Find x.\n\n\n\n2. Find y.\n\n  Then stop. \n\n"), ["1. Find x.", "2. Find y.", "Then stop."]);
		assert!(paragraphs(" \n\n ").is_empty());
	}
}
