//! The open tab's lit glass, the one lit thing in the bar. It glides to a newly opened tab on the
//! Zen spring, its left and right edges each a spring, so neither edge ever turns back or passes
//! the tab it goes to. While it glides it is drawn on its own over the tab row; at rest it is part
//! of its tab.

use gpui_kit::{AnyElement, App, Pixels, px};

use crate::kit::glass;
use crate::look::ActiveLook as _;
use crate::motion::on_a_pixel;
use crate::motion::spring::{Channel, Spring};

/// Closer than this, in points, the glass is at rest: the last step is under a pixel.
const REST: f64 = 0.5;

/// The lit glass: the stage-one lit tile, with the open space's color at 5% (`TRACE`).
pub(super) fn lit_glass(cx: &App) -> AnyElement {
	glass::backdrop(cx.look().tokens.glass.lit)
}

/// The lit glass's place along the row, from the row's start.
#[derive(Clone, Debug)]
pub(super) struct Glide {
	left: Channel,
	right: Channel,
	/// Where the last glide's center set out from, for how far along it is.
	from: f64,
}

/// The lit glass at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LitNow {
	pub(super) left: f64,
	pub(super) right: f64,
	/// Still gliding; while so it is drawn on its own.
	pub(super) moving: bool,
	/// How far along the glide is, 0 to 1; 1 at rest.
	pub(super) along: f32,
}

impl Glide {
	/// At rest on the tab from `left`, `width` wide.
	pub(super) fn at(left: f64, width: f64, now: f64) -> Self {
		let right = left + width;
		Self { left: Channel::at(left, REST, now), right: Channel::at(right, REST, now), from: (left + right) / 2. }
	}

	/// Sends it to the tab from `left`, `width` wide: on `spring`, or there at once with none.
	pub(super) fn go(&mut self, left: f64, width: f64, spring: Option<Spring>, now: f64) {
		let right = left + width;
		let target_center = (left + right) / 2.;
		let current_target_center = (self.left.target() + self.right.target()) / 2.;
		if target_center != current_target_center {
			self.from = (self.left.advance(now) + self.right.advance(now)) / 2.;
		}
		self.left.to(left, spring, now);
		self.right.to(right, spring, now);
	}

	/// Whether the glass is still gliding to a tab.
	pub(super) fn moving(&self) -> bool {
		self.left.moving() || self.right.moving()
	}

	pub(super) fn advance(&mut self, now: f64) -> LitNow {
		let (left, right) = (self.left.advance(now), self.right.advance(now));
		let moving = self.left.moving() || self.right.moving();
		let center = (left + right) / 2.;
		let target_center = (self.left.target() + self.right.target()) / 2.;
		let span = target_center - self.from;
		let along = if !moving || span.abs() < REST { 1. } else { ((center - self.from) / span).clamp(0., 1.) as f32 };
		LitNow { left, right, moving, along }
	}
}

impl LitNow {
	/// Its span as left edge and width, in points, with each edge on a whole pixel at `scale`.
	pub(super) fn span(self, scale: f32) -> (Pixels, Pixels) {
		let (left, right) = (on_a_pixel(px(self.left as f32), scale), on_a_pixel(px(self.right as f32), scale));
		(left, right - left)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::motion::spring::ZEN;

	#[test]
	fn a_glide_moves_each_edge_one_way_never_past_its_tab_and_rests_within_six_tenths_of_a_second() {
		for (from_l, from_w, to_l, to_w) in [(100., 80., 400., 120.), (0., 416., 581., 150.), (100., 76., 152., 330.)] {
			let mut lit = Glide::at(from_l, from_w, 0.);
			lit.go(to_l, to_w, Some(ZEN), 0.);
			let frames: Vec<LitNow> = (1..=72).map(|i| lit.advance(f64::from(i) / 120.)).collect();
			assert!(frames.windows(2).all(|w| w[1].left >= w[0].left && w[1].right >= w[0].right), "each edge moves one way ({from_l}, {from_w}) -> ({to_l}, {to_w})");
			assert!(frames.iter().all(|f| f.left <= to_l && f.right <= to_l + to_w), "never past the tab");
			let last = frames[frames.len() - 1];
			assert!(!last.moving && last.along == 1.);
			assert!((last.left - to_l).abs() < 0.1 && (last.right - (to_l + to_w)).abs() < 0.1, "{last:?}");
		}
	}

	#[test]
	fn neither_drawn_edge_steps_back_a_pixel_on_the_way() {
		// The window rounds a box's left edge and its width each to a whole pixel, two to a point here.
		let right_edges = |to: f64, span: fn(LitNow) -> (Pixels, Pixels)| {
			let mut lit = Glide::at(135., 412., 0.);
			lit.go(665. + to, 158.4, Some(ZEN), 0.);
			(1..=72).map(|i| span(lit.advance(f64::from(i) / 120.))).map(|(left, width)| (left * 2.).round() + (width * 2.).round()).collect::<Vec<_>>()
		};
		let steps_back = |span| (0..8).any(|eighths| right_edges(f64::from(eighths) / 8., span).windows(2).any(|w| w[1] < w[0]));
		assert!(steps_back(|now| (px(now.left as f32), px((now.right - now.left) as f32))), "these ways would show the fault");
		assert!(!steps_back(|now| now.span(2.)));
	}

	#[test]
	fn under_reduce_motion_it_is_there_at_once() {
		let mut lit = Glide::at(100., 80., 0.);
		lit.go(400., 120., None, 0.);
		assert_eq!(lit.advance(1. / 120.), LitNow { left: 400., right: 520., moving: false, along: 1. });
	}
}
