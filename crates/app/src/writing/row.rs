//! Rendering helpers for the writing box: the inline `=` calculator preview chip, and the input row.

use gpui_kit::component::{Size, h_flex};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, SharedString, TestSupportExt as _, Window, div, px};

use super::calc_parse::{CalcAnswer, CalcKind, Calculation};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::math::{Formula, Laid, Placement, lay_out, on_its_own_line};

/// The calculator preview chip's math size.
const CALC_SIZE: f32 = 15.;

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

/// Draws the inline `=` calculator chip; Tab or click inserts it.
pub(crate) fn draw_calc_preview(
	preview: Option<&CalcPreview>,
	on_keep: impl Fn(&mut Window, &mut App) + 'static,
	cx: &App,
) -> Option<AnyElement> {
	let preview = preview?;
	let tokens = &cx.look().tokens;
	let value_el: AnyElement = match &preview.laid {
		Some(laid) => on_its_own_line("calc-answer", Formula::new(laid.clone(), px(CALC_SIZE), tokens.text.one)),
		None => Words::new(preview.fallback.clone(), Role::Ui, tokens.text.one).named("lesson", "calc-ans").cut().into_any_element(),
	};
	let chip = Key::new(ctl("lesson", "calc-keep"), KeyKind::Tile)
		.h_auto()
		.min_h(tokens.size.key)
		.min_w_0()
		.max_w_full()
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

/// Draws the writing textarea, named `label` for VoiceOver. While a hint types, `typed` is drawn
/// where the field draws its hint, in the hint's look, unseen by VoiceOver, and the field's own
/// hint is empty, so what VoiceOver reads holds still.
pub(crate) fn draw_input_row(input: &Entity<TextareaState>, label: SharedString, typed: Option<SharedString>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let typed = typed.map(|shown| {
		div()
			.absolute()
			.top(Size::Medium.input_py())
			.left(Size::Medium.input_px())
			.whitespace_nowrap()
			.font_family(tokens.fonts.ui)
			.text_size(tokens.type_.body.size)
			.line_height(tokens.type_.body.line)
			.text_color(tokens.text.two)
			.child(shown)
	});
	div()
		.relative()
		.w_full()
		.child(
			Textarea::new(input)
				.aria_label(label)
				.appearance(false)
				.font_family(tokens.fonts.ui)
				.text_size(tokens.type_.body.size)
				.line_height(tokens.type_.body.line)
				.text_color(tokens.text.one),
		)
		.children(typed)
		.into_any_element()
}
