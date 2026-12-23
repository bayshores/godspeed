//! Math as the learner types it into a box, drawn in a band above the box once typing pauses; the
//! band is not there until the first key, and the last drawing stays faint while the source cannot
//! be drawn.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, Subscription, Task, TestSupportExt as _, div, px};

use super::lay_out_typed;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::math::{Formula, Laid, on_its_own_line};

/// How long typing must pause before the drawing is redone, so it is not redone for every key.
const REDRAW_AFTER: Duration = Duration::from_millis(60);
/// The drawn math's size in the band.
const BAND_SIZE: f32 = 22.;
/// A drawing the source no longer makes, kept while it is not drawable.
const STALE: f32 = 0.4;

pub(crate) struct MathBand {
	input: Entity<TextareaState>,
	/// The drawing of the box's source; none until something drawable is typed.
	drawn: Option<Laid>,
	/// The source as it now stands cannot be drawn.
	undrawable: bool,
	redraw: Task<()>,
	_typing: Subscription,
}

impl MathBand {
	pub(crate) fn new(input: &Entity<TextareaState>, cx: &mut Context<Self>) -> Self {
		let _typing = cx.subscribe(input, |this, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				this.redraw_soon(cx);
			}
		});
		Self { input: input.clone(), drawn: None, undrawable: false, redraw: Task::ready(()), _typing }
	}

	fn redraw_soon(&mut self, cx: &mut Context<Self>) {
		self.redraw = cx.spawn(async move |this, cx| {
			cx.background_executor().timer(REDRAW_AFTER).await;
			let _ = this.update(cx, |this, cx| this.draw(true, cx));
		});
	}

	/// Draws what the box holds now, for words put in by code, which the box does not report as
	/// typed. Nothing of the last drawing is kept, since it was of other words.
	pub(crate) fn redraw_now(&mut self, cx: &mut Context<Self>) {
		self.redraw = Task::ready(());
		self.draw(false, cx);
	}

	/// Lays out the box's words. Words that cannot be drawn keep the last drawing faint only when
	/// `keep_last`, for typing that passes through a half-written formula.
	fn draw(&mut self, keep_last: bool, cx: &mut Context<Self>) {
		match lay_out_typed(&self.input.read(cx).value()) {
			None => (self.drawn, self.undrawable) = (None, false),
			Some(Ok(laid)) => (self.drawn, self.undrawable) = (Some(laid), false),
			Some(Err(_)) => {
				self.undrawable = true;
				if !keep_last {
					self.drawn = None;
				}
			}
		}
		cx.notify();
	}

	/// The band to draw above the box, if anything was drawn.
	pub(crate) fn band(&self, cx: &App) -> Option<AnyElement> {
		let laid = self.drawn.clone()?;
		let formula = Formula::new(laid, px(BAND_SIZE), cx.look().tokens.text.one);
		Some(div().id("math-band").min_h(px(56.)).flex().items_center().opacity(if self.undrawable { STALE } else { 1. }).child(on_its_own_line("math-band", formula)).test_support().into_any_element())
	}

	/// The line under the box while its source cannot be drawn.
	pub(crate) fn cannot(&self, cx: &App) -> Option<AnyElement> {
		self.undrawable.then(|| Words::new("Can't draw this yet.", Role::Ui, cx.look().tokens.text.three).named("lesson", "cannot-draw").into_any_element())
	}
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::component::input::Textarea;
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, HeadlessAppContext, Window, size};

	use super::*;
	use crate::headless;

	/// A window that draws the box, so typed keys reach it.
	struct Host(Entity<TextareaState>);

	impl Render for Host {
		fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
			Textarea::new(&self.0)
		}
	}

	fn drawn(cx: &mut HeadlessAppContext, band: &Entity<MathBand>) -> (bool, bool) {
		cx.run_until_parked();
		cx.update(|cx| {
			let band = band.read(cx);
			(band.drawn.is_some(), band.undrawable)
		})
	}

	/// A window with the box drawn and focused, and a band watching it.
	fn open(cx: &mut HeadlessAppContext) -> (AnyWindowHandle, Entity<TextareaState>, Entity<MathBand>) {
		let (window, host) = headless::open(cx, size(px(600.), px(400.)), |window, cx| {
			let input = cx.new(|cx| TextareaState::new(window, cx));
			cx.new(|_| Host(input))
		});
		let input = cx.update(|cx| host.read(cx).0.clone());
		let band = cx.update(|cx| cx.new(|cx| MathBand::new(&input, cx)));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			input.update(cx, |input, cx| input.focus(window, cx));
		})
		.unwrap();
		(window, input, band)
	}

	#[test]
	fn what_is_typed_is_drawn_once_typing_has_paused_for_60_ms_and_kept_faint_while_it_cannot_be() {
		let mut cx = headless::context();
		let (window, _, band) = open(&mut cx);
		assert_eq!(drawn(&mut cx, &band), (false, false), "no band before the first key");
		cx.update_window(window, |_, window, cx| window.input("\\frac{1}{2}", cx)).unwrap();
		cx.advance_clock(Duration::from_millis(50));
		assert_eq!(drawn(&mut cx, &band), (false, false));
		cx.advance_clock(Duration::from_millis(10));
		assert_eq!(drawn(&mut cx, &band), (true, false));
		cx.update_window(window, |_, window, cx| window.input("\\frac{", cx)).unwrap();
		cx.advance_clock(REDRAW_AFTER);
		assert_eq!(drawn(&mut cx, &band), (true, true), "the last drawing stays while the source cannot be drawn");
	}

	#[test]
	fn words_put_in_by_code_are_drawn_at_once_with_nothing_kept_of_the_last_drawing() {
		let mut cx = headless::context();
		let (window, input, band) = open(&mut cx);
		cx.update_window(window, |_, window, cx| window.input("\\frac{1}{2}", cx)).unwrap();
		cx.advance_clock(REDRAW_AFTER);
		assert_eq!(drawn(&mut cx, &band), (true, false));
		let put = |cx: &mut HeadlessAppContext, words: &'static str| {
			cx.update_window(window, |_, window, cx| {
				input.update(cx, |input, cx| input.set_value(words.to_owned(), window, cx));
				band.update(cx, MathBand::redraw_now);
			})
			.unwrap();
		};
		put(&mut cx, "");
		assert_eq!(drawn(&mut cx, &band), (false, false), "an emptied box keeps no drawing");
		put(&mut cx, "\\frac{");
		assert_eq!(drawn(&mut cx, &band), (false, true), "an undrawable draft shows no other words' drawing");
		put(&mut cx, "x^2");
		assert_eq!(drawn(&mut cx, &band), (true, false), "a restored draft is drawn without a key");
	}
}
