//! The room the top bar keeps for the window's own buttons. On the Mac the three buttons sit in a
//! glass housing, so they are part of the bar and do not float over the fog.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, div, px};

/// A small margin at the bar's left on Windows and Linux, whose window buttons sit at its right end.
#[cfg(not(target_os = "macos"))]
const TRAFFIC_GUTTER: f32 = 8.;

/// One of the Mac's round window buttons, as drawn from the place the window is given: 14 across,
/// 23 from one's left edge to the next's.
#[cfg(target_os = "macos")]
const LIGHT: f32 = 14.;
#[cfg(target_os = "macos")]
const LIGHT_PITCH: f32 = 23.;
/// The housing is the three buttons' box grown by this on every side, so it is as tall as a tab
/// tile and its ends are half circles centered on the first and last button.
#[cfg(target_os = "macos")]
const HOUSING_ROOM: f32 = 11.;

/// The space left for the window buttons inside the bar's drag band, with the housing drawn behind
/// them. The housing is centered on the buttons, which the system draws where `traffic_lights()`
/// puts them whatever the bar's height, so it stays level with them at every text size. The room
/// ends one tile gap past the housing, so with the bar's own gap the tabs start two gaps after it.
#[cfg(target_os = "macos")]
pub(super) fn traffic_gutter(cx: &App) -> AnyElement {
	use crate::look::ActiveLook as _;
	use crate::look::glass::Glass;

	let tokens = &cx.look().tokens;
	let place = crate::look::quiet::traffic_lights();
	let (across, tall) = (LIGHT + 2. * LIGHT_PITCH + 2. * HOUSING_ROOM, LIGHT + 2. * HOUSING_ROOM);
	let housing = div()
		.absolute()
		.left(place.x - px(HOUSING_ROOM))
		.top(place.y - px(HOUSING_ROOM))
		.w(px(across))
		.h(px(tall))
		.child(crate::kit::glass::backdrop(Glass { radius: px(tall / 2.), ..tokens.glass.tile }));
	let room = place.x - px(HOUSING_ROOM) + px(across) + px(crate::kit::bar_tile::GAP);
	div().relative().flex_none().w(room).h_full().child(housing).into_any_element()
}

/// The space left for the window's buttons inside the bar's drag band: the Windows and Linux
/// buttons sit at the bar's right end, so only a small margin is kept at the left.
#[cfg(not(target_os = "macos"))]
pub(super) fn traffic_gutter(_: &App) -> AnyElement {
	div().flex_none().w(px(TRAFFIC_GUTTER)).h_full().into_any_element()
}
