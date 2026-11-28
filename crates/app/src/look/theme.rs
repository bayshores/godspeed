//! GPUI Kit's theme, kept in step with the look, so the Kit's ready widgets (the text view, the
//! inputs, the scrollbars) match it. The looks' own widgets read the tokens, not this theme.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, transparent_black};

use super::tokens::Tokens;

pub(super) fn apply(tokens: &Tokens, cx: &mut App) {
	Theme::change(ThemeMode::Dark, None, cx);
	Theme::update(cx, |theme| {
		theme.background = tokens.surface.page;
		theme.foreground = tokens.text.one;
		theme.muted_foreground = tokens.text.two;
		// No look draws lines between things.
		theme.border = transparent_black();
		theme.accent = tokens.surface.hover;
		theme.list_hover = tokens.surface.hover;
		theme.list_active = tokens.surface.selected;
		theme.font_family = tokens.fonts.ui.into();
		theme.font_size = tokens.type_.body.size;
		theme.mono_font_family = tokens.fonts.mono.into();
		theme.radius = tokens.radius.key;
	});
}
