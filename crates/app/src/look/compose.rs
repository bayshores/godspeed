//! What the frame hands Quiet's composition: the widths it composes for, the room a page is given
//! and the parts of the frame it arranges.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{AnyElement, Bounds, Entity, Pixels, SharedString, Size, Window, px};

use crate::frame::Frame;
use crate::lesson_bar::LessonBar;
use crate::magnifier::Camera;
use crate::motion::moment::Moment;
use crate::pages::activity::{ActivityPanelModel, ActivityRow, ActivityState, Doing, FollowSlipModel, TeacherPopoverModel};
use crate::pages::ask::AskPage;
use crate::pages::cheat_sheet::CheatSheetPage;
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::file_tree::FileTreeDrawerPage;
use crate::pages::files::FilesPage;
use crate::pages::graph::GraphPage;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::{Place, SpacePage};
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

/// A window under 700 points tall: a question draws at its small size, the conversation steps aside
/// while it waits (and the pinned problem strip too, for a choice question), and an empty writing
/// row lays its field and keys on one row, so a question's choices keep room.
pub(crate) fn is_short(window: &Window) -> bool {
	window.viewport_size().height < px(700.)
}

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

/// What the top bar and page sub-head show about where you are.
pub(crate) enum Head {
	/// Home: date and clock live in the Top Bar on every page.
	Home,
	/// A space's pages: its built-in tabs and any enabled Space plugin tabs, plus Edit space.
	Space { space: Space, page: Option<SpacePage>, active_plugin: Option<SharedString>, plugins: Vec<ShownPlugin>, counts: TabCounts },
	/// The lesson inside Study: the space it belongs to, its own title and tools, whether the
	/// Sessions sidebar is open, and lesson plugins where the services list them.
	Lesson { space: Option<Space>, lesson: Entity<LessonPage>, plugins: Option<Entity<LessonBar>>, sessions_open: bool },
	/// An open quick chat inside Study: its space, live title/rename crumb, and More menu.
	Talk { space: Option<Space>, ask: Entity<AskPage> },
	/// A mock exam: its space, deadline link, mock number, and live countdown clock.
	Mock { space: Option<Space>, mock: Entity<MockPage> },
	/// A deadline detail page: its space, deadline title, Cheat sheet link (unless interview),
	/// and Edit deadline word.
	Deadline(DeadlineHead),
	/// Cheat Sheet Studio: `<deadline> › Cheat sheet` crumb with Show in Finder and Print when made.
	CheatSheet { space: Option<Space>, deadline_id: SharedString, deadline_name: SharedString, can_export: bool, printing: bool, page: Entity<CheatSheetPage> },
	/// Any other place (Settings, Knowledge Graph without a space, or a missing place).
	Named,
}

impl Head {
	/// The current page's space color index when inside a space, or `None` outside a space.
	pub(crate) fn space_color(&self) -> Option<usize> {
		match self {
			Head::Space { space, .. } => Some(space.color_index),
			Head::Lesson { space, .. } | Head::Talk { space, .. } | Head::Mock { space, .. } | Head::CheatSheet { space, .. } => space.as_ref().map(|s| s.color_index),
			Head::Deadline(head) => head.space.as_ref().map(|s| s.color_index),
			Head::Home | Head::Named => None,
		}
	}
}

/// The counts beside a space's tabs: the share of its facts studied, in percent, its
/// files, and its deadlines still coming up; the first and last none while their read is out.
#[derive(Clone, Copy, Default)]
pub(crate) struct TabCounts {
	pub(crate) studied: Option<u32>,
	pub(crate) files: usize,
	pub(crate) deadlines: Option<usize>,
	/// A scan found files the learner has not seen on the Files page yet.
	pub(crate) files_new: bool,
}

impl TabCounts {
	/// The count shown beside `page`'s tab: the studied share reads "19%".
	pub(crate) fn of(&self, page: SpacePage) -> Option<String> {
		match page {
			SpacePage::Progress => self.studied.map(|n| format!("{n}%")),
			SpacePage::Files => Some(self.files.to_string()),
			SpacePage::Deadlines => self.deadlines.map(|n| n.to_string()),
			SpacePage::Graph => None,
		}
	}
}

/// A page whose words stand in the top bar.
pub(crate) enum BarPage {
	Files(Entity<FilesPage>),
	Graph(Entity<GraphPage>),
}

/// Everything the frame hands the look to arrange.
pub(crate) struct FrameParts {
	/// The frame itself, for the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	pub(crate) place: Place,
	/// Current epoch ms (frozen in tests) for the Top Bar's DotGothic16 date and clock.
	pub(crate) now: i64,
	/// The open spaces, for the navigation.
	pub(crate) spaces: Rc<[Space]>,
	/// How many files are new in each open space, by its id, for its tab's "N new".
	pub(crate) new_files: HashMap<SharedString, usize>,
	/// Closed spaces, offered inside the "+" menu to reopen.
	pub(crate) closed_spaces: Rc<[Space]>,
	pub(crate) head: Head,
	/// The page, already composed for its room.
	pub(crate) page: AnyElement,
	/// The teacher's name, for the strip and Activity, and what it is doing.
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
	/// Live right-edge strip teacher peek data (waiting approvals, ready lessons, Go to, last-day deadline).
	pub(crate) teacher_popover: TeacherPopoverModel,
	/// Whether Activity's Follow switch is on.
	pub(crate) follow: bool,
	/// Saved Activity pane width when the learner resized it; `None` uses the look's default.
	pub(crate) activity_width: Option<f32>,
	/// The page magnifier's camera (`magnifier::UNMAGNIFIED` at rest).
	pub(crate) magnifier: Camera,
	/// Updated during prepaint with the page area's window bounds for pinch and scroll gestures.
	pub(crate) page_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// Whether Settings -> General's Sounds switch is on (controls the Top Bar Noise word).
	pub(crate) sounds_on: bool,
	/// Whether procedural brown Noise is currently playing.
	pub(crate) noise_playing: bool,
	/// Total file-sync items needing attention across all open spaces.
	pub(crate) sync_attention: usize,
	/// Whether any open space has a folder problem or failed file read.
	pub(crate) sync_has_error: bool,
	/// Whether the global Sync files dialog is currently open.
	pub(crate) sync_open: bool,
	/// Global Quick File Tree drawer entity (`⌘B`).
	pub(crate) file_tree: Entity<FileTreeDrawerPage>,
	/// The page that puts words in the top bar (Find and its keys), when one is shown.
	pub(crate) bar_page: Option<BarPage>,
	/// Saved Quick File Tree drawer width when resized; `None` uses default.
	pub(crate) file_tree_width: Option<f32>,
	/// Whether the menu row shows above the top bar (Windows and Linux, after a lone Alt).
	pub(crate) menu_row: bool,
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
