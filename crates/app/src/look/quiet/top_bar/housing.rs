//! The room the top bar keeps before its tabs: for the window's own buttons, the sidebar's key
//! after them, and the sidebar as it stands beside the page. On the Mac the three buttons sit in a
//! glass housing, so they are part of the bar and do not float over the fog; the sidebar's own
//! glass houses them while it is in.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, div, px};

use super::RIGHT_PAD;
use crate::kit::bar_tile::GAP;
use crate::kit::space_sidebar::slot_width;
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;

/// The room before the tabs on the bar's first line (`one`) and on its second (`two`), and on the
/// Mac how much of the window buttons' housing shows (`housed`).
#[derive(Clone, Copy)]
pub(super) struct Lead {
	pub(super) one: f32,
	pub(super) two: f32,
	#[cfg(target_os = "macos")]
	housed: f32,
}

/// The room before the tabs this frame. Shut, the sidebar's key follows the window's buttons; as
/// the sidebar comes in beside the page the tabs move over with the page, to start after it.
pub(super) fn lead(parts: &FrameParts, cx: &App) -> Lead {
	let buttons = f32::from(gutter_width());
	let Some(sidebar) = parts.sidebar.as_ref() else {
		return Lead {
			one: buttons,
			two: RIGHT_PAD,
			#[cfg(target_os = "macos")]
			housed: 1.,
		};
	};
	let key = (f32::from(cx.look().tokens.size.bar_tile_h()) + GAP) * sidebar.key_room;
	let shut = buttons + key;
	let beside = slot_width(sidebar.width) + GAP;
	Lead {
		one: shut + (beside - shut).max(0.) * sidebar.beside,
		two: RIGHT_PAD + (beside + GAP - RIGHT_PAD).max(0.) * sidebar.beside,
		#[cfg(target_os = "macos")]
		housed: 1. - sidebar.shown,
	}
}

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
pub(super) fn traffic_gutter(lead: Lead, cx: &App) -> AnyElement {
	use crate::look::glass::Glass;

	let tokens = &cx.look().tokens;
	let place = crate::look::quiet::traffic_lights();
	let tall = LIGHT + 2. * HOUSING_ROOM;
	let housing = div()
		.absolute()
		.left(place.x - px(HOUSING_ROOM))
		.top(place.y - px(HOUSING_ROOM))
		.w(px(HOUSING_ACROSS))
		.h(px(tall))
		.opacity(lead.housed)
		.child(crate::kit::glass::backdrop(Glass { radius: px(tall / 2.), ..tokens.glass.tile }));
	div().relative().flex_none().w(px(lead.one)).h_full().child(housing).into_any_element()
}

/// The housing's width: the three buttons' box and its room on both sides.
#[cfg(target_os = "macos")]
const HOUSING_ACROSS: f32 = LIGHT + 2. * LIGHT_PITCH + 2. * HOUSING_ROOM;

/// How wide `traffic_gutter` is.
#[cfg(target_os = "macos")]
pub(super) fn gutter_width() -> Pixels {
	crate::look::quiet::traffic_lights().x - px(HOUSING_ROOM) + px(HOUSING_ACROSS) + px(crate::kit::bar_tile::GAP)
}

/// The space left for the window's buttons inside the bar's drag band: the Windows and Linux
/// buttons sit at the bar's right end, so only a small margin is kept at the left.
#[cfg(not(target_os = "macos"))]
pub(super) fn traffic_gutter(lead: Lead, _: &App) -> AnyElement {
	div().flex_none().w(px(lead.one)).h_full().into_any_element()
}

/// How wide `traffic_gutter` is.
#[cfg(not(target_os = "macos"))]
pub(super) fn gutter_width() -> Pixels {
	px(TRAFFIC_GUTTER)
}
