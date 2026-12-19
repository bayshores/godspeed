//! A growing slot (Find, growing out of its key into its field) on its way back to its narrow form.
//! It keeps drawing the wider form, at the width it had, while that form fades out where it stands,
//! and only then does its room shut, so no letter of the wider form is ever cut while it shows. The
//! fade has one clock, here: the owner holds the width while `WayBack::kept` is above 0, and the
//! drawer is given the same share in `Way::fade`, so the two cannot disagree about when the fade is
//! over.

use std::time::Duration;

use gpui_kit::{App, ElementId, Window};

use super::moment::Moment;
use super::{SlotDraw, Travel, to};
use crate::look::moves::{Curve, Move};

/// How long the wider form fades out: even, so no frame at 120 a second changes it by more than a
/// tenth. Under Reduce Motion the part is back at once.
const FADE: Move = Move::ms(90, Curve::Linear);

/// What a growing part's drawer is given while its room travels or holds: its width on screen, and
/// while it is on its way back, how much of the wider form is still kept (1 as it sets out, 0 once
/// faded).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Way {
	pub(crate) width: f32,
	pub(crate) fade: Option<f32>,
}

/// A part on its way back: the wider form it draws until it is back, and when it set out.
struct Back {
	draw: SlotDraw,
	since: Moment,
}

/// A growing slot's state: whether it is in its wider form, and while it shrinks back, the wider
/// form it keeps drawing until its room has closed.
pub(crate) struct WayBack {
	grown: bool,
	back: Option<Back>,
}

impl WayBack {
	pub(crate) fn new(grown: bool) -> WayBack {
		WayBack { grown, back: None }
	}

	/// Updates whether the slot is in its wider form, keeping `previous` to draw while it fades and
	/// shrinks back.
	pub(crate) fn take(&mut self, grown: bool, previous: &SlotDraw, cx: &App) {
		if self.grown && !grown {
			self.back = Some(Back { draw: previous.clone(), since: Moment::now(cx) });
		} else if grown {
			self.back = None;
		}
		self.grown = grown;
	}

	/// How much of the wider form is still kept on its way back, from 1 down to 0, or `None` when
	/// not shrinking back. Under Reduce Motion it is `Some(0.)` at once.
	pub(crate) fn kept(&self, window: &mut Window, cx: &App) -> Option<f32> {
		self.back.as_ref().map(|back| {
			if cx.reduce_motion() {
				0.
			} else {
				1. - back.since.at(FADE, Duration::ZERO, Travel::Tone, window, cx)
			}
		})
	}

	/// Whether the slot is on its way back to its narrow form.
	pub(crate) fn shrinking(&self) -> bool {
		self.back.is_some()
	}

	/// Ends the way back once the slot's width has settled at its narrow target.
	pub(crate) fn finish(&mut self) {
		self.back = None;
	}

	/// The drawer to use this frame: the wider form while shrinking back, or `current` otherwise.
	pub(crate) fn draw<'a>(&'a self, current: &'a SlotDraw) -> &'a SlotDraw {
		self.back.as_ref().map_or(current, |back| &back.draw)
	}
}

/// Opacity for a growing drawer whose closing fade is driven by `WayBack` (`fade`). While `fade`
/// is `Some(kept)`, the drawer follows `from * kept` directly on `WayBack`'s clock while keeping
/// the transition state `id` synced at that exact share (`Move::NONE`), so reopening mid-fade
/// resumes smoothly on `mv` from where it stood instead of snapping to 0 or 1.
pub(crate) fn tone(id: &str, fade: Option<f32>, target: f32, mv: Move, window: &mut Window, cx: &mut App) -> f32 {
	let from = window.use_keyed_state(ElementId::Name(format!("{id}:from").into()), cx, |_, _| target);
	match fade {
		Some(kept) => {
			let drawn = (*from.read(cx) * kept).clamp(0., 1.);
			to(id.to_owned(), drawn, Move::NONE, Travel::Tone, window, cx).clamp(0., 1.)
		}
		None => {
			let drawn = to(id.to_owned(), target, mv, Travel::Tone, window, cx).clamp(0., 1.);
			from.update(cx, |from, _| *from = drawn);
			drawn
		}
	}
}

#[cfg(test)]
mod tests {
	use std::rc::Rc;

	use gpui_kit::prelude::*;
	use gpui_kit::{Context, IntoElement, Render, TestAppContext, div};

	use super::*;

	fn stub(tag: &'static str) -> SlotDraw {
		Rc::new(move |_, _, _| div().id(tag).into_any_element())
	}

	struct Probe {
		way: WayBack,
		kept: Option<f32>,
	}

