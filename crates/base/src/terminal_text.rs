//! What a program printed for a terminal, as the words the terminal would show at the end.

/// `text` with no terminal escape sequence, such as a color, and of a redrawn line only its last state.
pub fn plain(text: &str) -> String {
	let mut pieces = text.split('\u{1b}');
	let mut words = pieces.next().unwrap_or_default().to_owned();
	words.extend(pieces.map(after_escape));
	words.split('\n').map(last_drawn).collect::<Vec<_>>().join("\n")
}

/// `line` as it was last drawn. A progress bar redraws its line many times with carriage returns. A
/// single one may stand inside a failure's words, so what stands around it is kept, on two lines.
fn last_drawn(line: &str) -> String {
	let parts: Vec<&str> = line.split('\r').filter(|part| !part.trim().is_empty()).collect();
	match parts[..] {
		[.., _, _, last] => last.to_owned(),
		_ => parts.join("\n"),
	}
}

/// The words of `piece`, the text from after one escape character up to the next, without the
/// sequence that character began.
fn after_escape(piece: &str) -> &str {
	// A window title or a link: up to its bell or the next escape. One that never ends takes no
	// more than its own line.
	if let Some(title) = piece.strip_prefix(']') {
		let rest = title.find(['\u{7}', '\n']).map_or("", |end| &title[end..]);
		return rest.strip_prefix('\u{7}').unwrap_or(rest);
	}
	// A color or a move of the cursor goes from a bracket through numbers to a letter. Any other
	// sequence is short.
	let (rest, last) = match piece.strip_prefix('[') {
		Some(rest) => (rest.trim_start_matches(|c: char| (' '..='?').contains(&c)), '@'..='~'),
		None => (piece.trim_start_matches(|c: char| (' '..='/').contains(&c)), '0'..='~'),
	};
	rest.strip_prefix(|c: char| last.contains(&c)).unwrap_or(rest)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn escape_sequences_go_and_the_words_around_them_stay() {
		assert_eq!(plain("\u{1b}[1;38;5;9mError\u{1b}[m: [31m is no color\n"), "Error: [31m is no color\n");
		assert_eq!(plain("\u{1b}]0;tests\u{7}see \u{1b}]8;;https://a.b\u{1b}\\the log\u{1b}]8;;\u{1b}\\."), "see the log.");
		assert_eq!(plain("\u{1b}]0;never ended\nnext\u{1b}(B line\u{1b}"), "\nnext line", "a title that never ends takes only its line");
		assert_eq!(plain("one\r\n\r\n  two\r\n"), "one\n\n  two\n", "a Windows line end is no redraw");
		assert_eq!(plain("\u{1b}[2K\r10%\u{1b}[2K\r50%\u{1b}[2K\r100%\r\n"), "100%\n");
		assert_eq!(plain("FAIL: got hello\r, want hello\n"), "FAIL: got hello\n, want hello\n", "a carriage return the learner's program read is no redraw");
		let words = "assert caf\u{e9} == 'cafe'\n\tat a.py:3\n\nend";
		assert_eq!(plain(words), words);
	}
}
