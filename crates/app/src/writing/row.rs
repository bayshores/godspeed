//! Rendering helpers for the lesson writing box: the live math preview band, the inline `=`
//! calculator preview chip, and the input row with its optional Attach (`+`) button.

use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, SharedString, TestSupportExt as _, Window, div, px};

use super::calc_parse::{CalcAnswer, CalcKind, Calculation};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::math::{Formula, Laid, Placement, lay_out};

/// The drawn math's size in the band.
const BAND_SIZE: f32 = 22.;
/// The calculator preview chip's math size.
const CALC_SIZE: f32 = 15.;
/// A drawing the source no longer makes, kept while it is not drawable.
const STALE: f32 = 0.4;

/// A worked-out inline calculator answer, laid out once so no frame lays it out again.
#[derive(Clone, Debug)]
pub(crate) struct CalcPreview {
	pub(crate) calc: Calculation,
	pub(crate) answer: CalcAnswer,
	pub(crate) caret: usize,
	pub(crate) laid: Option<Laid>,
	pub(crate) fallback: SharedString,
}

impl CalcPreview {
	pub(crate) fn new(calc: Calculation, answer: CalcAnswer, caret: usize) -> Self {
		let shown = if calc.kind == CalcKind::Solve {
			format!("\\to {}", answer.latex)
		} else {
			answer.latex.clone()
		};
		let laid = lay_out(&shown, Placement::Inline).ok();
		let fallback = match (calc.kind, &answer.plain) {
			(CalcKind::Solve, _) => SharedString::from(format!("→ {}", answer.latex)),
			(CalcKind::Value, Some(plain)) => SharedString::from(plain.clone()),
			(CalcKind::Value, None) => SharedString::from(answer.latex.clone()),
		};
		Self { calc, answer, caret, laid, fallback }
	}
}

/// Draws the `v0.6.83` inline `=` calculator chip in Literata/DotGothic16; Tab or click inserts it.
pub(crate) fn draw_calc_preview(
	preview: Option<&CalcPreview>,
	on_keep: impl Fn(&mut Window, &mut App) + 'static,
	cx: &App,
) -> Option<AnyElement> {
	let preview = preview?;
	let tokens = &cx.look().tokens;
	let value_el: AnyElement = match &preview.laid {
		Some(laid) => Formula::new(laid.clone(), px(CALC_SIZE), tokens.text.one).into_any_element(),
		None => Words::new(preview.fallback.clone(), Role::Ui, tokens.text.one).named("lesson", "calc-ans").into_any_element(),
	};
	let chip = Key::new(ctl("lesson", "calc-keep"), KeyKind::OnRaised)
		.h_auto()
		.min_h(px(28.))
		.px(px(10.))
		.py(px(4.))
		.gap(px(8.))
		.corner(tokens.radius.block)
		.tip("Keep the answer")
		.child(Words::new("=", Role::Count, tokens.text.three).named("lesson", "calc-eq"))
		.child(value_el)
		.child(Words::new("Tab", Role::Count, tokens.text.three).named("lesson", "calc-tab"))
		.on_click(move |_, window, cx| on_keep(window, cx));
	Some(
		h_flex()
			.id(reg("lesson:calc-preview"))
			.w_full()
			.items_center()
			.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
			.child(chip)
			.test_support()
			.into_any_element(),
	)
}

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
		let tokens = &cx.look().tokens;
		Key::new(ctl("lesson", "attach"), KeyKind::Plain)
			.size(tokens.size.bar_key)
			.justify_center()
			.tip("Add pictures or PDFs")
			.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two))
			.on_click(move |_, _, cx| on_attach(cx))
	});
	let tokens = &cx.look().tokens;
	let (face, size, line) = if math {
		(SharedString::from(tokens.fonts.mono), px(15.), px(22.))
	} else {
		(tokens.fonts.reading.clone(), tokens.type_.talk.size, tokens.type_.talk.line)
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