	impl Render for Probe {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			self.kept = self.way.kept(window, cx);
			div()
		}
	}

	fn draw(cx: &mut gpui_kit::VisualTestContext) -> usize {
		// Drain frames asked for before now so we count only this draw's.
		cx.update(|window, cx| window.simulate_next_frame(cx));
		cx.update(|window, cx| {
			window.refresh();
			window.draw(cx).clear(cx);
			window.simulate_next_frame(cx)
		})
	}

	#[gpui_kit::test]
	fn shrinking_holds_fade_from_one_to_zero_then_stops_asking_for_frames(cx: &mut TestAppContext) {
		let wide = stub("wide");
		let narrow = stub("narrow");
		let (view, cx) = cx.add_window_view(|_, _| Probe { way: WayBack::new(true), kept: None });
		assert_eq!(draw(cx), 0);
		assert_eq!(view.read_with(cx, |probe, _| probe.kept), None);

		view.update(cx, |probe, cx| probe.way.take(false, &wide, cx));
		assert!(view.read_with(cx, |probe, _| probe.way.shrinking()));
		let drawn = view.read_with(cx, |probe, _| probe.way.draw(&narrow).clone());
		assert!(Rc::ptr_eq(&drawn, &wide));

		let asked = draw(cx);
		assert!(asked > 0, "beginning the fade should ask for the next frame");
		assert_eq!(view.read_with(cx, |probe, _| probe.kept), Some(1.));

		cx.executor().advance_clock(Duration::from_millis(45));
		let asked = draw(cx);
		let mid = view.read_with(cx, |probe, _| probe.kept).expect("still fading");
		assert!(asked > 0 && (mid - 0.5).abs() < 0.02, "halfway kept was {mid} with {asked} frames asked");

		cx.executor().advance_clock(Duration::from_millis(50));
		let asked = draw(cx);
		assert_eq!(view.read_with(cx, |probe, _| probe.kept), Some(0.));
		assert_eq!(asked, 0, "after the fade ends, kept asks for no more frames");

		view.update(cx, |probe, _| probe.way.finish());
		assert!(!view.read_with(cx, |probe, _| probe.way.shrinking()));
		let drawn = view.read_with(cx, |probe, _| probe.way.draw(&narrow).clone());
		assert!(Rc::ptr_eq(&drawn, &narrow));
	}

	#[gpui_kit::test]
	fn reopening_mid_shrink_cancels_the_way_back(cx: &mut TestAppContext) {
		let wide = stub("wide");
		let narrow = stub("narrow");
		let (view, cx) = cx.add_window_view(|_, _| Probe { way: WayBack::new(true), kept: None });
		view.update(cx, |probe, cx| probe.way.take(false, &wide, cx));
		draw(cx);
		cx.executor().advance_clock(Duration::from_millis(30));
		view.update(cx, |probe, cx| probe.way.take(true, &narrow, cx));
		assert!(!view.read_with(cx, |probe, _| probe.way.shrinking()));
		assert_eq!(draw(cx), 0);
		assert_eq!(view.read_with(cx, |probe, _| probe.kept), None);
	}

	#[gpui_kit::test]
	fn under_reduce_motion_kept_is_zero_at_once(cx: &mut TestAppContext) {
		cx.update(|cx| cx.set_reduce_motion(true));
		let wide = stub("wide");
		let (view, cx) = cx.add_window_view(|_, _| Probe { way: WayBack::new(true), kept: None });
		view.update(cx, |probe, cx| probe.way.take(false, &wide, cx));
		let asked = draw(cx);
		assert_eq!(view.read_with(cx, |probe, _| probe.kept), Some(0.));
		assert_eq!(asked, 0);
	}

	struct ToneProbe {
		way: WayBack,
		target: f32,
		mv: Move,
		tone: f32,
	}

	impl Render for ToneProbe {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let fade = self.way.kept(window, cx);
			self.tone = tone("test:find-tone", fade, self.target, self.mv, window, cx);
			div()
		}
	}

	#[gpui_kit::test]
	fn reopening_mid_fade_resumes_tone_from_drawn_share_without_jumping(cx: &mut TestAppContext) {
		let wide = stub("wide");
		let narrow = stub("narrow");
		let open_mv = Move::ms(240, Curve::Linear);
		let (view, cx) = cx.add_window_view(|_, _| ToneProbe { way: WayBack::new(true), target: 1., mv: open_mv, tone: 0. });
		draw(cx);
		assert_eq!(view.read_with(cx, |probe, _| probe.tone), 1.);

		// Close and advance halfway through the 90 ms fade (~0.5 opacity).
		view.update(cx, |probe, cx| probe.way.take(false, &wide, cx));
		draw(cx);
		cx.executor().advance_clock(Duration::from_millis(45));
		draw(cx);
		let at_mid = view.read_with(cx, |probe, _| probe.tone);
		assert!((at_mid - 0.5).abs() < 0.02, "mid-fade tone was {at_mid}");

		// Reopen immediately while held: tone must stay at ~0.5 on frame 0 and rise smoothly to 1.
		view.update(cx, |probe, cx| probe.way.take(true, &narrow, cx));
		draw(cx);
		let on_reopen = view.read_with(cx, |probe, _| probe.tone);
		assert!((on_reopen - at_mid).abs() < 0.02, "reopening jumped tone from {at_mid} to {on_reopen}");

		cx.executor().advance_clock(Duration::from_millis(120));
		draw(cx);
		let climbing = view.read_with(cx, |probe, _| probe.tone);
		assert!(climbing > at_mid + 0.15 && climbing < 0.9, "reopened tone was {climbing}, expected halfway from {at_mid} to 1");

		// A second close mid-reopen starts from `climbing`, never flashing up to 1.
		view.update(cx, |probe, cx| probe.way.take(false, &wide, cx));
		draw(cx);
		let on_second_close = view.read_with(cx, |probe, _| probe.tone);
		assert!((on_second_close - climbing).abs() < 0.02, "second close jumped tone from {climbing} to {on_second_close}");

		cx.executor().advance_clock(Duration::from_millis(95));
		draw(cx);
		assert_eq!(view.read_with(cx, |probe, _| probe.tone), 0.);
	}
}
