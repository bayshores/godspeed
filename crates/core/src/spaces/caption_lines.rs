//! The words of a caption file (.vtt, .srt), told apart from its header, cue numbers, comments and
//! styles. The notes text and the search index both read captions through this, so neither misses
//! words the other has.

use gs_base::re::strip_tags;
use gs_base::text::trim;

/// A line of a caption file that says something, without its styling tags.
#[derive(Debug, PartialEq)]
pub enum CaptionLine {
	/// The times of a cue, as the file writes them.
	Timing(String),
	/// Words spoken in the cue whose times came last.
	Spoken(String),
	/// Words that stand in no cue. A WebVTT file has none: there they are a cue's name, or part of
	/// a comment or style block.
	Loose(String),
}

/// The lines of a caption file that say something, in order.
pub fn caption_lines(raw: &str) -> Vec<CaptionLine> {
	let mut out = Vec::new();
	// A cue runs from its timing line to the next empty line. Its lines are spoken, so there a
	// number or a line that starts with NOTE or STYLE stays. A line of only spaces does not end
	// it: YouTube's captions start a cue with one.
	let mut in_cue = false;
	let raw = raw.replace("\r\n", "\n").replace('\r', "\n");
	let mut lines = raw.split('\n').peekable();
	let is_header = |t: &str| t == "WEBVTT" || t.starts_with("WEBVTT ") || t.starts_with("WEBVTT\t");
	let is_webvtt = lines.peek().is_some_and(|first| is_header(trim(first)));
	while let Some(line) = lines.next() {
		let t = trim(line);
		if t.contains("-->") {
			in_cue = true;
			out.push(CaptionLine::Timing(t.to_owned()));
			continue;
		}
		if line.is_empty() {
			in_cue = false;
		}
		if t.is_empty() || is_header(t) || (!in_cue && (is_webvtt || t.starts_with("NOTE") || t.starts_with("STYLE"))) {
			continue;
		}
		// Some files have no blank line between cues, so a number right before a timing line is
		// the next cue's number.
		if t.bytes().all(|b| b.is_ascii_digit()) && (!in_cue || lines.peek().is_some_and(|next| next.contains("-->"))) {
			continue;
		}
		let text = strip_tags(t);
		let text = trim(&text);
		if !text.is_empty() {
			out.push(if in_cue { CaptionLine::Spoken(text.to_owned()) } else { CaptionLine::Loose(text.to_owned()) });
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::CaptionLine::{Loose, Spoken, Timing};
	use super::*;

	#[test]
	fn a_cue_goes_on_past_a_line_of_spaces_and_ends_before_the_next_number() {
		let srt = "Lecture 1\n\n1\n00:01 --> 00:02\n \n<i>Cells</i> divide\n42\n2\n00:02 --> 00:03\n7\n\nafter\n";
		let expected = [
			Loose("Lecture 1".to_owned()),
			Timing("00:01 --> 00:02".to_owned()),
			Spoken("Cells divide".to_owned()),
			Spoken("42".to_owned()),
			Timing("00:02 --> 00:03".to_owned()),
			Spoken("7".to_owned()),
			Loose("after".to_owned()),
		];
		assert_eq!(caption_lines(srt), expected);
	}
}
