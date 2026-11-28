//! Activity's open state, its rows and its room, with no look in it. Activity starts closed; the
//! learner opens or closes it, and a key that asks the teacher to do something while the learner
//! stays and watches opens it by itself. Nothing closes it but the learner: a change of page, look
//! or sample leaves it as it is. It docks beside the page while the page keeps `PAGE_LEAST`, and
//! takes the page's whole area where it would not.

use gpui_kit::{Pixels, SharedString, px};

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

	/// A "stay and watch" key asked the teacher something: it opens by itself, and stays open.
	pub(crate) fn watch(&mut self) {
		self.open = true;
	}
}

/// What the teacher is doing, as its row in the sidebar says it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Doing {
	Idle,
	/// Working, on its newest step once it has one.
	Working(Option<SharedString>),
	/// An Allow card waits for the learner.
	NeedsYou,
}

/// A row of what the teacher did, in Activity's list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ActivityRow {
	/// "You asked", with what the key asked.
	Asked(SharedString),
	/// The lesson's wait sentence, while the teacher works on a turn.
	Working(SharedString),
	/// One step of the teacher's work.
	Step(SharedString),
	/// The teacher's reply is ready, with "Read".
	Replied,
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
	fn stay_and_watch_opens_it_and_never_closes_it() {
		let mut state = ActivityState::default();
		state.watch();
		assert!(state.is_open());
		state.watch();
		assert!(state.is_open(), "a second ask leaves it open");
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
