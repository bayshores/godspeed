//! What the frame hands Quiet's composition: the widths it composes for, the room a page is given
//! and the parts of the frame it arranges.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{AnyElement, Bounds, Entity, Pixels, SharedString, Size, px};

use crate::derive::studied::Studied;
use crate::frame::Frame;
use crate::lesson_bar::LessonBar;
use crate::motion::moment::Moment;
use crate::pages::activity::{ActivityPanelModel, ActivityRow, ActivityState, Doing, FollowSlipModel, TeacherPopoverModel};
use crate::pages::cheat_sheet::CheatSheetPage;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::file_tree::FileTreeDrawerPage;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::{Place, SpacePage};
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

/// The four widths, read from the window for the frame and from the page's own room for a page.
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

/// Fields for `Head::Deadline`.
pub(crate) struct DeadlineHead {
	pub(crate) space: Option<Space>,
	pub(crate) title: SharedString,
	pub(crate) is_interview: bool,
	pub(crate) deadline_id: SharedString,
	pub(crate) detail: Entity<DeadlineDetailPage>,
}

/// What the head along the page says about where you are.
pub(crate) enum Head {
	/// Home's date, in full and short for a narrow page, and the days studied once they are read.
	Home { long: SharedString, short: SharedString, studied: Option<Studied> },
	/// A space's pages: its square and name, its built-in tabs, and any enabled Space plugin tabs.
	Space { space: Space, page: Option<SpacePage>, active_plugin: Option<SharedString>, plugins: Vec<ShownPlugin> },
	/// The lesson: the space it was opened from, its own title and its tools, with the plugins
	/// that show in lessons where the services list them.
	Lesson { space: Option<Space>, lesson: Entity<LessonPage>, plugins: Option<Entity<LessonBar>> },
	/// A mock exam: its space (for the square), deadline link, mock number, and live countdown clock.
	Mock { space: Option<Space>, mock: Entity<MockPage> },
	/// A deadline detail page: its space crumb, deadline title, Cheat sheet link (unless interview),
	/// and Edit deadline key.
	Deadline(DeadlineHead),
	/// Cheat Sheet Studio: `<deadline> › Cheat sheet` crumb with Show in Finder and Print when made.
	CheatSheet { deadline_id: SharedString, deadline_name: SharedString, can_export: bool, printing: bool, page: Entity<CheatSheetPage> },
	/// Any other place, by its name.
	Named { title: SharedString },
}

/// Everything the frame hands the look to arrange.
pub(crate) struct FrameParts {
	/// The frame itself, for the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) place: Place,
	/// The open spaces, for the navigation.
	pub(crate) spaces: Vec<Space>,
	/// Closed spaces, offered inside the "+ Add a space" menu to reopen.
	pub(crate) closed_spaces: Vec<Space>,
	/// Whether any lessons exist outside a space ("Lessons with no space" entry in "+ Add a space").
	pub(crate) has_no_space_lessons: bool,
	/// The spaces were read, and none is open.
	pub(crate) new_learner: bool,
	pub(crate) head: Head,
	/// The page, already composed for its room.
	pub(crate) page: AnyElement,
	/// The teacher's name, for its key and Activity, and what it is doing.
	pub(crate) teacher: SharedString,
	pub(crate) doing: Doing,
	pub(crate) activity: ActivityState,
	/// When Activity last opened or closed; none if it never has.
	pub(crate) activity_changed: Option<Moment>,
	/// What the teacher did, for Activity's scripted list, each row with the number its fade is kept by.
	pub(crate) watched: Vec<(u64, ActivityRow)>,
	/// Live 4-section Activity data (`You asked`, `Running in the background`, `Recent`, `Graph costs`).
	pub(crate) activity_live: ActivityPanelModel,
	/// Follow slip shown at the page's foot while Activity is shut and a round is live or just finished.
	pub(crate) follow_slip: Option<FollowSlipModel>,
	/// Live sidebar teacher popover data (waiting approvals, ready lessons, Go to, last-day deadline).
	pub(crate) teacher_popover: TeacherPopoverModel,
	/// Whether Activity's Follow switch is on.
	pub(crate) follow: bool,
	/// Saved Activity pane width when the learner resized it; `None` uses the look's default.
	pub(crate) activity_width: Option<f32>,
	/// The navigation is slid in over a narrow page.
	pub(crate) nav_out: bool,
	/// Current page magnifier zoom (`1.0` at rest).
	pub(crate) magnifier_zoom: f32,
	/// Updated during prepaint with the page area's window bounds for pinch and scroll gestures.
	pub(crate) page_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// Whether Settings -> General's Sounds switch is on (controls the sidebar Noise icon).
	pub(crate) sounds_on: bool,
	/// Whether procedural brown Noise is currently playing.
	pub(crate) noise_playing: bool,
	/// Global Quick File Tree drawer entity (`⌘B`).
	pub(crate) file_tree: Entity<FileTreeDrawerPage>,
	/// Saved Quick File Tree drawer width when resized; `None` uses default.
	pub(crate) file_tree_width: Option<f32>,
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
