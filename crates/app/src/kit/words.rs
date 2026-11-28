//! `Words`: the one way a line of text is drawn, in the look's face, size and line height.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Font, FontStyle, Hsla, Pixels, SharedString, TestSupportExt as _, TextRun, Window, div, font, relative};

use crate::look::ActiveLook as _;
use crate::look::tokens::{Tokens, TypeRole};

/// Which of the look's type roles a line takes.
#[derive(Clone, Copy)]
pub(crate) enum Role {
	Ui,
	Body,
	Key,
	Section,
	Title,
	/// A page's one large title, in the display face.
	Display,
	/// The teacher's note, in italic.
	Note,
	/// Home's wordmark, in the display face; `narrow` on a narrow page.
	Mark { narrow: bool },
}

impl Role {
	pub(crate) fn of(self, tokens: &Tokens) -> TypeRole {
		match self {
			Role::Ui => tokens.type_.ui,
			Role::Body => tokens.type_.body,
			Role::Key => tokens.type_.key,
			Role::Section => tokens.type_.section,
			Role::Title => tokens.type_.title,
			Role::Display => tokens.type_.display,
			Role::Note => tokens.type_.note,
			Role::Mark { narrow: false } => tokens.type_.mark,
			Role::Mark { narrow: true } => tokens.type_.mark_narrow,
		}
	}

	fn face(self, tokens: &Tokens) -> &'static str {
		match self {
			Role::Mark { .. } | Role::Display => tokens.fonts.display,
			Role::Note => tokens.fonts.reading,
			Role::Ui | Role::Body | Role::Key | Role::Section | Role::Title => tokens.fonts.ui,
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
	fit: Fit,
	struck: bool,
}

/// How a line meets the end of its room.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fit {
	/// One line as wide as its text, so a line too long for its row shows past the row's edge in
	/// the layout check instead of hiding.
	Own,
	/// One line, cut with an ellipsis where the room ends.
	Cut,
	/// As many lines as the room needs, as wide as its parent.
	Wraps,
	/// Wrapped onto at most this many lines, the last cut with an ellipsis.
	Clamped(usize),
}

impl Words {
	pub(crate) fn new(text: impl Into<SharedString>, role: Role, colour: Hsla) -> Words {
		Words { text: text.into(), role, colour, name: None, fit: Fit::Own, struck: false }
	}

	pub(crate) fn named(mut self, page: &str, thing: &str) -> Words {
		self.name = Some(format!("{page}:{thing}"));
		self
	}

	/// Cut with an ellipsis where the room ends, instead of taking its own width.
	pub(crate) fn cut(mut self) -> Words {
		self.fit = Fit::Cut;
		self
	}

	/// Wrapped onto as many lines as its parent's width needs.
	pub(crate) fn wraps(mut self) -> Words {
		self.fit = Fit::Wraps;
		self
	}

	/// Wrapped onto at most `lines` lines, and cut with an ellipsis only on the last.
	pub(crate) fn clamped(mut self, lines: usize) -> Words {
		self.fit = Fit::Clamped(lines);
		self
	}

	/// Struck through, as a done thing's name.
	pub(crate) fn struck(mut self) -> Words {
		self.struck = true;
		self
	}
}

/// A name striking through, left to right: `rest` is drawn struck once `strike` is 1, and while
/// it runs `copy`, laid out as the name, shows struck up to `strike` of its width.
pub(crate) fn striking(rest: Words, copy: Words, strike: f32) -> Div {
	let rest = if strike >= 1. { rest.struck() } else { rest };
	let running = (strike > 0.01 && strike < 1.).then(|| {
		let copy = div().absolute().top_0().left_0().w(relative(1. / strike)).child(copy.struck());
		div().absolute().top_0().left_0().bottom_0().w(relative(strike)).overflow_hidden().child(copy)
	});
	div().relative().min_w_0().child(rest).children(running)
}

/// How wide `text` is on one line in `role`, for a layout that must know before it places it.
pub(crate) fn width_of(text: &str, role: Role, window: &Window, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let type_role = role.of(tokens);
	let style = if matches!(role, Role::Note) { FontStyle::Italic } else { FontStyle::Normal };
	let face = Font { weight: type_role.weight, style, ..font(role.face(tokens)) };
	let run = TextRun { len: text.len(), font: face, color: tokens.text.one, background_color: None, underline: None, strikethrough: None };
	window.text_system().layout_line(text, type_role.size, &[run], None).width
}

impl RenderOnce for Words {
	fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		let role = self.role.of(tokens);
		let line = div().font_family(self.role.face(tokens)).text_size(role.size).line_height(role.line).font_weight(role.weight).text_color(self.colour);
		let line = match self.fit {
			Fit::Own => line.whitespace_nowrap().flex_none(),
			Fit::Cut => line.whitespace_nowrap().min_w_0().overflow_hidden().text_ellipsis(),
			Fit::Wraps => line.whitespace_normal().w_full(),
			Fit::Clamped(lines) => line.whitespace_normal().w_full().line_clamp(lines).text_ellipsis(),
		};
		let line = if self.struck { line.line_through() } else { line };
		let line = if matches!(self.role, Role::Note) { line.italic() } else { line };
		let kind = if matches!(self.fit, Fit::Cut | Fit::Clamped(_)) { "cut" } else { "txt" };
		let element: AnyElement = match self.name {
			Some(name) => line.id(ElementId::Name(format!("{kind}:{name}").into())).child(self.text).test_support().into_any_element(),
			None => line.child(self.text).into_any_element(),
		};
		element
	}
}
