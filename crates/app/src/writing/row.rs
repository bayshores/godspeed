//! Rendering helpers for the lesson writing box: the live math preview band and the input row
//! with its optional Attach (`+`) button.

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, div, px};

use crate::kit::keys;
use crate::look::ActiveLook as _;
use crate::math::{Formula, Laid};

/// The drawn math's size in the band.
const BAND_SIZE: f32 = 22.;
/// A drawing the source no longer makes, kept while it is not drawable.
const STALE: f32 = 0.4;

/// Draws the live math preview band above the writing input when `math` is active and a laid-out
/// formula is available.
pub(crate) fn draw_math_band(laid: Option<Laid>, math: bool, undrawable: bool, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let laid = laid.filter(|_| math)?;
	let formula = Formula::new(laid, px(BAND_SIZE), tokens.text.one);
	let drawing = div()
		.id("writing-band")
		.min_h(px(56.))
		.flex()
		.items_center()
		.opacity(if undrawable { STALE } else { 1. })
		.child(formula)
		.test_support();
	Some(drawing.into_any_element())
}

/// Draws the writing textarea paired with the optional compact `+` Attach button at its trailing
/// edge so sequential Tab traversal visits the textarea first and the button second.
pub(crate) fn draw_input_row(
	input: &Entity<TextareaState>,
	math: bool,
	attach_allowed: bool,
	on_attach: impl Fn(&mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let attach_btn = attach_allowed.then(|| {
		keys::icon("lesson", "attach", IconName::Plus, "Add pictures or PDFs", cx).on_click(move |_, _, cx| on_attach(cx))
	});
	let tokens = &cx.look().tokens;
	let (face, size, line) = if math {
		(tokens.fonts.mono, px(15.), px(22.))
	} else {
		(tokens.fonts.ui, tokens.type_.talk.size, tokens.type_.talk.line)
	};
	h_flex()
		.w_full()
		.items_end()
		.gap(px(6.))
		.child(
			div().flex_1().min_w_0().child(
				Textarea::new(input)
					.appearance(false)
					.font_family(face)
					.text_size(size)
					.line_height(line)
					.text_color(if math { tokens.text.two } else { tokens.text.one }),
			),
		)
		.children(attach_btn)
		.into_any_element()
}
