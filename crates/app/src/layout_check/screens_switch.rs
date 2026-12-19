//! A switch turning on or off: its knob keeps clear contrast with its track on every frame, and its
//! "On" and "Off" cross as words do, never changing in one frame. Measured on the frames the window
//! asks for, at 120 a second.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Context, ElementId, HeadlessAppContext, Render, Window, div, px, size};

use crate::headless::{self, Picture};
use crate::kit::choice::switch;
use crate::look::derive_theme::contrast_ratio;

/// The least a knob and the track under it differ by in contrast, on any frame of the glide.
const CLEAR: f64 = 1.4;

struct Probe {
	checked: Rc<Cell<bool>>,
}

impl Render for Probe {
	fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
		div().size_full().p(px(20.)).flex().items_start().child(switch("probe", "switch", self.checked.get(), "Probe", Rc::new(|_, _, _| {}), window, cx))
	}
}

fn opened() -> (HeadlessAppContext, AnyWindowHandle, Rc<Cell<bool>>) {
	let mut cx = headless::context();
	let checked = Rc::new(Cell::new(false));
	let shared = checked.clone();
	let (window, _) = headless::open(&mut cx, size(px(200.), px(80.)), move |_, cx| cx.new(|_| Probe { checked: shared }));
	frame(&mut cx, window, 400_000);
	(cx, window, checked)
}

fn frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle, micros: u64) {
	cx.background_executor.advance_clock(Duration::from_micros(micros));
	cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
}

fn rgb(picture: &Picture, x: f32, y: f32) -> [f64; 3] {
	let pixel = picture.image.get_pixel((x * picture.scale) as u32, (y * picture.scale) as u32);
	[f64::from(pixel.0[0]) / 255., f64::from(pixel.0[1]) / 255., f64::from(pixel.0[2]) / 255.]
}

/// Settles the switch at `to`, then turns it the other way and reads, on every frame, the contrast
/// between the knob's middle and the track's fill beside it, where the knob is not.
fn contrasts(to: bool) -> Vec<f64> {
	let (mut cx, window, checked) = opened();
	settle_at(&mut cx, window, &checked, !to);
	let switch = cx.update_window(window, |_, window, _| window.find(crate::kit::ctl("probe", "switch")).bounds()).unwrap();
	// The track is the switch's right end, 44 points wide: a point 2.5 inside its edge is its fill.
	let (left, right) = (f32::from(switch.right()) - 44. + 2.5, f32::from(switch.right()) - 2.5);
	checked.set(to);
	let mut seen = vec![];
	for _ in 0..30 {
		frame(&mut cx, window, 8_333);
		let knob = cx.update_window(window, |_, window, _| window.find(ElementId::Name("switch-knob:probe:switch".into())).bounds()).unwrap();
		let picture = headless::capture(&mut cx, window);
		let beside = if f32::from(knob.right()) + 1.5 <= right { f32::from(knob.right()) + 1.5 } else { (f32::from(knob.left()) - 1.5).max(left) };
		seen.push(contrast_ratio(rgb(&picture, f32::from(knob.center().x), f32::from(knob.center().y)), rgb(&picture, beside, f32::from(knob.center().y))));
	}
	seen
}

/// Sets the switch to `to` and draws until it has come to rest.
fn settle_at(cx: &mut HeadlessAppContext, window: AnyWindowHandle, checked: &Cell<bool>, to: bool) {
	checked.set(to);
	for _ in 0..40 {
		frame(cx, window, 16_000);
	}
}

#[test]
fn the_knob_keeps_clear_contrast_with_the_track_on_every_frame_of_its_glide() {
	for to in [true, false] {
		let seen = contrasts(to);
		let least = seen.iter().copied().fold(f64::MAX, f64::min);
		assert!(least >= CLEAR, "turning {}, the knob and the track were down to a contrast of {least:.2}: {seen:?}", if to { "on" } else { "off" });
	}
}

/// How many frames of the turn change what the words' place shows.
fn word_changes(to: bool) -> usize {
	let (mut cx, window, checked) = opened();
	settle_at(&mut cx, window, &checked, !to);
	let place = cx.update_window(window, |_, window, _| window.find(ElementId::Name("reg:clip:probe:switch-state-slide".into())).bounds()).unwrap();
	let region = |picture: &Picture| -> Vec<u8> {
		let (left, top) = ((f32::from(place.left()) * picture.scale) as u32, (f32::from(place.top()) * picture.scale) as u32);
		let (width, height) = ((f32::from(place.size.width) * picture.scale) as u32, (f32::from(place.size.height) * picture.scale) as u32);
		(top..top + height).flat_map(|y| (left..left + width).flat_map(move |x| picture.image.get_pixel(x, y).0)).collect()
	};
	let mut last = region(&headless::capture(&mut cx, window));
	checked.set(to);
	let mut changes = 0;
	for _ in 0..40 {
		frame(&mut cx, window, 8_333);
		let now = region(&headless::capture(&mut cx, window));
		changes += usize::from(now != last);
		last = now;
	}
	changes
}

#[test]
fn the_on_and_off_words_cross_over_several_frames_and_never_change_in_one() {
	for to in [true, false] {
		let changes = word_changes(to);
		assert!(changes >= 6, "turning {}, the words changed on {changes} frames", if to { "on" } else { "off" });
	}
}
