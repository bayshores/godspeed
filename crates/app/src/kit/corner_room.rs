//! The room between the corner card and the page. The corner keeps the room its card rests in, so a
//! page's last row can always scroll out from under it, and the room the whole card would take; the
//! space page tells back where its parts would lie then, so the corner can tell whether the whole
//! card would lie over the page. With no card up both rooms are nothing.

use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Global, Pixels, SharedString, Size, Window, div, px};

use crate::derive::space_page::Rect;

#[derive(Default)]
struct CornerRoom {
	/// How tall the card stands as it rests, with the room under it.
	kept: Pixels,
	/// How tall the whole card would stand, with the room under it.
	whole: Pixels,
	told: Option<PageParts>,
}

impl Global for CornerRoom {}

/// Where a space page's parts lie at its scroll top while the whole card stands in the corner,
/// taking the room `whole`: in its room `room`, whose bottom right corner is the window's, in a
/// window `window` big. `parts` is None when the page is loading or failed and has no parts to tell.
/// `file` is the open file pane's natural bounds (without shrinking for a whole card), kept apart
/// from `title_obstacles` because the drawn pane always ends cleanly above a resting title row.
/// `title_obstacles` holds the actual drawn words and panel active-controls bounds for the current
/// resting-title layout so the collapsed title row yields sideways to real controls.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageParts {
	pub(crate) space: SharedString,
	pub(crate) window: Size<Pixels>,
	pub(crate) whole: Pixels,
	pub(crate) room: Size<Pixels>,
	pub(crate) parts: Option<Vec<Rect>>,
	pub(crate) file: Option<Rect>,
	pub(crate) title_obstacles: Vec<Rect>,
}

impl PageParts {
	fn shift(&self, rect: Rect) -> Rect {
		let (dx, dy) = (f32::from(self.window.width - self.room.width), f32::from(self.window.height - self.room.height));
		Rect { x: rect.x + dx, y: rect.y + dy, ..rect }
	}

	/// The page's parts and any open file pane in the window's points, or None when the page had none to tell.
	pub(crate) fn in_window(&self) -> Option<Vec<Rect>> {
		self.parts.as_ref().map(|parts| parts.iter().copied().chain(self.file).map(|part| self.shift(part)).collect())
	}

	/// The page's actual drawn words and panel active-controls boxes in the window's points, used to
	/// yield the collapsed title row horizontally without overlapping active controls.
	pub(crate) fn title_obstacles_in_window(&self) -> Vec<Rect> {
		self.title_obstacles.iter().copied().map(|part| self.shift(part)).collect()
	}
}

fn room(cx: &App) -> Option<&CornerRoom> {
	cx.try_global::<CornerRoom>()
}

/// Keeps `kept`, the room the card rests in, and `whole`, the room the whole card would take, and
/// asks for one more frame when they change, so what was drawn before the corner this frame takes
/// them too.
pub(crate) fn keep(kept: Pixels, whole: Pixels, window: &Window, cx: &mut App) {
	let room = cx.default_global::<CornerRoom>();
	if (room.kept, room.whole) != (kept, whole) {
		(room.kept, room.whole) = (kept, whole);
		crate::motion::redraw_next_frame(window);
	}
}

/// The space page tells where its parts would lie under the whole card. A change asks for one more
/// frame, since the corner was drawn before the page.
pub(crate) fn tell(parts: PageParts, window: &Window, cx: &mut App) {
	let room = cx.default_global::<CornerRoom>();
	if room.told.as_ref() != Some(&parts) {
		room.told = Some(parts);
		crate::motion::redraw_next_frame(window);
	}
}

/// What the space page last told, if any.
pub(crate) fn told(cx: &App) -> Option<PageParts> {
	room(cx).and_then(|room| room.told.clone())
}

/// How tall the corner card stands as it rests, with the room under it; nothing with no card up.
pub(crate) fn height(cx: &App) -> Pixels {
	room(cx).map_or(px(0.), |room| room.kept)
}

/// How tall the whole corner card would stand, with the room under it; nothing with no card up.
pub(crate) fn whole(cx: &App) -> Pixels {
	room(cx).map_or(px(0.), |room| room.whole)
}

/// The empty room a page's scroll ends with.
pub(crate) fn foot(cx: &App) -> Div {
	div().flex_none().w_full().h(height(cx))
}
