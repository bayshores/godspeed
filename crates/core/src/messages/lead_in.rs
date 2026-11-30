//! The line the teacher writes just before it opens a problem or a part of one. What opens stands
//! before the lesson text in reading order (the page's left part, or pinned over the text in one
//! column), so a colon at the line's end would point at nothing after it.

/// `text` with the colon it ends in made a period (after trailing spaces, before closing `*` or
/// `_`), a full-width one made "。"; its trailing spaces kept. None when it does not end in a
/// single colon, or the words before it already end a sentence ("e.g.:", "Ready?:").
pub fn end_lead_in(text: &str) -> Option<String> {
	let body = text.trim_end();
	let words = trim_closing_marks(body);
	let (before, stop) = match words.strip_suffix(':') {
		Some(before) => (before.trim_end(), "."),
		None => (words.strip_suffix('\u{FF1A}')?, "\u{3002}"),
	};
	if before.is_empty() || before.ends_with([':', '\u{FF1A}', '.', '?', '!']) {
		return None;
	}
	Some(format!("{before}{stop}{}{}", &body[words.len()..], &text[body.len()..]))
}

/// `text` without the marks that close emphasis at its end: any run of `*`, or one or two `_` (a
/// longer run of `_` is a blank to fill in).
fn trim_closing_marks(text: &str) -> &str {
	let stars = text.trim_end_matches('*');
	let unders = stars.trim_end_matches('_');
	if stars.len() - unders.len() <= 2 { unders } else { stars }
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_line_ending_in_a_colon_ends_in_a_period() {
		for (text, ended) in [
			("Now the same format, run in the other direction:", "Now the same format, run in the other direction."),
			("**Try this one:**", "**Try this one.**"),
			("_Next one:_", "_Next one._"),
			("Next, the reverse:  \n", "Next, the reverse.  \n"),
			("Ein Schritt weiter:", "Ein Schritt weiter."),
			("Essayez dans l'autre sens\u{202F}:", "Essayez dans l'autre sens."),
			("\u{53CD}\u{8FC7}\u{6765}\u{FF1A}", "\u{53CD}\u{8FC7}\u{6765}\u{3002}"),
		] {
			assert_eq!(end_lead_in(text).as_deref(), Some(ended), "{text}");
		}
	}

	#[test]
	fn any_other_line_is_left_as_written() {
		for text in ["Ratio 2:1 holds.", "No colon here", "", ":", "C++ scope ::", "`key:`", "x \u{2192} y:\u{1F600}", "e.g.:", "Ready?:", "Fill in:___"] {
			assert_eq!(end_lead_in(text), None, "{text}");
		}
	}
}
