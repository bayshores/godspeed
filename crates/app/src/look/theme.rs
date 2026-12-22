//! GPUI Kit's theme, kept in step with the look, so the Kit's ready widgets (the text view, the
//! inputs, the thin 8 px square scrollbars) match it. The look's own widgets read the tokens.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{ScrollbarMode, ScrollbarMotion, ScrollbarStyles, ScrollbarTheme, Theme as BaseTheme};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, px, transparent_black};

use super::tint;
use super::tokens::{TextTiers, Tokens};
use crate::kit::scroll_edges::SCROLLBAR_W;

pub(super) fn apply(tokens: &Tokens, cx: &mut App) {
	// The glass look is dark for everyone, whatever the Mac's mode.
	Theme::change(ThemeMode::Dark, None, cx);
	Theme::update(cx, |theme| {
		theme.background = tokens.surface.page;
		theme.border = transparent_black();
		theme.input = transparent_black();
		// The Kit fills today's date with it; today is told by its words instead (`set_tinted`).
		theme.accent = transparent_black();
		theme.list_hover = tokens.menu.row_hover;
		theme.list_active = tokens.surface.selected;
		theme.tokens.switch = tokens.surface.border.into();
		theme.scrollbar = transparent_black();
		theme.scrollbar_thumb = tokens.surface.border;
		theme.tokens.scrollbar_thumb = tokens.surface.border.into();
		theme.font_family = tokens.fonts.ui.into();
		theme.font_size = tokens.type_.body.size;
		theme.mono_font_family = tokens.fonts.mono.into();
		// The Kit rounds its calendar pop-up and the calendar's days by this one value, so both take a
		// key's corners. The Kit also gives this value to its text views and scroll bars; the base
		// theme's radii are set back to square below, and the lesson table pins its own.
		theme.radius = tokens.radius.key;
		theme.radius_lg = px(0.);
		// The code editor lies on its box's glass: nothing behind its line numbers (its lines wrap,
		// so none slides under them), and no band on the current line, which the Kit paints twice under
		// the numbers and counts on a solid ground there to hide.
		let code = &mut Arc::make_mut(&mut theme.highlight_theme).style;
		let clear = Some(transparent_black());
		(code.editor_gutter_background, code.editor_active_line) = (clear, clear);
		set_tinted(theme, tokens.text, tokens.glass.lit.fill, tokens.tint, tokens.panel());
	});
	// The update above copies the radius into the Kit's base theme too; its text views and scroll
	// bars stay square, as the look's own parts draw any corners they need.
	let base = BaseTheme::global_mut(cx);
	let radius = &mut base.tokens.radius;
	(radius.sm, radius.md, radius.lg, radius.xl, radius.full) = (px(0.), px(0.), px(0.), px(0.), px(0.));
	// Thin square scrollbars matching the app's craft (transparent track, border thumb
	// brightening to muted-foreground on hover, zero idle fade timer at rest).
	base.scrollbar = ScrollbarTheme::new()
		.with_mode(ScrollbarMode::Always)
		.with_motion(ScrollbarMotion::default().with_idle(Duration::ZERO))
		.with_styles(
			ScrollbarStyles::default()
				.track(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.track_hover(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.track_active(|s| s.bg(transparent_black()).width(px(SCROLLBAR_W)))
				.thumb(|s| s.bg(tokens.surface.border).width(px(SCROLLBAR_W)).inset(px(0.)).radius(px(0.)))
				.thumb_hover(|s| s.bg(tokens.surface.edge).width(px(SCROLLBAR_W)).inset(px(0.)).radius(px(0.))),
		);
}

/// The Kit's colors that follow the window's tint: its words, and the fill of its own pop-ups (the
/// date picker's calendar). Those draw no background inside themselves, so their fill is the
/// panel as seen over the page, opaque. In the calendar the chosen day is the lit tile as seen
/// there (never a solid white tile) in the words' full color, and today has no fill and its number
/// in the space's second ink (with no space too, so it is always told apart).
fn set_tinted(theme: &mut Theme, text: TextTiers, lit: Hsla, tint: Hsla, popover: Hsla) {
	theme.foreground = text.one;
	theme.muted_foreground = text.two;
	theme.popover_foreground = text.one;
	theme.tokens.switch_thumb = text.two.into();
	theme.scrollbar_thumb_hover = text.two;
	theme.tokens.scrollbar_thumb_hover = text.two.into();
	theme.popover = popover;
	theme.tokens.popover = popover.into();
	let chosen = tint::seen(lit, popover);
	theme.primary = chosen;
	theme.tokens.primary = chosen.into();
	theme.primary_foreground = text.max;
	theme.accent_foreground = tint::mix(gpui_kit::white(), tint, super::quiet::SPOT_SHARE);
}

/// Moves the Kit's tinted colors with the tint as it glides. Written in place: the frame being
/// drawn already reads them, and `Theme::update` would re-sync the Kit's base theme (and with it
/// the scroll bars `apply` sets) and ask every window for more frames. The Kit's text views take
/// their color from the box around them, so they follow without it.
pub(super) fn follow_tint(text: TextTiers, lit: Hsla, tint: Hsla, popover: Hsla, cx: &mut App) {
	set_tinted(Theme::global_mut(cx), text, lit, tint, popover);
}
