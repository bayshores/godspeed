//! `tool_words`: wrapping words a tool wrote (a question, an answer, a kept sentence), with their
//! math drawn and fitted to the room they get, and their code and bold set.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, TestSupportExt as _, Window};

use super::reg;
use super::words::{Role, Words, in_role};
use crate::reading::{fitted_math, has_levels, has_math};

/// Whether a tool-written text is drawn as plain words, with no math, code, bold or raised part to draw.
pub(crate) fn is_plain(text: &str) -> bool {
	!has_math(text) && !has_markup(text)
}

/// Whether a tool-written text holds the signs of code, bold, or a raised or lowered part.
pub(crate) fn has_markup(text: &str) -> bool {
	text.contains('`') || text.contains("**") || has_levels(text)
}

/// `text` in `role` and `ink`, named `name` on `page`.
pub(crate) fn tool_words(page: &str, name: &str, text: &SharedString, (role, ink): (Role, Hsla), window: &mut Window, cx: &mut App) -> AnyElement {
	if is_plain(text) {
		return Words::new(text.clone(), role, ink).named(page, name).wraps().into_any_element();
	}
	let line = fitted_math(&format!("{page}-{name}"), text.clone(), window, cx);
	in_role(role, ink, cx).id(reg(&format!("{page}:{name}-drawn"))).w_full().min_w_0().child(line).test_support().into_any_element()
}
