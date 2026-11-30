//! GPUI Kit's theme, kept in step with the look, so the Kit's ready widgets (the text view, the
//! inputs, the scrollbars) match it. The look's own widgets read the tokens, not this theme.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, transparent_black};

use super::tokens::Tokens;

pub(super) fn apply(tokens: &Tokens, is_light: bool, cx: &mut App) {
	Theme::change(if is_light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
	Theme::update(cx, |theme| {
		theme.background = tokens.surface.page;
		theme.foreground = tokens.text.one;
		theme.muted_foreground = tokens.text.two;
		// The look draws no lines between things.
		theme.border = transparent_black();
		theme.input = transparent_black();
		theme.accent = tokens.keys.flat.hover;
		theme.list_hover = tokens.keys.flat.hover;
		theme.list_active = tokens.surface.selected;
		theme.popover = tokens.surface.overlay;
		// The Kit's tooltip reads its fill from here.
		theme.tokens.popover = tokens.surface.overlay.into();
		theme.popover_foreground = tokens.text.one;
		// The Kit's switch, off: a selected-tone track and a thumb in the supporting text's tone.
		theme.tokens.switch = tokens.surface.selected.into();
		theme.tokens.switch_thumb = tokens.text.two.into();
		theme.font_family = tokens.fonts.ui.into();
		theme.font_size = tokens.type_.body.size;
		theme.mono_font_family = tokens.fonts.mono.into();
		theme.radius = tokens.radius.key;
		theme.radius_lg = tokens.radius.menu;
	});
}
