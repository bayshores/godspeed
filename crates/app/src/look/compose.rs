//! What the frame hands Quiet's composition: the widths it composes for, the room a page is given
//! and the parts of the frame it arranges.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{AnyElement, App, Bounds, Entity, FocusHandle, Pixels, SharedString, Size, Window, px};

use crate::kit::one_window::fits_two_columns;
use crate::kit::space_sidebar::Slide;
use crate::derive::space_sky::LessonFocus;
use crate::derive::time_left::NearestDays;
use crate::frame::Frame;
use crate::lesson_bar::LessonBar;
use crate::magnifier::Camera;
use crate::pages::activity::{Doing, FollowSlipModel, TeacherSheetModel};
use crate::pages::deadline_detail::DeadlineDetailPage;
use crate::pages::graph::{GraphModel, GraphPage};
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::progress::ProgressModel;
use crate::pages::space_files::SpaceFileTools;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Feed;
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

/// A window under 700 points tall: a question draws at its small size, the conversation steps aside
/// while it waits, and an empty writing row lays its field and keys on one row, so a question's
/// choices keep room.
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

/// A space's sidebar, as the frame draws it this frame.
pub(crate) struct SidebarParts {
	/// The space's lists.
	pub(crate) model: Rc<ProgressModel>,
	/// The chat open in the page, whose row shows it.
	pub(crate) chat: Option<SharedString>,
	/// The file the teacher reads in that chat.
	pub(crate) reading_file: Option<SharedString>,
	/// The tools under each file's More key.
	pub(crate) file_tools: Entity<SpaceFileTools>,
	pub(crate) width: f32,
	/// How far in it is, from 0 to 1.
	pub(crate) shown: f32,
	/// The share of its slot it takes from the page, from 0 to 1.
	pub(crate) beside: f32,
	pub(crate) open: bool,
	/// Whether it peeks over the page while the pointer rests at the window's left edge.
	pub(crate) peeking: bool,
	/// The focus it holds while open over the page.
	pub(crate) keys: Option<FocusHandle>,
	/// Whether the page shown has a sidebar. Not so while one slides away from a page that has
	/// none, which then has no key for it.
	pub(crate) here: bool,
	/// How far its key is in the top bar, from 0 to 1: it comes and goes with `here`, and the tabs
	/// make room for it as it comes.
	pub(crate) key_room: f32,
}

impl SidebarParts {
	/// How the sidebar is drawn this frame. Its keys answer while it is open, once it rests
	/// beside the page or holds the focus over it.
	pub(crate) fn slide(&self) -> Slide<'_> {
		let live = self.open && (self.keys.is_some() || self.peeking || self.beside >= 1.);
		Slide { width: self.width, shown: self.shown, beside: self.beside, live, keys: self.keys.as_ref() }
	}
}

/// Fields for `Head::Deadline`.
pub(crate) struct DeadlineHead {
	pub(crate) space: Option<Space>,
	pub(crate) title: SharedString,
	pub(crate) detail: Entity<DeadlineDetailPage>,
}

/// What the top bar and page sub-head show about where you are.
pub(crate) enum Head {
	/// The "+" page, where a space is made.
	NewSpace,
	/// A space's pages: Progress, Graph, or an enabled Space plugin tab.
	Space { space: Space, page: Option<SpacePage>, active_plugin: Option<SharedString>, plugins: Vec<ShownPlugin> },
	/// An active session: the space it belongs to, its own title and tools, and lesson plugins.
	Lesson { space: Option<Space>, lesson: Entity<LessonPage>, plugins: Option<Entity<LessonBar>> },
	/// A mock exam: its space, deadline link, mock number, and live countdown clock.
	Mock { space: Option<Space>, mock: Entity<MockPage> },
	/// A deadline detail page: its space, deadline title and Edit deadline word.
	Deadline(DeadlineHead),
	/// Any other place (Settings, Knowledge Graph without a space, or a missing place).
	Named,
}

impl Head {
	/// The current page's space when inside one.
	pub(crate) fn space(&self) -> Option<&Space> {
		match self {
			Head::Space { space, .. } => Some(space),
			Head::Lesson { space, .. } | Head::Mock { space, .. } => space.as_ref(),
			Head::Deadline(head) => head.space.as_ref(),
			Head::NewSpace | Head::Named => None,
		}
	}

}

/// A page whose words stand in the top bar.
pub(crate) enum BarPage {
	Graph(Entity<GraphPage>),
}

