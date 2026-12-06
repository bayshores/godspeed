//! A writing row's trip from the middle of a fresh page (Ask's new chat, an unstarted lesson) to
//! the page's foot once the page starts: where the row stood in the middle is kept each frame, and
//! when the page starts, the row's rest at the foot is measured and it glides the difference.

use std::time::Duration;

use gpui_kit::{App, Bounds, Entity, Pixels, Window, px};

use super::{Travel, redraw_next_frame};
use super::moment::Moment;
use crate::look::moves::{Curve, Move};

#[derive(Clone, Copy, Default)]
pub(crate) struct RowGlide {
	/// The row stands in the page's middle.
	centered: bool,
	/// Where it stood there, on the last frame drawn.
	from: Option<f32>,
	/// The page started; the glide begins once the row's rest at the foot is measured.
	pending: bool,
	/// The distance, when it began, and how long it takes.
	active: Option<(f32, Moment, u64)>,
}

/// The row's glide kept under `key`, told whether the row stands `centered` this frame.
pub(crate) fn row_glide(key: &'static str, centered: bool, window: &mut Window, cx: &mut App) -> Entity<RowGlide> {
	let glide = window.use_keyed_state(key, cx, |_, _| RowGlide::default());
	glide.update(cx, |glide, _| {
		if centered {
			*glide = RowGlide { centered: true, from: glide.from, ..RowGlide::default() };
		} else if glide.centered {
			(glide.centered, glide.pending) = (false, true);
		}
	});
	glide
}

/// The glide's duration, 110 to 320 ms by the distance travelled.
pub(crate) fn glide_duration_ms(distance: f32) -> u64 {
	let share = (distance.abs() / 420.).clamp(0., 1.);
	(110. + share * 210.).round() as u64
}

/// How far the row still lies from its rest this frame: none at rest.
pub(crate) fn offset(glide: &Entity<RowGlide>, window: &mut Window, cx: &mut App) -> Pixels {
	let Some((dy, started, ms)) = glide.read(cx).active else { return px(0.) };
	let t = started.at(Move::ms(ms, Curve::Bezier(0.2, 0., 0., 1.)), Duration::ZERO, Travel::Place, window, cx);
	if t < 1. {
		return px(dy * (1. - t));
	}
	glide.update(cx, |glide, _| glide.active = None);
	px(0.)
}

/// For the centered row's holder: keeps where its child, the row, stands.
pub(crate) fn measure_from(glide: &Entity<RowGlide>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
	let glide = glide.clone();
	move |children, _, cx| {
		let Some(top) = children.first().map(|row| f32::from(row.origin.y)) else { return };
		if glide.read(cx).from != Some(top) {
			glide.update(cx, |glide, _| glide.from = Some(top));
		}
	}
}

/// For the holder of the row at the foot, drawn `offset` from its rest: once the page started, the
/// row's rest (its `row`th child) is measured and the glide begins, if the row moved.
pub(crate) fn measure_rest(glide: &Entity<RowGlide>, offset: Pixels, row: fn(&[Bounds<Pixels>]) -> Option<&Bounds<Pixels>>) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
	let glide = glide.clone();
	move |children, window, cx| {
		let Some(rest) = row(&children).map(|row| f32::from(row.origin.y - offset)) else { return };
		let (pending, from) = (glide.read(cx).pending, glide.read(cx).from);
		if let (true, Some(from)) = (pending, from) {
			let mut started = false;
			glide.update(cx, |glide, cx| {
				glide.pending = false;
				let dy = from - rest;
				if dy.abs() > 2. {
					glide.active = Some((dy, Moment::now(cx), glide_duration_ms(dy)));
					started = true;
				}
			});
			if started {
				redraw_next_frame(window);
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::glide_duration_ms;

	#[test]
	fn the_glide_takes_longer_the_farther_the_row_travels() {
		assert_eq!(glide_duration_ms(0.), 110);
		assert_eq!(glide_duration_ms(-210.), 215);
		assert_eq!(glide_duration_ms(-420.), 320);
		assert_eq!(glide_duration_ms(-900.), 320);
	}
}
