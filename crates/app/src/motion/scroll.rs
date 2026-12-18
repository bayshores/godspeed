//! The chat's view gliding to its growing end while it follows a reply. A spring chases the end, so
//! new lines and blocks slide in from below in one continuous motion that never restarts on a new
//! line and never overshoots, where a jump to the end each layout moved the view a whole block at
//! once. While letters still show behind the words laid out, it chases the caret instead, so the
//! view never shows room the letters have not reached.

use std::time::{Duration, Instant};

use gpui_kit::{Pixels, ScrollHandle, point, px};

use super::spring::{Channel, Spring};

/// One swing in 0.55 s, critically damped, as the lab picked: the view speeds up and slows down
/// over about half a second, by under 2 points a frame at 120 frames a second for a check card 232
/// points tall.
const FOLLOW: Spring = Spring { response: 0.55, damping: 1. };
/// Closer than this to the end, in points, and slower than twenty times this a second, the glide
/// is over.
const REST: f64 = 0.05;
/// For this long after the follow first places the view, the view jumps to the end: a page opens
/// at rest, and what lays out a moment after it shows (a formula, a late strip) is part of opening.
const OPENING: Duration = Duration::from_secs(1);
/// Room under the caret's line while letters show, in points: one line.
const UNDER_CARET: f64 = 28.;

/// The glide's state: the view's place and speed, where it placed the view last, in points down
/// from the column's top, whether the last draw placed it there (so a view above it now was moved
/// by something else), the column's width then, and when it first placed the view, from which its
/// spring counts time. The spring is exact, so a late frame lands where steady frames would.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Follow {
	view: Channel,
	placed: f64,
	held: bool,
	width: Option<Pixels>,
	opened: Option<Instant>,
}

impl Default for Follow {
	fn default() -> Self {
		Self { view: Channel::at(0., REST, 0.), placed: 0., held: false, width: None, opened: None }
	}
}

impl Follow {
	/// Moves `handle`'s view toward the end the last layout found, from where the view is, at
	/// `now`, or while a caret was painted at `caret_foot` in the window, toward one line under it,
	/// never back up. The view is there at once under `reduced` motion, while the page opens
	/// (`OPENING`), when the column has a new width (its words rewrapped, which is nothing new to
	/// read), and when it is a screen or more away. Gives whether the glide still moves, so the
	/// caller asks for the next frame.
	pub(crate) fn toward_end(&mut self, handle: &ScrollHandle, caret_foot: Option<Pixels>, reduced: bool, now: Instant) -> bool {
		let end = f64::from(handle.max_offset().y);
		let at = -f64::from(handle.offset().y);
		let bounds = handle.bounds();
		let view = bounds.size;
		let aim = caret_foot.map_or(end, |foot| (f64::from(foot - bounds.top()) + at + UNDER_CARET - f64::from(view.height)).clamp(at.min(end), end));
		let rewrapped = self.width.replace(view.width) != Some(view.width);
		let since = now.saturating_duration_since(*self.opened.get_or_insert(now));
		if reduced || since < OPENING || rewrapped || aim - at >= f64::from(view.height) {
			if aim < end {
				handle.set_offset(point(handle.offset().x, px(-aim as f32)));
			} else {
				handle.scroll_to_bottom();
			}
			// The view is placed now, so a view above it next draw was moved by something else.
			*self = Self { view: Channel::at(aim, REST, 0.), placed: aim, width: self.width, opened: self.opened, ..Self::default() };
			return false;
		}
		let clock = since.as_secs_f64();
		// The glide starts from where the view is: at rest, or moved since the last frame by
		// something else (a page opened, the end shrinking under it).
		if !self.view.moving() || (self.placed - at).abs() > 0.5 {
			self.view = Channel::at(at, REST, clock);
		}
		self.view.to(aim, Some(FOLLOW), clock);
		self.placed = self.view.advance(clock);
		handle.set_offset(point(handle.offset().x, px(-self.placed as f32)));
		self.view.moving()
	}

	/// Whether the last draw placed the view, and from now on that it did not: the view is let go
	/// until a draw places it again.
	pub(crate) fn let_go(&mut self) -> bool {
		std::mem::replace(&mut self.held, false)
	}

	/// Whether this draw placed the view, so the next draw can tell a view moved since.
	pub(crate) fn hold(&mut self, held: bool) {
		self.held = held;
	}

	/// Where the glide placed the view last, down from the column's top; the last layout holds it
	/// no lower than the column's end.
	pub(crate) fn placed(&self, handle: &ScrollHandle) -> Pixels {
		px(self.placed as f32).min(handle.max_offset().y)
	}
}
