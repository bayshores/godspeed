//! Lesson Answer Box (`.lh-answer-box`, `globals.css:1263-1325`): framed `2px` stepped-corner box
//! around deeper blank fill (`--lh-blank`), smooth `110ms` frame transition (`34%` rest → `55%`
//! hover → `tokens.active_spot` focused), and GPU-native `checkerboard(active_spot, 1.)` shadow
//! sliding `(+4px, +4px)` out on focus and back under on blur.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Hsla, TestSupportExt as _, Window, canvas, checkerboard, div, fill, point, px, size};

use super::turn::TurnParts;
use crate::kit::keys;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::tokens::{Tokens, mix_oklab};
use crate::motion::{self, Travel};
use crate::pages::lesson::LessonPage;
use crate::pages::lesson_state::BoxAction;

/// Computes `(--lh-blank, --lh-frame)` for `.lh-answer-box` (`globals.css:1268-1302`).
pub(crate) fn answer_box_colors(tokens: &Tokens, hovered: bool, focused: bool) -> (Hsla, Hsla) {
	let wash = if tokens.is_light { gpui_kit::white() } else { gpui_kit::black() };
	let blank = mix_oklab(wash, tokens.surface.page, 0.24);
	let frame = if focused {
		tokens.active_spot
	} else if hovered {
		mix_oklab(tokens.text.one, tokens.surface.page, 0.55)
	} else {
		mix_oklab(tokens.text.one, tokens.surface.page, 0.34)
	};
	(blank, frame)
}

/// Paints `.lh-answer-box::after`: 2 px stepped-corner frame (`3px` outer step, `5px/2px` inner fill).
fn answer_box_frame_backdrop(blank: Hsla, frame: Hsla) -> AnyElement {
	canvas(
		|_, _, _| {},
		move |bounds, (), window, _| {
			let w = f32::from(bounds.size.width);
			let h = f32::from(bounds.size.height);
			if w <= 10. || h <= 10. {
				window.paint_quad(fill(bounds, blank));
				return;
			}
			let mut rect = |x: f32, y: f32, rw: f32, rh: f32, c: Hsla| {
				window.paint_quad(fill(Bounds::new(bounds.origin + point(px(x), px(y)), size(px(rw), px(rh))), c));
			};
			rect(3., 0., w - 6., h, frame);
			rect(0., 3., w, h - 6., frame);
			rect(5., 2., w - 10., h - 4., blank);
			rect(2., 5., w - 4., h - 10., blank);
		},
	)
	.absolute()
	.inset_0()
	.into_any_element()
}

/// The pinned `.lh-answer-box` writing row: framed `2px` stepped-corner blank with `110ms` hover/focus
/// frame easing and GPU checkerboard shadow sliding `(+4px, +4px)` out on focus.
pub(crate) fn well(parts: &TurnParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let hovered_state = window.use_keyed_state("lesson:answer-box-hover", cx, |_, _| false);
	let focus_handle = window.use_keyed_state("lesson:answer-box-focus", cx, |_, cx| cx.focus_handle().tab_stop(false)).read(cx).clone();
	let hovered = *hovered_state.read(cx);
	let focused = focus_handle.contains_focused(window, cx);
	let (blank, target_frame, spot, focus_mv) = {
		let look = cx.look();
		let (blank, frame) = answer_box_colors(&look.tokens, hovered, focused);
		(blank, frame, look.tokens.active_spot, look.moves.focus)
	};
	let (frame_color, shadow_t) = window.with_element_namespace(reg("lesson:well"), |window| {
		let frame = motion::to("answer-frame", target_frame, focus_mv, Travel::Tone, window, cx);
		let shadow = motion::to("answer-shadow", if focused { 1. } else { 0. }, focus_mv, Travel::Place, window, cx).clamp(0., 1.);
		(frame, shadow)
	});
	let shadow_el = (shadow_t > 0.01).then(|| {
		let shift = px(4. * shadow_t);
		div()
			.id("lesson:answer-shadow")
			.absolute()
			.top(shift)
			.left(shift)
			.right(px(4. - 4. * shadow_t))
			.bottom(px(4. - 4. * shadow_t))
			.bg(checkerboard(spot, 1.))
			.test_support()
	});

	let stop = parts.busy.then(|| {
		let page = parts.page.clone();
		keys::plain("lesson", "stop", "Stop", cx).on_click(move |_, _, cx| page.update(cx, LessonPage::stop))
	});
	let box_keys = parts.view.keys.iter().map(|key| {
		let thing = match key.action {
			BoxAction::Submit => "submit",
			BoxAction::Send if parts.busy => "send",
			BoxAction::Send => "ask",
		};
		let made = if key.bright && !parts.allow { keys::main("lesson", thing, key.label.clone(), cx) } else { keys::plain("lesson", thing, key.label.clone(), cx) };
		if key.off {
			return div().opacity(0.5).child(made).into_any_element();
		}
		let (page, action) = (parts.page.clone(), key.action);
		made.on_click(move |_, _, cx| page.update(cx, |page, cx| page.press(action, cx))).into_any_element()
	});
	let row = h_flex().w_full().gap(px(8.)).children(stop).child(div().flex_1()).children(box_keys);
	let hover_write = hovered_state.clone();
	let framed = v_flex()
		.id("lesson:answer-box-frame")
		.relative()
		.w_full()
		.p(px(12.))
		.gap(px(10.))
		.track_focus(&focus_handle)
		.on_hover(move |over, _, cx| {
			if *hover_write.read(cx) != *over {
				hover_write.update(cx, |h, cx| {
					*h = *over;
					cx.notify();
				});
			}
		})
		.child(answer_box_frame_backdrop(blank, frame_color))
		.child(div().id(ctl("lesson", "box")).w_full().child(parts.writing.clone()).test_support())
		.child(row);

	div()
		.id(reg("lesson:well"))
		.relative()
		.w_full()
		.flex_none()
		.pr(px(4.))
		.pb(px(4.))
		.children(shadow_el)
		.child(framed)
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::look::quiet;

	#[test]
	fn answer_box_frame_eases_through_rest_hover_and_active_spot() {
		let mut tokens = quiet::tokens();
		tokens.active_spot = tokens.spaces[0].spot;
		let (blank_rest, frame_rest) = answer_box_colors(&tokens, false, false);
		let (blank_hover, frame_hover) = answer_box_colors(&tokens, true, false);
		let (_, frame_focus) = answer_box_colors(&tokens, false, true);
		assert_eq!(blank_rest, blank_hover);
		assert_ne!(blank_rest, tokens.surface.page, "--lh-blank is deeper than bare page");
		assert_ne!(frame_rest, frame_hover, "hover brightens the answer box frame");
		assert_eq!(frame_focus, tokens.active_spot, "focus switches frame to active_spot");
	}
}
