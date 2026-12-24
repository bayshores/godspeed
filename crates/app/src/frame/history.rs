//! Back and Forward through the places the window has been.

use gpui_kit::base::History;
use gpui_kit::{App, Context};

use super::Frame;
use crate::pages::Place;

impl Frame {
	/// Goes to the nearest place before this one that is still there.
	pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
		let passed = self.history.entries().rev().skip(1).position(|place| self.leads_on(place, cx));
		self.step(passed, History::back, cx);
	}

	/// Goes to the nearest place Back left that is still there.
	pub(crate) fn forward(&mut self, cx: &mut Context<Self>) {
		let passed = self.history.forward_entries().position(|place| self.leads_on(place, cx));
		self.step(passed, History::forward, cx);
	}

	/// Whether Back or Forward may stop at `place`: it is still there, and it is not the page shown,
	/// nor the "+" page while a space is open, as that only leads to the start place.
	fn leads_on(&self, place: &Place, cx: &App) -> bool {
		place != self.place.shown() && !self.gone(place, cx) && (*place != Place::NewSpace || self.start_space(cx).is_none())
	}

	/// Takes `step` over the `passed` places that lead nowhere, and on to the one after them. With
	/// none to reach, the history stays where it is, at the page shown.
	fn step(&mut self, passed: Option<usize>, step: fn(&mut History<Place>) -> Option<Place>, cx: &mut Context<Self>) {
		let Some(passed) = passed else { return };
		for _ in 0..passed {
			step(&mut self.history);
		}
		if let Some(place) = step(&mut self.history) {
			self.travel(place, cx);
		}
	}

	/// Takes the chats and mocks whose ids are `removed` out of the history and off the Follow slip's
	/// Back, so neither opens an empty page. The page shown stays, as the history counts from it.
	/// Called once the window left a removed mock, because leaving one sends its open answer once more.
	pub(crate) fn forget_removed(&mut self, removed: impl Fn(&str) -> bool, cx: &mut Context<Self>) {
		let shown = self.place.shown();
		let gone = |place: &Place| matches!(place, Place::SavedLesson(id) | Place::Mock { mock: id, .. } if removed(id));
		self.history.retain(|place| !gone(place) || place == shown);
		self.forget_return(|_, place, _| gone(place), cx);
		self.mock.update(cx, |mock, _| {
			if removed(&mock.mock_id) {
				mock.forget_answers();
			}
		});
	}
}
