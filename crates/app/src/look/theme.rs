//! GPUI Kit's theme, kept in step with the look, so the Kit's ready widgets (the text view, the
//! inputs, the thin 8 px square scrollbars) match it. The look's own widgets read the tokens.

use std::time::Duration;

use gpui_kit::base::{ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme, Theme as BaseTheme};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, px, transparent_black};

use super::tokens::Tokens;
use crate::kit::scroll_edges::SCROLLBAR_W;

pub(super) fn apply(tokens: &Tokens, is_light: bool, cx: &mut App) {
	Theme::change(if is_light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
	Theme::update(cx, |theme| {
		theme.background = tokens.surface.page;
		theme.foreground = tokens.text.one;
		theme.muted_foreground = tokens.text.two;
		theme.border = transparent_black();
		theme.input = transparent_black();
		theme.accent = tokens.keys.flat.hover;
		theme.list_hover = tokens.keys.flat.hover;
		theme.list_active = tokens.surface.selected;
		theme.popover = tokens.bar.fill;
		// The Kit's tooltip reads its fill from here (bar-dark .lh-popup).
		theme.tokens.popover = tokens.bar.fill.into();
		theme.popover_foreground = tokens.bar.ink;
		theme.tokens.switch = tokens.surface.border.into();
		theme.tokens.switch_thumb = tokens.text.two.into();
		theme.scrollbar = transparent_black();
		theme.scrollbar_thumb = tokens.surface.border;
		theme.scrollbar_thumb_hover = tokens.text.two;
		theme.tokens.scrollbar_thumb = tokens.surface.border.into();
		theme.tokens.scrollbar_thumb_hover = tokens.text.two.into();
		theme.font_family = tokens.fonts.ui.into();
		theme.font_size = tokens.type_.body.size;
		theme.mono_font_family = tokens.fonts.mono.into();
		theme.radius = px(0.);
		theme.radius_lg = px(0.);
	});
	// Thin square scrollbars matching the app's craft (transparent track, border thumb
	// brightening to muted-foreground on hover, zero idle fade timer at rest).
	BaseTheme::global_mut(cx).scrollbar = ScrollbarTheme::new()
		.with_mode(ScrollbarMode::Always)
		.with_motion(ScrollbarMotion::default().with_idle(Duration::ZERO))
		.with_styles(
			ScrollbarStyles::default()
				.track(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.track_hover(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.track_active(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.thumb(|s| s.bg(tokens.surface.border).width(px(SCROLLBAR_W)).inset(px(0.)).radius(px(0.)))
				.thumb_hover(|s| s.bg(tokens.text.two).width(px(SCROLLBAR_W)).inset(px(0.)).radius(px(0.))),
		);
}
