//! Command: one lit, layered control surface on a mid graphite floor, after Raycast. Places are
//! tiles along the top edge and everything else is one field away in the command bar's palette;
//! every page is panels lifted off the floor by tone and soft shadow, never by a line; and a flat
//! foot bar names the main action in the colour of the space it acts in.

mod bar;
mod detail;
mod foot;
mod frame;
mod head;
mod home;
mod home_list;
mod lane;
mod marks;
mod palette;
mod palette_rows;
mod spaces;
mod tokens;

use gpui_kit::{AnyElement, App, Window};

pub(super) use self::tokens::{moves, tokens};
use crate::look::compose::{Compose, FrameParts, Room};
use crate::pages::home::HomeModel;

pub(super) struct Command;

impl Compose for Command {
	fn frame(&self, parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
		frame::frame(parts, window, cx)
	}

	fn home(&self, home: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
		home::home(home, room, window, cx)
	}

	fn activity_closes(&self) -> bool {
		true
	}

	/// The palette lists Home's lessons, deadlines and topics from every page.
	fn home_everywhere(&self) -> bool {
		true
	}

	#[cfg(target_os = "macos")]
	fn traffic_lights(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
		frame::traffic_lights()
	}
}
