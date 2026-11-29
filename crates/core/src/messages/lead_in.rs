//! The line the teacher writes just before it poses a problem. A posed problem shows in its own
//! pane, not under the line, so a colon at the line's end would point at nothing beside it.

/// `text` with the colon it ends in made a period (after trailing spaces, before closing `*` or
/// `_`), its trailing spaces kept; None when it does not end in a single colon.
pub fn end_lead_in(text: &str) -> Option<String> {
	let body = text.trim_end();
	let words = body.trim_end_matches(['*', '_']);
	let before = words.strip_suffix(':').filter(|before| !before.ends_with(':'))?;
	Some(format!("{before}.{}{}", &body[words.len()..], &text[body.len()..]))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_line_ending_in_a_colon_ends_in_a_period() {
		assert_eq!(end_lead_in("Now the same format, run in the other direction:").as_deref(), Some("Now the same format, run in the other direction."));
		assert_eq!(end_lead_in("**Try this one:**").as_deref(), Some("**Try this one.**"));
		assert_eq!(end_lead_in("Next, the reverse:  \n").as_deref(), Some("Next, the reverse.  \n"));
		assert_eq!(end_lead_in("Ein Schritt weiter:").as_deref(), Some("Ein Schritt weiter."));
	}

	#[test]
	fn any_other_line_is_left_as_written() {
		for text in ["Ratio 2:1 holds.", "No colon here", "", "C++ scope ::", "`key:`", "x \u{2192} y:\u{1F600}"] {
			assert_eq!(end_lead_in(text), None, "{text}");
		}
	}
}
