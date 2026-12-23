//! The words of a caption file (.vtt, .srt), told apart from its header, cue numbers, comments and
//! styles. The notes text and the search index both read captions through this, so neither misses
//! words the other has.

use std::sync::LazyLock;

use gs_base::entities::decode_html;
use gs_base::re::{Re, strip_tags};
use gs_base::text::trim;

/// A line of a caption file that says something, without its styling tags.
#[derive(Clone, Debug, PartialEq)]
pub enum CaptionLine {
	/// When a cue is shown, in seconds. NaN stands for a time that is no number.
	Timing { start: f64, end: f64 },
	/// Words spoken in the cue whose times came last.
	Spoken(String),
	/// Words that stand in no cue. A WebVTT file has none: there they are a cue's name, or part of
	/// a comment or style block.
	Loose(String),
}

/// "00:01:02,500" / "01:02.500" to seconds.
pub fn cue_seconds(stamp: &str) -> f64 {
	let number = |part: &str| if trim(part).is_empty() { 0.0 } else { trim(part).parse().unwrap_or(f64::NAN) };
	stamp.replacen(',', ".", 1).split(':').map(number).fold(0.0, |total, n| total * 60.0 + n)
}

/// The lines of a caption file that say something, in order, each once however long it stays on
/// the screen.
pub fn caption_lines(raw: &str) -> Vec<CaptionLine> {
	static TIMING: LazyLock<Re> = LazyLock::new(|| Re::new(r"^([\d:.,]+)\s*-->\s*([\d:.,]+)", ""));
	static PLACE_CODE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\{\\(?:(?:an?|[biusqk])\d|[1-4]?c&|pos\(|move\(|fad\(|fs\d|fn[A-Z@])[^}]*\}", "g"));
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
			if let Some(timing) = TIMING.captures(t) {
				let seconds = |i| cue_seconds(&timing.get(i).unwrap_or_default());
				out.push(CaptionLine::Timing { start: seconds(1), end: seconds(2) });
			}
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
		// Codes in braces come from .srt files and stay in one turned into WebVTT: "{\an8}" puts the
		// line at the top of the picture. Only known codes go: a formula or code read aloud has
		// braces with a backslash too.
		let text = PLACE_CODE.replace(&strip_tags(t), "");
		// WebVTT writes "<" and "&" in a cue as codes, so they are read after the tags are gone.
		// In an .srt file the same letters are the words themselves.
		let text = if is_webvtt { decode_html(&text) } else { text };
		let text = trim(&text);
		if text.is_empty() {
			continue;
		}
		let line = if in_cue { CaptionLine::Spoken(text.to_owned()) } else { CaptionLine::Loose(text.to_owned()) };
		// Words in no cue have no times to tell a repeat by, so one right after its equal goes.
		if in_cue || out.last() != Some(&line) {
			out.push(line);
		}
	}
	without_rolled_lines(&out)
}

/// Rolling captions show the last lines of a cue again at the top of the next one, so those are
/// left out there. After a pause the same words were said again, and they stay. Many files end a cue
/// a frame or a millisecond before the next one, which is no pause.
fn without_rolled_lines(lines: &[CaptionLine]) -> Vec<CaptionLine> {
	let mut out = Vec::new();
	let mut before: &[CaptionLine] = &[];
	let mut before_end = f64::NAN;
	for cue in lines.chunk_by(|_, next| !matches!(next, CaptionLine::Timing { .. })) {
		let [timing @ CaptionLine::Timing { start, end }, words @ ..] = cue else {
			out.extend_from_slice(cue);
			continue;
		};
		let paused = *start > before_end + 0.1;
		let rolled = (1..=words.len()).rev().find(|&n| !paused && before.ends_with(&words[..n])).unwrap_or(0);
		out.push(timing.clone());
		out.extend_from_slice(&words[rolled..]);
		(before, before_end) = (words, *end);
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
			Timing { start: 1.0, end: 2.0 },
			Spoken("Cells divide".to_owned()),
			Spoken("42".to_owned()),
			Timing { start: 2.0, end: 3.0 },
			Spoken("7".to_owned()),
			Loose("after".to_owned()),
		];
		assert_eq!(caption_lines(srt), expected);
	}

	/// The spoken lines of cues given as their times and their lines.
	fn spoken(cues: &[(&str, &str)]) -> Vec<String> {
		let vtt = cues.iter().fold("WEBVTT\n\n".to_owned(), |file, (times, lines)| format!("{file}{times}\n{lines}\n\n"));
		let words = caption_lines(&vtt).into_iter().filter_map(|line| match line {
			Spoken(words) => Some(words),
			_ => None,
		});
		words.collect()
	}

	#[test]
	fn a_line_that_stays_on_the_screen_is_kept_once() {
		let youtube = [("00:00.000 --> 00:02.390", " \nso<c> today</c>"), ("00:02.390 --> 00:02.400", "so today\n "), ("00:02.400 --> 00:04.000", "so today\nwe<c> are</c>"), ("00:04.000 --> 00:04.010", "we are\n "), ("00:04.010 --> 00:06.000", "we are\ngoing to")];
		assert_eq!(spoken(&youtube), ["so today", "we are", "going to"]);
		let three_lines = [("00:00.000 --> 00:02.000", "one\ntwo\nthree"), ("00:02.000 --> 00:04.000", "two\nthree\nfour")];
		assert_eq!(spoken(&three_lines), ["one", "two", "three", "four"]);
		let a_frame_apart = [("00:00.000 --> 00:01.999", "A\nB"), ("00:02.000 --> 00:03.960", "B\nC"), ("00:04.000 --> 00:05.999", "C\nD")];
		assert_eq!(spoken(&a_frame_apart), ["A", "B", "C", "D"]);
		let shown_whole_again = [("00:00.000 --> 00:02.000", "one\ntwo"), ("00:01.000 --> 00:04.000", "one\ntwo")];
		assert_eq!(spoken(&shown_whole_again), ["one", "two"]);
	}

	#[test]
	fn character_codes_are_read_in_webvtt_only() {
		assert_eq!(spoken(&[("00:01.000 --> 00:03.000", "&gt;&gt; Q&amp;A:&nbsp;<i>a</i> &lt; b &#62; c&lrm;\n&nbsp;\n&amp;lt; &quot;caf&eacute;&quot; &nothing;")]), [">> Q&A: a < b > c", "&lt; \"café\" &nothing;"]);
		let srt = caption_lines("1\n00:00:01,000 --> 00:00:03,000\nWrite &amp;lt; in HTML\n");
		assert_eq!(srt[1..], [Spoken("Write &amp;lt; in HTML".to_owned())]);
	}

	#[test]
	fn codes_for_where_an_srt_line_stands_are_not_words() {
		let srt = caption_lines("1\n00:00:01,000 --> 00:00:03,000\n{\\an8}<i>Heaps</i> are {\\b1}trees\nuse {x} here\n{\\pos(10,20)}\n");
		assert_eq!(srt[1..], [Spoken("Heaps are trees".to_owned()), Spoken("use {x} here".to_owned())]);
		let braces = caption_lines("1\n00:00:01,000 --> 00:00:03,000\n$\\frac{\\pi}{2}$ and {\\bf x}\nprintf {\\n}\n");
		assert_eq!(braces[1..], [Spoken("$\\frac{\\pi}{2}$ and {\\bf x}".to_owned()), Spoken("printf {\\n}".to_owned())], "a formula and code keep their braces");
		let vtt = caption_lines("WEBVTT\n\n00:01.000 --> 00:03.000\n{\\an8}Heaps are trees\n");
		assert_eq!(vtt[1..], [Spoken("Heaps are trees".to_owned())]);
	}

	#[test]
	fn words_between_a_less_and_a_greater_sign_are_kept() {
		let srt = caption_lines("1\n00:00:01,000 --> 00:00:03,000\nfor x <3 and i <n and y> 2\n<i>Cells</i><00:01.500><c> divide</c>\n");
		assert_eq!(srt[1..], [Spoken("for x <3 and i <n and y> 2".to_owned()), Spoken("Cells divide".to_owned())]);
	}

	#[test]
	fn words_said_again_are_kept() {
		assert_eq!(spoken(&[("00:00.000 --> 00:02.000", "Any questions?"), ("00:05.000 --> 00:07.000", "Any questions?")]), ["Any questions?", "Any questions?"], "after a pause");
		assert_eq!(spoken(&[("00:00.000 --> 00:02.000", "no\nno"), ("00:02.000 --> 00:04.000", "yes\nno")]), ["no", "no", "yes", "no"], "not at the top of the next cue");
	}

	#[test]
	fn cue_times_read_as_seconds() {
		assert_eq!((cue_seconds("00:01:02,500"), cue_seconds("01:02.500"), cue_seconds("12")), (62.5, 62.5, 12.0));
		assert!(cue_seconds("1,2,3").is_nan());
	}
}
