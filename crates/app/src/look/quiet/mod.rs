//! Quiet: a near-black window with one rounded panel inset in it, a sidebar on the window's own
//! tone, no lines anywhere.

pub(in crate::look) mod frame;
pub(in crate::look) mod home;
mod tokens;

use gpui_kit::{AnyElement, App, Pixels, Point, Window};

pub(super) use self::tokens::tokens;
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

	fn traffic_lights(&self) -> Point<Pixels> {
		frame::traffic_lights()
	}
}