/// State for the one shared Space Sky / Knowledge Graph layer anchored behind the page area.
pub(crate) struct SharedSkyModel {
	pub(crate) graph: Rc<GraphModel>,
	/// True when the active place is Graph (`SpacePage::Graph` or `Place::Graph`).
	pub(crate) in_graph: bool,
	/// True when the sky should be visible (active space Overview/Lesson, or Graph).
	pub(crate) show_sky: bool,
	/// Active lesson's live learning context while on a space lesson, else `None`.
	pub(crate) lesson_focus: Option<Rc<LessonFocus>>,
	/// Active space id when inside a space, used for smooth space-switch sky fades.
	pub(crate) space: Option<SharedString>,
}

/// Everything the frame hands the look to arrange.
pub(crate) struct FrameParts {
	/// The frame itself, for the keys that go somewhere.
	pub(crate) frame: Entity<Frame>,
	/// What the app has read, for Search.
	pub(crate) feed: Entity<Feed>,
	/// The frame's clock, which dates Search's rows.
	pub(crate) now_ms: i64,
	pub(crate) place: Place,
	/// Saved text-size zoom factor (`1.0` at rest) for the Top Bar's zoom chip.
	pub(crate) text_size: f32,
	/// The open spaces, for the navigation.
	pub(crate) spaces: Rc<[Space]>,
	/// How many files are new in each open space, by its id, for its tab's "N new".
	pub(crate) new_files: HashMap<SharedString, usize>,
	/// Each open space's nearest deadline still to come and its days ("3 days"), by its id, for its
	/// tab.
	pub(crate) space_days: HashMap<SharedString, NearestDays>,
	/// The deadline the page shown now says in large words: the tab whose days are that deadline's
	/// does not say them again.
	pub(crate) days_said: Option<SharedString>,
	/// Closed spaces, each a row in the Menu to reopen.
	pub(crate) closed_spaces: Rc<[Space]>,
	pub(crate) head: Head,
	/// The page, already composed for its room.
	pub(crate) page: AnyElement,
	/// The one shared Space Sky / Graph canvas and Graph chrome overlay.
	pub(crate) shared_sky: SharedSkyModel,
	/// The teacher's name, for its key and its sheet, and what it is doing.
	pub(crate) teacher: SharedString,
	pub(crate) doing: Doing,
	/// What the teacher's sheet lists, read only while it shows.
	pub(crate) teacher_sheet: TeacherSheetModel,
	/// Follow slip shown at the page's foot while the teacher's sheet is shut and a round is live or just finished.
	pub(crate) follow_slip: Option<FollowSlipModel>,
	/// The page magnifier's camera (`magnifier::UNMAGNIFIED` at rest).
	pub(crate) magnifier: Camera,
	/// Updated during prepaint with the page area's window bounds for pinch and scroll gestures.
	pub(crate) page_bounds: Rc<Cell<Bounds<Pixels>>>,
	/// Whether Settings -> General's Sounds switch is on (controls Noise in Menu and the Top Bar chip).
	pub(crate) sounds_on: bool,
	/// Whether procedural brown Noise is currently playing.
	pub(crate) noise_playing: bool,
	/// The space's sidebar (`⌘B`), or none where no space is open and none is leaving.
	pub(crate) sidebar: Option<SidebarParts>,
	/// Whether the page shown is a chat in a space, the one page with a right column.
	pub(crate) chat_in_space: bool,
	/// Whether the bar offers `Add a folder` for the space's page shown.
	pub(crate) offer_folder: bool,
	/// The page that puts words in the top bar (Find and its keys), when one is shown.
	pub(crate) bar_page: Option<BarPage>,
	/// Whether the menu row shows above the top bar (Windows and Linux, after a lone Alt).
	pub(crate) menu_row: bool,
}

impl FrameParts {
	/// The page's width this frame: the window's, less what the sidebar beside the page takes.
	pub(crate) fn page_width(&self, window: &Window) -> Pixels {
		window.viewport_size().width - px(self.sidebar.as_ref().map_or(0., |sidebar| sidebar.slide().takes()))
	}

	/// Whether this frame has room for a chat's right column: the page is as wide as the chat's own
	/// layout asks (`fits_two_columns`), so the bar's words and the column agree.
	pub(crate) fn has_right_column(&self, window: &Window, cx: &App) -> bool {
		self.chat_in_space && fits_two_columns(self.page_width(window), cx)
	}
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
