//! Quiet: a near-black window with one rounded panel inset in it, a sidebar on the window's own
//! tone, no lines anywhere.

mod frame;
mod home;
mod home_box;
mod home_sparse;
mod sidebar;
mod tokens;

use gpui_kit::{AnyElement, App, Window};

pub(super) use self::tokens::{moves, tokens};
use crate::look::compose::{Compose, FrameParts, Room};
use crate::pages::home::HomeModel;

pub(super) struct Quiet;

impl Compose for Quiet {
	fn frame(&self, parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
		frame::frame(parts, window, cx)
	}

	fn home(&self, home: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
		home::home(home, room, window, cx)
	}

	fn activity_closes(&self) -> bool {
		true
	}

	#[cfg(target_os = "macos")]
	fn traffic_lights(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
		frame::traffic_lights()
	}
}
