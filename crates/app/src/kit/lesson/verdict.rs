//! Shared glass-native verdict ink and chips for active choice plates, settled answered cards,
//! problem close cards, and "From earlier" review cards.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, px};

use crate::derive::lesson::Verdict;
use crate::kit::glass;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::glass::{Glass, Rim};
use crate::look::tint;
use crate::look::tokens::{Tokens, hex};

/// Keeps a verdict word above the 4.5 panel contrast floor on `surface` inside the lesson panel.
pub(super) fn verdict_ink(base: Hsla, surface: Hsla, tokens: &Tokens) -> Hsla {
	let on_panel = tint::over(surface, tokens.glass.panel.fill);
	ensure_contrast(base, &[on_panel], 4.6, tokens.page())
}

/// Glass-native verdict chip for settled answered cards and "From earlier" review cards.
pub(super) fn verdict_chip(verdict: Verdict, name: &str, opacity: f32, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (chip_glass, fg, glyph) = match verdict {
		Verdict::Right => {
			let g = Glass { radius: tokens.radius.block, ..tokens.glass.right };
			(g, verdict_ink(tokens.status.right, glass::as_drawn(g), tokens), Some((PixelGlyph::Check, 12.)))
		}
		Verdict::Partial => {
			let g = Glass {
				fill: hex(0x8c6d1f).opacity(0.38),
				rim: Some(Rim { top: tokens.status.soon.opacity(0.48), bottom: tokens.status.soon.opacity(0.16) }),
				radius: tokens.radius.block,
				..tokens.glass.right
			};
			(g, verdict_ink(tokens.status.soon, glass::as_drawn(g), tokens), None)
		}
		Verdict::Wrong => {
			let g = Glass { radius: tokens.radius.block, ..tokens.glass.wrong };
			(g, verdict_ink(tokens.error_ink(), glass::as_drawn(g), tokens), Some((PixelGlyph::Close, 11.)))
		}
		Verdict::DidntKnow | Verdict::Skipped => {
			let g = Glass { fill: tokens.surface.selected, rim: None, radius: tokens.radius.block, ..tokens.glass.card };
			(g, verdict_ink(tokens.text.two, tokens.surface.selected, tokens), None)
		}
	};
	chip_shell(chip_glass, fg, glyph, verdict.word(), name, opacity, cx)
}

/// Glass-native outcome chip for a concluded homework or practice problem card.
pub(super) fn outcome_chip(label: &'static str, solved: bool, name: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (chip_glass, fg, glyph) = if solved {
		let g = Glass { radius: tokens.radius.block, ..tokens.glass.right };
		(g, verdict_ink(tokens.status.right, glass::as_drawn(g), tokens), Some((PixelGlyph::Check, 12.)))
	} else {
		let g = Glass { fill: tokens.surface.selected, rim: None, radius: tokens.radius.block, ..tokens.glass.card };
		(g, verdict_ink(tokens.text.two, tokens.surface.selected, tokens), None)
	};
	chip_shell(chip_glass, fg, glyph, label, name, 1., cx)
}

fn chip_shell(chip_glass: Glass, fg: Hsla, glyph: Option<(PixelGlyph, f32)>, label: &'static str, name: &str, opacity: f32, cx: &App) -> AnyElement {
	h_flex()
		.relative()
		.flex_none()
		.h(cx.look().tokens.size.chip)
		.px(px(8.))
		.gap(px(6.))
		.opacity(opacity)
		.items_center()
		.child(glass::backdrop(chip_glass))
		.children(glyph.map(|(g, sz)| PixelIcon::new(g).size(px(sz)).color(fg)))
		.child(Words::new(label, Role::Small, fg).named("lesson", name).medium())
		.into_any_element()
}
