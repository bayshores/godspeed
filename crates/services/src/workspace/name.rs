//! Claude Code's paste wrapper, read for a talk chat's name and for a chat's earlier words. Claude
//! Code wraps text pasted into its terminal in `<pasted_content id="N">` and
//! `</pasted_content id="N">`, the same id on both, so a chat from the terminal can start with a
//! whole pasted document before the learner's question. A chat is named by the learner's own words.

use gs_base::text::{one_line, trim};

/// A talk chat's name is its first line, cut to this many characters.
const NAME_MAX: usize = 60;
/// What a chat with no name of its own is called: one whose first message has no words (a picture
/// alone), or an old chat carried over without one.
pub(super) const UNNAMED: &str = "A chat";

const OPEN: &str = "<pasted_content id=\"";

/// The name of a chat made for `text`: the first line the learner wrote outside a paste, or, when
/// there is none, the paste's own first line.
pub(crate) fn chat_name(text: &str) -> String {
	first_line(&bare(own_words(text))).or_else(|| first_line(&bare(unwrapped(text)))).unwrap_or_else(|| UNNAMED.to_owned())
}

/// `text` without a whole opening tag left in it (a paste inside a paste), so no name holds one
/// and a chat named again is never named a third time.
fn bare(mut text: String) -> String {
	while let Some((start, end, _)) = next_paste(&text) {
		text.replace_range(start..end, "");
	}
	text
}

/// Whether a name was made from the wrapper itself, as an older build named its chats.
pub(super) fn holds_wrapper(text: &str) -> bool {
	next_paste(text).is_some()
}

/// `text` with each paste's two tags taken out, the paste standing as it was typed. A paste left
/// open runs to the end; anything that is not a whole tag stays as it was written.
pub(super) fn unwrapped(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut rest = text;
	while let Some((start, end, close)) = next_paste(rest) {
		out.push_str(&rest[..start]);
		let inside = &rest[end..];
		match inside.find(&close) {
			Some(at) => {
				out.push_str(&inside[..at]);
				rest = &inside[at + close.len()..];
			}
			None => {
				out.push_str(inside);
				rest = "";
			}
		}
	}
	out.push_str(rest);
	out
}

/// `text` with each paste taken out, tags and all. A paste left open runs to the end.
fn own_words(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut rest = text;
	while let Some((start, end, close)) = next_paste(rest) {
		out.push_str(&rest[..start]);
		rest = rest[end..].find(&close).map_or("", |at| &rest[end + at + close.len()..]);
	}
	out.push_str(rest);
	out
}

/// The next whole opening tag: where it starts, where it ends, and the closing tag of its id.
fn next_paste(text: &str) -> Option<(usize, usize, String)> {
	let mut from = 0;
	while let Some(found) = text[from..].find(OPEN) {
		let id_start = from + found + OPEN.len();
		let id = text[id_start..].split_once("\">").map(|(id, _)| id).filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()));
		if let Some(id) = id {
			return Some((from + found, id_start + id.len() + 2, format!("</pasted_content id=\"{id}\">")));
		}
		from = id_start;
	}
	None
}

fn first_line(text: &str) -> Option<String> {
	text.lines().map(trim).find(|line| !line.is_empty()).map(|line| one_line(line, NAME_MAX))
}

#[cfg(test)]
mod tests {
	use super::*;

	const PASTED: &str = "\n\n<pasted_content id=\"7208\">\n\\documentclass{article}\n\\end{document}\n</pasted_content id=\"7208\">\n\n\ncan u check my proof\n";

	#[test]
	fn a_chat_is_named_by_the_learner_s_words_after_a_paste() {
		assert_eq!(chat_name(PASTED), "can u check my proof");
	}

	#[test]
	fn a_paste_alone_names_the_chat_by_its_first_line() {
		assert_eq!(chat_name("<pasted_content id=\"1\">\nWeek 3 notes\nmore\n</pasted_content id=\"1\">"), "Week 3 notes");
		assert_eq!(chat_name("<pasted_content id=\"1\"> \\documentcla…"), "\\documentcla…", "an old name cut inside its paste");
		assert_eq!(chat_name(""), UNNAMED);
	}

	#[test]
	fn a_long_name_is_never_cut_inside_an_emoji() {
		let letters = "x".repeat(58);
		assert_eq!(chat_name(&format!("{letters}😀 more words")), format!("{letters}…"));
	}

	#[test]
	fn words_before_a_paste_come_first() {
		assert_eq!(chat_name("Is this right?\n<pasted_content id=\"2\">\nx = 3\n</pasted_content id=\"2\">"), "Is this right?");
	}

	#[test]
	fn a_paste_ends_only_at_the_closing_tag_of_its_own_id() {
		let pasted = "<pasted_content id=\"1\">\nlog: </pasted_content id=\"0\"> done\nmore\n</pasted_content id=\"1\">\nwhy does this fail?";
		assert_eq!(chat_name(pasted), "why does this fail?");
		assert_eq!(unwrapped(pasted), "\nlog: </pasted_content id=\"0\"> done\nmore\n\nwhy does this fail?");
	}

	#[test]
	fn the_paste_reads_as_typed_without_its_tags() {
		assert_eq!(unwrapped(PASTED), "\n\n\n\\documentclass{article}\n\\end{document}\n\n\n\ncan u check my proof\n");
		let typed = "why does my chat say <pasted_content in its name";
		assert_eq!((unwrapped(typed).as_str(), chat_name(typed).as_str()), (typed, typed), "not a whole tag: left as written");
	}

	#[test]
	fn only_a_whole_tag_is_the_wrapper_and_no_name_made_here_holds_one() {
		assert!(holds_wrapper("<pasted_content id=\"7208\"> \\documentcla…"));
		assert!(!holds_wrapper("Study for Test 2"));
		assert!(!holds_wrapper("<pasted_content id=\"\">"));
		for text in [PASTED, "<pasted_content id=\"1\"> \\documentcla…", "<pasted_content id=\"1\">\n<pasted_content id=\"2\">\nx"] {
			assert!(!holds_wrapper(&chat_name(text)), "{text}");
		}
	}
}
