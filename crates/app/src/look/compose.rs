//! What cannot be tokens: where a look puts things. Each look implements `Compose`, and the frame
//! hands it the parts it arranges.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, Size, Window, px};

use crate::derive::nearest::Nearest;
use crate::derive::studied::Studied;
use crate::frame::Frame;
use crate::motion::moment::Moment;
use crate::pages::activity::{ActivityRow, ActivityState};
use crate::pages::home::HomeModel;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The four widths every look uses, read from the window for the frame and from the page's own
/// room for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Width {
	Narrow,
	Medium,
	Wide,
	VeryWide,
}

impl Width {
	pub(crate) fn of(width: Pixels) -> Width {
		if width < px(800.) {
			Width::Narrow
		} else if width < px(1180.) {
			Width::Medium
		} else if width < px(1800.) {
			Width::Wide
		} else {
			Width::VeryWide
		}
	}

	/// Its name in a region's test id, which the layout check reads back.
	pub(crate) fn name(self) -> &'static str {
		match self {
			Width::Narrow => "narrow",
			Width::Medium => "medium",
			Width::Wide => "wide",
			Width::VeryWide => "very-wide",
		}
	}
}

/// The room a page's composition is given: the size its area was laid out at.
#[derive(Clone, Copy)]
pub(crate) struct Room {
	pub(crate) size: Size<Pixels>,
	pub(crate) width: Width,
}

impl Room {
	pub(crate) fn of(size: Size<Pixels>) -> Room {
		Room { size, width: Width::of(size.width) }
	}
}

/// What the head along the page says about where you are.
pub(crate) enum Head {
	/// Home's date, in full and short for a narrow page, and the days studied once they are read.
	Home { long: SharedString, short: SharedString, studied: Option<Studied> },
	/// A space's pages: its square and name, and a tab for each page.
	Space { space: Space, page: SpacePage },
	Lesson { title: SharedString },
	/// Any other place, by its name.
	Named { title: SharedString },
}

/// Everything the frame hands a look to arrange.
pub(crate) struct FrameParts {
	/// The frame itself, for the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) place: Place,
	/// The open spaces, for the navigation.
	pub(crate) spaces: Vec<Space>,
	/// The spaces were read, and none is open.
	pub(crate) new_learner: bool,
	/// Each open space's nearest open deadline, the soonest first.
	pub(crate) nearest: Vec<Nearest>,
	/// Some lesson has no space.
	pub(crate) no_space_lessons: bool,
	pub(crate) head: Head,
	/// The page, already composed for its room.
	pub(crate) page: AnyElement,
	/// Home's model while Home is the place, or on every page where the look's frame draws Home's
	/// things there.
	pub(crate) home: Option<Rc<HomeModel>>,
	/// The teacher's name, for its key and Activity.
	pub(crate) teacher: SharedString,
	pub(crate) activity: ActivityState,
	/// When Activity last opened or closed; none if it never has.
	pub(crate) activity_changed: Option<Moment>,
	/// What the teacher did, for Activity's list.
	pub(crate) watched: Vec<ActivityRow>,
	/// The navigation is slid in over a narrow page.
	pub(crate) nav_out: bool,
	/// The learner put the docked navigation away.
	pub(crate) nav_shut: bool,
	/// The spaces whose pages the navigation lists under them.
	pub(crate) expanded: HashSet<SharedString>,
}

pub(crate) trait Compose: Sync {
	fn frame(&self, parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement;
	fn home(&self, home: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement;
	/// Activity's head has a close key where no "Hide" shows; else only the teacher's key closes it.
	fn activity_closes(&self) -> bool;
	/// The look's frame draws Home's lessons, deadlines and topics on every page, so the frame works
	/// out Home's model on every page and not only on Home.
	fn home_everywhere(&self) -> bool {
		false
	}
	/// Where the Mac's window buttons sit, from the window's top left.
	#[cfg(target_os = "macos")]
	fn traffic_lights(&self) -> gpui_kit::Point<Pixels>;
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn each_width_starts_where_the_kit_says() {
		let at = |width: f32| Width::of(px(width));
		assert_eq!([at(640.), at(799.), at(800.), at(1179.), at(1180.), at(1799.), at(1800.)], [
			Width::Narrow,
			Width::Narrow,
			Width::Medium,
			Width::Medium,
			Width::Wide,
			Width::Wide,
			Width::VeryWide
		]);
	}
}
