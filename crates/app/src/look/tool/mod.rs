//! Tool: a warm grey working surface with a serif for reading. It lays out Quiet's frame and pages
//! in its own tokens.

mod tokens;

use gpui_kit::{AnyElement, App, Window};

pub(super) use self::tokens::{moves, tokens};
use super::quiet;
use crate::look::compose::{Compose, FrameParts, Room};
use crate::pages::home::HomeModel;

pub(super) struct Tool;

impl Compose for Tool {
	fn frame(&self, parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
		quiet::frame::frame(parts, window, cx)
	}

	fn home(&self, home: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
		quiet::home::home(home, room, window, cx)
	}

	#[cfg(target_os = "macos")]
	fn traffic_lights(&self) -> gpui_kit::Point<gpui_kit::Pixels> {
		quiet::frame::traffic_lights()
	}
}
