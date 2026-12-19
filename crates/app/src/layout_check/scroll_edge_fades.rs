//! A scroll region's edge fades come in as a scroll leaves an edge and go out as it reaches one,
//! over several frames and never by more than a tenth of their strength in one, and a region at
//! rest asks for no frames.

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyWindowHandle, Context, HeadlessAppContext, Hsla, Render, ScrollHandle, Window, black, div, point, px, size, white};

use super::pixels::{crop, keep_film, max_channel_diff, picture_of, sample_pixel};
use super::{frames_asked_at_rest, settle, step_frame};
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

/// How light the top edge of the first region is on the frame just drawn.
fn top_edge(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> u8 {
	light(&picture_of(cx, window))
}

fn light(picture: &headless::Picture) -> u8 {
	max_channel_diff(sample_pixel(picture, px(80.), px(1.)), image::Rgba([0, 0, 0, 255]))
}

fn run(reduced: bool) {
	let mut cx = headless::context();
	cx.update(|cx| cx.set_reduce_motion(reduced));
	let (surface, panel) = (ScrollHandle::new(), ScrollHandle::new());
	let (window, _) = headless::open(&mut cx, size(px(240.), px(400.)), |_, cx| cx.new(|_| Regions { surface: surface.clone(), panel: panel.clone() }));
	settle(&mut cx, window);
	let at = if reduced { "under Reduce Motion" } else { "with motion" };
	assert!(top_edge(&mut cx, window) > 240, "the top edge at the top of the scroll is not clear ({at})");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a region asked for frames at rest ({at})");

	let mut stills = Vec::new();
	let mut film = |cx: &mut HeadlessAppContext, offset: f32| -> Vec<u8> {
		surface.set_offset(point(px(0.), px(offset)));
		panel.set_offset(point(px(0.), px(offset)));
		(0..40)
			.map(|at| {
				step_frame(cx, window);
				let picture = picture_of(cx, window);
				if at % 3 == 0 && at < 36 {
					stills.push(crop(&picture, gpui_kit::Bounds::new(gpui_kit::point(px(0.), px(0.)), size(px(240.), px(400.)))));
				}
				light(&picture)
			})
			.collect()
	};
	let away = film(&mut cx, -200.);
	let held = top_edge(&mut cx, window);
	assert!(held < 60, "the top edge does not fade once content is clipped above it ({held}, {at})");
	let range = away.first().copied().unwrap_or(0).abs_diff(held);
	let step = away.windows(2).map(|pair| pair[0].abs_diff(pair[1])).max().unwrap_or(0);
	assert!(u32::from(step) * 10 <= u32::from(range) + 12, "the fade came in by {step} of {range} in one frame ({at})");
	let mid = away.iter().filter(|level| u32::from(**level) * 10 > u32::from(held) + 10 && u32::from(**level) * 10 < u32::from(away[0]) * 9).count();
	assert!(mid >= if reduced { 4 } else { 7 }, "the fade came in over {mid} frames only ({at}): {away:?}");
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a region with its edge faded asked for frames at rest ({at})");

	let back = film(&mut cx, 0.);
	let (step, mid) = (
		back.windows(2).map(|pair| pair[0].abs_diff(pair[1])).max().unwrap_or(0),
		back.iter().filter(|level| u32::from(**level) * 10 > u32::from(held) * 10 / 9 + 10 && u32::from(**level) * 10 < 240 * 9).count(),
	);
	assert!(u32::from(step) * 10 <= u32::from(range) + 12, "the fade went out by {step} of {range} in one frame ({at})");
	assert!(mid >= if reduced { 4 } else { 7 }, "the fade went out over {mid} frames only ({at}): {back:?}");
	assert!(top_edge(&mut cx, window) > 240, "the top edge did not clear on reaching the top ({at})");
	keep_film(&format!("scroll-edge-fades-{}", if reduced { "reduced" } else { "motion" }), &stills, 8);
	assert_eq!(frames_asked_at_rest(&mut cx, window), 0, "a region back at its top asked for frames at rest ({at})");
}

#[test]
fn an_edge_fade_comes_in_and_goes_out_over_frames_and_asks_for_none_at_rest() {
	run(false);
	run(true);
}
