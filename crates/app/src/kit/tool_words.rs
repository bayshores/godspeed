//! `tool_words`: wrapping words a tool wrote (a question, an answer, a kept sentence), with their
//! math drawn and fitted to the room they get, and their code and bold set.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, Window};

use super::reg;
use super::words::{Role, Words, in_role};
use crate::reading::{fitted_math, has_marks, has_math, has_tags, repair_math_for_display};

/// Whether a tool-written text is drawn as plain words, with no math and no markup to draw.
pub(crate) fn is_plain(text: &str) -> bool {
	!has_math(text) && !has_markup(text)
}

/// Whether a tool-written text holds the signs of code, bold, italics, words struck through, a link,
/// a table or a tag, or line breaks written out as `\n\n`. The sign of a heading or a list counts for
/// none, since an option such as "# of electrons" or "- 5" would lose it.
pub(crate) fn has_markup(text: &str) -> bool {
	text.contains('`') || text.contains("**") || has_tags(text) || has_marks(text) || (text.contains("\\n") && repair_math_for_display(text) != text)
}

/// `text` in `role` and `ink`, named `name` on `page`.
pub(crate) fn tool_words(page: &str, name: &str, text: &SharedString, (role, ink): (Role, Hsla), window: &mut Window, cx: &mut App) -> AnyElement {
	if is_plain(text) {
		return Words::new(text.clone(), role, ink).named(page, name).wraps().into_any_element();
	}
	let line = fitted_math(&format!("{page}-{name}"), text.clone(), window, cx);
	in_role(role, ink, cx).id(reg(&format!("{page}:{name}-drawn"))).w_full().min_w_0().child(line).test_support().into_any_element()
}

#[cfg(test)]
mod tests {
	use super::is_plain;

	#[test]
	fn a_text_with_marks_to_draw_is_not_plain() {
		for text in [
			"Which is *not* prime?",
			"_All_ of them (*not* some), said \"*Hamlet*\"",
			"Explain it *(briefly)*.",
			"これは*重要*です",
			"~~old~~ new",
			"See [the notes](https://a.de).",
			r"5 \* 3",
			r"file\_name",
			"| x | 1 |\n|---|---|\n| y | 2 |",
			"item | cost\n---|---\nink | 2",
			r"Read the code.\n\nWhat does it print?",
			"One line<br>another",
			"First,<br><br>second",
			"<pre>\nint x;\n</pre>",
			"f(x)<br>g(x)",
			"Which is <b>not</b> prime?",
			"2<sup>10</sup> bytes",
			"A vector&lt;int&gt; holds",
		] {
			assert!(!is_plain(text), "{text}");
		}
	}

	#[test]
	fn signs_that_are_part_of_the_words_leave_them_plain() {
		for text in [
			"5 * 3 * 2",
			"2*3*4",
			"a*b + c*d",
			"(a)*b*(c)",
			"P(A|B)",
			"|x| + |y|",
			"file_name",
			"__init__",
			"# of electrons",
			"- 5",
			"1. one",
			"~p and ~q",
			"arr[i](x)",
			"int *a, *b;",
			"https://a.de/file_name",
			"(_) and (_)",
			"(___) and (___)",
			"(+, *, /) and (*, -)",
			"\"*\" or \"/\", then \"*\"",
			"#include <map> and vector<int>",
			"a < b and b > c",
			r#"What does printf("hi\n") print?"#,
			"<b>",
			"<b></b>",
			"</p>",
			"&lt;",
			"What does <br> do?",
			"Is it \"<br>\" or <hr>?",
			"What stands between <b> and </b>?",
			r#"<a href="https://a.de">Site</a>"#,
			"<ul><li>A</li></ul>",
			"p && q; r",
		] {
			assert!(is_plain(text), "{text}");
		}
	}
}
