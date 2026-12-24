//! The marks a line of plain words cannot show: italics, words struck through, links and tables.

use std::sync::{LazyLock, Mutex, PoisonError};

use markdown::mdast::Node;

use super::kept::Kept;
use super::spans::{every_node, markdown_math_options, options_without_math, parse_mdast};
use super::table_bars::open_rows;

/// Whether `text` holds words in italics or struck through, a link, a table, or a star or a low line
/// written with a backslash. Signs that are part of the words, such as the stars of `2*3*4` and the
/// bar of `P(A|B)`, are none of these.
pub(crate) fn has_marks(text: &str) -> bool {
	static KEPT: LazyLock<Mutex<Kept<bool>>> = LazyLock::new(Mutex::default);
	// Asked on every frame, so only a text with one of these signs is parsed, and once.
	text.contains(['*', '_', '~', '[', '|']) && KEPT.lock().unwrap_or_else(PoisonError::into_inner).get_or(text, holds_marks)
}

fn holds_marks(text: &str) -> bool {
	if text.contains(r"\*") || text.contains(r"\_") {
		return true;
	}
	let text = open_rows(text.to_owned());
	let Some(root) = parse_mdast(&text, &markdown_math_options()) else { return false };
	every_node(&root).any(|node| match node {
		Node::Table(_) => true,
		Node::Emphasis(_) | Node::Delete(_) | Node::Link(_) => sets_apart(&text, node),
		_ => false,
	})
}

/// Whether `node` sets words apart. The parser also pairs signs that are part of the words, as in
/// `a*b + c*d`, `arr[i](x)` and the two blanks of `(_) and (_)`.
fn sets_apart(text: &str, node: &Node) -> bool {
	let Some(place) = node.position() else { return false };
	let (before, after) = (&text[..place.start.offset], &text[place.end.offset..]);
	let marked = &text[place.start.offset..place.end.offset];
	// Chinese and Japanese put no space beside a mark, and their letters have no case.
	let joins = |c: char| c.is_numeric() || c.is_lowercase() || c.is_uppercase();
	if before.ends_with(|c: char| joins(c) || ")]^".contains(c)) || after.starts_with(|c: char| joins(c) || "([".contains(c)) {
		return false;
	}
	if matches!(node, Node::Link(_)) {
		// An address written bare reads the same as words.
		return marked.starts_with('[');
	}
	!marked.trim_start_matches(['*', '_', '~']).starts_with(|c: char| c.is_ascii_punctuation() && !"([$\\".contains(c))
}

/// `text` without its tables, which one line cannot show. A text that is only a table stays.
pub(super) fn without_tables(text: String) -> String {
	if !text.contains('|') {
		return text;
	}
	let Some(root) = parse_mdast(&text, &options_without_math()) else { return text };
	let mut words = String::with_capacity(text.len());
	let mut from = 0;
	for place in every_node(&root).filter(|node| matches!(node, Node::Table(_))).filter_map(Node::position) {
		words.push_str(&text[from..place.start.offset]);
		from = place.end.offset;
	}
	words.push_str(&text[from..]);
	if words.trim().is_empty() { text } else { words }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_table_goes_and_the_words_around_it_stay() {
		assert_eq!(without_tables("Data:\n\n| x | 1 |\n|---|---|\n| y | 2 |\n\nWhat is y?".into()), "Data:\n\n\n\nWhat is y?");
		for stays in ["What is P(A|B)?", "| x | 1 |\n|---|---|\n| y | 2 |", "```sh\na | b\n--|--\n```"] {
			assert_eq!(without_tables(stays.into()), stays);
		}
	}
}
