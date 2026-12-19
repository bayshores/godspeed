//! A scroll region's edge fades come in as a scroll leaves an edge and go out as it reaches one,
//! over several frames and never by more than a tenth of their strength in one, and a region at
//! rest asks for no frames.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Context, HeadlessAppContext, Hsla, Render, ScrollHandle, Window, black, div, point, px, size, white};

use super::pixels::{crop, keep_film, max_channel_diff, sample_pixel};
use super::scroll_glides::wheel;
use super::scroll_glides_lesson::scrolled_up_chat;
use super::{HEIGHT, frames_asked_at_rest, settle, step_frame};
use crate::headless;
use crate::kit::scroll_edges::{under_panel_fades, with_edge_fades};

/// Two scrolling regions of white blocks on black: one fading into the opaque black behind it, one
/// into a panel's glass.
struct Regions {
	surface: ScrollHandle,
	panel: ScrollHandle,
}

const SIDE: f32 = 160.;

impl Render for Regions {
	fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
		let region = |handle: &ScrollHandle| div().id("blocks").h(px(SIDE)).w(px(SIDE)).overflow_y_scroll().track_scroll(handle).child(div().w_full().h(px(900.)).bg(white()));
		let black: Hsla = black();
		let surface = with_edge_fades(region(&self.surface), &self.surface, black).h(px(SIDE)).w(px(SIDE + 12.));
		let panel = under_panel_fades(region(&self.panel), &self.panel).h(px(SIDE)).w(px(SIDE));
		v_flex().size_full().bg(black).gap(px(20.)).child(surface).child(panel)
	}
}

/// How light the top edge of each region is on the frame just drawn: the one fading into opaque
/// black, and the one fading into a panel's glass.
fn light(picture: &headless::Picture) -> (u8, u8) {
	let at = |y: f32| max_channel_diff(sample_pixel(picture, px(80.), px(y)), image::Rgba([0, 0, 0, 255]));
	(at(1.), at(SIDE + 20. + 1.))
}

/// How many of `levels` lie clear of both `a` and `b`, a tenth of the way between them or more: the
/// frames a fade between them is seen on.
fn between(levels: &[u8], (a, b): (u8, u8)) -> usize {
	let (low, high) = (u32::from(a.min(b)), u32::from(a.max(b)));
	let margin = (high - low) / 10;
	levels.iter().filter(|level| u32::from(**level) > low + margin && u32::from(**level) < high - margin).count()
}

/// The biggest change from one of `levels` to the next.
fn steepest(levels: &[u8]) -> u8 {
	levels.windows(2).map(|pair| pair[0].abs_diff(pair[1])).max().unwrap_or(0)
}

fn run(reduced: bool) {
	let mut cx = headless::context();
	cx.update(|cx| cx.set_reduce_motion(reduced));
	let (surface, panel) = (ScrollHandle::new(), ScrollHandle::new());
	let (window, _) = headless::open(&mut cx, size(px(240.), px(400.)), |_, cx| cx.new(|_| Regions { surface: surface.clone(), panel: panel.clone() }));
	settle(&mut cx, window);
	let at = if reduced { "under Reduce Motion" } else { "with motion" };
	let clear = light(&headless::capture(&mut cx, window));
	assert!(clear.0 > 240 && clear.1 > 240, "the top edges at the top of the scroll are not clear ({clear:?}, {at})");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a region asked for frames at rest ({at})");

	let mut stills = Vec::new();
	let mut film = |cx: &mut HeadlessAppContext, offset: f32| -> Vec<(u8, u8)> {
		surface.set_offset(point(px(0.), px(offset)));
		panel.set_offset(point(px(0.), px(offset)));
		(0..40)
			.map(|at| {
				step_frame(cx, window);
				let picture = headless::capture(cx, window);
				if at % 3 == 0 && at < 36 {
					stills.push(crop(&picture, gpui_kit::Bounds::new(gpui_kit::point(px(0.), px(0.)), size(px(240.), px(400.)))));
				}
				light(&picture)
			})
			.collect()
	};
	let away = film(&mut cx, -200.);
	let held = light(&headless::capture(&mut cx, window));
	assert!(held.0 < 60 && held.1 + 100 < clear.1, "a top edge does not fade once content is clipped above it ({held:?}, {at})");
	let back = film(&mut cx, 0.);
	for (name, pick) in [("fading into the surface", (|pair: (u8, u8)| pair.0) as fn((u8, u8)) -> u8), ("fading into the panel", |pair| pair.1)] {
		let (clear, held) = (pick(clear), pick(held));
		for (way, levels) in [("came in", away.iter().copied().map(pick).collect::<Vec<u8>>()), ("went out", back.iter().copied().map(pick).collect())] {
			let range = clear.abs_diff(held);
			let step = steepest(&levels);
			assert!(u32::from(step) * 10 <= u32::from(range) + 12, "the fade {name} {way} by {step} of {range} in one frame ({at})");
			let seen = between(&levels, (clear, held));
			assert!(seen >= if reduced { 4 } else { 7 }, "the fade {name} {way} over {seen} frames only ({at}): {levels:?}");
		}
	}
	let end = light(&headless::capture(&mut cx, window));
	assert!(end.0 > 240 && end.1 > 240, "a top edge did not clear on reaching the top ({end:?}, {at})");
	keep_film(&format!("scroll-edge-fades-{}", if reduced { "reduced" } else { "motion" }), &stills, 8);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a region back at its top asked for frames at rest ({at})");
}

#[test]
fn an_edge_fade_comes_in_and_goes_out_over_frames_and_asks_for_none_at_rest() {
	run(false);
	run(true);
}

/// How far the brightest and the dimmest pixel of the picture's row at `y` lie apart, the three
/// colors summed, from `left` to `right`: a row crossing letters is wide, a clear one narrow.
fn row_contrast(picture: &headless::Picture, (left, right): (f32, f32), y: f32) -> u32 {
	let sums: Vec<u32> = (left as i32..right as i32).map(|x| sample_pixel(picture, px(x as f32), px(y)).0.iter().take(3).map(|channel| u32::from(*channel)).sum()).collect();
	sums.iter().max().unwrap_or(&0) - sums.iter().min().unwrap_or(&0)
}

/// The reading column's foot dissolves letters before its edge, wherever the lines lie: on the
/// row at the edge no letter shows, however the column is scrolled.
#[test]
fn the_chat_columns_foot_fades_letters_out_and_never_cuts_them() {
	let (mut cx, window, _page, column) = scrolled_up_chat(HEIGHT, false, 2.);
	let bounds = column.bounds();
	let span = (f32::from(bounds.left()) + 40., f32::from(bounds.right()) - 40.);
	let mid = f32::from(bounds.center().y);
	let (mut whole, mut at_edge, mut near_edge) = (0, 0, 0);
	for _ in 0..12 {
		wheel(&mut cx, window, bounds.center(), 3.);
		settle(&mut cx, window);
		let picture = headless::capture(&mut cx, window);
		whole = whole.max(row_contrast(&picture, span, mid));
		at_edge = at_edge.max(row_contrast(&picture, span, f32::from(bounds.bottom()) - 1.));
		near_edge = near_edge.max(row_contrast(&picture, span, f32::from(bounds.bottom()) - 3.));
	}
	assert!(whole > 150, "the row in the middle of the column shows no letters ({whole})");
	assert!(at_edge * 10 <= whole, "letters still show on the row at the column's foot ({at_edge} of {whole})");
	assert!(near_edge * 10 <= whole, "letters still show a few pixels above the column's foot, a straight cut ({near_edge} of {whole})");
}
