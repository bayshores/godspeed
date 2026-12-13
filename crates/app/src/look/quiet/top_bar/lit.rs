//! The open tab's lit glass, the one lit thing in the bar. It glides to a newly opened tab on the
//! Zen spring, its center and width each a spring, so it never passes the tab it goes to. While it
//! glides it is drawn on its own over the tab row; at rest it is part of its tab.

use gpui_kit::{AnyElement, App, Pixels, px};

use crate::kit::glass;
use crate::look::ActiveLook as _;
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
	center: Channel,
	width: Channel,
	/// Where the last glide set out from, for how far along it is.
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
		let center = left + width / 2.;
		Self { center: Channel::at(center, REST, now), width: Channel::at(width, REST, now), from: center }
	}

	/// Sends it to the tab from `left`, `width` wide: on `spring`, or there at once with none.
	pub(super) fn go(&mut self, left: f64, width: f64, spring: Option<Spring>, now: f64) {
		let center = left + width / 2.;
		if center != self.center.target() {
			self.from = self.center.advance(now);
		}
		self.center.to(center, spring, now);
		self.width.to(width, spring, now);
	}

	/// Whether the glass is still gliding to a tab.
	pub(super) fn moving(&self) -> bool {
		self.center.moving() || self.width.moving()
	}

	pub(super) fn advance(&mut self, now: f64) -> LitNow {
		let (center, width) = (self.center.advance(now), self.width.advance(now));
		let moving = self.center.moving() || self.width.moving();
		let span = self.center.target() - self.from;
		let along = if !moving || span.abs() < REST { 1. } else { ((center - self.from) / span).clamp(0., 1.) as f32 };
		LitNow { left: center - width / 2., right: center + width / 2., moving, along }
	}
}

impl LitNow {
	/// Its span as left edge and width, in points.
	pub(super) fn span(self) -> (Pixels, Pixels) {
		(px(self.left as f32), px((self.right - self.left) as f32))
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::motion::spring::ZEN;

	#[test]
	fn a_glide_moves_each_edge_one_way_never_past_its_tab_and_rests_within_six_tenths_of_a_second() {
		let mut lit = Glide::at(100., 80., 0.);
		lit.go(400., 120., Some(ZEN), 0.);
		let frames: Vec<LitNow> = (1..=72).map(|i| lit.advance(f64::from(i) / 120.)).collect();
		assert!(frames.windows(2).all(|w| w[1].left >= w[0].left && w[1].right >= w[0].right), "each edge moves one way");
		assert!(frames.iter().all(|f| f.left <= 400. && f.right <= 520.), "never past the tab");
		let last = frames[frames.len() - 1];
		assert!(!last.moving && last.along == 1.);
		assert!((last.left - 400.).abs() < 0.1 && (last.right - 520.).abs() < 0.1, "{last:?}");
	}

	#[test]
	fn under_reduce_motion_it_is_there_at_once() {
		let mut lit = Glide::at(100., 80., 0.);
		lit.go(400., 120., None, 0.);
		assert_eq!(lit.advance(1. / 120.), LitNow { left: 400., right: 520., moving: false, along: 1. });
	}
}
