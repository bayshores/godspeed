//! `Words`: the one way a line of text is drawn, in the look's face, size and line height.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, SharedString, TestSupportExt as _, Window, div};

use crate::look::ActiveLook as _;
use crate::look::tokens::{Tokens, TypeRole};

/// Which of the look's type roles a line takes.
#[derive(Clone, Copy)]
pub(crate) enum Role {
	Ui,
	Body,
	Key,
}

impl Role {
	pub(crate) fn of(self, tokens: &Tokens) -> TypeRole {
		match self {
			Role::Ui => tokens.type_.ui,
			Role::Body => tokens.type_.body,
			Role::Key => tokens.type_.key,
		}
	}
}

#[derive(IntoElement)]
pub(crate) struct Words {
	text: SharedString,
	role: Role,
	colour: Hsla,
	/// `<page>:<thing>` for its test id.
	name: Option<String>,
	cut: bool,
}

impl Words {
	pub(crate) fn new(text: impl Into<SharedString>, role: Role, colour: Hsla) -> Words {
		Words { text: text.into(), role, colour, name: None, cut: false }
	}

	pub(crate) fn named(mut self, page: &str, thing: &str) -> Words {
		self.name = Some(format!("{page}:{thing}"));
		self
	}

	/// Cut with an ellipsis where the room ends, instead of taking its own width.
	pub(crate) fn cut(mut self) -> Words {
		self.cut = true;
		self
	}
}

impl RenderOnce for Words {
	fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		let role = self.role.of(tokens);
		let line = div().font_family(tokens.fonts.ui).text_size(role.size).line_height(role.line).font_weight(role.weight).text_color(self.colour).whitespace_nowrap();
		// One line takes its text's own width, so a line too long for its row shows past the row's
		// edge in the layout check instead of hiding.
		let line = if self.cut { line.min_w_0().overflow_hidden().text_ellipsis() } else { line.flex_none() };
		let kind = if self.cut { "cut" } else { "txt" };
		let element: AnyElement = match self.name {
			Some(name) => line.id(ElementId::Name(format!("{kind}:{name}").into())).child(self.text).test_support().into_any_element(),
			None => line.child(self.text).into_any_element(),
		};
		element
	}
}
