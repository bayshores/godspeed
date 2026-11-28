//! A swap: when what a place shows becomes another thing, the old one fades out, then the new one
//! fades in as it travels into place. The page area swaps when the place changes, and Home's
//! starter rows when the next thing changes.

use std::time::Duration;

use gpui_kit::{App, Pixels, Window, px};

use super::Travel;
use super::moment::Moment;
use crate::look::moves::SwapMoves;

/// What is shown and, while a swap runs, what it replaced and when the swap began.
pub(crate) struct Swap<T> {
	shown: T,
	left: Option<(T, Moment)>,
}

/// What a swap draws on one frame: the content, how opaque, and how far from its place it still is,
/// across and down.
pub(crate) struct Drawn<T> {
	pub(crate) content: T,
	pub(crate) opacity: f32,
	pub(crate) off: (Pixels, Pixels),
}

impl<T: Clone> Swap<T> {
	pub(crate) fn new(shown: T) -> Swap<T> {
		Swap { shown, left: None }
	}

	pub(crate) fn shown(&self) -> &T {
		&self.shown
	}

	/// Swaps to `next`, another thing than the one shown.
	pub(crate) fn swap_to(&mut self, next: T, cx: &App) {
		self.left = Some((std::mem::replace(&mut self.shown, next), Moment::now(cx)));
	}

	/// Shows `next` in place of the shown one, as a newer state of the same thing.
	pub(crate) fn renew(&mut self, next: T) {
		self.shown = next;
	}

	/// The content to draw now with `moves`: the one left while it fades out, then the shown one
	/// fading in on its way into place.
	pub(crate) fn drawn(&mut self, moves: SwapMoves, window: &mut Window, cx: &App) -> Drawn<T> {
		let Some((left, began)) = &self.left else { return Drawn { content: self.shown.clone(), opacity: 1., off: (px(0.), px(0.)) } };
		let out = began.at(moves.leave, Duration::ZERO, Travel::Tone, window, cx);
		if out < 1. {
			return Drawn { content: left.clone(), opacity: 1. - out, off: (px(0.), px(0.)) };
		}
		let fade = began.at(moves.enter, moves.leave.length, Travel::Tone, window, cx);
		let travel = began.at(moves.enter, moves.leave.length, Travel::Place, window, cx);
		if fade >= 1. && travel >= 1. {
			self.left = None;
		}
		let (across, down) = moves.from;
		Drawn { content: self.shown.clone(), opacity: fade, off: (across * (1. - travel), down * (1. - travel)) }
	}
}
