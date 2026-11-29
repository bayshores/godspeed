//! A talk chat's name: the first line of the learner's own words. Claude Code wraps text pasted
//! into its terminal in `<pasted_content id="N">` and `</pasted_content id="N">`, so a chat from
//! the terminal can start with a whole pasted document before the learner's question.

use gs_base::text::{one_line, trim};

/// A talk chat's name is its first line, cut to this many characters.
const NAME_MAX: usize = 60;
/// What a chat with no name of its own is called: one whose first message has no words (a picture
/// alone), or an old chat carried over without one.
pub(super) const UNNAMED: &str = "A chat";

const OPEN: &str = "<pasted_content";
const CLOSE: &str = "</pasted_content";

/// The name of a chat made for `text`: the first line the learner wrote outside a paste, or, when
/// there is none, the paste's own first line.
pub(super) fn chat_name(text: &str) -> String {
	first_line(&own_words(text)).or_else(|| first_line(&unwrapped(text))).unwrap_or_else(|| UNNAMED.to_owned())
}

/// Whether a name was made from the wrapper itself, as an older build named its chats.
pub(super) fn is_wrapper_name(name: &str) -> bool {
	name.starts_with(OPEN)
}

/// `text` with the wrapper's tags taken out, each paste standing as it was typed.
pub(super) fn unwrapped(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut rest = text;
	while let Some(at) = next_tag(rest) {
		out.push_str(&rest[..at]);
		rest = rest[at..].split_once('>').map_or("", |(_, after)| after);
	}
	out.push_str(rest);
	out
}

/// `text` with each paste taken out, tags and all. A paste left open runs to the end.
fn own_words(text: &str) -> String {
	let mut out = String::with_capacity(text.len());
	let mut rest = text;
	while let Some(at) = rest.find(OPEN) {
		out.push_str(&rest[..at]);
		rest = rest[at..].find(CLOSE).and_then(|end| rest[at + end..].split_once('>')).map_or("", |(_, after)| after);
	}
	out.push_str(rest);
	out
}

/// Where the next opening or closing tag starts.
fn next_tag(text: &str) -> Option<usize> {
	[text.find(OPEN), text.find(CLOSE)].into_iter().flatten().min()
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
	fn words_before_a_paste_come_first() {
		assert_eq!(chat_name("Is this right?\n<pasted_content id=\"2\">\nx = 3\n</pasted_content id=\"2\">"), "Is this right?");
	}

	#[test]
	fn the_paste_reads_as_typed_without_its_tags() {
		assert_eq!(unwrapped(PASTED), "\n\n\n\\documentclass{article}\n\\end{document}\n\n\n\ncan u check my proof\n");
		assert_eq!(unwrapped("no paste here"), "no paste here");
	}

	#[test]
	fn only_a_name_made_from_the_wrapper_is_one() {
		assert!(is_wrapper_name("<pasted_content id=\"7208\"> \\documentcla…"));
		assert!(!is_wrapper_name("Study for Test 2"));
	}
}
