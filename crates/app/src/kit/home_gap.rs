//! `v0.6.83` missing-deadline corner `.lh-popup` card (`gap-notice`): sits in its dedicated Frame
//! slot directly above `NoticeStack` so auto-dismissing notices never crowd or dismiss it. Uses
//! `tokens.bar.*` dark pop-up tones for high contrast on both dark Graphite and light Paper.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, Hsla, Pixels, SharedString, TestSupportExt as _, Window, canvas, div, fill, point, px, size};
use gs_core::spaces::space_gaps::Gap;

use super::keys::{Key, KeyKind};
use super::marks::square;
use super::pixel::{self, SHEET_STEP};
use super::words::{Role, Words};
use super::{ctl, reg};
use crate::frame::Frame;
use crate::look::ActiveLook as _;

/// Paints a crisp 2 px dashed outline inset inside its bounds (`.lh-dashed`), using pixel-snapped
/// quads so missing-deadline gap blocks and saving note pages never show blurry 1 px strokes.
pub(crate) fn dashed_outline(color: Hsla) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| paint_dashed_rect(bounds, 2., 6., 4., color, window),
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

fn paint_dashed_rect(bounds: Bounds<Pixels>, stroke: f32, dash: f32, gap: f32, color: Hsla, window: &mut Window) {
	let w = f32::from(bounds.size.width);
	let h = f32::from(bounds.size.height);
	if w < stroke * 2. || h < stroke * 2. || color.a <= 0. {
		return;
	}
	let step = dash + gap;
	let mut x = 0.0_f32;
	while x < w {
		let len = dash.min(w - x);
		let top = Bounds::new(bounds.origin + point(px(x), px(0.)), size(px(len), px(stroke)));
		let bot = Bounds::new(bounds.origin + point(px(x), px(h - stroke)), size(px(len), px(stroke)));
		window.paint_quad(fill(top, color));
		window.paint_quad(fill(bot, color));
		x += step;
	}
	let mut y = stroke + gap;
	let y_end = (h - stroke).max(stroke);
	while y < y_end {
		let len = dash.min(y_end - y);
		let left = Bounds::new(bounds.origin + point(px(0.), px(y)), size(px(stroke), px(len)));
		let right = Bounds::new(bounds.origin + point(px(w - stroke), px(y)), size(px(stroke), px(len)));
		window.paint_quad(fill(left, color));
		window.paint_quad(fill(right, color));
		y += step;
	}
}

/// What the corner card needs to draw one missing-deadline gap.
pub(crate) struct GapCardModel {
	pub(crate) frame: Entity<Frame>,
	pub(crate) gap: Gap,
	pub(crate) space_name: SharedString,
	pub(crate) space_color: usize,
	pub(crate) teacher: SharedString,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Maximum width of a floating corner card so it stays unobtrusive in the bottom-right corner.
const CORNER_WIDTH: f32 = 312.;

/// Draws the `.lh-popup` corner card for `model` inside `max_w`.
pub(crate) fn gap_card(model: GapCardModel, max_w: Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = &tokens.bar;
	let width = max_w.min(px(CORNER_WIDTH));
	let head = h_flex()
		.w_full()
		.min_w_0()
		.items_start()
		.gap(px(8.))
		.child(div().pt(px(5.)).flex_none().child(square(model.space_color, cx).size(px(10.))))
		.child(div().flex_1().min_w_0().child(Words::new(model.gap.title.clone(), Role::Section, bar.ink).named("gap-notice", "title").wraps()));
	let line = Words::new(model.gap.line.clone(), Role::Ui, bar.muted).named("gap-notice", "line").wraps();
	let error = model.error.clone().map(|err| Words::new(err, Role::Ui, bar.wrong).named("gap-notice", "error").wraps());
	let busy = model.busy;
	let main_key = if model.gap.close {
		let (frame, gap_key, space_id, space_name, color) =
			(model.frame.clone(), SharedString::from(model.gap.key.clone()), SharedString::from(model.gap.space_id.clone()), model.space_name.clone(), model.space_color);
		let mut key = Key::new(ctl("gap-notice", "close-space"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new("Close space", Role::Key, bar.fill).named("gap-notice", "close-space"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.close_space_from_gap(gap_key.clone(), space_id.clone(), space_name.clone(), color, cx)));
		}
		key
	} else {
		let (frame, key_id, space_name) = (model.frame.clone(), SharedString::from(model.gap.key.clone()), model.space_name.clone());
		let label = format!("Ask {}", model.teacher);
		let mut key = Key::new(ctl("gap-notice", "update"), KeyKind::Bar)
			.fill(bar.ink)
			.h(tokens.size.small_key)
			.px(px(12.))
			.child(Words::new(label, Role::Key, bar.fill).named("gap-notice", "update"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.ask_gap_update(key_id.clone(), space_name.clone(), cx)));
		}
		key
	};
	let answer_key = {
		let (frame, space_id, key_id) = (model.frame.clone(), SharedString::from(model.gap.space_id.clone()), SharedString::from(model.gap.key.clone()));
		let mut key = Key::new(ctl("gap-notice", "answer"), KeyKind::Bar)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new(model.gap.answer.clone(), Role::Key, bar.muted).named("gap-notice", "answer"));
		if busy {
			key = key.opacity(0.45);
		} else {
			key = key.on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.answer_gap(space_id.clone(), key_id.clone(), cx)));
		}
		key
	};
	let actions = h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(answer_key).child(main_key);
	let rim = (bar.rim != bar.fill).then_some(bar.rim);
	v_flex()
		.id(reg("gap-notice"))
		.relative()
		.w(width)
		.px(px(18.))
		.py(px(16.))
		.gap(px(8.))
		.occlude()
		.child(pixel::stepped_popup_backdrop(bar.fill, rim, [SHEET_STEP; 4]))
		.child(head)
		.child(line)
		.children(error)
		.child(actions)
		.test_support()
		.into_any_element()
}
