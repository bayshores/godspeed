//! A swap: when what a place shows becomes another thing, the old one fades out, then the new one
//! fades in as it travels into place. The page area swaps when the place changes, and Home's
//! starter rows when the next thing changes.

use std::time::Duration;

use gpui_kit::{App, Pixels, Window, px};

use super::moment::Moment;
use super::{Travel, under_reduced_motion};
use crate::look::moves::SwapMoves;

/// What is shown and, while a swap runs, what it replaced and when the swap began.
pub(crate) struct Swap<T> {
	shown: T,
	left: Option<(T, Moment)>,
}

/// What a swap draws on one frame: the content, how opaque, how far from its place it still is
/// across and down, and whether the outgoing content is still leaving.
pub(crate) struct Drawn<T> {
	pub(crate) content: T,
	pub(crate) opacity: f32,
	pub(crate) off: (Pixels, Pixels),
	/// True while fading out the previous content; callers wrap leaving views in `motion::inert`.
	pub(crate) leaving: bool,
}

impl<T: Clone> Swap<T> {
	pub(crate) fn new(shown: T) -> Swap<T> {
		Swap { shown, left: None }
	}

	pub(crate) fn shown(&self) -> &T {
		&self.shown
	}

	/// Swaps to `next`, another thing than the one shown.
	pub(crate) fn swap_to(&mut self, next: T, cx: &App) {
		self.left = Some((std::mem::replace(&mut self.shown, next), Moment::now(cx)));
	}

	/// Shows `next` in place of the shown one, as a newer state of the same thing.
	pub(crate) fn renew(&mut self, next: T) {
		self.shown = next;
	}

	/// The content to draw now with `moves`: the one left while it fades out, then the shown one
	/// fading in on its way into place.
	pub(crate) fn drawn(&mut self, moves: SwapMoves, window: &mut Window, cx: &App) -> Drawn<T> {
		let Some((left, began)) = &self.left else {
			return Drawn { content: self.shown.clone(), opacity: 1., off: (px(0.), px(0.)), leaving: false };
		};
		let out = began.at(moves.leave, Duration::ZERO, Travel::Tone, window, cx);
		if out < 1. {
			return Drawn { content: left.clone(), opacity: 1. - out, off: (px(0.), px(0.)), leaving: true };
		}
		// The new one starts once the old one has gone, reduced motion or not.
		let entered = began.after(under_reduced_motion(moves.leave, Travel::Tone, cx).length);
		let fade = entered.at(moves.enter, Duration::ZERO, Travel::Tone, window, cx);
		let travel = entered.at(moves.enter, Duration::ZERO, Travel::Place, window, cx);
		if fade >= 1. && travel >= 1. {
			self.left = None;
		}
		let (across, down) = moves.from;
		Drawn { content: self.shown.clone(), opacity: fade, off: (across * (1. - travel), down * (1. - travel)), leaving: false }
	}
}

#[cfg(test)]
mod tests {
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;
	use crate::look::quiet;

	struct Swapping {
		swap: Swap<u8>,
		drawn: (u8, f32, bool),
	}

	impl Render for Swapping {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let drawn = self.swap.drawn(quiet::moves().page, window, cx);
			self.drawn = (drawn.content, drawn.opacity, drawn.leaving);
			div()
		}
	}

	#[gpui_kit::test]
	fn under_reduced_motion_the_new_content_starts_clear_once_the_old_has_gone(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_reduce_motion(true));
		let (view, cx) = cx.add_window_view(|_, _| Swapping { swap: Swap::new(1), drawn: (0, 0., false) });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		draw(cx);
		view.update(cx, |swapping, cx| swapping.swap.swap_to(2, cx));
		let leave = cx.update(|_, cx| under_reduced_motion(quiet::moves().page.leave, Travel::Tone, cx).length);
		cx.executor().advance_clock(leave + Duration::from_millis(1));
		draw(cx);
		let (content, opacity, leaving) = cx.update(|_, cx| view.read(cx).drawn);
		assert!(content == 2 && opacity < 0.05 && !leaving, "the new content is at {opacity} (leaving={leaving}) as it comes in");
	}

	#[gpui_kit::test]
	fn leaving_is_true_only_during_the_outgoing_leave_half(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_reduce_motion(false));
		let (view, cx) = cx.add_window_view(|_, _| Swapping { swap: Swap::new(1), drawn: (0, 0., false) });
		let draw = |cx: &mut gpui_kit::VisualTestContext| {
			cx.update(|window, cx| {
				window.refresh();
				window.draw(cx).clear(cx);
			});
		};
		draw(cx);
		let (c0, op0, leave0) = cx.update(|_, cx| view.read(cx).drawn);
		assert_eq!((c0, op0, leave0), (1, 1., false));

		view.update(cx, |swapping, cx| swapping.swap.swap_to(2, cx));
		cx.executor().advance_clock(Duration::from_millis(55));
		draw(cx);
		let (c1, op1, leave1) = cx.update(|_, cx| view.read(cx).drawn);
		assert!(c1 == 1 && leave1 && op1 > 0. && op1 < 1., "expected outgoing content 1 with leaving=true, got ({c1}, {op1}, {leave1})");

		cx.executor().advance_clock(Duration::from_millis(75));
		draw(cx);
		let (c2, op2, leave2) = cx.update(|_, cx| view.read(cx).drawn);
		assert!(c2 == 2 && !leave2 && op2 > 0. && op2 < 1., "expected incoming content 2 with leaving=false, got ({c2}, {op2}, {leave2})");

		cx.executor().advance_clock(Duration::from_millis(200));
		draw(cx);
		let (c3, op3, leave3) = cx.update(|_, cx| view.read(cx).drawn);
		assert!(c3 == 2 && !leave3 && (op3 - 1.).abs() < 0.001, "expected settled content 2, got ({c3}, {op3}, {leave3})");
	}
}
