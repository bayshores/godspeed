//! One line of words that fades out at the end of its box where the box cuts it, in place of a
//! "…". It is drawn whole up to its last `FADE` points, and there once in each of `STRIPS` strips,
//! each fainter than the one before, so it fades to nothing at the box's end. Masks and opacity
//! work on glass as on any fill, where a band of the fill's color painted over the words would not.

use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, ContentMask, Hsla, Pixels, SharedString, TextAlign, TextRun, Window, canvas, point, px};

use super::words::single_line_text;
use crate::motion::on_a_pixel;

/// How far before the box's end the words start to fade.
const FADE: f32 = 16.;
/// How many steps the fade takes.
const STRIPS: usize = 8;

/// `text` in `color`, in the words' style of the box it fills: whole where it fits, and fading out
/// at the box's end where the box cuts it. The box's own words are drawn clear, so they keep its
/// layout and this draws what shows.
pub(crate) fn fading(text: SharedString, color: Hsla) -> impl IntoElement {
	let text = if text.contains(['\r', '\n']) { SharedString::from(single_line_text(&text)) } else { text };
	canvas(
		|_, _, _| {},
		move |room: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
			if room.size.width <= px(0.) {
				return;
			}
			let style = window.text_style();
			let line_height = style.line_height_in_pixels(window.rem_size());
			let run = TextRun { color, ..style.to_run(text.len()) };
			let line = window.text_system().shape_line(text.clone(), style.font_size.to_pixels(window.rem_size()), &[run], None);
			let draw = |window: &mut Window, cx: &mut App| {
				if let Err(err) = line.paint(room.origin, line_height, TextAlign::Left, None, window, cx) {
					eprintln!("[words] a line that fades out at its end could not be drawn: {err:?}");
				}
			};
			if line.width <= room.size.width + px(0.5) {
				draw(window, cx);
				return;
			}
			// Snap interior edges to device pixels so no column is drawn twice or missed between two.
			let scale = window.scale_factor();
			let snap = |at: Pixels| on_a_pixel(at, scale);
			let from = snap((room.right() - px(FADE)).max(room.left())).clamp(room.left(), room.right());
			let step = (room.right() - from) / STRIPS as f32;
			let band = |left: Pixels, right: Pixels| ContentMask { bounds: Bounds::from_corners(point(left, room.top()), point(right, room.bottom())) };
			if from > room.left() {
				window.with_content_mask(Some(band(room.left(), from)), |window| draw(window, cx));
			}
			for at in 0..STRIPS {
				let left = if at == 0 { from } else { snap(from + step * at as f32).clamp(from, room.right()) };
				let right = if at + 1 == STRIPS { room.right() } else { snap(from + step * (at + 1) as f32).clamp(from, room.right()) };
				if right <= left {
					continue;
				}
				let shown = 1. - (at as f32 + 0.5) / STRIPS as f32;
				window.with_content_mask(Some(band(left, right)), |window| window.with_element_opacity(Some(shown), |window| draw(window, cx)));
			}
		},
	)
	.absolute()
	.top_0()
	.left_0()
	.size_full()
}
