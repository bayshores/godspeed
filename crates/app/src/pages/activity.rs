//! Activity's open state and its room, with no look in it. Activity starts closed and only the
//! learner opens or closes it: a change of page, look or sample leaves it as it is. It docks beside
//! the page while the page keeps `PAGE_LEAST`, and takes the page's whole area where it would not.

use gpui_kit::{Pixels, px};

/// The least the page keeps beside Activity.
const PAGE_LEAST: f32 = 480.;
/// A page beside Activity narrower than this is squeezed, and Activity's head offers "Hide".
const PAGE_SQUEEZED: f32 = 800.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActivityState {
	open: bool,
}

impl ActivityState {
	pub(crate) fn is_open(self) -> bool {
		self.open
	}

	/// The teacher's key: the learner opens it, or closes it.
	pub(crate) fn toggle(&mut self) {
		self.open = !self.open;
	}

	/// The close key, or "Hide": the learner closes it.
	pub(crate) fn close(&mut self) {
		self.open = false;
	}
}

/// Where an open Activity goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ActivityRoom {
	/// Docked beside the page, which keeps `page`.
	Beside { page: Pixels },
	/// In the page's whole area, under the same head.
	TakesPage,
}

impl ActivityRoom {
	/// Where Activity `activity` wide goes, `gap` from a page that is `page` wide without it.
	pub(crate) fn of(page: Pixels, activity: Pixels, gap: Pixels) -> ActivityRoom {
		let beside = page - activity - gap;
		if beside >= px(PAGE_LEAST) { ActivityRoom::Beside { page: beside } } else { ActivityRoom::TakesPage }
	}

	/// "Hide" shows while the page beside is squeezed, and where there is no page beside.
	pub(crate) fn hides(self) -> bool {
		match self {
			ActivityRoom::Beside { page } => page < px(PAGE_SQUEEZED),
			ActivityRoom::TakesPage => true,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn it_starts_closed_and_only_the_learners_keys_change_it() {
		let mut state = ActivityState::default();
		assert!(!state.is_open());
		state.toggle();
		assert!(state.is_open());
		state.toggle();
		assert!(!state.is_open());
		state.toggle();
		state.close();
		state.close();
		assert!(!state.is_open());
	}

	#[test]
	fn it_docks_while_the_page_keeps_480_and_offers_hide_under_800() {
		let room = |page: f32| ActivityRoom::of(px(page + 368.), px(360.), px(8.));
		assert_eq!(room(479.), ActivityRoom::TakesPage);
		assert_eq!(room(480.), ActivityRoom::Beside { page: px(480.) });
		assert_eq!([room(479.).hides(), room(799.).hides(), room(800.).hides()], [true, true, false]);
	}
}
