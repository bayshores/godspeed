//! Tool: a workbench in one warm grey, after Zed with its borders taken away. A permanent tree of
//! the spaces, the page in the deepest tone with one raised lead slab, data in sunken wells, a
//! status row along the foot, and a serif for reading.

mod frame;
mod home;
mod home_lists;
mod lead;
mod status;
mod tokens;
mod tree;

use gpui_kit::{AnyElement, App, Window};

pub(super) use self::tokens::{moves, tokens};
use crate::look::compose::{Compose, FrameParts, Room};
use crate::pages::home::HomeModel;

pub(super) struct Tool;

impl Compose for Tool {
	fn frame(&self, parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
		frame::frame(parts, window, cx)
	}

	fn home(&self, home: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
		home::home(home, room, window, cx)
	}

	/// Only the status row's teacher item, or "Hide" where it shows, closes Tool's Activity.
	fn activity_closes(&self) -> bool {
		false
	}

	#[cfg(target_os = "macos")]
	fn traffic_lights(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
		frame::traffic_lights()
	}
}
